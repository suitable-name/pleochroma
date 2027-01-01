//! [`Merger`]: the one merged radiance buffer and exact sample count of an image epoch.
//!
//! The contract (determinism, invalid values, memory) is written on [`Merger`], which is
//! what the crate documents.

use crate::SampleRange;
use glam::Vec3;
use pleochroma_net::radiance::shuffle::is_valid_sample;
use std::{
    collections::BTreeMap,
    fmt,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
};

#[cfg(test)]
mod tests;

/// The largest per-sample radiance a pixel component may carry: 2^94.
///
/// A chunk of `done` samples may hold components up to `done * MAX_SAMPLE_RADIANCE`;
/// larger ones are zeroed like any invalid value. The bound keeps the fold finite:
///
/// - A rounded add `fl(s + x)` is at most `x` away from the exact `s + x`, because `s`
///   itself is representable, so the merged value never exceeds twice the exact sum.
/// - The exact sum of one epoch is at most `2^94 * u32::MAX` (at most `u32::MAX`
///   samples, each below the bound).
/// - `2 * 2^94 * u32::MAX` is below `2^127`, which is below [`f32::MAX`].
///
/// The check runs once per chunk, outside the lock; the fold stays branch-free.
const MAX_SAMPLE_RADIANCE: f32 = f32::from_bits((127 + 94) << 23);

/// An external byte budget a [`Merger`] charges its parked (full-frame) buffers against.
///
/// Stops parked chunks from growing without bound behind a stalled frontier (see the
/// "Memory" section of [`Merger`]). See [`Merger::with_parked_budget`].
pub trait ParkedBudget: fmt::Debug + Send + Sync {
    /// Reserves `bytes` for one newly parked chunk; `false` refuses (nothing charged).
    fn reserve(&self, bytes: u64) -> bool;

    /// Releases `bytes` reserved by earlier [`Self::reserve`] calls once their chunks
    /// fold into the merged prefix (or the [`Merger`] is consumed by
    /// [`Merger::into_parts`] or dropped while the chunks were still parked).
    ///
    /// One call may release several reservations at once: when the chunk at the
    /// frontier arrives, every parked chunk contiguous with it folds in the same add, and
    /// `bytes` is the sum of their charges.
    fn release(&self, bytes: u64);
}

/// Why [`Merger::add`] refused a chunk. A refused chunk contributes nothing, so the
/// count always matches the buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum MergeError {
    /// The chunk's buffer is not `width * height` long.
    WrongLength {
        /// The merger's pixel count.
        expected: usize,
        /// The chunk's buffer length.
        got: usize,
    },
    /// The chunk starts before the first sample of the merger's range, or overlaps
    /// samples already merged or parked: a disjointness violation.
    Overlap {
        /// The refused chunk's first sample.
        first_sample: u32,
        /// The refused chunk's traced sample count.
        done: u32,
    },
    /// Parking this chunk would exceed the [`ParkedBudget`] passed to
    /// [`Merger::with_parked_budget`]; refused, not parked, so the count and buffer
    /// stay exactly what they were before this call.
    ParkedBudgetExceeded {
        /// The bytes this one chunk's buffer would have cost.
        bytes: u64,
        /// The merge frontier at the moment of the refusal: the chunk can park once the
        /// frontier has moved (see [`Merger::frontier`]).
        frontier: u32,
    },
    /// The chunk's range runs past the end of the merger's range (or past the last
    /// sample index, `first_sample + done` not fitting `u32`): no real chunk of this
    /// epoch does that. Nothing was touched.
    OutOfRange {
        /// The refused chunk's first sample.
        first_sample: u32,
        /// The refused chunk's traced sample count.
        done: u32,
    },
}

impl fmt::Display for MergeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongLength { expected, got } => write!(
                f,
                "chunk buffer holds {got} pixels, the image has {expected}"
            ),
            Self::Overlap { first_sample, done } => write!(
                f,
                "chunk [{first_sample}, +{done}) starts before the range or overlaps samples \
                 already merged or parked"
            ),
            Self::ParkedBudgetExceeded { bytes, frontier } => write!(
                f,
                "parking this {bytes}-byte chunk would exceed the merger's parked-bytes budget \
                 (merge frontier {frontier})"
            ),
            Self::OutOfRange { first_sample, done } => write!(
                f,
                "chunk [{first_sample}, +{done}) runs past the end of the merger's range"
            ),
        }
    }
}

