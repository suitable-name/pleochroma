//! [`Accumulator`]: the epoch-gated radiance sum a viewer keeps for one connection's
//! worth of remote rendering.
//!
//! # The invariant this exists to enforce
//!
//! A `CANCEL` can be in flight past a worker that's already mid-batch, so
//! `FRAME`/`PREVIEW`/`DONE` payloads for a just-cancelled request may still arrive after
//! the client has moved on to a new `request_id`. The rule that makes this safe is
//! mechanical and applies uniformly to every message: **honor/sum/display a payload iff
//! its `request_id` matches the accumulator's CURRENT epoch; drop everything else.**
//! [`Accumulator::apply`] is the one place a `request_id` is ever compared; every other
//! piece of client code goes through it rather than re-implementing the check.
//!
//! # `FRAME` vs `PREVIEW`, mirrored from `crate::messages`
//!
//! `FRAME` is a full-resolution DELTA: [`Accumulator::apply`] sums it straight into
//! [`Accumulator::buffer`]. `PREVIEW` is a cumulative, reduced-resolution snapshot: it
//! REPLACES [`Accumulator::last_preview`] rather than being summed into anything --
//! summing a reduced-resolution buffer into a full-resolution one isn't even
//! dimensionally sound. See `crate::messages`'s own module docs for the full argument.
//!
//! # Payload encodings
//!
//! A `FRAME`/`PREVIEW` payload is decoded according to its OWN header's `encoding`
//! (never the handshake's negotiated one), through the accumulator's reusable
//! [`PayloadDecoder`], with every bounded-decode check `crate::radiance::payload`
//! documents: `raw_len` must equal `width * height * 12` for this accumulator's frame
//! size (a `FRAME`) or the header's own size (a `PREVIEW`), decompression writes into
//! exactly `raw_len` bytes, and short or oversized output is an error. A compressed
//! delta sums bit-identically to the same delta sent raw.
//!
//! The picture events (`DISPLAY_FRAME`, `FINAL_IMAGE`) are epoch-gated the same way and
//! kept ENCODED (see [`PictureSnapshot`]); decode them with `crate::display` when they are
//! shown or saved. `PONG` and `CAPABILITY_CHANGED` carry no `request_id` and are always
//! reported regardless of the epoch. `ERROR` is gated exactly like `FRAME`/`PREVIEW`/`DONE`
//! when it carries a `request_id`, and reported unconditionally only when it doesn't (a
//! connection-level refusal that precedes any request); see [`crate::messages::ErrorMsg`].
//!
//! # Expected sample range: containment, not contiguity
//!
//! A caller that knows which absolute sample range it asked for can start the epoch
//! with [`Accumulator::begin_request_for_range`]. From then on every `FRAME` whose
//! `[first_sample, first_sample + samples)` does not lie inside that range is a
//! protocol bug somewhere (a worker tracing indices it was never assigned would
//! silently duplicate samples another backend also traces, biasing the merged
//! average). Such a frame is rejected with [`RadianceError::FrameOutsideRange`] (and a
//! `tracing::warn!`), so a misbehaving peer can never sum an out-of-range delta into the
//! buffer.
//!
//! The check is CONTAINMENT of each frame in the request range, never contiguity
//! between frames: a coordinator's `FRAME` carries a SET of samples gathered from
//! several lanes (not necessarily contiguous), reports `first_sample =
//! request.first_sample` and an exact `samples` count, so `[first_sample, first_sample +
//! samples)` is still inside the request range while the individual samples need not
//! be that exact interval. The sample COUNT (`samples_done`) is what the divisor uses,
//! and it is exact either way.
//!
//! A caller talking to a PLAIN worker, whose frames are contiguous sub-ranges, starts the
//! epoch with [`Accumulator::begin_request_contiguous`] instead. A frame must then begin
//! exactly where the previous ones ended (`first_sample == start + samples_done`), so a frame
//! delivered twice, or out of order, is refused with [`RadianceError::FrameNotContiguous`]
//! before it is summed. [`frames_tile`] is the matching check for a set of recorded spans
//! (a coordinator folding the frames of several lanes).
//!
//! Containment alone does not catch every misbehaving peer: two `FRAME`s that are each
//! individually inside `[start, end)` can still double-count samples if their declared
//! ranges overlap (or if either lane simply over-reports its own `samples`). So
//! [`Accumulator::apply_frame`] also checks the CUMULATIVE total: this epoch's running
//! `samples_done` plus the incoming `FRAME`'s `samples` must not exceed the range's total
//! width `end - start`. A `FRAME` that would push the total over that width is rejected
//! with [`RadianceError::SampleCountOverrun`] -- this catches an overlapping or
//! over-counted contribution that a purely per-frame containment check cannot. A `FRAME`
//! claiming zero samples is rejected with [`RadianceError::ZeroSampleFrame`].
//!
//! # What else a `FRAME` or `PREVIEW` must satisfy
//!
//! - A `FRAME` carries its own `width` and `height`; one that differs from the accumulator's
//!   is refused with [`RadianceError::FrameSizeMismatch`] before anything is summed.
//! - A `FRAME` after the `DONE` or the `ERROR` of its own request is refused with
//!   [`RadianceError::FrameAfterEnd`].
//! - A `PREVIEW` with more pixels than the accumulator's own frame is refused with
//!   [`RadianceError::PreviewLargerThanFrame`] before its payload is decoded; the size of
//!   the buffer a preview allocates is therefore bounded by the frame the caller asked for,
//!   not by the header.
//!
//! # Invalid radiance values
//!
//! A pixel of a summed `FRAME` with a non-finite or negative component is not added (the
//! tracer's own rule: dropped but still counted in `samples_done`), and neither is a pixel
//! whose sum would not be finite. The running total of skipped pixels is
//! [`Accumulator::dropped_pixels`], logged once when the epoch's `DONE` arrives.

