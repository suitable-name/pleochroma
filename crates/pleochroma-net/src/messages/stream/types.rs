//! The data types: per-message header/payload structs, [`ClientMessage`], and
//! [`StreamEvent`]. Wire encode/decode for these lives in [`super::wire`].

use super::LostLight;
use crate::{
    framing::MAX_FRAME_LEN,
    messages::{
        encoding::{DisplayEncoding, PayloadEncoding},
        hello::RenderCapability,
    },
    radiance::EncodedPayload,
};
use serde::{Deserialize, Serialize};

/// The largest payload of a `FRAME`: a raw radiance delta, `width * height * 12` bytes, which
/// `crate::radiance::checked_frame_len` caps at the frame cap.
pub const MAX_FRAME_PAYLOAD_LEN: u32 = MAX_FRAME_LEN;

/// The largest payload of a `PREVIEW`: a radiance snapshot, never larger than a `FRAME`.
pub const MAX_PREVIEW_PAYLOAD_LEN: u32 = MAX_FRAME_LEN;

/// The largest payload of a `DISPLAY_FRAME`: an 8-bit picture, never larger than the frame cap.
pub const MAX_DISPLAY_PAYLOAD_LEN: u32 = MAX_FRAME_LEN;

/// The largest payload of a `FINAL_IMAGE`: the finished picture, never larger than the frame
/// cap.
pub const MAX_FINAL_IMAGE_PAYLOAD_LEN: u32 = MAX_FRAME_LEN;

/// The largest payload of a `BATCH_ITEM_DONE`: one finished picture as PNG (256 MiB, half the
/// frame cap, above the 8-bit RGBA size of any picture a worker renders).
pub const MAX_BATCH_PICTURE_LEN: u32 = MAX_FRAME_LEN / 2;

/// The largest payload of a `LIVE_PASS`: 4 Mi live pixels of 24 bytes (the most one
/// `LivePassRequest` may name, see `crate::messages::live_pass`).
pub const MAX_LIVE_PASS_PAYLOAD_LEN: u32 = 4 * 1024 * 1024 * 24;

/// A payload length as the `u32` the stream headers carry. Frames are far below 4 GiB
/// (the framing layer caps a frame well under that), so a larger payload is a bug.
///
/// The length is split into its little-endian bytes, so the narrowing needs no `as` cast and
/// stays a `const fn`; a payload that does not fit panics (pinned by
/// `a_payload_length_over_u32_max_is_refused_and_one_that_fits_is_kept`).
pub const fn payload_len_u32(len: usize) -> u32 {
    let bytes = (len as u64).to_le_bytes();
    assert!(
        bytes[4] == 0 && bytes[5] == 0 && bytes[6] == 0 && bytes[7] == 0,
        "stream payload exceeds u32::MAX bytes"
    );
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

/// The `postcard`-encoded header half of a `<- FRAME` message: a DELTA, at full
/// resolution.
///
/// See the module docs for the contrast with [`PreviewHeader`] and for why the radiance
/// payload travels as a second, raw (non-`postcard`) frame.
///
/// # Which samples a FRAME carries
///
/// `samples` is EXACT: the delta is the sum of exactly that many samples per pixel, and
/// a client adds exactly that to its count. The samples all lie inside the request's
/// `[first_sample, first_sample + samples)` range. A plain worker's frames are contiguous
/// sub-ranges starting at `first_sample`; a coordinator's frame is a SET of samples
/// gathered from several lanes (not necessarily contiguous), and it reports
/// `first_sample = request.first_sample`. A client therefore checks containment of
/// `[first_sample, first_sample + samples)` in the request range, never contiguity
/// between frames (see `crate::client::accumulate`).
///
/// # Encoding
///
/// `payload_len` is the ON-WIRE size of the payload frame that follows (what
/// `framing::MAX_FRAME_LEN` bounds); `raw_len` is the decoded size, which must equal
/// `width * height * 12` for the receiver's own frame size -- see
/// `crate::radiance::payload`. `width` and `height` state that size: a receiver refuses a
/// frame whose size differs from the one it accumulates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameHeader {
    /// The request this delta belongs to.
    pub request_id: u32,
    /// See the "Which samples" section: the start of the carried range (plain worker)
    /// or the request's own `first_sample` (coordinator).
    pub first_sample: u32,
    /// Exact number of samples summed into this delta.
    pub samples: u32,
    /// Size in bytes of the payload frame that follows, as sent.
    pub payload_len: u32,
    /// How the payload is encoded.
    pub encoding: PayloadEncoding,
    /// Size in bytes of the payload once decoded.
    pub raw_len: u32,
    /// Width in pixels of the picture this delta is a sum for. `raw_len` is `width * height *
    /// 12`.
    pub width: u32,
    /// Height in pixels of the picture this delta is a sum for.
    pub height: u32,
    /// What the samples of THIS delta lost to failed field solves; a receiver adds it to the
    /// sum it adds the delta to.
    pub lost: LostLight,
}