impl std::error::Error for MergeError {}

/// A chunk [`Merger::try_add`] refused, handed back whole so the caller can offer it
/// again ([`Merger::add_refused`]) without tracing it again.
///
/// The buffer is already validated (see "Invalid values" on [`Merger`]), and the count
/// of pixels that validation dropped travels with it: the retry does not validate again
/// and counts them once, when the chunk is finally merged.
#[derive(Debug, Clone, PartialEq)]
pub struct Refused {
    /// Why the merger refused the chunk.
    pub error: MergeError,
    sum: Vec<Vec3>,
    dropped: u64,
}

impl Refused {
    /// The refused chunk's buffer.
    #[must_use]
    pub fn into_sum(self) -> Vec<Vec3> {
        self.sum
    }

    /// The merge frontier the refusal was waiting on when the budget refused the chunk,
    /// or `None` for a refusal no waiting can fix.
    #[must_use]
    pub const fn deferred_frontier(&self) -> Option<u32> {
        match self.error {
            MergeError::ParkedBudgetExceeded { frontier, .. } => Some(frontier),
            _ => None,
        }
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.error, f)
    }
}

impl std::error::Error for Refused {}

/// A chunk that arrived ahead of the fold's frontier.
#[derive(Debug)]
struct Parked {
    done: u32,
    sum: Vec<Vec3>,
}

#[derive(Debug)]
struct MergeState {
    /// Every chunk below `frontier`, folded in order. Allocated on the first fold.
    merged: Vec<Vec3>,
    merged_count: u32,
    /// The next sample index the fold expects.
    frontier: u32,
    /// Chunks at or past `frontier`, keyed by `first_sample`.
    parked: BTreeMap<u32, Parked>,
    parked_count: u32,
}

/// The one merged radiance buffer and exact sample count of an image epoch.
///
/// Shared by reference between the pool's lane threads (which
/// [`add`](Self::add)) and any thread that reads [`total`](Self::total) or
/// [`frontier`](Self::frontier), which take no lock.
///
/// # Determinism of the float summation
///
/// Chunks finish in whatever order the lanes happen to finish them. Adding each chunk
/// into the merged buffer on arrival would make the float rounding of the result
/// depend on thread timing. Instead the merge is a left fold **in ascending
/// `first_sample` order**, starting from zero:
///
/// ```text
/// merged = ((0 + chunk[a]) + chunk[b]) + chunk[c] + ...   with a < b < c < ...
/// ```
///
/// A chunk that arrives ahead of the fold's frontier (the next unmerged sample index)
/// is parked in a pending map keyed by its `first_sample`; whenever the chunk starting
/// exactly at the frontier arrives, it and every parked chunk contiguous with it are
/// folded in, in order. Because the samples of one epoch come from one
/// [`SampleCursor`](crate::SampleCursor), the finished chunks tile the range exactly, so
/// the frontier always reaches the end and nothing stays parked in a complete run.
///
/// **What this guarantees:** for a given partition of the range into chunks, and given
/// the own sum of each chunk, the merged buffer is bit-identical no matter which lane
/// traced which chunk or in which order they finished.
///
/// **What it does not:** the partition itself, and the sum of a chunk. With a timed
/// [`ChunkPolicy`](crate::ChunkPolicy), chunk sizes come from measured rates, so two
/// runs may cut the range differently and round differently; the results are then
/// statistically equivalent, not bit-identical. [`ChunkPolicy::fixed`](crate::ChunkPolicy::fixed)
/// (and no lane failures) makes the partition timing-independent too. Different backends
/// are never bit-identical to each other (GPU `fma` fusion), so a chunk's own sum is
/// only reproducible on the same lane, and with lanes on different backends which lane
/// traced which chunk changes the bits.
///
/// # Invalid values
///
/// A chunk sum arrives from a lane (possibly a remote, untrusted one). A pixel with a
/// non-finite or negative component, or one above 2^94 times the chunk's sample count, is
/// replaced by zero before the chunk is parked or folded -- dropped but still counted, the
/// tracer's own rule -- so no bad value, and no sum of valid ones, can poison the epoch's
/// buffer with an infinity. The same pass turns a `-0.0` component into `+0.0`, which
/// makes adopting the first chunk's buffer bit-identical to adding it onto zeros.
/// [`Self::dropped_pixels`] is the running total, for the caller to log once per request.
/// The validity test is the protocol crate's `is_valid_sample`.
///
/// # Memory
///
/// A parked chunk holds a full-frame buffer. Parking only happens while an earlier chunk
/// is still in flight, so chunks of similar duration keep the parked set to a few per
/// lane. A stalled frontier chunk (a wedged tracer that still heartbeats) breaks that:
/// the other lanes keep completing chunks that pile up in the parked set.
/// [`Self::with_parked_budget`] charges each parked chunk against an external budget and
/// refuses once it is exhausted ([`MergeError::ParkedBudgetExceeded`]). A refusal is
/// back-pressure, not a lane fault: [`Self::try_add`] hands the chunk back whole, and the
/// pool keeps it, waits for the frontier to move and offers it again
/// ([`Self::add_refused`]) instead of tracing it a second time.
#[derive(Debug)]
pub struct Merger {
    pixels: usize,
    /// The samples this merger is built for: a chunk outside it is refused.
    range: SampleRange,
    state: Mutex<MergeState>,
    /// External byte budget every newly parked chunk is charged against, if any -- see
    /// [`Self::with_parked_budget`].
    budget: Option<Arc<dyn ParkedBudget>>,
    /// Pixels zeroed so far for a non-finite or negative component, or one above
    /// `done * MAX_SAMPLE_RADIANCE` ("Invalid values").
    dropped_pixels: AtomicU64,
    /// `state.frontier`, written under the state lock, so [`Self::frontier`] never takes
    /// the lock (a caller holding its own lock can ask without nesting).
    frontier_mirror: AtomicU32,
    /// `state.merged_count + state.parked_count`, mirrored like `frontier_mirror`.
    total_mirror: AtomicU32,
}

