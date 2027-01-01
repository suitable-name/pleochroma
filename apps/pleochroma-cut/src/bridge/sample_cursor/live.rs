//! [`LiveEpoch`]: one settled live-viewport image's shared sample budget and its merged
//! remote contribution.
//!
//! One `LiveEpoch` exists per settle (a new camera pose, scene or size starts a new
//! one; the old one is dropped, never carried over). It owns:
//!
//! - the epoch's [`SampleCursor`] over `[0, target_samples)`: the local tracer claims
//!   its per-frame range from it ([`LiveEpoch::claim_local`]) and the remote lane
//!   claims chunks from it ([`LiveEpoch::claim_remote`]), so every absolute sample
//!   index of the epoch is traced at most once across both backends;
//! - the remote side's merged radiance: the sum of every FINISHED chunk with its sample
//!   count, and the in-flight chunk's own [`Accumulator`] (each chunk gets a fresh one) --
//!   the live counterpart of the export's `RemoteProgress`.
//!
//! # Consistent reads
//!
//! The state is split over two mutexes. The sums are held during a pass over the whole
//! frame ([`LiveEpoch::add_remote_into`], [`LiveEpoch::merge_chunk`]). The desk holds the
//! counts and the state of the chunk, is held for a few instructions only and is never held
//! during a pass, so the window thread's questions wait for none.
//!
//! Lock order is sums, then chunk accumulator, then desk. The desk is always the last lock,
//! and nothing else is locked while it is held. The finished count changes only while the
//! sums are held, so a display read sees a chunk in flight or already merged, never both or
//! neither; the finished count and the chunk change together under the desk, so no count
//! read counts a chunk twice or not at all. The connection thread applying `FRAME`s only
//! takes the chunk accumulator's lock.

use super::SampleCursor;
use glam::Vec3;
use pleochroma_dispatch::SampleRange;
use pleochroma_net::client::{Accumulator, LentBuffers};
use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError, TryLockError,
    atomic::{AtomicU32, Ordering},
};

/// The full-frame half: held during a pass over the frame, never taken on the window thread
/// for a chunk whose end came over the connection.
struct RemoteSums {
    /// Radiance of every finished chunk, summed. The first merged chunk's buffer becomes it,
    /// so an epoch the remote side never contributes to costs no full-frame buffer.
    sum: Vec<Vec3>,
}

/// The small half: held for a few instructions only.
struct Desk {
    /// Samples folded into the sum.
    finished: u32,
    chunk: Chunk,
    /// The decoder and the zeroed sum buffer of the last finished or abandoned chunk, lent
    /// to the next chunk's accumulator instead of being rebuilt.
    lent: Option<LentBuffers>,
    /// Whether an ended chunk's samples or pictures lost light to failed crystal boundary
    /// solves.
    lost_light: bool,
}

/// The remote chunk of this epoch.
enum Chunk {
    Idle,
    Streaming {
        range: SampleRange,
        accumulator: Arc<Mutex<Accumulator>>,
        /// The accumulator's sample count, readable without its lock.
        done: Arc<AtomicU32>,
    },
    /// Merged by the connection thread; the lane has not taken note yet.
    Ended(ChunkEnd),
}

impl Chunk {
    /// The accumulator of the running chunk.
    const fn streaming(&self) -> Option<&Arc<Mutex<Accumulator>>> {
        match self {
            Self::Streaming { accumulator, .. } => Some(accumulator),
            Self::Idle | Self::Ended(_) => None,
        }
    }

    /// The range of the running chunk, if `accumulator` is its accumulator.
    fn range_of(&self, accumulator: &Arc<Mutex<Accumulator>>) -> Option<SampleRange> {
        match self {
            Self::Streaming {
                range,
                accumulator: running,
                ..
            } if Arc::ptr_eq(running, accumulator) => Some(*range),
            _ => None,
        }
    }
}

fn lock_accumulator(accumulator: &Mutex<Accumulator>) -> MutexGuard<'_, Accumulator> {
    accumulator.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether what `acc` received says it lost light: its frames, or a picture it holds.
