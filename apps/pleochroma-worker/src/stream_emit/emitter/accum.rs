//! Delta coalescing and the emitter's own accumulation state: [`PendingDelta`] is the
//! shared buffer un-emitted `FRAME` deltas sum into between emissions, and
//! [`EmitterAccum`] is the running total [`super::run_stream`]'s emitter folds each
//! taken delta into.

use super::{
    super::{Output, StreamSpec, tracer::SharedState},
    display::{DisplayDenoiser, DisplayUpdate},
};
use glam::Vec3;
use pleochroma::optics::raytracer::FrameSolveReport;
use pleochroma_net::{
    SceneState,
    messages::{LostLight, NetError, TransferMode, adaptive::PeerLink},
    radiance::{self, EncodedPayload},
};
use std::sync::{Arc, Mutex};

/// Checks that every pixel of `contribution` is finite in debug builds and unit tests.
/// The tracer clears non-finite pixels before folding each sub-batch
/// (`Reporter::fold_and_notify`), and the coordinator's merger clears them in every chunk
/// it accepts. A NaN that reaches the sum affects every picture made from it.
fn debug_assert_finite(contribution: &[Vec3]) {
    if cfg!(any(debug_assertions, test)) {
        assert!(
            contribution.iter().all(|pixel| pixel.is_finite()),
            "a contribution with a non-finite pixel reached the pending delta"
        );
    }
}

/// A full-resolution radiance delta accumulated (coalesced) since it was last taken --
/// the shared buffer `run_tracer`'s sub-batches fold into and `run_stream`'s emitter
/// drains on the cadence.
///
/// Coalescing two adjacent deltas is exactly `PendingDelta::add` twice before one
/// `take`: contributions sum elementwise and sample ranges merge into one contiguous
/// union, so a delta sent as two separate `FRAME`s or one coalesced one sums identically.
pub(in crate::stream_emit) struct PendingDelta {
    buffer: Vec<Vec3>,
    /// `(first_sample, samples)` of the buffer's contents so far, or `None` if nothing
    /// has been folded in since the last `take`.
    range: Option<(u32, u32)>,
    /// What the buffer's samples lost to failed field solves; it goes out with them.
    lost: FrameSolveReport,
}

impl PendingDelta {
    pub(in crate::stream_emit) fn new(pixel_count: usize) -> Self {
        Self {
            buffer: vec![Vec3::ZERO; pixel_count],
            range: None,
            lost: FrameSolveReport::default(),
        }
    }

    /// Adds what samples folded into this delta lost to failed field solves.
    pub(in crate::stream_emit) fn add_lost(&mut self, lost: FrameSolveReport) {
        self.lost.merge(lost);
    }

    /// Takes what the pending samples lost, to send it with them.
    pub(in crate::stream_emit) fn take_lost(&mut self) -> FrameSolveReport {
        std::mem::take(&mut self.lost)
    }

    /// Adopt the first completed hybrid frame or calibration probe without copying it.
    pub(in crate::stream_emit) fn adopt(&mut self, first: u32, count: u32, sum: Vec<Vec3>) {
        debug_assert!(self.range.is_none() && self.buffer.is_empty());
        self.buffer = sum;
        self.range = Some((first, count));
    }

    /// A synchronous pass has exclusive access to the sum. Only a successful pass
    /// advances the range. Once a prefix exists, the dispatch must preserve it on failure.
    pub(in crate::stream_emit) fn extend(
        &mut self,
        first: u32,
        samples: u32,
        trace: impl FnOnce(&mut Vec<Vec3>, bool) -> bool,
    ) -> bool {
        let (start, count) = self.range.unwrap_or((first, 0));
        debug_assert_eq!(start + count, first);
        if !trace(&mut self.buffer, self.range.is_some()) {
            return false;
        }
        self.range = Some((start, count + samples));
        true
    }