impl Merger {
    /// An empty merge for a `pixels`-pixel image over the samples of `range`. A chunk
    /// that lies outside `range` is refused ([`MergeError::OutOfRange`]) instead of being
    /// parked until [`Self::into_parts`].
    #[must_use]
    pub const fn new(pixels: usize, range: SampleRange) -> Self {
        Self {
            pixels,
            range,
            state: Mutex::new(MergeState {
                merged: Vec::new(),
                merged_count: 0,
                frontier: range.first_sample(),
                parked: BTreeMap::new(),
                parked_count: 0,
            }),
            budget: None,
            dropped_pixels: AtomicU64::new(0),
            frontier_mirror: AtomicU32::new(range.first_sample()),
            total_mirror: AtomicU32::new(0),
        }
    }

    /// Charges every chunk this merger parks (see "Memory" on [`Merger`])
    /// against `budget`, refusing (as [`MergeError::ParkedBudgetExceeded`]) instead of
    /// parking once it says no; released again as each chunk folds.
    #[must_use]
    pub fn with_parked_budget(mut self, budget: Arc<dyn ParkedBudget>) -> Self {
        self.budget = Some(budget);
        self
    }

    /// The image's pixel count.
    #[must_use]
    pub const fn pixel_count(&self) -> usize {
        self.pixels
    }

    /// The first sample index of the range this merger was built for.
    #[must_use]
    pub const fn first_sample(&self) -> u32 {
        self.range.first_sample()
    }

    /// The samples this merger was built for.
    #[must_use]
    pub const fn range(&self) -> SampleRange {
        self.range
    }

    /// The next sample index the fold expects: every sample below it is already folded
    /// into the merged prefix. Advances as the chunk at the frontier arrives.
    ///
    /// Lock-free: reads the value [`Self::add`] last published, so a caller holding its
    /// own lock can ask without nesting.
    #[must_use]
    pub fn frontier(&self) -> u32 {
        self.frontier_mirror.load(Ordering::Acquire)
    }

    /// How many pixels of added chunks were zeroed for a non-finite or negative
    /// component, or for one above `done * MAX_SAMPLE_RADIANCE`: no genuine pixel sum of
    /// `done` samples exceeds 2^94 times `done`, so a larger one is corrupt, and zeroing it
    /// keeps a sum of valid values from overflowing to infinity ("Invalid values" on
    /// [`Merger`]).
    #[must_use]
    pub fn dropped_pixels(&self) -> u64 {
        self.dropped_pixels.load(Ordering::Relaxed)
    }

