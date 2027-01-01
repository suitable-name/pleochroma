//! One coordinator-to-worker request over a checked-out joined connection.
//!
//! Write it, read the worker's `StreamEvent`s until `DONE`/`ERROR` under the deadlines of
//! [`PatientReader`] (see `reader` for the liveness, stall and cancel rules and for forwarding
//! an HDR map), and decode the radiance.
//!
//! # What of a reply is usable
//!
//! [`Reply::settle`] decides it in one place, on every way a reply can end (`DONE`, `ERROR`, a
//! broken stream): the samples received count when they are a valid prefix of the chunk, or when
//! they are the whole chunk and their frames tile it exactly; anything else is nothing, whatever
//! ended the reply.
//!
//! # What a worker may ask
//!
//! A `NEED_ASSET` is answered once per request ([`AssetAsks`]): the protocol says at most once per
//! asset, a request names one map, and a worker that asks again is looping. A `PREPARING` counts
//! as progress only while its `done` grows (see `reader`), so a warm-up that hangs in the driver
//! is failed like any other stall.

use super::{
    fault,
    reader::{LaneTimeouts, POLL, PatientReader, WRITE_TIMEOUT, frame_payload_bound},
};
use crate::{assets::HeldAsset, coordinator::WorkerConn, serve::warmup::RemotePreparing};
use glam::Vec3;
use pleochroma_dispatch::{CancelToken, marginal_rate};
use pleochroma_net::{
    SceneState,
    client::accumulate::frames_tile,
    messages::{
        ClientMessage, ContentHash, FrameHeader, LostLight, NetError, RenderRequest, RequestIntent,
        StreamConfig, StreamEvent, TransferMode, ZoningPayload, hash_hex,
    },
    radiance::PayloadDecoder,
};
use std::{io::Write, time::Instant};

/// The cadence asked of a worker: `PROGRESS` once a second (its heartbeat), well under
/// [`LaneTimeouts::liveness`].
const WORKER_CADENCE_MS: u32 = 1000;

/// How one request on a connection ended.
pub(super) struct Reply {
    /// Summed radiance of `done` samples (`width * height` long).
    pub(super) sum: Vec<Vec3>,
    /// Samples received; after [`Self::settle`] the samples that are usable, a prefix of the
    /// request or all of it.
    pub(super) done: u32,
    /// What the `done` samples lost to failed field solves, as their frames say.
    pub(super) lost: LostLight,
    /// Whether `done` is a valid PREFIX of the request (every frame so far was contiguous
    /// from its start); a frame set that is not a prefix is only usable once complete, and
    /// then only if its frames tile the request exactly (see [`frames_tile`](pleochroma_net::client::accumulate::frames_tile)).
    prefix: bool,
    /// The worker's rendering rate, if measurable: the samples between its first and its
    /// last progress report that advanced the count, over the time between those two
    /// reports (see [`rate_from_progress`]). That span ends before the final `FRAME`'s
    /// encode, upload and decode, so it measures tracing alone. A chunk with fewer than
    /// two advancing reports falls back to the first report to `DONE`.
    pub(super) rate: Option<f64>,
    /// Why the request ended short (worker error, protocol problem), if it did.
    pub(super) error: Option<String>,
    /// The worker's own `ERROR` code, when it refused or failed the request.
    pub(super) worker_code: Option<u32>,
    /// Set when the worker's error is one the job itself decides ([`fault`]): no retry can
    /// succeed, so the lane reports it as the reason the job fails. The worker's own text.
    pub(super) fatal: Option<String>,
    /// `ASSET` transfers (HDR maps) sent to the worker for this request.
    pub(super) assets_sent: u32,
    /// `Some(why)` when the connection itself can no longer be used.
    pub(super) broken: Option<String>,
    /// Every accepted `FRAME`'s `(first_sample, samples)`, for the tiling check.
    spans: Vec<(u32, u32)>,
    /// Pixels skipped across this reply's frames for a non-finite or negative component.
    dropped_pixels: u64,
    /// Whether [`Self::settle`] threw the samples away because they cannot be merged.
    discarded: bool,
}

impl Reply {
    fn new(pixels: usize) -> Self {
        Self {
            sum: vec![Vec3::ZERO; pixels],
            done: 0,
            lost: LostLight::NONE,
            prefix: true,
            rate: None,
            error: None,
            worker_code: None,
            fatal: None,
            assets_sent: 0,
            broken: None,
            spans: Vec::new(),
            dropped_pixels: 0,
            discarded: false,
        }
    }