    /// Folds `contribution` (the sum for sample sub-range `[first_sample, first_sample +
    /// samples)`) into this delta. Must immediately follow whatever range is already
    /// pending; debug-asserted since a violation would mean `run_tracer` is broken, not
    /// caller-supplied data.
    pub(in crate::stream_emit) fn add(
        &mut self,
        first_sample: u32,
        samples: u32,
        contribution: &[Vec3],
    ) {
        debug_assert_eq!(contribution.len(), self.buffer.len());
        debug_assert_finite(contribution);
        match self.range {
            None => {
                self.buffer.copy_from_slice(contribution);
                self.range = Some((first_sample, samples));
            }
            Some((range_first, range_samples)) => {
                debug_assert_eq!(
                    first_sample,
                    range_first + range_samples,
                    "sub-batches must coalesce in contiguous sample order"
                );
                for (acc, c) in self.buffer.iter_mut().zip(contribution) {
                    *acc += *c;
                }
                self.range = Some((range_first, range_samples + samples));
            }
        }
    }

    /// [`Self::add`] for a caller that owns its finished frame: with nothing pending the delta
    /// takes `contribution`'s buffer by an O(1) swap (the vector then holds the delta's
    /// stale buffer of the same length, which the caller overwrites before its next pass),
    /// otherwise the two are summed as in [`Self::add`].
    pub(in crate::stream_emit) fn add_owned(
        &mut self,
        first_sample: u32,
        samples: u32,
        contribution: &mut Vec<Vec3>,
    ) {
        if self.range.is_some() {
            self.add(first_sample, samples, contribution);
            return;
        }
        debug_assert_eq!(contribution.len(), self.buffer.len());
        debug_assert_finite(contribution);
        std::mem::swap(&mut self.buffer, contribution);
        self.range = Some((first_sample, samples));
    }

    /// Folds `contribution`, the sum of `samples` samples that need NOT be contiguous
    /// with what is already pending -- a coordinator's chunk from any lane. The pending
    /// range then reads `(anchor, total)`: a SET of `total` samples inside the request
    /// that starts at `anchor`, which is exactly what a coordinator `FRAME` header says
    /// (`first_sample = request.first_sample`, `samples` exact).
    pub(in crate::stream_emit) fn add_set(
        &mut self,
        anchor: u32,
        samples: u32,
        contribution: &[Vec3],
    ) {
        debug_assert_eq!(contribution.len(), self.buffer.len());
        debug_assert_finite(contribution);
        match self.range {
            None => {
                self.buffer.copy_from_slice(contribution);
                self.range = Some((anchor, samples));
            }
            Some((range_first, range_samples)) => {
                for (acc, c) in self.buffer.iter_mut().zip(contribution) {
                    *acc += *c;
                }
                self.range = Some((range_first, range_samples + samples));
            }
        }
    }

    /// Test-only: where this delta's buffer lives, to tell that a caller got that very buffer
    /// and not a copy of it.
    #[cfg(test)]
    pub(in crate::stream_emit) const fn buffer_ptr(&self) -> *const Vec3 {
        self.buffer.as_ptr()
    }

    /// Takes the whole delta out: its buffer (all zeros when nothing was added) and the range
    /// of what it holds. For a caller that owns the delta outright (a synchronous trace) and
    /// would otherwise swap it into a second buffer it allocated for the purpose.
    pub(in crate::stream_emit) fn into_parts(self) -> (Vec<Vec3>, Option<(u32, u32)>) {
        (self.buffer, self.range)
    }

    /// Exchanges this delta's buffer with `spare` via `mem::swap` -- O(1), no allocation
    /// or per-pixel copy -- resetting this delta to empty and leaving what was pending
    /// in `spare` for the caller. Returns the previous range (`None` if nothing had been
    /// added since the last swap).
    ///
    /// `spare` must be the same length as this delta's buffer (debug-asserted); its
    /// contents on the way in are never inspected, since [`Self::add`]'s first call
    /// after this always overwrites the whole buffer via `copy_from_slice`.
    ///
    /// Called by [`EmitterAccum::swap_and_fold`] (the emitter's tick and final emission) and
    /// by the tests. The swap keeps the shared `Mutex` held for O(1) work, not a copy.
    pub(in crate::stream_emit) fn swap_with(
        &mut self,
        spare: &mut Vec<Vec3>,
    ) -> Option<(u32, u32)> {
        debug_assert_eq!(
            spare.len(),
            self.buffer.len(),
            "swap_with's spare buffer must match this delta's pixel count"
        );
        std::mem::swap(&mut self.buffer, spare);
        self.range.take()
    }
}