fn accumulator_lost_light(acc: &Accumulator) -> bool {
    !acc.lost_light().is_none() || acc.last_preview().is_some_and(|p| !p.lost.is_none())
}

/// How a finished (or failed) chunk ended, as [`LiveEpoch::finish_chunk`] reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkEnd {
    /// The range the chunk was assigned.
    pub range: SampleRange,
    /// How many of its samples the worker actually traced and were merged -- always the
    /// valid PREFIX of `range`, never more than `range.samples()`.
    pub done: u32,
}

impl ChunkEnd {
    /// The untraced tail of the range after the merged prefix; empty when the chunk
    /// finished completely.
    #[must_use]
    pub const fn remainder(self) -> SampleRange {
        self.range.after_prefix(self.done)
    }

    /// Whether a non-empty range ended without one merged sample:
    /// a `DONE` like that is not a completion.
    #[must_use]
    pub const fn traced_nothing(self) -> bool {
        self.done == 0 && !self.range.is_empty()
    }

    /// Whether every assigned sample was traced and merged.
    #[must_use]
    pub const fn is_complete(self) -> bool {
        self.done == self.range.samples()
    }
}

/// See the module doc comment.
pub struct LiveEpoch {
    cursor: SampleCursor,
    width: u32,
    height: u32,
    /// The scene generation this epoch was dispatched for -- an opaque number from the
    /// owner's scene-identity counter (the app's `RenderContext::scene_generation`).
    /// A backend may only contribute to this epoch while tracing that same scene.
    scene_generation: u64,
    sums: Mutex<RemoteSums>,
    desk: Mutex<Desk>,
    /// Bytes [`Self::remote_snapshot`] has copied out so far, for the tests of redraw cost.
    #[cfg(test)]
    snapshot_bytes: std::sync::atomic::AtomicUsize,
    /// The [`SumsCopy`] values of this epoch that are alive, for the same tests; made by the
    /// first reader, since [`Self::new`] is `const`.
    #[cfg(test)]
    copies: std::sync::OnceLock<Arc<CopyCount>>,
}

/// How many copies of an epoch's sums are alive, and the most there were at once.
#[cfg(test)]
#[derive(Default)]
pub struct CopyCount {
    /// `(alive now, most alive at once)`.
    counts: Mutex<(usize, usize)>,
    /// Told of every change of the counts.
    changed: std::sync::Condvar,
}

#[cfg(test)]
impl CopyCount {
    fn counts(&self) -> std::sync::MutexGuard<'_, (usize, usize)> {
        self.counts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `(alive now, most alive at once)`.
    #[must_use]
    pub fn read(&self) -> (usize, usize) {
        *self.counts()
    }

    /// Returns once no copy is alive.
    pub fn wait_until_none(&self) {
        drop(
            self.changed
                .wait_while(self.counts(), |counts| counts.0 != 0)
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
    }

    fn add(&self) {
        let mut counts = self.counts();
        counts.0 += 1;
        counts.1 = counts.1.max(counts.0);
        drop(counts);
        self.changed.notify_all();
    }

    /// Stops at none, for a copy made by hand and never counted in.
    fn remove(&self) {
        let mut counts = self.counts();
        counts.0 = counts.0.saturating_sub(1);
        drop(counts);
        self.changed.notify_all();
    }
}

/// A copy of an epoch's merged sum on its way to a picture: the redraw's, then the denoise
/// pass's.
pub struct SumsCopy {
    sums: Vec<Vec3>,
    #[cfg(test)]
    count: Arc<CopyCount>,
}

impl std::ops::Deref for SumsCopy {
    type Target = [Vec3];