impl FrameHeader {
    /// This header, saying what the delta's samples lost.
    #[must_use]
    pub const fn with_lost(mut self, lost: LostLight) -> Self {
        self.lost = lost;
        self
    }

    /// Builds a header for a RAW payload whose `payload_len`/`raw_len` are derived from
    /// `xyz_bytes`, so they can never disagree with the payload it's paired with in
    /// [`super::wire::write_stream_event`]. `width` and `height` are the picture size the
    /// payload is a sum for.
    #[must_use]
    pub const fn for_payload_sized(
        request_id: u32,
        first_sample: u32,
        samples: u32,
        (width, height): (u32, u32),
        xyz_bytes: &[u8],
    ) -> Self {
        Self {
            request_id,
            first_sample,
            samples,
            payload_len: payload_len_u32(xyz_bytes.len()),
            encoding: PayloadEncoding::Raw,
            raw_len: payload_len_u32(xyz_bytes.len()),
            width,
            height,
            lost: LostLight::NONE,
        }
    }

    /// Builds a header for an already-encoded payload (see
    /// [`crate::radiance::payload::PayloadEncoder::encode`]) of a `width x height` picture.
    #[must_use]
    pub const fn for_encoded_sized(
        request_id: u32,
        first_sample: u32,
        samples: u32,
        (width, height): (u32, u32),
        encoded: &EncodedPayload<'_>,
    ) -> Self {
        Self {
            request_id,
            first_sample,
            samples,
            payload_len: payload_len_u32(encoded.bytes.len()),
            encoding: encoded.encoding,
            raw_len: encoded.raw_len,
            width,
            height,
            lost: LostLight::NONE,
        }
    }
}

/// The `postcard`-encoded header half of a `<- PREVIEW` message: a CUMULATIVE,
/// reduced-resolution snapshot -- see the module docs for the contrast with
/// [`FrameHeader`].
///
/// `samples_done` is the whole request's progress so far (not a sub-range), letting a
/// viewer normalize the sum into a displayable average without waiting on `PROGRESS`.
/// `payload_len`/`encoding`/`raw_len` follow [`FrameHeader`]'s rules, with `raw_len`
/// checked against this header's own `width * height * 12`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewHeader {
    /// The request this snapshot belongs to.
    pub request_id: u32,
    /// Preview width in pixels.
    pub width: u32,
    /// Preview height in pixels.
    pub height: u32,
    /// Samples folded into the snapshot so far.
    pub samples_done: u32,
    /// Size in bytes of the payload frame that follows, as sent.
    pub payload_len: u32,
    /// How the payload is encoded.
    pub encoding: PayloadEncoding,
    /// Size in bytes of the payload once decoded.
    pub raw_len: u32,
    /// What the snapshot's samples lost to failed field solves, counted over the whole
    /// picture.
    pub lost: LostLight,
}

impl PreviewHeader {
    /// This header, saying what the snapshot's samples lost.
    #[must_use]
    pub const fn with_lost(mut self, lost: LostLight) -> Self {
        self.lost = lost;
        self
    }