    fn broke(mut self, why: String) -> Self {
        self.error.get_or_insert_with(|| why.clone());
        self.broken = Some(why);
        self
    }

    /// Decides what of the reply is usable, whatever ended it (see the module doc comment):
    /// `done` stays when it is a prefix of the chunk `(first_sample, samples)` or the whole of
    /// it with frames that tile it; otherwise it becomes 0 and the reply says why. Running it
    /// again changes nothing.
    fn settle(mut self, (first_sample, samples): (u32, u32), worker_id: u32) -> Self {
        let usable = self.done == 0
            || self.prefix
            || (self.done == samples && frames_tile(&mut self.spans, first_sample, samples));
        if !usable {
            let received = self.done;
            self.error.get_or_insert_with(|| {
                format!(
                    "worker #{worker_id} sent {received} of {samples} samples whose FRAMEs are not \
                     a prefix of the chunk and do not tile it exactly; result discarded"
                )
            });
            self.done = 0;
            self.lost = LostLight::NONE;
            self.discarded = true;
        }
        self
    }
}

/// The `NEED_ASSET` a worker may raise: once per request.
#[derive(Default)]
struct AssetAsks {
    asked: bool,
}

impl AssetAsks {
    /// Whether this ask is the first of the request; every later one is a worker that loops.
    const fn allow(&mut self) -> bool {
        let first = !self.asked;
        self.asked = true;
        first
    }
}

/// The first and the last `Progress` report that advanced the sample count, each as the instant
/// it arrived and the `samples_done` it carried: the span a rate is measured over.
#[derive(Default)]
struct ProgressSpan {
    first: Option<(Instant, u32)>,
    last: Option<(Instant, u32)>,
}

impl ProgressSpan {
    /// Notes a report. Only a genuine advance moves the end of the span: a heartbeat repeating
    /// the same count, or the quiet while the frame uploads, must not.
    fn note(&mut self, samples_done: u32) {
        if samples_done == 0 {
            return;
        }
        let now = Instant::now();
        if self.first.is_none() {
            self.first = Some((now, samples_done));
        }
        if self.last.is_none_or(|(_, done)| samples_done > done) {
            self.last = Some((now, samples_done));
        }
    }
}

/// The per-chunk `RenderRequest` a joined worker gets: the job's scene byte for byte, a
/// coordinator-local `request_id`, `FinalOnly` with no preview (the coordinator makes its
/// own), and the job's `intent` (a worker builds its Stone Shadow at the quality the intent
/// picks, which must be the one the rest of the job and the viewer's local half use).
pub(super) fn worker_request(
    request_id: u32,
    scene: &SceneState,
    (first_sample, samples): (u32, u32),
    intent: RequestIntent,
) -> RenderRequest {
    RenderRequest {
        request_id,
        scene: scene.clone(),
        first_sample,
        samples,
        stream: StreamConfig {
            transfer_mode: TransferMode::FinalOnly,
            cadence_ms: WORKER_CADENCE_MS,
            preview: None,
        },
        intent,
    }
}

/// Who runs one request and under which rules (see [`run_request`]).
#[derive(Clone, Copy)]
pub(super) struct Exchange<'a> {
    /// The worker's registry id (for messages).
    pub(super) worker_id: u32,
    /// The job's cancel token.
    pub(super) cancel: &'a CancelToken,
    /// The lane's liveness deadlines.
    pub(super) timeouts: LaneTimeouts,
    /// The HDR map the coordinator holds for the job, if the scene names one.
    pub(super) asset: Option<&'a HeldAsset>,
    /// Where the worker's `PREPARING` counts go: this coordinator's, not a process-wide book.
    pub(super) preparing: &'a RemotePreparing,
}