/// The emitter's own accumulation state: a running total maintained by folding in every
/// delta taken from [`SharedState::pending_delta`], plus the spare buffer that delta
/// gets swapped into. Owned solely by `run_stream`'s emitter -- never behind the shared
/// `Mutex`, never touched by the tracer thread -- so building a `PREVIEW` or the
/// `FinalOnly` final `FRAME` never needs the lock and can never stall `run_tracer`.
///
/// [`Self::swap_and_fold`] is called every cadence tick and once more in `emit_final`,
/// regardless of `TransferMode`: `running_total` must stay current for
/// `PREVIEW` under every transfer mode, and for `FinalOnly`'s own final `FRAME` at the
/// end. Whether the swapped-out delta is ALSO written to the wire as a `FRAME` is a
/// separate decision `emit_tick`/`emit_final` make afterward.
pub(in crate::stream_emit) struct EmitterAccum {
    /// The full-resolution cumulative sum of every delta folded in so far (empty when nothing
    /// reads it, see [`Self::folds_total`]). Read (never written) by [`super::emit::write_preview`] and by `emit_final`'s
    /// `TransferMode::FinalOnly` branch.
    running_total: Vec<Vec3>,
    /// Exchanged with [`SharedState::pending_delta`]'s buffer via
    /// [`PendingDelta::swap_with`] on every [`Self::swap_and_fold`] call; holds whatever
    /// delta was most recently swapped out until the next swap overwrites it.
    spare: Vec<Vec3>,
    /// The connection's adaptive-compression state (its encoder with the reusable scratch
    /// buffers and compression context, and the bandwidth measurement). Used only by the
    /// emitter thread, so compression never runs under the shared `Mutex`.
    link: Arc<PeerLink>,
    /// A `DisplayOnly` request's denoise thread, started by the first
    /// [`Self::display_tick`] (never for any other transfer mode).
    display: Option<DisplayDenoiser>,
    /// `samples_done` as of the most recent `PREVIEW` this emitter actually wrote --
    /// `None` before the first one. See [`Self::preview_due`].
    last_preview_samples_done: Option<u32>,
    /// Whether [`Self::swap_and_fold`] folds each delta into `running_total`. Off for a request
    /// nothing reads the total of (see [`reads_running_total`]): the total is then not even
    /// allocated, and the fold would be a full-frame pass per tick.
    folds_total: bool,
    /// What the delta most recently swapped out lost to failed field solves.
    delta_lost: FrameSolveReport,
    /// What every delta so far lost, the losses of [`Self::running_total`]'s samples.
    lost: FrameSolveReport,
}

/// Whether anything of this request reads [`EmitterAccum::running_total`]: a `PREVIEW`, every
/// `DisplayOnly` tick, and the `FinalOnly` and `FINAL_IMAGE` pictures unless the producer
/// supplies the whole sum itself ([`StreamSpec::final_total_supplied`]). A `LiveProgressive`
/// request without a preview, whose output is the radiance stream itself, sends only deltas.
pub(in crate::stream_emit) fn reads_running_total(spec: &StreamSpec<'_>) -> bool {
    let stream = &spec.request.stream;
    if stream.preview.is_some() || stream.transfer_mode == TransferMode::DisplayOnly {
        return true;
    }
    if spec.final_total_supplied {
        return false;
    }
    stream.transfer_mode == TransferMode::FinalOnly || matches!(spec.output, Output::FinalImage(_))
}

impl EmitterAccum {
    /// Test-only: an accumulator whose payloads go out raw, with no compression.
    #[cfg(test)]
    pub(in crate::stream_emit) fn new(pixel_count: usize) -> Self {
        Self::with_link(
            pixel_count,
            Arc::new(PeerLink::fixed(
                pleochroma_net::messages::PayloadEncoding::Raw,
            )),
            true,
        )
    }