    /// Builds a header for a RAW payload whose `payload_len`/`raw_len` are derived from
    /// `xyz_bytes`, so they can never disagree with the payload it's paired with in
    /// [`super::wire::write_stream_event`].
    #[must_use]
    pub const fn for_payload(
        request_id: u32,
        width: u32,
        height: u32,
        samples_done: u32,
        xyz_bytes: &[u8],
    ) -> Self {
        Self {
            request_id,
            width,
            height,
            samples_done,
            payload_len: payload_len_u32(xyz_bytes.len()),
            encoding: PayloadEncoding::Raw,
            raw_len: payload_len_u32(xyz_bytes.len()),
            lost: LostLight::NONE,
        }
    }

    /// Builds a header for an already-encoded payload, like
    /// [`FrameHeader::for_encoded_sized`].
    #[must_use]
    pub const fn for_encoded(
        request_id: u32,
        width: u32,
        height: u32,
        samples_done: u32,
        encoded: &EncodedPayload<'_>,
    ) -> Self {
        Self {
            request_id,
            width,
            height,
            samples_done,
            payload_len: payload_len_u32(encoded.bytes.len()),
            encoding: encoded.encoding,
            raw_len: encoded.raw_len,
            lost: LostLight::NONE,
        }
    }
}

/// The header half of a `<- DISPLAY_FRAME` (`TransferMode::DisplayOnly`).
///
/// A tone-mapped, denoised 8-bit picture of the whole request so far. Like `PREVIEW` it
/// is CUMULATIVE and REPLACES the previous one; unlike `PREVIEW` it is never merged with
/// anything (8-bit pixels are not additive). The payload (`payload_len` bytes, encoded
/// per `encoding`) follows as a raw frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayFrameHeader {
    /// The request this picture belongs to.
    pub request_id: u32,
    /// Samples folded into the picture so far.
    pub samples_done: u32,
    /// Picture width in pixels.
    pub width: u32,
    /// Picture height in pixels.
    pub height: u32,
    /// How the RGBA8 payload is encoded.
    pub encoding: DisplayEncoding,
    /// Size in bytes of the payload frame that follows, as sent.
    pub payload_len: u32,
    /// What the picture's samples lost to failed field solves, over the whole request so far.
    pub lost: LostLight,
}

/// The header half of a `<- FINAL_IMAGE` (the reply to a `FinalImageRequest`).
///
/// The finished picture, sent once, followed by `DONE`. The payload follows as a raw
/// frame; for `FinalOutput::PngRgba8` it is a PNG (`encoding == DisplayEncoding::Png`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinalImageHeader {
    /// The request this picture answers.
    pub request_id: u32,
    /// Picture width in pixels.
    pub width: u32,
    /// Picture height in pixels.
    pub height: u32,
    /// Samples the picture was averaged over (the request's `samples` on success).
    pub samples_done: u32,
    /// How the payload is encoded.
    pub encoding: DisplayEncoding,
    /// Size in bytes of the payload frame that follows, as sent.
    pub payload_len: u32,
    /// What the picture lost to failed field solves of the samples the server traced (the
    /// viewer counts its own contribution itself).
    pub lost: LostLight,
}

/// `<- PROGRESS`: a lightweight, cadence-paced progress ping.
///
/// Sent even under `TransferMode::FinalOnly` (where `FRAME` itself only arrives once at
/// the end), so a viewer always has SOME live feedback regardless of transfer mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    /// The request this progress belongs to.
    pub request_id: u32,
    /// Samples traced so far.
    pub samples_done: u32,
    /// Image rows the CPU tracer has finished, counted over the whole request (a render chunk) or
    /// over the connection's batch session (a batch heartbeat); never falls while the request
    /// runs. It grows INSIDE a long sub-batch or batch item, where `samples_done` stands still
    /// until the unit ends, so a coordinator can tell a tracer that works from one that is
    /// wedged. It also grows while the request is queued for processors, which is no stall. A GPU
    /// dispatch reports no rows; `0` where the sender cannot tell.
    pub rows_done: u64,
}

/// `<- PREPARING`: the server's graphics card is building its shader cache.
///
/// This request has no samples yet. `done` of `total` build steps (`total == 0`: unknown). Sent on the
/// heartbeat cadence instead of `PROGRESS` while nothing is traced; counts as liveness like
/// `PROGRESS`. Epoch-gated by `request_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preparing {
    /// The request this notice belongs to.
    pub request_id: u32,
    /// Shader-cache build steps finished so far.
    pub done: u32,
    /// Build steps in total; `0` when the server does not know.
    pub total: u32,
}