#[cfg(test)]
mod hostile_tests;
mod lend;
mod pictures;
#[cfg(test)]
mod tests;

use crate::{
    messages::{
        DisplayEncoding, Done, ErrorMsg, FrameHeader, LostLight, Preparing, PreviewHeader,
        Progress, Stats, StreamEvent,
    },
    radiance::{BYTES_PER_PIXEL, PayloadDecoder, RadianceError, checked_frame_len},
};
use glam::Vec3;
pub use lend::LentBuffers;
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

/// A `PREVIEW`'s payload, decoded and kept as the accumulator's single
/// "most recent preview" slot -- see the module doc comment on why a new one replaces
/// (never sums with) whatever was there before.
#[derive(Debug, Clone, PartialEq)]
// `buffer: Vec<Vec3>` is float data, so `Eq` isn't derivable here.
pub struct PreviewSnapshot {
    /// Preview width in pixels, from the event header.
    pub width: u32,
    /// Preview height in pixels, from the event header.
    pub height: u32,
    /// The whole request's progress so far (not a sub-range) -- see [`FrameHeader`]'s
    /// doc comment for the analogous `FRAME` field.
    pub samples_done: u32,
    /// The decoded, reduced-resolution radiance buffer -- `width * height` long.
    pub buffer: Vec<Vec3>,
    /// What the snapshot's samples lost to failed field solves.
    pub lost: LostLight,
}

/// An 8-bit picture event's payload (`DISPLAY_FRAME` or `FINAL_IMAGE`), as received.
///
/// `bytes` is `encoding`-encoded RGBA8 -- decode it with
/// `crate::display::decode_rgba8_cow(encoding, width, height, &bytes)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureSnapshot {
    /// Picture width in pixels, from the event header.
    pub width: u32,
    /// Picture height in pixels, from the event header.
    pub height: u32,
    /// Samples the picture reflects.
    pub samples_done: u32,
    /// How `bytes` is encoded.
    pub encoding: DisplayEncoding,
    /// The payload as received.
    pub bytes: Vec<u8>,
}