/// Runs `request` on `conn` to its end (see the module doc comment). Never forwards the
/// worker's `ErrorMsg`: it only becomes a coordinator-worded [`Reply::error`].
///
/// Takes the request by value so the wire message is built once from it (no second copy
/// of the scene); `decoder` is the lane's long-lived one, so its plane buffer and zstd
/// context are reused across chunks.
pub(super) fn run_request(
    mut conn: &mut dyn WorkerConn,
    request: RenderRequest,
    decoder: &mut PayloadDecoder,
    exchange: Exchange<'_>,
) -> Reply {
    let (width, height) = (request.scene.width, request.scene.height);
    let reply = Reply::new(width as usize * height as usize);
    if let Err(e) = conn.set_timeouts(Some(POLL), Some(WRITE_TIMEOUT)) {
        return reply.broke(format!("could not arm the socket deadlines: {e}"));
    }
    if let Err(e) = write_zones(&mut conn, &request) {
        return reply.broke(format!("sending the chunk's color zones failed: {e}"));
    }
    let message = ClientMessage::RenderRequest(Box::new(request));
    let ClientMessage::RenderRequest(request) = &message else {
        return reply.broke("internal error: the chunk message lost its request".to_string());
    };
    let request: &RenderRequest = request;
    let reply = if let Err(e) = pleochroma_net::messages::write_message(&mut conn, &message) {
        reply.broke(format!("sending the chunk failed: {e}"))
    } else {
        let cancel = exchange.cancel;
        let mut reader = PatientReader::new(conn, request.request_id, exchange.timeouts, || {
            cancel.is_cancelled()
        })
        .with_payload_bound(frame_payload_bound(width, height));
        let finished = read_reply(&mut reader, exchange, request, decoder, reply);
        exchange.preparing.clear(exchange.worker_id);
        finished
    };
    if reply.broken.is_none() {
        let _ = conn.set_timeouts(None, None);
    }
    reply
}

/// Writes the color zones of `request`'s scene ahead of it, keyed by its `request_id`, when it
/// has any (v36).
///
/// A zoned material is written without its zones (`GemMaterial::zoning` is `serde(skip)`);
/// the joined worker keeps the payload for the request that follows
/// (`crate::serve::zoning`). It runs this coordinator's protocol version and release, so it
/// always reads it. A Ray-Traced scene carries it too (the engine renders the zones).
fn write_zones<W: Write>(conn: &mut W, request: &RenderRequest) -> Result<(), NetError> {
    ZoningPayload::for_scene(request.request_id, &request.scene).map_or(Ok(()), |payload| {
        pleochroma_net::messages::write_control_message(
            conn,
            &ClientMessage::ZoningPayload(Box::new(payload)),
        )
    })
}

/// Why [`forward_asset`] could not answer a `NEED_ASSET`.
enum ForwardAssetError {
    /// The worker asked for a hash that isn't this job's map: out of sync, the
    /// connection must be discarded.
    Protocol(String),
    /// The transport itself failed while forwarding: the connection is out of sync and
    /// must be discarded.
    Transport(String),
}

/// Answers the worker's `NEED_ASSET { hash }` from the job's held map (see the module
/// doc comment of `reader`).
fn forward_asset<F: FnMut() -> bool>(
    reader: &mut PatientReader<'_, F>,
    exchange: Exchange<'_>,
    hash: &ContentHash,
) -> Result<(), ForwardAssetError> {
    let worker_id = exchange.worker_id;
    let Some(asset) = exchange.asset.filter(|a| a.content_hash() == *hash) else {
        return Err(ForwardAssetError::Protocol(format!(
            "worker #{worker_id} asked for asset {}, which is not this job's HDR map (protocol violation)",
            hash_hex(hash)
        )));
    };
    // The job holds the bytes for as long as it lives (`HeldAsset`), so there is nothing to lose.
    let bytes = asset.bytes();
    tracing::info!(
        "coordinator: forwarding HDR map {} ({} bytes) to worker #{worker_id}",
        hash_hex(hash),
        bytes.len()
    );
    reader.send_asset(bytes, hash).map_err(|e| {
        ForwardAssetError::Transport(format!(
            "forwarding HDR map {} to worker #{worker_id}: {e}",
            hash_hex(hash)
        ))
    })
}

/// Reads events for `request` until its `DONE`/`ERROR` (or a broken stream) and settles what of
/// the reply is usable ([`Reply::settle`]), on every one of those ends.
fn read_reply<F: FnMut() -> bool>(
    reader: &mut PatientReader<'_, F>,
    exchange: Exchange<'_>,
    request: &RenderRequest,
    decoder: &mut PayloadDecoder,
    reply: Reply,
) -> Reply {
    collect_reply(reader, exchange, request, decoder, reply)
        .settle((request.first_sample, request.samples), exchange.worker_id)
}