/// `<- BATCH_ITEM_PROGRESS`: one item of a `BatchRenderRequest` has been traced.
///
/// Sent per item as the worker finishes tracing it (before its PNG is encoded), so a
/// viewer's progress and stall deadlines move per picture; the batch-wide `PROGRESS`
/// heartbeat covers the quiet in between.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchItemProgress {
    /// The batch this belongs to.
    pub request_id: u32,
    /// The item within the batch.
    pub item_id: u32,
    /// Samples traced for this item so far (its full `samples` once traced).
    pub samples_done: u32,
}

/// The header half of a `<- BATCH_ITEM_DONE`: one finished picture.
///
/// The payload (`payload_len` bytes) follows as a raw frame: a PNG for
/// `BatchReply::FinalPng`. Sent exactly once per answered item, never together with a
/// [`BatchItemFailed`] for the same item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchItemDoneHeader {
    /// The batch this belongs to.
    pub request_id: u32,
    /// The item within the batch.
    pub item_id: u32,
    /// Samples the picture was averaged over (the item's `samples` on success).
    pub samples_done: u32,
    /// Size in bytes of the payload frame that follows.
    pub payload_len: u32,
    /// What this item's picture lost to failed field solves.
    pub lost: LostLight,
}

/// `<- BATCH_ITEM_FAILED`: this item produced no picture; the rest of the batch
/// carries on. `reason` is a human-readable sentence for the viewer's log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchItemFailed {
    /// The batch this belongs to.
    pub request_id: u32,
    /// The item within the batch.
    pub item_id: u32,
    /// Why no picture was produced.
    pub reason: String,
}

/// `<- BATCH_DONE`: the terminal message of a `BatchRenderRequest`, exactly once.
///
/// Sent after every `BATCH_ITEM_DONE`/`BATCH_ITEM_FAILED` of that batch. `cancelled` is `true`
/// when a `CANCEL` (or the peer closing) stopped it before every item was answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchDone {
    /// The batch that ended.
    pub request_id: u32,
    /// Whether it ended because of a `CANCEL`.
    pub cancelled: bool,
}

/// The header half of a `<- LIVE_PASS`: the reply to a `LivePassRequest`.
///
/// The payload (`payload_len = live_pixels * 24` raw bytes) follows as a raw frame -- for each
/// live pixel the pass total and the odd-sample total, see [`crate::messages::live_pass`]. Sent
/// exactly once per answered request, instead of an `ERROR` for the same request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LivePassHeader {
    /// The request this answers.
    pub request_id: u32,
    /// The absolute index of the pass's first sample, echoing the request.
    pub first_sample: u32,
    /// Samples per pixel the payload sums, echoing the request.
    pub samples: u32,
    /// Live pixels in the payload.
    pub live_pixels: u32,
    /// Size in bytes of the payload frame that follows.
    pub payload_len: u32,
    /// What the pass lost to failed field solves, over its live pixels.
    pub lost: LostLight,
}

/// `-> CANCEL`: asks the worker to stop tracing `request_id` as soon as possible,
/// without dropping the connection.
///
/// A connection drop would force a full mutual-TLS re-handshake (plus `HELLO`/`WELCOME`
/// re-verification) on the very next request -- unacceptable when the triggering
/// gesture is camera manipulation, which can fire several times a second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cancel {
    /// The request to cancel.
    pub request_id: u32,
}