/// What [`Accumulator::apply`] did with one [`StreamEvent`].
///
/// `Copy`: every variant only carries small `Copy` tags (`u32`/`u64`/`bool`, a 32-byte
/// hash), so callers can take it by value cheaply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// A `FRAME` delta was summed into [`Accumulator::buffer`].
    FrameSummed { samples_done: u32 },
    /// A `PREVIEW` snapshot replaced [`Accumulator::last_preview`].
    PreviewReplaced,
    /// A `PROGRESS` ping for the current epoch.
    Progress { samples_done: u32 },
    /// A `PREPARING` notice for the current epoch: the server is building its shader cache,
    /// `done` of `total` steps (`total == 0`: unknown). Liveness only; nothing was
    /// accumulated.
    Preparing { done: u32, total: u32 },
    /// `DONE` for the current epoch -- the request finished or was cancelled; no
    /// further payload for this epoch follows.
    Done { cancelled: bool },
    /// `ERROR` -- the worker rejected or failed a request, or refused the connection
    /// outright. Only reached for the current epoch (or for one that carries no
    /// `request_id` at all) -- see [`crate::messages::ErrorMsg`]'s doc comment; a stale
    /// one is [`Self::StaleDropped`] instead.
    WorkerError,
    /// The event's `request_id` didn't match [`Accumulator::current_request_id`] --
    /// dropped without touching `buffer` or `last_preview`. See the module doc comment.
    StaleDropped,
    /// A `DISPLAY_FRAME` for the current epoch replaced
    /// [`Accumulator::last_display_frame`].
    DisplayFrameReplaced,
    /// The `FINAL_IMAGE` for the current epoch is in
    /// [`Accumulator::final_image`]; `DONE` follows.
    FinalImageReceived,
    /// A `PONG` (not epoch-gated) answering the `PING` with this `nonce`.
    Pong { nonce: u64 },
    /// `CAPABILITY_CHANGED` (not epoch-gated); the new capability is in the event.
    CapabilityChanged,
    /// `NEED_ASSET` (not epoch-gated): the server asks for the asset with
    /// this SHA-256 before it can proceed. The caller answers with
    /// `crate::client::send_asset` (or drops the connection).
    NeedAsset { content_hash: [u8; 32] },
}

/// The epoch-gated radiance sum for one session's remote render.
///
/// Owns a `width * height` buffer that holds zeros every time
/// [`begin_request`](Self::begin_request) starts a new epoch.
pub struct Accumulator {
    width: u32,
    height: u32,
    /// `None` before the first [`begin_request`](Self::begin_request) call -- nothing
    /// is ever "current epoch" yet, so every event is dropped as stale until a request
    /// actually starts.
    current_request_id: Option<u32>,
    /// The absolute sample range `[start, end)` the current epoch's request asked
    /// for, when the caller declared one via
    /// [`begin_request_for_range`](Self::begin_request_for_range). `None` accepts any
    /// `FRAME` range (the pre-existing behaviour of [`begin_request`](Self::begin_request)).
    expected_range: Option<(u32, u32)>,
    /// Whether the declared range is walked contiguously (a plain worker): every `FRAME`
    /// must start where the previous ones ended.
    contiguous: bool,
    buffer: Vec<Vec3>,
    /// Whether `buffer` holds zeros only (an empty one does).
    clean: bool,
    /// Shared with [`Self::progress_counter`]; only the owner of the accumulator writes it.
    samples_done: Arc<AtomicU32>,
    last_preview: Option<PreviewSnapshot>,
    last_display_frame: Option<PictureSnapshot>,
    final_image: Option<PictureSnapshot>,
    /// The current epoch's `DONE.stats`, once it arrived -- see [`Self::done_stats`].
    done_stats: Option<Stats>,
    /// Whether this epoch's `DONE`, or an `ERROR` naming its request, arrived: no `FRAME`
    /// follows either.
    finished: bool,
    /// Pixels skipped this epoch for a non-finite or negative component.
    dropped_pixels: u64,
    /// See [`Self::lost_light`].
    lost: LostLight,
    /// Reusable decompression scratch for compressed payloads.
    decoder: PayloadDecoder,
}