/// Folds the worker's events into `reply` until the request ends.
fn collect_reply<F: FnMut() -> bool>(
    reader: &mut PatientReader<'_, F>,
    exchange: Exchange<'_>,
    request: &RenderRequest,
    decoder: &mut PayloadDecoder,
    mut reply: Reply,
) -> Reply {
    let worker_id = exchange.worker_id;
    let mut span = ProgressSpan::default();
    let mut asks = AssetAsks::default();
    loop {
        let (event, payload) = match reader.read_event() {
            Ok(read) => read,
            Err(e) => return reply.broke(format!("worker #{worker_id}: {e}")),
        };
        if event
            .request_id()
            .is_some_and(|id| id != request.request_id)
        {
            continue; // a late event of an earlier request on this connection
        }
        match event {
            StreamEvent::Frame(header) => {
                if let Err(why) = fold_frame(&mut reply, decoder, request, &header, payload) {
                    return reply.broke(format!("worker #{worker_id} {why}"));
                }
            }
            StreamEvent::Preparing(p) => {
                // The worker's graphics card builds its shader cache: progress only while its
                // count grows (the reader's stall clock), and the viewer's combined `PREPARING`
                // follows it.
                reader.note_preparing(p.done);
                exchange.preparing.note(worker_id, p.done, p.total);
            }
            StreamEvent::Progress(p) => {
                if p.samples_done > 0 {
                    exchange.preparing.clear(worker_id);
                }
                reader.note_progress(p.samples_done, p.rows_done);
                span.note(p.samples_done);
            }
            StreamEvent::Done(done) => {
                if reply.dropped_pixels > 0 {
                    tracing::warn!(
                        "coordinator: worker #{worker_id} sent {} pixels with non-finite or negative \
                         radiance; they were skipped",
                        reply.dropped_pixels
                    );
                }
                return finish_done(reply, request, worker_id, done.cancelled, &span);
            }
            StreamEvent::Error(e) => {
                reply.error = Some(format!(
                    "worker #{worker_id} refused or failed the chunk (worker error code {})",
                    e.code
                ));
                reply.worker_code = Some(e.code);
                reply.fatal = fault::fatal_of(worker_id, &e);
                return reply;
            }
            StreamEvent::NeedAsset { content_hash } => {
                if !asks.allow() {
                    return reply.broke(format!(
                        "worker #{worker_id} asked for its HDR map twice in one request \
                         (protocol violation)"
                    ));
                }
                match forward_asset(reader, exchange, &content_hash) {
                    Ok(()) => reply.assets_sent += 1,
                    Err(ForwardAssetError::Protocol(why) | ForwardAssetError::Transport(why)) => {
                        return reply.broke(why);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Checks one `FRAME` against its chunk and sums it into `reply`.
///
/// The frame must be non-empty, lie inside the chunk, and keep the running sample count
/// within the chunk; its stated width and height must be the request's picture size; its
/// payload must decode. Invalid pixels are skipped (and counted in
/// `reply.dropped_pixels`) but the frame's samples still count as done.
///
/// # Errors
///
/// The reason the frame was refused (the worker's connection is then discarded).
fn fold_frame(
    reply: &mut Reply,
    decoder: &mut PayloadDecoder,
    request: &RenderRequest,
    header: &FrameHeader,
    payload: Option<Vec<u8>>,
) -> Result<(), String> {
    let end = u64::from(request.first_sample) + u64::from(request.samples);
    let contained = header.samples > 0
        && header.first_sample >= request.first_sample
        && u64::from(header.first_sample) + u64::from(header.samples) <= end
        && reply
            .done
            .checked_add(header.samples)
            .is_some_and(|total| total <= request.samples);
    if !contained {
        return Err(format!(
            "sent a FRAME [{}, +{}) outside its chunk",
            header.first_sample, header.samples
        ));
    }
    if (header.width, header.height) != (request.scene.width, request.scene.height) {
        return Err(format!(
            "sent a FRAME for a {}x{} picture, the request is {}x{}",
            header.width, header.height, request.scene.width, request.scene.height
        ));
    }
    let pixels = u64::from(request.scene.width) * u64::from(request.scene.height);
    if !header.lost.fits(pixels) {
        return Err(format!(
            "sent a FRAME naming {} failed solves in {} pixels of a {pixels}-pixel picture",
            header.lost.solves, header.lost.pixels
        ));
    }
    let bytes = payload.unwrap_or_default();
    let dropped = decoder
        .decode_and_add(
            header.encoding,
            header.raw_len,
            &bytes,
            request.scene.width,
            request.scene.height,
            &mut reply.sum,
        )
        .map_err(|e| format!("sent an undecodable FRAME: {e}"))?;
    reply.dropped_pixels = reply.dropped_pixels.saturating_add(u64::from(dropped));
    reply.prefix &= header.first_sample == request.first_sample + reply.done;
    reply.done += header.samples;
    reply.lost = reply.lost.add(header.lost, pixels);
    reply.spans.push((header.first_sample, header.samples));
    Ok(())
}

/// The worker's rendering rate for a chunk of `samples`, from its first and its last
/// `Progress` report that advanced the sample count (each as the instant it arrived and the
/// `samples_done` it carried).
///
/// With two distinct advances the rate is the samples between them over the time between
/// them, so the quiet while the final `FRAME` is encoded, uploaded and decoded (it follows
/// the last advance and precedes `DONE`) is not counted as rendering. A chunk too short
/// for two advances falls back to the samples after the first report over the time since
/// it, which does include that tail. `None` when no report arrived or nothing can be
/// measured.
fn rate_from_progress(
    first: Option<(Instant, u32)>,
    last: Option<(Instant, u32)>,
    samples: u32,
    now: Instant,
) -> Option<f64> {
    let (first_at, first_done) = first?;
    last.filter(|&(_, done)| done > first_done)
        .and_then(|(last_at, last_done)| {
            marginal_rate(
                last_done - first_done,
                last_at.saturating_duration_since(first_at),
            )
        })
        .or_else(|| {
            marginal_rate(
                samples.saturating_sub(first_done),
                now.saturating_duration_since(first_at),
            )
        })
}

/// The reply once the worker's `DONE` arrived.
///
/// A reply whose frames cannot be merged (see [`Reply::settle`]) is reported as a failed chunk
/// (nothing usable, connection still in sync).
fn finish_done(
    reply: Reply,
    request: &RenderRequest,
    worker_id: u32,
    cancelled: bool,
    span: &ProgressSpan,
) -> Reply {
    let samples = request.samples;
    let mut reply = reply.settle((request.first_sample, samples), worker_id);
    if reply.discarded {
        return reply;
    }
    if reply.done == samples {
        reply.rate = rate_from_progress(span.first, span.last, samples, Instant::now());
        // A chunk that finished fully overrides an earlier soft error. `reply.broken` is never
        // set on this path, so no connection failure is lost.
        reply.error = None;
    } else if !cancelled {
        reply.error = Some(format!(
            "worker #{worker_id} reported DONE after {} of {samples} samples",
            reply.done
        ));
    }
    reply
}

#[cfg(test)]
mod reply_tests;
#[cfg(test)]
mod stall_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A zoned chunk is preceded by its zones under the chunk's own request id; an unzoned one
    /// writes nothing.
    #[test]
    fn a_zoned_chunk_is_preceded_by_its_zones() {
        let mut zoned = crate::serve::tests::fixtures::tiny_scene();
        zoned.material =
            zoned
                .material
                .with_zoning(pleochroma::optics::zoning::ZonedAbsorption::new(
                    pleochroma::optics::zoning::ZoneAbsorption::per_mm(
                        pleochroma::optics::absorption::AbsorptionTensor::isotropic(vec![]),
                    ),
                ));
        let request = worker_request(77, &zoned, (0, 4), RequestIntent::Batch);
        assert!(
            request.scene.material.zoning.is_some(),
            "the chunk's scene keeps its zones in memory"
        );
        let mut out = Vec::new();
        write_zones(&mut out, &request).unwrap();
        let message: ClientMessage =
            pleochroma_net::messages::read_message(&mut std::io::Cursor::new(out)).unwrap();
        let ClientMessage::ZoningPayload(payload) = message else {
            panic!("expected the zones, got {message:?}");
        };
        assert_eq!(Some(*payload), ZoningPayload::for_scene(77, &zoned));

        let plain = worker_request(
            78,
            &crate::serve::tests::fixtures::tiny_scene(),
            (0, 4),
            RequestIntent::Batch,
        );
        let mut none = Vec::new();
        write_zones(&mut none, &plain).unwrap();
        assert_eq!(none, Vec::<u8>::new());
    }

    /// Progress 10 at `t0`, 50 at `t0 + 2 s`, then a slow `FRAME` upload until `DONE` at
    /// `t0 + 10 s`: the worker rendered 40 samples in 2 s. The `DONE` instant is not an
    /// input at all, where the first-progress-to-`DONE` window would give 40 / 10 s.
    #[test]
    fn rate_from_progress_ends_at_the_last_advance_not_at_done() {
        let t0 = Instant::now();
        let first = Some((t0, 10));
        let last = Some((t0 + Duration::from_secs(2), 50));
        let rate = rate_from_progress(first, last, 50, t0 + Duration::from_secs(10))
            .expect("two advances are measurable");
        assert!((rate - 20.0).abs() < 1e-9, "{rate}");
        let through_done = marginal_rate(40, Duration::from_secs(10));
        assert_eq!(through_done, Some(4.0), "the rate this replaces");
    }

    /// A chunk with one advancing report (or none past the first) has no span to
    /// measure, so it falls back to the samples after the first report over the time
    /// since it.
    #[test]
    fn rate_from_progress_falls_back_to_the_whole_window_without_two_advances() {
        let started = Instant::now();
        let now = started + Duration::from_secs(4);
        let first = Some((started, 10));
        for last in [None, first, Some((started + Duration::from_secs(1), 10))] {
            let rate = rate_from_progress(first, last, 50, now).expect("40 samples in 4 s");
            assert_eq!(rate, 10.0, "the clock is the injected one");
        }
    }

    /// `fold_frame` compares a `FRAME`'s stated width and height with the
    /// request's picture. A 2 x 8 frame carries the byte count of the 4 x 4 request, so only the
    /// stated size can tell them apart; it is refused with nothing summed.
    #[test]
    fn fold_frame_refuses_a_frame_of_another_picture_size() {
        let scene = crate::serve::tests::fixtures::tiny_scene();
        let request = worker_request(5, &scene, (0, 4), RequestIntent::Batch);
        let bytes = vec![0u8; 4 * 4 * 12];
        let mut decoder = PayloadDecoder::new();

        let mut reply = Reply::new(16);
        let wrong = FrameHeader::for_payload_sized(5, 0, 4, (2, 8), &bytes);
        let why = fold_frame(
            &mut reply,
            &mut decoder,
            &request,
            &wrong,
            Some(bytes.clone()),
        )
        .expect_err("a frame of another picture size is refused");
        assert!(why.contains("2x8"), "{why}");
        assert_eq!(reply.done, 0);
        assert_eq!(reply.spans, [] as [(u32, u32); 0]);

        let right = FrameHeader::for_payload_sized(5, 0, 4, (4, 4), &bytes);
        fold_frame(&mut reply, &mut decoder, &request, &right, Some(bytes))
            .expect("the request's own size is accepted");
        assert_eq!(reply.done, 4);
    }

    /// Fails when a joined worker's losses are not added up over its frames, when a
    /// frame naming more pixels than the picture is summed, or when a discarded reply still
    /// tells them.
    #[test]
    fn fold_frame_adds_up_the_losses_and_refuses_impossible_ones() {
        let scene = crate::serve::tests::fixtures::tiny_scene();
        let request = worker_request(5, &scene, (0, 4), RequestIntent::Batch);
        let bytes = vec![0u8; 4 * 4 * 12];
        let mut decoder = PayloadDecoder::new();
        let frame = |first, solves, pixels| {
            FrameHeader::for_payload_sized(5, first, 2, (4, 4), &bytes)
                .with_lost(LostLight { solves, pixels })
        };
        let mut reply = Reply::new(16);
        for header in [frame(0, 3, 2), frame(2, 4, 4)] {
            fold_frame(
                &mut reply,
                &mut decoder,
                &request,
                &header,
                Some(bytes.clone()),
            )
            .expect("a loss that fits the picture");
        }
        assert_eq!(
            reply.lost,
            LostLight {
                solves: 7,
                pixels: 6
            }
        );

        let mut refused = Reply::new(16);
        let why = fold_frame(
            &mut refused,
            &mut decoder,
            &request,
            &frame(0, 17, 17),
            Some(bytes.clone()),
        )
        .expect_err("17 pixels of 16");
        assert!(why.contains("17 failed solves"), "{why}");
        assert_eq!((refused.done, refused.lost), (0, LostLight::NONE));

        // Samples 4..8 of the chunk without a tiling: not usable, so neither are the losses.
        reply.prefix = false;
        let discarded = reply.settle((0, 8), 1);
        assert_eq!((discarded.done, discarded.lost), (0, LostLight::NONE));
    }

    /// No progress report at all: nothing to measure.
    #[test]
    fn rate_from_progress_is_none_without_any_progress() {
        let last = Some((Instant::now(), 50));
        assert_eq!(rate_from_progress(None, None, 50, Instant::now()), None);
        assert_eq!(rate_from_progress(None, last, 50, Instant::now()), None);
    }
}