    fn lock(&self) -> MutexGuard<'_, MergeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Bytes one parked (full-frame) chunk buffer costs.
    const fn chunk_bytes(&self) -> u64 {
        (self.pixels as u64).saturating_mul(std::mem::size_of::<Vec3>() as u64)
    }

    /// Adds the chunk `[first_sample, first_sample + done)` whose summed radiance is
    /// `sum`, returning the new exact total count. `done == 0` is a no-op (and `sum`
    /// may then be empty).
    ///
    /// # Errors
    ///
    /// [`MergeError`] when `sum` has the wrong length, the chunk lies outside the
    /// merger's range, the chunk overlaps samples already added, or parking it would
    /// exceed [`Self::with_parked_budget`]'s budget; nothing is merged then, and the
    /// budget is untouched. The buffer is dropped with the error: a caller that wants to
    /// offer it again uses [`Self::try_add`].
    pub fn add(&self, first_sample: u32, done: u32, sum: Vec<Vec3>) -> Result<u32, MergeError> {
        self.try_add(first_sample, done, sum)
            .map_err(|refused| refused.error)
    }

    /// Like [`Self::add`], handing the chunk back when it is refused: the pool keeps a
    /// chunk the parked-bytes budget refused and offers it again with
    /// [`Self::add_refused`] once the frontier has moved, instead of tracing it again.
    ///
    /// # Errors
    ///
    /// [`Refused`] as for [`Self::add`], carrying the buffer; for a budget refusal the
    /// error holds the frontier at the moment of the refusal.
    pub fn try_add(&self, first_sample: u32, done: u32, sum: Vec<Vec3>) -> Result<u32, Refused> {
        self.try_add_observed(first_sample, done, sum, &mut |_| {})
    }

    /// Like [`Self::try_add`], and lends the accepted chunk's buffer to `accepted` before
    /// the merger keeps it.
    ///
    /// `accepted` is called exactly once, and only when the chunk is accepted (merged or
    /// parked); a refused chunk never reaches it. It sees the validated buffer (invalid
    /// pixels zeroed, see "Invalid values" on [`Merger`]) of the chunk itself, before the fold adds it to
    /// the merged prefix and before the first chunk's buffer is adopted as the prefix, so
    /// the caller can read what it needs from the chunk without keeping a copy of every
    /// chunk it hands over.
    ///
    /// `accepted` runs while the merger's lock is held: it must be short, must not call
    /// back into this merger, and must not panic (a panic there leaves the chunk's parked
    /// bytes reserved against the budget). `done == 0` is a no-op and does not call it.
    ///
    /// # Errors
    ///
    /// [`Refused`] as for [`Self::try_add`].
    pub fn try_add_observed(
        &self,
        first_sample: u32,
        done: u32,
        mut sum: Vec<Vec3>,
        accepted: &mut dyn FnMut(&[Vec3]),
    ) -> Result<u32, Refused> {
        if done == 0 {
            return Ok(self.total());
        }
        if let Err(error) = self.check_shape(first_sample, done, sum.len()) {
            return Err(Refused {
                error,
                sum,
                dropped: 0,
            });
        }
        let dropped = zero_invalid_pixels(&mut sum, done);
        self.merge_validated(first_sample, done, sum, dropped, accepted)
    }

    /// Offers a chunk this merger refused once ([`Self::try_add`]) again, for the same
    /// `first_sample` and `done`. The buffer is not validated a second time and the
    /// pixels its first validation dropped are counted once, when it is merged.
    ///
    /// # Errors
    ///
    /// [`Refused`] as for [`Self::try_add`].
    pub fn add_refused(
        &self,
        first_sample: u32,
        done: u32,
        refused: Refused,
    ) -> Result<u32, Refused> {
        self.add_refused_observed(first_sample, done, refused, &mut |_| {})
    }