/// Every message a client may send after the handshake, tagged so a worker always
/// knows which follows -- never left to be inferred from position alone.
///
/// See the module doc comment for why variant ORDER here is load-bearing across
/// differently-`cfg`-feature-flagged builds: every variant after `Library` is
/// `render`-gated and appended in order (indices 2 to 13).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ClientMessage {
    /// `-> CANCEL` for one request.
    Cancel(Cancel),
    /// A read-only design-library request -- see [`crate::library::LibraryRequest`].
    /// Always available, regardless of this crate's `render` feature.
    Library(Box<crate::library::LibraryRequest>),
    /// Boxed to keep this enum's stack footprint close to `Cancel`'s tiny one rather
    /// than every `ClientMessage` paying for `RenderRequest`'s much larger `SceneState`.
    ///
    /// `render`-feature only, declared before [`Self::TiltCurvesRequest`] (the module
    /// doc comment explains the ordering).
    #[cfg(feature = "render")]
    RenderRequest(Box<crate::messages::render::RenderRequest>),
    /// `-> TILT_CURVES`: a request for one design's full tilt-performance sweep -- see
    /// [`crate::messages::tilt::TiltCurvesRequest`]. Boxed for the same reason
    /// `RenderRequest` is.
    ///
    /// `render`-feature only, appended after `RenderRequest`.
    #[cfg(feature = "render")]
    TiltCurvesRequest(Box<crate::messages::tilt::TiltCurvesRequest>),
    /// `-> PING`: a liveness probe on an otherwise idle connection (a coordinator
    /// pings each joined worker). The server answers
    /// [`StreamEvent::Pong`] with the same `nonce` as soon as it reads it -- also while a
    /// request is streaming, interleaved with that stream's events. `render`-feature
    /// only (index 4): only render-capable peers join a coordinator.
    #[cfg(feature = "render")]
    Ping {
        /// Opaque value echoed in the `PONG`.
        nonce: u64,
    },
    /// `-> FINAL_IMAGE_REQUEST`: render and tone-map on the server, reply with one
    /// PNG -- see [`crate::messages::final_image`]. Boxed like `RenderRequest`.
    /// `render`-feature only (index 5).
    #[cfg(feature = "render")]
    FinalImageRequest(Box<crate::messages::final_image::FinalImageRequest>),
    /// `-> ASSET`: the bytes a server asked for with
    /// [`StreamEvent::NeedAsset`] -- this header, then the raw bytes as one separate frame
    /// of exactly `len` bytes (see [`crate::messages::asset`]). `render`-feature only
    /// (index 6), like every render-side variant.
    #[cfg(feature = "render")]
    Asset(crate::messages::asset::AssetHeader),
    /// `-> CONTRIBUTION`: the viewer's own share of a `FinalImageRequest`'s
    /// reserved tail -- this header, then one raw payload frame (see
    /// [`crate::messages::contribution`]). `render`-feature only (index 7).
    #[cfg(feature = "render")]
    Contribution(crate::messages::contribution::ContributionHeader),
    /// `-> BATCH_RENDER_REQUEST`: several finished pictures in one request -- see
    /// `crate::messages::batch`. Boxed like `RenderRequest`. `render`-feature only
    /// (index 8). `CANCEL` with the batch's `request_id` cancels it.
    #[cfg(feature = "render")]
    BatchRenderRequest(Box<crate::messages::batch::BatchRenderRequest>),
    /// `-> ZONING_PAYLOAD` (`render` feature, no protocol bump; index 9): the color zones of
    /// the request that follows, keyed by its `request_id` -- see
    /// [`crate::messages::zoning`]. Sent only to a peer whose `WELCOME` advertised the zoning
    /// capability (a peer without it cannot decode this index), so it never reaches a
    /// peer without the extension. Boxed like the requests.
    #[cfg(feature = "render")]
    ZoningPayload(Box<crate::messages::zoning::ZoningPayload>),
    /// `-> JOB`: a durable server job request -- submit, status, fetch, cancel,
    /// delete, list, or the upload of a job's HDR asset (see [`crate::messages::job`]). The
    /// reply is one [`crate::messages::JobResponse`], never a [`StreamEvent`]. Boxed like
    /// the requests. `render`-feature only (index 10).
    #[cfg(feature = "render")]
    Job(Box<crate::messages::job::JobRequest>),
    /// `-> LIVE_PASS_REQUEST`: one chunk of an adaptive-sampling pass, the samples of a
    /// pass for a set of live tiles -- see [`crate::messages::live_pass`]. The reply is one
    /// [`StreamEvent::LivePass`]. Boxed like the requests. `render`-feature only (index 11).
    #[cfg(feature = "render")]
    LivePassRequest(Box<crate::messages::live_pass::LivePassRequest>),
    /// `-> RI_RANGE`: one design's traced refractive-index range -- see
    /// [`crate::messages::ri_range`]. The reply is one [`crate::messages::RiRangeResponse`], not a
    /// [`StreamEvent`]. Boxed like the requests. `render`-feature only (index 12).
    #[cfg(feature = "render")]
    RiRangeRequest(Box<crate::messages::ri_range::RiRangeRequest>),
    /// `-> PATTERN_SCORE`: the final scoring of one solved Design Paths candidate -- see
    /// [`crate::messages::pattern`]. The reply is one [`crate::messages::PatternScoreResponse`],
    /// not a [`StreamEvent`]. Boxed like the requests. `render`-feature only (index 13).
    #[cfg(feature = "render")]
    PatternScore(Box<crate::messages::pattern::PatternScoreRequest>),
}