    fn deref(&self) -> &[Vec3] {
        &self.sums
    }
}

/// Sums that no epoch counts, for a denoise pass set up by hand.
#[cfg(test)]
impl From<Vec<Vec3>> for SumsCopy {
    fn from(sums: Vec<Vec3>) -> Self {
        Self {
            sums,
            count: Arc::default(),
        }
    }
}

#[cfg(test)]
impl Drop for SumsCopy {
    fn drop(&mut self) {
        self.count.remove();
    }
}

impl LiveEpoch {
    /// A fresh epoch for a `width x height` image whose combined budget is
    /// `target_samples` (the live view's single global sample target).
    #[must_use]
    pub const fn new(width: u32, height: u32, target_samples: u32) -> Self {
        Self {
            cursor: SampleCursor::new(0, target_samples),
            width,
            height,
            scene_generation: 0,
            sums: Mutex::new(RemoteSums { sum: Vec::new() }),
            desk: Mutex::new(Desk {
                finished: 0,
                chunk: Chunk::Idle,
                lent: None,
                lost_light: false,
            }),
            #[cfg(test)]
            snapshot_bytes: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            copies: std::sync::OnceLock::new(),
        }
    }

    /// Stamps the scene generation this epoch is for (see [`Self::scene_generation`]).
    #[must_use]
    pub const fn for_scene(mut self, scene_generation: u64) -> Self {
        self.scene_generation = scene_generation;
        self
    }

    /// The scene generation this epoch was dispatched for; `0` unless stamped with
    /// [`Self::for_scene`].
    #[must_use]
    pub const fn scene_generation(&self) -> u64 {
        self.scene_generation
    }

    fn lock_sums(&self) -> MutexGuard<'_, RemoteSums> {
        self.sums.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock_desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    const fn pixel_count(&self) -> usize {
        self.width as usize * self.height as usize
    }

    /// The image dimensions this epoch was created for.
    #[must_use]
    pub const fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Changes this image's stopping target while retaining all valid contributions.
    pub fn set_target_samples(&self, target: u32) {
        self.cursor.set_end(target);
    }

    /// The current stopping target; already assigned work may finish above it.
    #[must_use]
    pub fn target_samples(&self) -> u32 {
        self.cursor.end()
    }

    /// The local tracer's per-frame claim: up to `want` samples, a failed remote
    /// chunk's returned remainder first -- see [`SampleCursor::claim_local_bounded`]. A
    /// `RemoteOnly` lane, which has no local tracer, claims with this too: it is how that
    /// lane retries the tail of its own failed chunk.
    #[must_use]
    pub fn claim_local(&self, want: u32) -> Option<SampleRange> {
        self.cursor.claim_local_bounded(want)
    }

    /// The remote lane's chunk claim: up to `want` fresh samples from the shared pool
    /// only (never the local retry pile).
    #[must_use]
    pub fn claim_remote(&self, want: u32) -> Option<SampleRange> {
        self.cursor.claim(want)
    }

    /// Hands `range` to the local tracer after a remote chunk failed to trace it -- see
    /// [`SampleCursor::return_to_local`]. An empty range has nothing to hand back.
    pub fn return_to_local(&self, range: SampleRange) {
        if !range.is_empty() {
            self.cursor.return_to_local(range);
        }
    }

    /// Records `accumulator` as the in-flight chunk covering `range`. A `Streaming` chunk
    /// still recorded is dropped WITHOUT being merged (callers always finish or abandon a
    /// chunk before starting the next one).
    pub fn begin_chunk(&self, range: SampleRange, accumulator: Arc<Mutex<Accumulator>>) {
        let done = lock_accumulator(&accumulator).progress_counter();
        self.lock_desk().chunk = Chunk::Streaming {
            range,
            accumulator,
            done,
        };
    }

    /// Whether a remote chunk is being traced for this epoch right now, or has ended and
    /// the lane has not taken note yet.
    #[must_use]
    pub fn has_chunk_in_flight(&self) -> bool {
        !matches!(self.lock_desk().chunk, Chunk::Idle)
    }