    /// [`Self::add_refused`] with the observer of [`Self::try_add_observed`].
    ///
    /// # Errors
    ///
    /// [`Refused`] as for [`Self::try_add`].
    pub fn add_refused_observed(
        &self,
        first_sample: u32,
        done: u32,
        refused: Refused,
        accepted: &mut dyn FnMut(&[Vec3]),
    ) -> Result<u32, Refused> {
        let Refused { sum, dropped, .. } = refused;
        if let Err(error) = self.check_shape(first_sample, done, sum.len()) {
            return Err(Refused {
                error,
                sum,
                dropped,
            });
        }
        self.merge_validated(first_sample, done, sum, dropped, accepted)
    }

    /// Whether a non-empty chunk of `done` samples from `first_sample` with a `len`-pixel
    /// buffer fits this merger's range and pixel count.
    fn check_shape(&self, first_sample: u32, done: u32, len: usize) -> Result<(), MergeError> {
        let inside = first_sample
            .checked_add(done)
            .is_some_and(|end| end <= self.range.end());
        if !inside {
            return Err(MergeError::OutOfRange { first_sample, done });
        }
        if len != self.pixels {
            return Err(MergeError::WrongLength {
                expected: self.pixels,
                got: len,
            });
        }
        Ok(())
    }

    /// Merges a chunk that passed [`Self::check_shape`] and validation. `dropped` is the
    /// pixel count of its validation, added to [`Self::dropped_pixels`] once the chunk
    /// is accepted.
    fn merge_validated(
        &self,
        first_sample: u32,
        done: u32,
        sum: Vec<Vec3>,
        dropped: u64,
        accepted: &mut dyn FnMut(&[Vec3]),
    ) -> Result<u32, Refused> {
        let end = first_sample.saturating_add(done);
        let refuse = |error: MergeError, sum: Vec<Vec3>| Refused {
            error,
            sum,
            dropped,
        };
        let chunk_bytes = self.chunk_bytes();
        let mut state = self.lock();
        if overlaps(&state, first_sample, end) {
            return Err(refuse(MergeError::Overlap { first_sample, done }, sum));
        }
        // Invariant: reserved bytes equal `parked.len() * chunk_bytes`. A chunk starting
        // at the frontier folds away at once and needs no budget; any other chunk stays
        // parked, so it is charged first and refused before the state is touched.
        let parks = first_sample != state.frontier;
        if parks
            && let Some(budget) = &self.budget
            && !budget.reserve(chunk_bytes)
        {
            let frontier = state.frontier;
            return Err(refuse(
                MergeError::ParkedBudgetExceeded {
                    bytes: chunk_bytes,
                    frontier,
                },
                sum,
            ));
        }
        // Accepted for certain from here on: lend the buffer before it is parked or folded.
        accepted(&sum);
        state.parked.insert(first_sample, Parked { done, sum });
        state.parked_count += done;
        let (folded_chunks, spent) = advance_frontier(&mut state);
        if let Some(budget) = &self.budget {
            // Every folded chunk but this call's own (it was never charged) was parked.
            let released = folded_chunks.saturating_sub(usize::from(!parks));
            if released > 0 {
                budget.release(chunk_bytes.saturating_mul(released as u64));
            }
        }
        let total = state.merged_count + state.parked_count;
        self.frontier_mirror
            .store(state.frontier, Ordering::Release);
        self.total_mirror.store(total, Ordering::Release);
        drop(state);
        drop(spent);
        if dropped > 0 {
            self.dropped_pixels.fetch_add(dropped, Ordering::Relaxed);
        }
        Ok(total)
    }

    /// The exact number of samples added so far (folded plus parked). Lock-free, like
    /// [`Self::frontier`].
    #[must_use]
    pub fn total(&self) -> u32 {
        self.total_mirror.load(Ordering::Acquire)
    }

    /// Consumes the merger: the merged buffer (`pixel_count` long, zeros if nothing
    /// was added) and its exact sample count. Parked chunks left behind by an
    /// incomplete run (cancel, lanes lost) are folded in `first_sample` order, so this
    /// is deterministic too.
    #[must_use]
    pub fn into_parts(mut self) -> (Vec<Vec3>, u32) {
        let pixels = self.pixels;
        let parked = self.take_parked();
        let chunks = parked.len();
        let state = self.state.get_mut().unwrap_or_else(PoisonError::into_inner);
        for chunk in parked.into_values() {
            drop(fold(&mut state.merged, chunk.sum));
            state.merged_count += chunk.done;
        }
        if state.merged.is_empty() {
            state.merged = vec![Vec3::ZERO; pixels];
        }
        let parts = (std::mem::take(&mut state.merged), state.merged_count);
        self.release_parked(chunks);
        parts
    }