/// Delivery statistics reported on [`Done`].
///
/// Lets a viewer show when delivery fell behind the requested cadence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stats {
    /// Total samples actually traced before this request ended (finished or cancelled).
    pub samples_done: u32,
    /// Echoes the request's own `StreamConfig::cadence_ms`, so a viewer doesn't need to
    /// have kept its own request around to compare against.
    pub requested_cadence_ms: u32,
    /// Actual average interval between emissions over the life of this request, in
    /// milliseconds. Larger than `requested_cadence_ms` when the link or hardware
    /// couldn't sustain the requested cadence (deltas coalesced under backpressure); `0`
    /// if this request never emitted more than once.
    pub effective_cadence_ms: u32,
    /// Samples of a `FinalImageRequest`'s viewer-reserved range this server
    /// rendered ITSELF because the `CONTRIBUTION` did not arrive in time (or was
    /// invalid). `0` otherwise, and for every `RENDER`.
    pub reclaimed_samples: u32,
}

/// `<- DONE`: the terminal message for a `RENDER` request, exactly once.
///
/// Either it finished (`cancelled: false`) or a `CANCEL` was honored (`cancelled: true`,
/// in which case no further `FRAME`/`PREVIEW` payload for this `request_id` follows --
/// an unsent buffer is discarded rather than flushed on cancellation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Done {
    /// The request that ended.
    pub request_id: u32,
    /// Whether it ended because of a `CANCEL` (or a pipelined replacement).
    pub cancelled: bool,
    /// Delivery statistics.
    pub stats: Stats,
}

/// `<- ERROR`: a worker's rejection of a request (or `HELLO`), with a machine-readable
/// `code` (see [`crate::messages::error_codes`]) and a human-readable `message`.
///
/// # `request_id`
///
/// `Some(id)` when this refusal or failure concerns one specific request -- everything
/// from `serve::connection::requests`'s `VALIDATION_FAILED`/`TRACE_PANIC` refusals
/// through the emitter's own `StreamOutcome::Failed` -- so
/// [`crate::client::accumulate::Accumulator::apply`]
/// can drop it exactly like any other stale `FRAME`/`PREVIEW`/`DONE` when it arrives for
/// an epoch the client has already moved on from (see that module's doc comment: a
/// `CANCEL` can be in flight past a worker that's already mid-batch). `None` for a
/// refusal that precedes any request at all -- a `HELLO`-phase `BUILD_MISMATCH`/
/// `ROLE_REFUSED`, [`super::super::connection::refuse_for_capacity`]'s
/// `CONNECTION_LIMIT_REACHED`, or a `LibraryRequest` failure (the library protocol has no
/// epoch to be stale against) -- which is never epoch-gated and always reported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorMsg {
    /// One of [`crate::messages::error_codes`].
    pub code: u32,
    /// Human-readable detail.
    pub message: String,
    /// The request this error concerns, when it concerns exactly one -- see the struct
    /// doc comment. `postcard` decodes fields positionally, and the `HELLO` gate refuses a
    /// `protocol_version` mismatch before any message shaped by it crosses the wire.
    pub request_id: Option<u32>,
}