    /// The accumulator of `spec`'s request, its payloads encoded and sent through `link`: the
    /// running total exists only when something of the request reads it (see
    /// [`reads_running_total`]).
    pub(in crate::stream_emit) fn for_spec(spec: &StreamSpec<'_>, link: Arc<PeerLink>) -> Self {
        let scene = &spec.request.scene;
        Self::with_link(
            scene.width as usize * scene.height as usize,
            link,
            reads_running_total(spec),
        )
    }

    /// An accumulator whose payloads are encoded and sent through `link`. With `keeps_total`
    /// false there is no running total at all: no frame of memory is held for it and no delta
    /// is folded into it; deltas are still swapped out and sent.
    pub(in crate::stream_emit) fn with_link(
        pixel_count: usize,
        link: Arc<PeerLink>,
        keeps_total: bool,
    ) -> Self {
        Self {
            running_total: if keeps_total {
                vec![Vec3::ZERO; pixel_count]
            } else {
                Vec::new()
            },
            spare: vec![Vec3::ZERO; pixel_count],
            link,
            display: None,
            last_preview_samples_done: None,
            folds_total: keeps_total,
            delta_lost: FrameSolveReport::default(),
            lost: FrameSolveReport::default(),
        }
    }

    /// Test-only: seeds `running_total` directly, standing in for "several ticks'
    /// worth of deltas have already been folded in", without needing to actually drive
    /// a `SharedState` through that many swaps first.
    #[cfg(test)]
    pub(in crate::stream_emit) fn from_running_total(running_total: Vec<Vec3>) -> Self {
        let spare = vec![Vec3::ZERO; running_total.len()];
        Self {
            running_total,
            spare,
            link: Arc::new(PeerLink::fixed(
                pleochroma_net::messages::PayloadEncoding::Raw,
            )),
            display: None,
            last_preview_samples_done: None,
            folds_total: true,
            delta_lost: FrameSolveReport::default(),
            lost: FrameSolveReport::default(),
        }
    }