/// Whether a `FRAME` covering `[first_sample, first_sample + samples)` lies entirely
/// inside `[start, end)`.
///
/// Containment is the only range property a `FRAME` promises (see the module doc
/// comment). Overflow-safe: a header whose end would overflow `u32` is never inside any
/// range.
#[must_use]
pub const fn frame_within_range(first_sample: u32, samples: u32, start: u32, end: u32) -> bool {
    match first_sample.checked_add(samples) {
        Some(frame_end) => first_sample >= start && frame_end <= end,
        None => false,
    }
}

/// Whether `spans` (`(first_sample, samples)` pairs) tile `[first, first + samples)`
/// exactly: sorted by start they are contiguous, non-overlapping, and cover the whole
/// range.
///
/// The check for a caller that records every frame's span, as a coordinator folding frames
/// from several lanes does; a plain worker's stream is held to the same rule frame by frame by
/// [`Accumulator::begin_request_contiguous`]. Sorts `spans`.
#[must_use]
pub fn frames_tile(spans: &mut [(u32, u32)], first: u32, samples: u32) -> bool {
    spans.sort_unstable();
    let spans: &[(u32, u32)] = spans;
    let mut next = u64::from(first);
    for &(start, len) in spans {
        if u64::from(start) != next {
            return false;
        }
        next += u64::from(len);
    }
    next == u64::from(first) + u64::from(samples)
}