/// Every reply a worker sends after the handshake, tagged so a reader always knows which
/// follows.
///
/// That is one `RENDER` request's events from the first one through `Done`/`Error`,
/// plus the connection-level events (`Pong`, `CapabilityChanged`) and the 8-bit
/// picture events.
///
/// `Frame`, `Preview`, `DisplayFrame`, `FinalImage`, `BatchItemDone` and `LivePass` carry only
/// the small header here; the payload that goes with each follows as a second, separate raw
/// frame -- see
/// [`super::wire::write_stream_event`]/[`super::wire::read_stream_event`], the sole way
/// these variants are meant to go over the wire, and [`Self::payload_len`]. Variant
/// order is wire-load-bearing; append only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamEvent {
    /// A full-resolution radiance delta (sum it) -- see [`FrameHeader`].
    Frame(FrameHeader),
    /// A cumulative reduced-resolution snapshot (replace, never sum).
    Preview(PreviewHeader),
    /// Doubles as this stream's liveness heartbeat: emitted every cadence tick
    /// regardless of real progress, and the client treats any event (this one included)
    /// as proof of life, dropping the connection after 8s of receiving nothing. See the
    /// heartbeat note on [`crate::messages::PROTOCOL_VERSION`].
    Progress(Progress),
    /// The terminal event of a request, exactly once.
    Done(Done),
    /// A rejection or failure. Epoch-gated exactly like `Frame`/`Preview`/`Done` when it
    /// carries a `request_id` (see [`ErrorMsg`]); a connection-level refusal with no
    /// `request_id` (e.g. a `HELLO`-phase refusal) is never gated and always reported.
    Error(ErrorMsg),
    /// `<- PONG`: the answer to `ClientMessage::Ping`, echoing its `nonce`. Not
    /// tied to any request; never epoch-gated.
    Pong {
        /// The nonce from the `PING` being answered.
        nonce: u64,
    },
    /// `<- DISPLAY_FRAME`: a tone-mapped 8-bit picture, `TransferMode::DisplayOnly`
    /// only -- see [`DisplayFrameHeader`].
    DisplayFrame(DisplayFrameHeader),
    /// `<- FINAL_IMAGE`: the reply picture to a `FinalImageRequest` -- see
    /// [`FinalImageHeader`] and [`crate::messages::final_image`].
    FinalImage(FinalImageHeader),
    /// `<- CAPABILITY_CHANGED`: the server's render capacity changed since
    /// `WELCOME` (a coordinator gained its first joined worker, or lost its last). Sent
    /// between stream requests, never inside one, and only on a connection that has made a
    /// stream request (`RENDER`, `FINAL_IMAGE_REQUEST`, a batch): a library session or a
    /// connection used for one-shot requests never receives it, so it can never arrive in
    /// place of one of their single replies. Not epoch-gated. `render` is what
    /// `WELCOME.render` would say now.
    CapabilityChanged {
        /// The server's current render capability.
        render: Option<RenderCapability>,
    },
    /// `<- NEED_ASSET`: the current request's scene names an asset (an HDR
    /// map) this server does not have; the client answers with `ClientMessage::Asset`
    /// carrying exactly those bytes, and the request then proceeds (or ends with
    /// `ERROR(ASSET_FAILED)`). Sent at most once per asset per request, before any other
    /// event of that request. Carries no `request_id` (it always concerns the request
    /// being started); never epoch-gated.
    NeedAsset {
        /// SHA-256 of the wanted bytes (see `crate::messages::asset`).
        content_hash: [u8; 32],
    },
    /// `<- BATCH_ITEM_PROGRESS`: one batch item has been traced -- see
    /// [`BatchItemProgress`]. Epoch-gated by its batch's `request_id`.
    BatchItemProgress(BatchItemProgress),
    /// `<- BATCH_ITEM_DONE`: one finished picture, followed by its payload frame --
    /// see [`BatchItemDoneHeader`].
    BatchItemDone(BatchItemDoneHeader),
    /// `<- BATCH_ITEM_FAILED`: one batch item produced no picture -- see
    /// [`BatchItemFailed`].
    BatchItemFailed(BatchItemFailed),
    /// `<- BATCH_DONE`: the terminal event of a batch -- see [`BatchDone`].
    BatchDone(BatchDone),
    /// `<- LIVE_PASS`: the traced pass of a `LivePassRequest`, followed by its payload
    /// frame -- see [`LivePassHeader`].
    LivePass(LivePassHeader),
    /// `<- PREPARING`: the server is still building its shader cache, so the request has
    /// no samples yet -- see [`Preparing`]. Liveness like `Progress`. Epoch-gated by its
    /// `request_id`.
    Preparing(Preparing),
}