    /// Sends the delta most recently swapped out by [`Self::swap_and_fold`], encoded for
    /// the wire (zero-copy when the encoding is `Raw`): `write` gets the encoded payload
    /// and must write it to the socket; only that call is timed. Meaningful only when that
    /// call returned `Some`; otherwise stale-but-harmless (already folded into
    /// `running_total`), since no caller reads this without first checking the range.
    pub(in crate::stream_emit) fn send_delta(
        &self,
        write: impl FnOnce(&EncodedPayload<'_>) -> Result<(), NetError>,
    ) -> Result<(), NetError> {
        self.link
            .send_payload(radiance::as_bytes(self.delta()), write)
    }

    /// The delta for a nonempty range returned by the last swap.
    pub(super) fn delta(&self) -> &[Vec3] {
        &self.spare
    }

    /// Sends a downsampled preview using the same encoder as the delta.
    pub(in crate::stream_emit) fn send_other(
        &self,
        buffer: &[Vec3],
        write: impl FnOnce(&EncodedPayload<'_>) -> Result<(), NetError>,
    ) -> Result<(), NetError> {
        self.link.send_payload(radiance::as_bytes(buffer), write)
    }

    /// The connection's link: what `DISPLAY_FRAME`/`FINAL_IMAGE` pictures are encoded and
    /// timed through.
    pub(in crate::stream_emit) fn link(&self) -> &PeerLink {
        &self.link
    }

    /// Locks `state` just long enough to swap [`SharedState::pending_delta`]'s buffer
    /// into `self.spare` and read `samples_done`, then releases the lock before doing
    /// anything else -- no clone or socket write ever happens while this `Mutex` is
    /// held. Once unlocked, if a delta was swapped out, folds it into
    /// `self.running_total` elementwise -- the only place `running_total` is updated,
    /// entirely outside the lock.
    ///
    /// Returns the swapped-out delta's `(first_sample, samples)` range alongside
    /// `samples_done`, read under the same lock acquisition so the two can never
    /// disagree about which tick they describe.
    pub(in crate::stream_emit) fn swap_and_fold(
        &mut self,
        state: &Mutex<SharedState>,
    ) -> (Option<(u32, u32)>, u32) {
        let (range, samples_done, lost) = {
            let mut guard = crate::blocks::lock::lock(state);
            let lost = guard.pending_delta.take_lost();
            let range = guard.pending_delta.swap_with(&mut self.spare);
            (range, guard.samples_done, lost)
        };
        self.lost.merge(lost.clone());
        self.delta_lost = lost;
        if range.is_some() && self.folds_total {
            for (total, c) in self.running_total.iter_mut().zip(self.spare.iter()) {
                *total += *c;
            }
        }
        (range, samples_done)
    }

    /// What the delta of the last swap lost, for its `FRAME` header.
    pub(in crate::stream_emit) fn delta_lost(&self) -> LostLight {
        LostLight::of_report(&self.delta_lost, self.pixels())
    }

    /// What every sample swapped out so far lost, for a header of a cumulative picture.
    pub(in crate::stream_emit) fn total_lost(&self) -> LostLight {
        LostLight::of_report(&self.lost, self.pixels())
    }

    fn pixels(&self) -> u64 {
        u64::try_from(self.spare.len()).unwrap_or(u64::MAX)
    }

    /// The full-resolution cumulative sum of every delta folded in so far -- this
    /// emitter's own copy, never read from `SharedState`.
    pub(in crate::stream_emit) fn running_total(&self) -> &[Vec3] {
        &self.running_total
    }

    /// Whether a `PREVIEW` for `samples_done` (out of `sample_budget` total) should
    /// actually go out now, given whichever one this emitter last wrote.
    ///
    /// The first opportunity (nothing written yet this request) always qualifies, so a
    /// caller sees the earliest possible look rather than waiting on 1% of what may be
    /// a very large budget. Every later one needs `samples_done` to have advanced by at
    /// least 1% of `sample_budget` (floored, never less than one sample) since that
    /// last write -- otherwise a coordinator job's per-merge cadence (whose running
    /// total, and so `samples_done`, only advances when a chunk merges: see
    /// `crate::coordinator::job::producer`) would resend an unchanged `PREVIEW` on
    /// every cadence tick between merges.
    #[must_use]
    pub(in crate::stream_emit) fn preview_due(
        &self,
        samples_done: u32,
        sample_budget: u32,
    ) -> bool {
        self.last_preview_samples_done.is_none_or(|last| {
            let threshold = (sample_budget / 100).max(1);
            samples_done.saturating_sub(last) >= threshold
        })
    }

    /// Whether the last `PREVIEW` written does not yet show `samples_done` (or none was
    /// written): the final preview needs only this, not [`Self::preview_due`]'s 1% step,
    /// so a client never ends on a picture older than the finished one.
    #[must_use]
    pub(in crate::stream_emit) fn preview_stale(&self, samples_done: u32) -> bool {
        self.last_preview_samples_done != Some(samples_done)
    }

    /// Records that a `PREVIEW` reflecting `samples_done` was just written -- see
    /// [`Self::preview_due`].
    pub(in crate::stream_emit) const fn record_preview_sent(&mut self, samples_done: u32) {
        self.last_preview_samples_done = Some(samples_done);
    }

    /// A `DisplayOnly` cadence tick's picture work (see `super::display`): starts this
    /// request's denoise thread for `scene` on first use, then
    /// [`DisplayDenoiser::tick`]s it with the running total (`fresh`: samples were folded
    /// in by this tick's swap).
    pub(in crate::stream_emit) fn display_tick(
        &mut self,
        scene: &SceneState,
        fresh: bool,
        samples_done: u32,
    ) -> DisplayUpdate {
        self.display
            .get_or_insert_with(|| DisplayDenoiser::spawn(scene))
            .tick(fresh, samples_done, &self.running_total)
    }

    /// Takes this request's display denoiser (for the final picture), if a tick started
    /// one.
    pub(in crate::stream_emit) const fn take_display(&mut self) -> Option<DisplayDenoiser> {
        self.display.take()
    }
}