    /// Merges the chunk whose end just arrived. Call it on the thread that received it.
    ///
    /// Adds the valid prefix (the accumulator's `samples_done`, clamped to the chunk's own
    /// length) to the finished-chunk sum and records how the chunk ended, for
    /// [`Self::finish_chunk`]. Does nothing unless `accumulator` is the running chunk's.
    pub fn merge_chunk(&self, accumulator: &Arc<Mutex<Accumulator>>) {
        let mut sums = self.lock_sums();
        let desk = self.lock_desk();
        let Some(range) = desk.chunk.range_of(accumulator) else {
            return;
        };
        drop(desk);
        let mut acc = lock_accumulator(accumulator);
        // A mismatched buffer length cannot happen for an accumulator this epoch's own
        // lane built; treated as "nothing traced" so the count stays honest.
        let merged = if acc.buffer().len() == self.pixel_count() {
            acc.samples_done().min(range.samples())
        } else {
            0
        };
        // A final-picture chunk sums no radiance; its display frame stays on screen.
        let lost =
            (merged > 0 || acc.last_display_frame().is_some()) && accumulator_lost_light(&acc);
        if merged > 0 {
            acc.move_sum_into(&mut sums.sum);
        }
        let lent = acc.lend();
        drop(acc);
        let mut desk = self.lock_desk();
        desk.finished += merged;
        desk.lost_light |= lost;
        desk.lent = Some(lent);
        // A chunk abandoned meanwhile leaves the desk as it is: its samples then stand in
        // sum and count alike, in an epoch that is given up anyway.
        if desk.chunk.range_of(accumulator).is_some() {
            desk.chunk = Chunk::Ended(ChunkEnd {
                range,
                done: merged,
            });
        }
        drop(desk);
        drop(sums);
    }

    /// Takes note of the in-flight chunk's end and returns how it ended; `None` when there
    /// is no chunk.
    ///
    /// A chunk that [`Self::merge_chunk`] already merged is only read. A chunk still
    /// streaming (its end was raised on this thread, so nothing is coming for it) is merged
    /// first.
    pub fn finish_chunk(&self) -> Option<ChunkEnd> {
        if let Some(end) = self.take_ended() {
            return Some(end);
        }
        let desk = self.lock_desk();
        let accumulator = Arc::clone(desk.chunk.streaming()?);
        drop(desk);
        self.merge_chunk(&accumulator);
        self.take_ended()
    }

    fn take_ended(&self) -> Option<ChunkEnd> {
        let mut desk = self.lock_desk();
        let Chunk::Ended(end) = desk.chunk else {
            return None;
        };
        desk.chunk = Chunk::Idle;
        drop(desk);
        Some(end)
    }

    /// Whether a chunk is being traced whose end has not been merged.
    #[must_use]
    pub fn has_chunk_streaming(&self) -> bool {
        self.lock_desk().chunk.streaming().is_some()
    }

    /// Drops the in-flight chunk WITHOUT merging anything (a drag or scene change made
    /// it worthless). Returns the range of a chunk that was still streaming; `None` when
    /// there was none or its end was merged.
    ///
    /// The decoder and buffer of a streaming chunk are kept only if its accumulator is free
    /// right now; else the next chunk makes new ones. A buffer that received samples is not
    /// lent.
    pub fn abandon_chunk(&self) -> Option<SampleRange> {
        let chunk = std::mem::replace(&mut self.lock_desk().chunk, Chunk::Idle);
        let (range, accumulator) = match chunk {
            Chunk::Idle | Chunk::Ended(_) => return None,
            Chunk::Streaming {
                range, accumulator, ..
            } => (range, accumulator),
        };
        let lent = match accumulator.try_lock() {
            Ok(mut acc) => Some(acc.lend()),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner().lend()),
            Err(TryLockError::WouldBlock) => None,
        };
        if let Some(lent) = lent {
            self.lock_desk().lent = Some(lent);
        }
        Some(range)
    }

    /// What the last ended chunk lends to the next chunk's accumulator
    /// (`Accumulator::with_lent`); `None` before any chunk ended or once it was taken.
    #[must_use]
    pub fn take_lent(&self) -> Option<LentBuffers> {
        self.lock_desk().lent.take()
    }

    /// Samples the remote side has contributed so far: every finished chunk plus the
    /// in-flight chunk's streamed progress.
    #[must_use]
    pub fn remote_done(&self) -> u32 {
        let desk = self.lock_desk();
        let live = match &desk.chunk {
            Chunk::Streaming { done, .. } => done.load(Ordering::Acquire),
            Chunk::Idle | Chunk::Ended(_) => 0,
        };
        let finished = desk.finished;
        drop(desk);
        finished + live
    }