impl StreamEvent {
    /// The declared size of the raw payload frame that follows this event on the wire,
    /// or `None` for a variant that carries no payload.
    #[must_use]
    pub const fn payload_len(&self) -> Option<u32> {
        match self {
            Self::Frame(h) => Some(h.payload_len),
            Self::Preview(h) => Some(h.payload_len),
            Self::DisplayFrame(h) => Some(h.payload_len),
            Self::FinalImage(h) => Some(h.payload_len),
            Self::BatchItemDone(h) => Some(h.payload_len),
            Self::LivePass(h) => Some(h.payload_len),
            Self::Progress(_)
            | Self::Preparing(_)
            | Self::Done(_)
            | Self::Error(_)
            | Self::Pong { .. }
            | Self::CapabilityChanged { .. }
            | Self::NeedAsset { .. }
            | Self::BatchItemProgress(_)
            | Self::BatchItemFailed(_)
            | Self::BatchDone(_) => None,
        }
    }

    /// The largest payload frame this variant may declare, or `None` for a variant that
    /// carries no payload. A reader refuses a header over it before reading the frame.
    ///
    /// Radiance and picture payloads may reach [`MAX_FRAME_LEN`]; a batch picture is bounded
    /// by [`MAX_BATCH_PICTURE_LEN`]; a live pass by [`MAX_LIVE_PASS_PAYLOAD_LEN`], the size of its
    /// largest legal request.
    #[must_use]
    pub const fn max_payload_len(&self) -> Option<u32> {
        match self {
            Self::Frame(_) => Some(MAX_FRAME_PAYLOAD_LEN),
            Self::Preview(_) => Some(MAX_PREVIEW_PAYLOAD_LEN),
            Self::DisplayFrame(_) => Some(MAX_DISPLAY_PAYLOAD_LEN),
            Self::FinalImage(_) => Some(MAX_FINAL_IMAGE_PAYLOAD_LEN),
            Self::BatchItemDone(_) => Some(MAX_BATCH_PICTURE_LEN),
            Self::LivePass(_) => Some(MAX_LIVE_PASS_PAYLOAD_LEN),
            Self::Progress(_)
            | Self::Preparing(_)
            | Self::Done(_)
            | Self::Error(_)
            | Self::Pong { .. }
            | Self::CapabilityChanged { .. }
            | Self::NeedAsset { .. }
            | Self::BatchItemProgress(_)
            | Self::BatchItemFailed(_)
            | Self::BatchDone(_) => None,
        }
    }

    /// The `request_id` this event belongs to, or `None` for a request-less event
    /// (`Pong`, `CapabilityChanged`, `NeedAsset`, or an `Error` that doesn't concern one
    /// specific request -- see [`ErrorMsg`]'s doc comment).
    #[must_use]
    pub const fn request_id(&self) -> Option<u32> {
        match self {
            Self::Frame(h) => Some(h.request_id),
            Self::Preview(h) => Some(h.request_id),
            Self::Progress(p) => Some(p.request_id),
            Self::Preparing(p) => Some(p.request_id),
            Self::Done(d) => Some(d.request_id),
            Self::DisplayFrame(h) => Some(h.request_id),
            Self::FinalImage(h) => Some(h.request_id),
            Self::BatchItemProgress(p) => Some(p.request_id),
            Self::BatchItemDone(h) => Some(h.request_id),
            Self::BatchItemFailed(f) => Some(f.request_id),
            Self::BatchDone(d) => Some(d.request_id),
            Self::LivePass(h) => Some(h.request_id),
            Self::Error(e) => e.request_id,
            Self::Pong { .. } | Self::CapabilityChanged { .. } | Self::NeedAsset { .. } => None,
        }
    }
}