impl Accumulator {
    /// Builds an empty accumulator for a `width * height` render. No request is
    /// current yet -- see [`begin_request`](Self::begin_request).
    ///
    /// # Panics
    ///
    /// Panics if `width * height * 12` bytes overflow or exceed `framing::MAX_FRAME_LEN`: such
    /// a frame cannot be sent as one message. Use [`Self::try_new`] for dimensions a caller does
    /// not control.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        match Self::try_new(width, height) {
            Ok(accumulator) => accumulator,
            Err(e) => panic!("{e}"),
        }
    }

    /// [`Self::new`] for dimensions the caller does not control.
    ///
    /// # Errors
    ///
    /// [`RadianceError::TooLarge`] if the frame's byte size overflows or exceeds
    /// `framing::MAX_FRAME_LEN` ([`checked_frame_len`]).
    pub fn try_new(width: u32, height: u32) -> Result<Self, RadianceError> {
        let pixels = Self::pixel_len(width, height)?;
        let buffer = vec![Vec3::ZERO; pixels];
        Ok(Self::build(width, height, PayloadDecoder::new(), buffer))
    }

    /// The pixel count of a `width * height` frame that can travel as one message.
    fn pixel_len(width: u32, height: u32) -> Result<usize, RadianceError> {
        checked_frame_len(width, height)
            .map(|bytes| bytes / BYTES_PER_PIXEL)
            .ok_or(RadianceError::TooLarge { width, height })
    }

    /// An accumulator with no current request; `buffer` holds zeros only.
    fn build(width: u32, height: u32, decoder: PayloadDecoder, buffer: Vec<Vec3>) -> Self {
        Self {
            width,
            height,
            current_request_id: None,
            expected_range: None,
            contiguous: false,
            buffer,
            clean: true,
            samples_done: Arc::default(),
            last_preview: None,
            last_display_frame: None,
            final_image: None,
            done_stats: None,
            finished: false,
            dropped_pixels: 0,
            lost: LostLight::NONE,
            decoder,
        }
    }

    /// Starts a new epoch: `request_id` becomes
    /// [`current_request_id`](Self::current_request_id), `buffer` is zeroed, `samples_done`
    /// resets to 0, and any pending [`last_preview`](Self::last_preview) (and picture) is
    /// cleared -- a preview from the previous, superseded request is exactly as stale as a
    /// `FRAME` from it would be.
    ///
    /// Call this the moment a new `RenderRequest` is sent, NOT when its reply starts
    /// arriving: any bytes for the OLD epoch still in flight on the wire must see the
    /// new epoch already in place so [`apply`](Self::apply) drops them.
    pub fn begin_request(&mut self, request_id: u32) {
        self.current_request_id = Some(request_id);
        self.expected_range = None;
        self.contiguous = false;
        let pixels = self.width as usize * self.height as usize;
        if self.buffer.len() != pixels {
            self.buffer = vec![Vec3::ZERO; pixels];
        } else if !self.clean {
            self.buffer.fill(Vec3::ZERO);
        }
        self.clean = true;
        self.samples_done.store(0, Ordering::Release);
        self.last_preview = None;
        self.last_display_frame = None;
        self.final_image = None;
        self.done_stats = None;
        self.finished = false;
        self.dropped_pixels = 0;
        self.lost = LostLight::NONE;
    }

    /// [`begin_request`](Self::begin_request), plus declaring the absolute sample
    /// range `[first_sample, first_sample + samples)` this request asked for -- see
    /// the module doc comment's "Expected sample range" section. A range whose end
    /// would overflow `u32` saturates at `u32::MAX`.
    pub fn begin_request_for_range(&mut self, request_id: u32, first_sample: u32, samples: u32) {
        self.begin_request(request_id);
        self.expected_range = Some((first_sample, first_sample.saturating_add(samples)));
    }

    /// [`begin_request_for_range`](Self::begin_request_for_range) for a plain worker, whose
    /// frames are contiguous sub-ranges: every `FRAME` must also begin at
    /// `first_sample + samples_done`, so a frame delivered twice or out of order is refused
    /// with [`RadianceError::FrameNotContiguous`] instead of being summed. Do not use it for a
    /// coordinator, whose frames each report the request's own `first_sample`.
    pub fn begin_request_contiguous(&mut self, request_id: u32, first_sample: u32, samples: u32) {
        self.begin_request_for_range(request_id, first_sample, samples);
        self.contiguous = true;
    }

    /// The current epoch's declared sample range `[start, end)`, if any -- see
    /// [`begin_request_for_range`](Self::begin_request_for_range).
    #[must_use]
    pub const fn expected_range(&self) -> Option<(u32, u32)> {
        self.expected_range
    }

    /// The current epoch's `request_id`, or `None` before the first
    /// [`begin_request`](Self::begin_request) call.
    #[must_use]
    pub const fn current_request_id(&self) -> Option<u32> {
        self.current_request_id
    }

    /// The running `width * height` radiance sum for the current epoch -- what every
    /// current-epoch `FRAME` has summed into so far (see [`ApplyOutcome::FrameSummed`]).
    /// May be empty before the first request of an accumulator made by
    /// [`with_lent`](Self::with_lent).
    #[must_use]
    pub fn buffer(&self) -> &[Vec3] {
        &self.buffer
    }

    /// Samples summed into [`Self::buffer`] so far for the current epoch.
    #[must_use]
    pub fn samples_done(&self) -> u32 {
        self.samples_done.load(Ordering::Acquire)
    }

    /// The samples summed so far, readable without the accumulator's lock.
    #[must_use]
    pub fn progress_counter(&self) -> Arc<AtomicU32> {
        Arc::clone(&self.samples_done)
    }

    /// Ends the accumulator and adds its sum to `total`.
    ///
    /// An empty `total` takes the buffer itself, without a pass, and leaves an empty one
    /// here; else every pixel is added and zeroed here in the same pass. A later `FRAME` of this request is refused with
    /// [`RadianceError::FrameAfterEnd`]; [`Self::samples_done`] and the last pictures stay
    /// readable.
    ///
    /// Call it once, after the request ended; `total` is empty or has this frame's length.
    pub fn move_sum_into(&mut self, total: &mut Vec<Vec3>) {
        if total.is_empty() {
            *total = std::mem::take(&mut self.buffer);
        } else {
            for (dst, src) in total.iter_mut().zip(&mut self.buffer) {
                *dst += std::mem::take(src);
            }
        }
        self.clean = self.buffer.len() <= total.len();
        self.finished = true;
    }

    /// The most recent `PREVIEW` snapshot for the current epoch, if any -- replaced
    /// (never summed) by the next one, and cleared by [`begin_request`](Self::begin_request).
    #[must_use]
    pub const fn last_preview(&self) -> Option<&PreviewSnapshot> {
        self.last_preview.as_ref()
    }

    /// The most recent `DISPLAY_FRAME` of the current epoch, still encoded.
    #[must_use]
    pub const fn last_display_frame(&self) -> Option<&PictureSnapshot> {
        self.last_display_frame.as_ref()
    }

    /// The current epoch's `FINAL_IMAGE`, still encoded, once it arrived.
    #[must_use]
    pub const fn final_image(&self) -> Option<&PictureSnapshot> {
        self.final_image.as_ref()
    }

    /// The current epoch's `DONE.stats`, once `DONE` arrived -- e.g.
    /// `reclaimed_samples` for a final-picture export where the viewer's own
    /// contribution didn't arrive in time. Cleared by
    /// [`begin_request`](Self::begin_request).
    #[must_use]
    pub const fn done_stats(&self) -> Option<Stats> {
        self.done_stats
    }

    /// Pixels of this epoch's `FRAME`s that were skipped for a non-finite or negative
    /// component. Reset by [`begin_request`](Self::begin_request).
    #[must_use]
    pub const fn dropped_pixels(&self) -> u64 {
        self.dropped_pixels
    }

    /// This accumulator's fixed `(width, height)`, set once at [`Self::new`].
    #[must_use]
    pub const fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Applies one [`StreamEvent`] (as read by [`crate::messages::read_stream_event`],
    /// `payload` being whatever it returned alongside), enforcing the epoch rule
    /// described in the module doc comment.
    ///
    /// [`StreamEvent::Pong`], [`StreamEvent::CapabilityChanged`] and
    /// [`StreamEvent::NeedAsset`] are never epoch-gated (they carry no `request_id`) and
    /// are always reported, regardless of what's currently current. [`StreamEvent::Error`]
    /// is gated exactly like a `FRAME`/`PREVIEW`/`DONE` when it names a
    /// `request_id`, and reported unconditionally only when it doesn't.
    ///
    /// # Errors
    ///
    /// Returns [`crate::radiance::RadianceError`] if a `FRAME`/`PREVIEW` payload fails
    /// to decode against its own header (wrong length, lying `raw_len`, a decompression
    /// bomb, an unsupported encoding), if a frame or preview breaks one of the rules of the
    /// module doc comment (its size, its sample range, its place after `DONE`), or a raw
    /// RGBA8 picture has the wrong length -- a malformed payload, not a stale one (a stale
    /// payload is still well-formed; it's just for the wrong epoch), so it's a hard error
    /// rather than a silent drop.
    pub fn apply(
        &mut self,
        event: &StreamEvent,
        payload: Option<&[u8]>,
    ) -> Result<ApplyOutcome, RadianceError> {
        if let Some(request_id) = event.request_id()
            && Some(request_id) != self.current_request_id
        {
            return Ok(ApplyOutcome::StaleDropped);
        }
        let bytes = payload.unwrap_or(&[]);
        match event {
            StreamEvent::Frame(header) => self.apply_frame(header, bytes),
            StreamEvent::Preview(header) => self.apply_preview(header, bytes),
            StreamEvent::Progress(Progress { samples_done, .. }) => Ok(ApplyOutcome::Progress {
                samples_done: *samples_done,
            }),
            StreamEvent::Preparing(Preparing { done, total, .. }) => Ok(ApplyOutcome::Preparing {
                done: *done,
                total: *total,
            }),
            StreamEvent::Done(Done {
                cancelled, stats, ..
            }) => {
                self.done_stats = Some(*stats);
                self.finished = true;
                if self.dropped_pixels > 0 {
                    tracing::warn!(
                        dropped_pixels = self.dropped_pixels,
                        "skipped pixels with non-finite or negative radiance in this request's frames"
                    );
                }
                Ok(ApplyOutcome::Done {
                    cancelled: *cancelled,
                })
            }
            StreamEvent::Error(ErrorMsg { request_id, .. }) => {
                // An error that names this request ends it; one without a `request_id` is a
                // connection-level refusal and ends nothing.
                self.finished |= request_id.is_some();
                Ok(ApplyOutcome::WorkerError)
            }
            StreamEvent::Pong { nonce } => Ok(ApplyOutcome::Pong { nonce: *nonce }),
            StreamEvent::CapabilityChanged { .. } => Ok(ApplyOutcome::CapabilityChanged),
            StreamEvent::NeedAsset { content_hash } => Ok(ApplyOutcome::NeedAsset {
                content_hash: *content_hash,
            }),
            StreamEvent::DisplayFrame(h) => self.apply_display(h, bytes.to_vec()),
            StreamEvent::FinalImage(h) => self.apply_final(h, bytes.to_vec()),
            // Batch replies belong to a `BatchRenderRequest`, which has no accumulator
            // (every item lands in its own PNG). One reaching a single-render accumulator
            // is a stray from another request on a shared connection: dropped like any
            // other stale reply. The viewer's batch client reads them itself. The same
            // holds for `LivePass`, the reply to a `LivePassRequest`, which the adaptive
            // export's own live-pass client reads.
            StreamEvent::BatchItemProgress(_)
            | StreamEvent::BatchItemDone(_)
            | StreamEvent::BatchItemFailed(_)
            | StreamEvent::BatchDone(_)
            | StreamEvent::LivePass(_) => Ok(ApplyOutcome::StaleDropped),
        }
    }

    /// [`apply`](Self::apply) for a payload the caller owns: a `DISPLAY_FRAME` or
    /// `FINAL_IMAGE` keeps `payload` as it is instead of copying it, every other event behaves
    /// exactly as in [`apply`](Self::apply).
    ///
    /// # Errors
    ///
    /// As [`apply`](Self::apply).
    pub fn apply_owned(
        &mut self,
        event: &StreamEvent,
        payload: Option<Vec<u8>>,
    ) -> Result<ApplyOutcome, RadianceError> {
        match event {
            StreamEvent::DisplayFrame(h) if Some(h.request_id) == self.current_request_id => {
                self.apply_display(h, payload.unwrap_or_default())
            }
            StreamEvent::FinalImage(h) if Some(h.request_id) == self.current_request_id => {
                self.apply_final(h, payload.unwrap_or_default())
            }
            _ => self.apply(event, payload.as_deref()),
        }
    }

    /// The current-epoch `FRAME` path: size, end, zero-sample and range checks, then
    /// decode-and-sum.
    fn apply_frame(
        &mut self,
        header: &FrameHeader,
        bytes: &[u8],
    ) -> Result<ApplyOutcome, RadianceError> {
        if header.width != self.width || header.height != self.height {
            tracing::warn!(
                request_id = header.request_id,
                width = header.width,
                height = header.height,
                "rejecting a FRAME whose size differs from the accumulator's"
            );
            return Err(RadianceError::FrameSizeMismatch {
                width: header.width,
                height: header.height,
                expected_width: self.width,
                expected_height: self.height,
            });
        }
        if self.finished {
            tracing::warn!(
                request_id = header.request_id,
                "rejecting a FRAME that follows the DONE or ERROR of its request"
            );
            return Err(RadianceError::FrameAfterEnd);
        }
        // The buffer was lent on: this epoch is given up and nobody reads the frame.
        if self.buffer.is_empty() && self.frame_pixels() > 0 {
            return Ok(ApplyOutcome::StaleDropped);
        }
        if header.samples == 0 {
            tracing::warn!(
                request_id = header.request_id,
                "rejecting a FRAME that claims zero samples"
            );
            return Err(RadianceError::ZeroSampleFrame);
        }
        if let Some((start, end)) = self.expected_range {
            if !frame_within_range(header.first_sample, header.samples, start, end) {
                tracing::warn!(
                    request_id = header.request_id,
                    first_sample = header.first_sample,
                    samples = header.samples,
                    expected_start = start,
                    expected_end = end,
                    "rejecting a FRAME outside the requested sample range"
                );
                return Err(RadianceError::FrameOutsideRange {
                    first_sample: header.first_sample,
                    samples: header.samples,
                    start,
                    end,
                });
            }

            if self.contiguous {
                let expected = start.saturating_add(self.samples_done());
                if header.first_sample != expected {
                    tracing::warn!(
                        request_id = header.request_id,
                        first_sample = header.first_sample,
                        expected,
                        "rejecting a FRAME that does not continue the previous ones"
                    );
                    return Err(RadianceError::FrameNotContiguous {
                        first_sample: header.first_sample,
                        expected,
                    });
                }
            }

            // Containment alone doesn't catch two individually-in-range FRAMEs whose
            // ranges overlap (or a lane that over-reports its own `samples`): check the
            // CUMULATIVE total against the range's own width too (module doc comment).
            let range_len = end - start;
            let cumulative = self.samples_done().saturating_add(header.samples);
            if cumulative > range_len {
                tracing::warn!(
                    request_id = header.request_id,
                    first_sample = header.first_sample,
                    samples = header.samples,
                    samples_done = self.samples_done(),
                    range_len,
                    "rejecting a FRAME that would push this epoch's cumulative samples_done over \
                     the requested range's width"
                );
                return Err(RadianceError::SampleCountOverrun {
                    cumulative,
                    range_len,
                });
            }
        }
        Self::check_lost(header.lost, self.frame_pixels())?;
        // Decodes straight into the running sum: a raw payload is reinterpreted in
        // place, a compressed one summed from its decompressed planes -- never an owned
        // full-frame copy first.
        self.clean = false;
        let dropped = self.decoder.decode_and_add(
            header.encoding,
            header.raw_len,
            bytes,
            self.width,
            self.height,
            &mut self.buffer,
        )?;
        self.dropped_pixels = self.dropped_pixels.saturating_add(u64::from(dropped));
        self.lost = self.lost.add(header.lost, self.frame_pixels());
        // Stored after the frame was added: whoever sees the count can rely on the sum.
        let samples_done = self.samples_done().saturating_add(header.samples);
        self.samples_done.store(samples_done, Ordering::Release);
        Ok(ApplyOutcome::FrameSummed { samples_done })
    }

    /// The current-epoch `PREVIEW` path: refuse a preview larger than the frame, decode at
    /// the header's own size, replace.
    fn apply_preview(
        &mut self,
        header: &PreviewHeader,
        bytes: &[u8],
    ) -> Result<ApplyOutcome, RadianceError> {
        let preview_pixels = u64::from(header.width) * u64::from(header.height);
        let frame_pixels = u64::from(self.width) * u64::from(self.height);
        if preview_pixels > frame_pixels {
            tracing::warn!(
                request_id = header.request_id,
                width = header.width,
                height = header.height,
                "rejecting a PREVIEW larger than the frame"
            );
            return Err(RadianceError::PreviewLargerThanFrame {
                width: header.width,
                height: header.height,
                frame_width: self.width,
                frame_height: self.height,
            });
        }
        Self::check_lost(header.lost, self.frame_pixels())?;
        let buffer = self.decoder.decode_to_vec(
            header.encoding,
            header.raw_len,
            bytes,
            header.width,
            header.height,
        )?;
        self.last_preview = Some(PreviewSnapshot {
            width: header.width,
            height: header.height,
            samples_done: header.samples_done,
            buffer,
            lost: header.lost,
        });
        Ok(ApplyOutcome::PreviewReplaced)
    }
}