    /// Empties the parked map. The caller returns the chunks' budget charge with
    /// [`Self::release_parked`] once their buffers are freed or folded, so the charge is
    /// returned exactly once however the merger ends ([`Self::into_parts`] or [`Drop`]).
    fn take_parked(&mut self) -> BTreeMap<u32, Parked> {
        let state = self.state.get_mut().unwrap_or_else(PoisonError::into_inner);
        state.parked_count = 0;
        std::mem::take(&mut state.parked)
    }

    /// Returns the budget charge of `chunks` parked chunks taken by [`Self::take_parked`].
    fn release_parked(&self, chunks: usize) {
        if let Some(budget) = &self.budget
            && chunks > 0
        {
            budget.release(self.chunk_bytes().saturating_mul(chunks as u64));
        }
    }
}

impl Drop for Merger {
    /// Returns whatever is still charged for parked chunks, so a merger dropped without
    /// [`Merger::into_parts`] (a cancelled or exhausted run) does not leak its parked
    /// bytes into a shared budget. The buffers are freed before the budget hears of it, so
    /// it never reports as free what is still allocated.
    fn drop(&mut self) {
        let parked = self.take_parked();
        let chunks = parked.len();
        drop(parked);
        self.release_parked(chunks);
    }
}

/// Zeroes every pixel that fails [`is_valid_sample`] or has a component above
/// `done * MAX_SAMPLE_RADIANCE`, returns how many there were, and turns a `-0.0`
/// component of every kept pixel into `+0.0`.
fn zero_invalid_pixels(sum: &mut [Vec3], done: u32) -> u64 {
    // Exact in f64: a u32 times a power of two.
    let bound = f64::from(done) * f64::from(MAX_SAMPLE_RADIANCE);
    let mut dropped = 0u64;
    for pixel in sum {
        let in_bound = pixel.to_array().into_iter().all(|c| f64::from(c) <= bound);
        if is_valid_sample(*pixel) && in_bound {
            // `-0.0 + 0.0` is `+0.0` and every other value is unchanged, so the first
            // fold can adopt this buffer as `0 + chunk` without a visible difference.
            *pixel += Vec3::ZERO;
        } else {
            *pixel = Vec3::ZERO;
            dropped += 1;
        }
    }
    dropped
}

/// Whether `[first, end)` intersects the folded prefix or any parked chunk.
fn overlaps(state: &MergeState, first: u32, end: u32) -> bool {
    if first < state.frontier {
        return true;
    }
    let before = state.parked.range(..=first).next_back();
    if before.is_some_and(|(&start, chunk)| start.saturating_add(chunk.done) > first) {
        return true;
    }
    state
        .parked
        .range(first..)
        .next()
        .is_some_and(|(&start, _)| start < end)
}

/// Folds every parked chunk that starts exactly at the frontier, in order. Returns how
/// many chunks it folded and the buffers the fold is finished with, so the caller can
/// free them after releasing the state lock.
fn advance_frontier(state: &mut MergeState) -> (usize, Vec<Vec<Vec3>>) {
    let mut chunks = 0usize;
    let mut spent = Vec::new();
    while let Some(chunk) = state.parked.remove(&state.frontier) {
        spent.extend(fold(&mut state.merged, chunk.sum));
        state.frontier = state.frontier.saturating_add(chunk.done);
        state.merged_count += chunk.done;
        state.parked_count -= chunk.done;
        chunks += 1;
    }
    (chunks, spent)
}

/// `merged += sum`. The first chunk's buffer becomes `merged` (its pixels are already
/// free of `-0.0`, so this equals `0 + sum` bit for bit); the buffer of every later
/// chunk is handed back to be freed outside the lock.
fn fold(merged: &mut Vec<Vec3>, sum: Vec<Vec3>) -> Option<Vec<Vec3>> {
    if merged.is_empty() {
        *merged = sum;
        return None;
    }
    add_assign(merged, &sum);
    Some(sum)
}

fn add_assign(dst: &mut [Vec3], src: &[Vec3]) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d += *s;
    }
}