    /// Whether what the remote side contributed to this image, in finished chunks or the
    /// in-flight one, lost light to failed crystal boundary solves.
    ///
    /// The live view's note reads this when the view is published, and a loss of the in-flight
    /// chunk alone wakes no publish: in a remote-only view the note can first appear when that
    /// chunk finishes.
    #[must_use]
    pub fn remote_lost_light(&self) -> bool {
        let desk = self.lock_desk();
        let lost = desk.lost_light;
        let streaming = desk.chunk.streaming().map(Arc::clone);
        drop(desk);
        lost || streaming.is_some_and(|acc| accumulator_lost_light(&lock_accumulator(&acc)))
    }

    /// Adds the remote side's current radiance (finished chunks plus the in-flight
    /// chunk) into `dst` and returns EXACTLY the sample count that radiance
    /// represents, read consistently under the same locks. `dst` must be this epoch's
    /// `width * height`; any other length adds nothing and returns `0`, so the returned
    /// count always matches what was actually added.
    pub fn add_remote_into(&self, dst: &mut [Vec3]) -> u32 {
        if dst.len() != self.pixel_count() {
            return 0;
        }
        let sums = self.lock_sums();
        if !sums.sum.is_empty() {
            for (d, s) in dst.iter_mut().zip(&sums.sum) {
                *d += *s;
            }
        }
        let desk = self.lock_desk();
        let mut count = desk.finished;
        let streaming = desk.chunk.streaming().map(Arc::clone);
        drop(desk);
        if let Some(accumulator) = streaming {
            let acc = lock_accumulator(&accumulator);
            if acc.buffer().len() == dst.len() {
                for (d, s) in dst.iter_mut().zip(acc.buffer()) {
                    *d += *s;
                }
                count += acc.samples_done();
            }
            drop(acc);
        }
        drop(sums);
        count
    }

    /// The remote side's current radiance as a fresh `width * height` buffer, plus its
    /// sample count -- what `RemoteOnly` displays (see [`Self::add_remote_into`]).
    #[must_use]
    pub fn remote_snapshot(&self) -> (Vec<Vec3>, u32) {
        let mut buffer = vec![Vec3::ZERO; self.pixel_count()];
        #[cfg(test)]
        self.snapshot_bytes.fetch_add(
            std::mem::size_of_val(buffer.as_slice()),
            std::sync::atomic::Ordering::SeqCst,
        );
        let count = self.add_remote_into(&mut buffer);
        (buffer, count)
    }

    /// [`Self::remote_snapshot`] as a [`SumsCopy`], the form a redraw carries.
    #[must_use]
    pub fn copy_of_sums(&self) -> (SumsCopy, u32) {
        let (sums, count) = self.remote_snapshot();
        let copy = SumsCopy {
            sums,
            #[cfg(test)]
            count: {
                let count = self.copy_count();
                count.add();
                count
            },
        };
        (copy, count)
    }

    /// Runs `work` while the sums are held, as a pass over the frame holds them.
    #[cfg(test)]
    pub fn while_sums_are_held<T>(&self, work: impl FnOnce() -> T) -> T {
        let sums = self.lock_sums();
        let value = work();
        drop(sums);
        value
    }

    /// Where the finished-chunk sum lies, to tell a moved buffer from a copied one.
    #[cfg(test)]
    #[must_use]
    pub fn sum_address(&self) -> *const Vec3 {
        self.lock_sums().sum.as_ptr()
    }

    /// Whether no chunk has been merged into the sum.
    #[cfg(test)]
    #[must_use]
    pub fn sum_is_empty(&self) -> bool {
        self.lock_sums().sum.is_empty()
    }

    /// The counter of this epoch's live copies.
    #[cfg(test)]
    #[must_use]
    pub fn copy_count(&self) -> Arc<CopyCount> {
        Arc::clone(self.copies.get_or_init(Arc::default))
    }

    /// The bytes [`Self::remote_snapshot`] has copied out of this epoch's sums.
    #[cfg(test)]
    #[must_use]
    pub fn snapshot_bytes_copied(&self) -> usize {
        self.snapshot_bytes
            .load(std::sync::atomic::Ordering::SeqCst)
    }
}
