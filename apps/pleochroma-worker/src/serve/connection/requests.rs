//! The post-`WELCOME` request loop, shared by every render-capable connection whoever dialled it.
//!
//! A viewer connection `serve` accepted, and a `join`ed worker's outbound connection to its
//! coordinator. On the latter the roles invert at the application layer -- the worker is the
//! TLS/TCP client but the PROTOCOL server: it reads `ClientMessage`s and answers `StreamEvent`s,
//! exactly as here.

#[cfg(feature = "adaptive-sampling")]
use super::live_pass;
use super::{
    NO_RENDER_CAPACITY_CODE, batch,
    hdr_prepare::{HdrPin, Prepared, prepare_hdr},
    next_message::{NextRequest, classify_message, read_next_message},
    render_check::render_refusal,
};
use crate::{
    assets::AssetCache,
    blocks::clock::{Clock, SystemClock},
    cli::ComputeMode,
    control::renders::{self, ActiveRenderStart},
    coordinator::{self, CapabilityWatch, ViewerSession},
    serve::library::LibraryHandle,
    stream_emit::{self, StreamOutcome, TimeoutRead, TimeoutWrite},
};
use pleochroma::renderer::gpu_backend::GpuBackend;
#[cfg(feature = "adaptive-sampling")]
use pleochroma_net::messages::LivePassRequest;
use pleochroma_net::{
    admin::status::RenderKind,
    messages::{
        BatchRenderRequest, ErrorMsg, NetError, PayloadEncoding, RenderRequest, RequestIntent,
        TransferMode, adaptive::PeerLink, error_codes,
    },
};
use std::{
    io::{Read, Write},
    sync::Arc,
};

/// `<- ERROR`/`TiltCurvesResponse::Error` code for a request whose embedded scene failed
/// [`crate::validate::validate_scene`].
///
/// Shared verbatim between `RenderRequest` and `TiltCurvesRequest` validation failures even though
/// the reply envelope differs.
pub const VALIDATION_FAILED_CODE: u32 = error_codes::VALIDATION_FAILED;
/// `<- ERROR`/`TiltCurvesResponse::Error` code for a `pleochroma` panic caught by
/// `catch_unwind` on a validation-passing but pathological scene.
pub const TRACE_PANIC_CODE: u32 = error_codes::TRACE_PANIC;

/// Everything [`serve_requests`] needs for one connection.
pub struct RequestContext<'a> {
    /// CPU tracer threads (`0` = all cores).
    pub threads: usize,
    /// The process's shared GPU backend (disabled when this machine renders on the CPU
    /// only, or has no own lane at all).
    pub gpu: &'a Arc<GpuBackend>,
    /// The connection's library, opened by its first library request (never by any other
    /// kind of request), or `None` on a `join`ed worker's connection (the coordinator
    /// serves the library).
    pub db: Option<&'a LibraryHandle>,
    /// `--only-gpu`/`--only-cpu`/hybrid for the own lane.
    pub compute_mode: ComputeMode,
    /// The encoding negotiated in `WELCOME`: what a request sends when there is no
    /// [`Self::link`].
    pub payload_encoding: PayloadEncoding,
    /// The connection's adaptive-compression state, shared by every request on it.
    pub link: Option<&'a Arc<PeerLink>>,
    /// Whether this machine renders requests itself (`serve --render`, or any `join`ed
    /// worker). Without it (and without a [`Self::session`]) a `RenderRequest` is refused
    /// (see [`refuse_without_own_lane`]).
    pub own_lane: bool,
    /// A coordinator's viewer connection: requests execute through
    /// [`crate::coordinator`] (own lane directly, or a job over joined workers), and
    /// capacity changes are announced between requests. `None` on a `join`ed worker's
    /// connection and a plain single worker.
    pub session: Option<&'a ViewerSession>,
    /// The HDR asset cache: with it, requests whose scene names an HDR map are resolved
    /// first (`crate::assets::ensure_environment`); without it they are refused (see
    /// `crate::assets::hdr_route`).
    pub assets: Option<&'a AssetCache>,
    /// The durable job service: `None` on a server without an own render lane and on a
    /// `join`ed worker's connection, where job requests are refused.
    pub jobs: Option<&'a Arc<crate::jobs::JobService>>,
    /// The asking viewer's identity key (`certificate:<hex>`, `address:<ip>`, or empty for a
    /// viewer with neither), so its requests are listed as running renders in the coordinator
    /// status. `None` on a `join`ed worker's connection, whose chunks the coordinator lists.
    pub viewer: Option<&'a str>,
    /// How the process serves batched previews (`None`: the default setup, the stream pipeline
    /// without a hub).
    pub batch: Option<&'a crate::serve::stream_hub::BatchSetup>,
    /// The time bounds of this connection: how long it may idle, and the write bound of its
    /// requests (a `join`ed worker's connection runs on the defaults).
    pub timeouts: crate::serve::ConnectionTimeouts,
    /// The batch credits this connection's handshake granted (`0`: none recorded).
    pub granted_credits: u16,
    /// The GPU frame buffers of this connection's live passes: kept between its passes, never
    /// shared with another connection, freed with it. Every constructor starts it with
    /// `ConnectionFrames::default()`.
    #[cfg(feature = "adaptive-sampling")]
    pub frames: crate::render_core::live::ConnectionFrames,
}

/// What [`render_start`] reads off a request.
struct Facts {
    kind: RenderKind,
    width: u32,
    height: u32,
    is_ray: bool,
    target: Option<u32>,
    /// The viewer's coordinator forwards it whole to a joined worker (when it has no lane).
    forwarded: bool,
    /// This connection serves the request at all (a refusal is not a render).
    served: bool,
}

fn render_facts(next: &NextRequest, ctx: &RequestContext<'_>) -> Option<Facts> {
    let lane = ctx.own_lane;
    let coordinated = ctx.session.is_some();
    // A coordinator's batch router serves a batch over every machine.
    let routed = ctx
        .session
        .is_some_and(|session| session.coordinator.batches().is_some());
    let live_target =
        |samples: u32| (samples > 0 && samples < renders::OPEN_ENDED_SAMPLES).then_some(samples);
    let facts = match next {
        NextRequest::Render(r) => Facts {
            kind: match r.intent {
                RequestIntent::Interactive => RenderKind::Live,
                RequestIntent::Batch => RenderKind::FinalImage,
            },
            width: r.scene.width,
            height: r.scene.height,
            is_ray: r.scene.engine.is_ray(),
            target: live_target(r.samples),
            forwarded: false,
            served: lane || coordinated,
        },
        NextRequest::FinalImage(r) => Facts {
            kind: RenderKind::FinalImage,
            width: r.scene.width,
            height: r.scene.height,
            is_ray: r.scene.engine.is_ray(),
            target: Some(r.samples),
            forwarded: false,
            served: coordinated,
        },
        NextRequest::TiltCurves(r) => Facts {
            kind: RenderKind::TiltCurves,
            width: r.scene.width,
            height: r.scene.height,
            is_ray: r.scene.engine.is_ray(),
            target: None,
            forwarded: true,
            served: true,
        },
        NextRequest::LivePass(r) => Facts {
            kind: RenderKind::LivePass,
            width: r.scene.width,
            height: r.scene.height,
            is_ray: r.scene.engine.is_ray(),
            target: Some(r.samples),
            forwarded: true,
            served: lane || coordinated,
        },
        NextRequest::Batch(r) => {
            let first = r.items.first()?;
            Facts {
                kind: RenderKind::Batch,
                width: first.scene.width,
                height: first.scene.height,
                is_ray: first.scene.engine.is_ray(),
                target: None,
                forwarded: false,
                served: lane || routed,
            }
        }
        // `RiRange` and `PatternScore` are not pictures: a design's RI range or pattern figures are
        // measured and answered at once, and the status list (`RenderKind`) has no entry for them.
        NextRequest::Job(_) | NextRequest::RiRange(_) | NextRequest::PatternScore(_) => {
            return None;
        }
    };
    if !facts.served {
        return None;
    }
    Some(facts)
}

/// The registry entry for `next`, or `None` when this is not a viewer's connection, the
/// request is not a render (a job is on the durable queue), or it is refused up front.
fn render_start(next: &NextRequest, ctx: &RequestContext<'_>) -> Option<ActiveRenderStart> {
    let viewer = ctx.viewer?;
    let facts = render_facts(next, ctx)?;
    let route = match ctx.session {
        Some(session) if session.coordinator.own().is_none() => {
            let joined = session
                .coordinator
                .registry()
                .map_or(0, |registry| registry.workers().len());
            renders::RenderRoute::without_own_lane(if facts.forwarded { 1 } else { joined })
        }
        _ => renders::RenderRoute::new(true, 0),
    };
    let (device, fingerprint) = renders::viewer_identity(viewer);
    Some(ActiveRenderStart {
        device,
        fingerprint,
        kind: facts.kind,
        engine: renders::engine_text(facts.is_ray).to_owned(),
        width: facts.width,
        height: facts.height,
        target: facts.target,
        route,
    })
}

mod refusals;
#[cfg(not(feature = "adaptive-sampling"))]
use refusals::refuse_live_pass_unbuilt;
use refusals::{refuse_unsupported, refuse_without_own_lane};

/// A `LivePassRequest` in a build with the `adaptive-sampling` feature: one chunk of an
/// adaptive pass. A coordinator with a lane of its own traces it there; without one it
/// forwards the request whole to one idle joined worker. A connection with a lane traces it
/// there, and any other connection refuses it with `NO_RENDER_CAPACITY`.
#[cfg(feature = "adaptive-sampling")]
fn serve_live_pass_request<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: LivePassRequest,
    ctx: &RequestContext<'_>,
) -> Result<(), NetError> {
    match ctx.session {
        Some(session) if session.coordinator.own().is_none() => {
            coordinator::serve_live_pass(stream, &request, session)
        }
        _ if ctx.own_lane || ctx.session.is_some() => {
            live_pass::serve_live_pass(stream, request, ctx)
        }
        _ => refuse_without_own_lane(stream, &ctx.timeouts.standing_replies(), request.request_id),
    }
}

/// The post-`WELCOME` request loop.
///
/// Dispatches `Cancel`/`Library`/`Ping` inline and runs each `RenderRequest` (validate, then
/// stream) and `TiltCurvesRequest` until the peer closes the connection.
///
/// Each `RenderRequest` usually comes from a fresh [`read_next_message`] call, but may
/// already be in hand if the client pipelined it ahead of the previous request's `DONE`
/// (handed back by [`stream_emit::run_stream`]). `TiltCurvesRequest` supports no
/// pipelining and goes straight to [`crate::serve::tilt::handle_tilt_curves_request`].
///
/// # Errors
///
/// Returns [`NetError`] for a transport-level failure. A validation failure or caught
/// tracing panic is NOT an error return -- both are reported to the peer as a
/// `StreamEvent::Error` and the loop continues.
pub fn serve_requests<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    ctx: &RequestContext<'_>,
) -> Result<(), NetError> {
    // However this loop ends, the connection ends with it: a parked socket watcher of the last
    // streamed request would otherwise keep the socket open after the stream is dropped (see
    // `stream_emit::CloseOnDrop`). Shared by the viewer connection and the `join`ed session.
    let _close = stream_emit::CloseOnDrop::of(&*stream);
    // A request already in hand: a `RenderRequest` `run_stream` pulled off the wire while
    // streaming the previous request (client-pipelined ahead of its `DONE`), or the message a
    // batch session handed back from its idle linger. It is processed next iteration as if
    // freshly read. `None` means read one instead.
    let mut pending: Option<NextRequest> = None;
    // A coordinator viewer connection announces capacity changes between requests.
    let mut watch = ctx.session.and_then(CapabilityWatch::new);

    loop {
        let mut next = if let Some(n) = pending.take() {
            n
        } else if let Some(n) = read_next_message(stream, ctx.db, watch.as_mut(), &ctx.timeouts)? {
            n
        } else {
            // The peer closing the connection is the normal end of this loop.
            return Ok(());
        };
        // Only a connection that has made a request answered with `StreamEvent`s may be sent
        // `CAPABILITY_CHANGED`; a library session or a one-shot request reads a single reply.
        if next.is_answered_with_events()
            && let Some(watch) = watch.as_mut()
        {
            watch.start_listening();
        }
        // The payload of this request, if nothing below claimed it, is dropped when this turn
        // ends however it ends (served, refused, skipped, the peer left): a request that takes no
        // zones, or is refused before it attaches them, must not leave them for a later request
        // that reuses the id.
        let _claim = ZoningClaim(next.request_id());
        // A coordinator re-attaches the zones the viewer sent ahead of a picture request: its
        // own lane traces the scene as held, and its joined workers get them again
        // ahead of every chunk (`coordinator::lanes::chunk`). A plain worker with a lane does
        // the same here, BEFORE its HDR map is fetched, so a payload that does not fit refuses
        // the request without an asset transfer.
        if (ctx.session.is_some() || ctx.own_lane)
            && !attach_zoning_on_coordinator(stream, &ctx.timeouts.standing_replies(), &mut next)?
        {
            continue;
        }
        // The same for a tilt-curves, RI-range or pattern-score request, on every connection:
        // without its zones a zoned material would be measured as its base material.
        if !attach_zoning_for_analysis(stream, &mut next, &ctx.timeouts)? {
            continue;
        }
        // An HDR scene's map is resolved (and pinned for the whole request)
        // before the request is served at all.
        let hdr_pin = match prepare_hdr(stream, &next, ctx)? {
            Prepared::Serve(pin) => pin,
            Prepared::Skip(next_request) => {
                pending = next_request.map(|request| NextRequest::Render(*request));
                continue;
            }
            Prepared::Closed => return Ok(()),
        };

        // The request is listed as a running render exactly as long as it is served: the guard
        // goes with this iteration, however it ends (done, cancelled, the viewer left, a failure).
        // A batch is listed by its own session, only while a batch is unfinished: the session
        // lingers after its last batch, which is not a running render.
        let start = render_start(&next, ctx);
        let (_render_guard, batch_listing) = if matches!(next, NextRequest::Batch(_)) {
            (None, start)
        } else {
            (start.map(renders::begin), None)
        };

        pending = serve_next(stream, next, ctx, &hdr_pin, batch_listing)?;
        // The request is served, so its HDR map is unpinned.
        drop(hdr_pin);
    }
}

/// Drops the zoning payload stashed for a request id when one turn of [`serve_requests`] ends.
struct ZoningClaim(Option<u32>);

impl Drop for ZoningClaim {
    fn drop(&mut self) {
        if let Some(request_id) = self.0 {
            crate::serve::zoning::discard(request_id);
        }
    }
}

fn serve_tilt<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: &pleochroma_net::messages::TiltCurvesRequest,
    ctx: &RequestContext<'_>,
) -> Result<(), NetError> {
    match ctx.session {
        Some(session) => coordinator::serve_tilt(stream, request, session, ctx.db, &ctx.timeouts),
        None => {
            crate::serve::tilt::handle_tilt_curves_request(stream, request, ctx.db, &ctx.timeouts)
        }
    }
}

fn serve_ri_range<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: &pleochroma_net::messages::RiRangeRequest,
    ctx: &RequestContext<'_>,
) -> Result<(), NetError> {
    match ctx.session {
        Some(session) => {
            coordinator::serve_ri_range(stream, request, session, ctx.db, &ctx.timeouts)
        }
        None => crate::serve::handle_ri_range_request(stream, request, ctx.db, &ctx.timeouts),
    }
}

fn serve_pattern_score<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: &pleochroma_net::messages::PatternScoreRequest,
    ctx: &RequestContext<'_>,
) -> Result<(), NetError> {
    match ctx.session {
        Some(session) => {
            coordinator::serve_pattern_score(stream, request, session, ctx.db, &ctx.timeouts)
        }
        None => crate::serve::handle_pattern_score_request(stream, request, ctx.db, &ctx.timeouts),
    }
}

/// Serves one request of the loop in [`serve_requests`] and returns the request that is
/// already in hand for the next turn, if any: the render request the stream pulled off the
/// wire ahead of its turn, or the message a batch session handed back.
fn serve_next<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    next: NextRequest,
    ctx: &RequestContext<'_>,
    hdr_pin: &HdrPin,
    batch_listing: Option<ActiveRenderStart>,
) -> Result<Option<NextRequest>, NetError> {
    Ok(match (next, ctx.session) {
        (NextRequest::Render(request), Some(session)) => {
            coordinator::serve_render(stream, request, session, hdr_pin.held.clone())?
                .map(NextRequest::Render)
        }
        (NextRequest::Render(request), None) if ctx.own_lane => {
            serve_one_render(stream, request, ctx)?.map(NextRequest::Render)
        }
        (NextRequest::Render(request), None) => {
            refuse_without_own_lane(stream, &ctx.timeouts.standing_replies(), request.request_id)?;
            None
        }
        (NextRequest::FinalImage(request), Some(session)) => {
            coordinator::serve_final_image(stream, &request, session, hdr_pin.held.clone())?
                .map(NextRequest::Render)
        }
        (NextRequest::FinalImage(request), None) => {
            refuse_unsupported(
                stream,
                &ctx.timeouts.standing_replies(),
                &format!("FinalImageRequest (request_id={})", request.request_id),
                request.request_id,
            )?;
            None
        }
        (NextRequest::TiltCurves(request), _) => {
            serve_tilt(stream, &request, ctx)?;
            None
        }
        (NextRequest::RiRange(request), _) => {
            serve_ri_range(stream, &request, ctx)?;
            None
        }
        (NextRequest::PatternScore(request), _) => {
            serve_pattern_score(stream, &request, ctx)?;
            None
        }
        // A batch of finished pictures. A coordinator with a batch router routes it over all
        // its machines (the joined computers and the own lane); otherwise it runs on the own
        // lane, and a server with no render lane refuses it with `NO_RENDER_CAPACITY`. It
        // keeps serving later batches that arrive while it runs, so it returns only once none
        // is unfinished and the idle linger has passed, or a request that is not a batch
        // arrives during the linger.
        (NextRequest::Batch(batch_request), _) => {
            serve_batch_next(stream, batch_request, ctx, batch_listing)?
        }
        // One chunk of an adaptive pass ([`serve_live_pass_request`]). Without the
        // `adaptive-sampling` feature every one is refused and the connection keeps serving.
        (NextRequest::LivePass(request), _) => {
            #[cfg(feature = "adaptive-sampling")]
            {
                serve_live_pass_request(stream, *request, ctx)?;
            }
            #[cfg(not(feature = "adaptive-sampling"))]
            {
                refuse_live_pass_unbuilt(
                    stream,
                    &ctx.timeouts.standing_replies(),
                    request.request_id,
                )?;
            }
            None
        }
        // A durable job request, answered at once (the render itself runs on the job
        // executor, never on this connection). Its owner is the viewer identity.
        (NextRequest::Job(job_request), session) => {
            crate::jobs::serve_job(
                stream,
                *job_request,
                ctx.jobs.map(|jobs| &**jobs),
                session.map(|session| &*session.viewer),
                &ctx.timeouts,
            )?;
            None
        }
    })
}

/// Serves a batch session and returns what it handed back from its idle linger, sorted like a
/// freshly read message: a request to serve next, or `None` when the message was handled here.
fn serve_batch_next<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: BatchRenderRequest,
    ctx: &RequestContext<'_>,
    listing: Option<ActiveRenderStart>,
) -> Result<Option<NextRequest>, NetError> {
    let router = ctx
        .session
        .and_then(|session| session.coordinator.batches());
    let handed_back = match router {
        Some(router) => coordinator::serve_batches(
            stream,
            request,
            router,
            ctx.granted_credits,
            listing,
            &ctx.timeouts,
        )?,
        None => batch::serve_batches(stream, request, ctx, listing)?,
    };
    handed_back.map_or(Ok(None), |message| {
        classify_message(stream, message, ctx.db, &ctx.timeouts)
    })
}

/// Installs the zones the viewer sent ahead of `next` on its scene, on a coordinator
/// connection, and on a plain worker's own lane. `Ok(false)` means the
/// payload did not fit the scene: the request was refused with `VALIDATION_FAILED` and must
/// not be served.
///
/// A batch session attaches its own zones, whether it is the own lane's (`batch::serve_batches`)
/// or the router's (`coordinator::serve_batches`); a tilt-curves request and a job never carry
/// any.
fn attach_zoning_on_coordinator<S: Write + TimeoutWrite, C: Clock>(
    stream: &mut S,
    replies: &crate::serve::ReplyWrites<C>,
    next: &mut NextRequest,
) -> Result<bool, NetError> {
    let (request_id, scene) = match next {
        NextRequest::Render(r) => (r.request_id, &mut r.scene),
        NextRequest::FinalImage(r) => (r.request_id, &mut r.scene),
        // The zones are installed on the scene here; the own lane then finds no payload left
        // (an unzoned request as far as it can tell) and a joined worker is sent them again.
        NextRequest::LivePass(r) => (r.request_id, &mut r.scene),
        NextRequest::TiltCurves(_)
        | NextRequest::RiRange(_)
        | NextRequest::PatternScore(_)
        | NextRequest::Batch(_)
        | NextRequest::Job(_) => {
            return Ok(true);
        }
    };
    let Err(message) = crate::serve::zoning::attach_to_render(request_id, scene) else {
        return Ok(true);
    };
    replies.write_error(stream, VALIDATION_FAILED_CODE, message, request_id)?;
    Ok(false)
}

/// Installs the zones the client sent ahead of a tilt-curves, RI-range or pattern-score request
/// on its scene, before the request is validated or measured. `Ok(false)` means the
/// payload did not fit the scene: the request was refused with `VALIDATION_FAILED`, in the reply
/// envelope of its own kind, and must not be served. Any other request passes unchanged.
///
/// A coordinator then finds the zones on the scene: its own lane measures it as held, and a joined
/// worker is sent them again ahead of the request ([`coordinator::forward`]).
fn attach_zoning_for_analysis<S: Write + TimeoutWrite>(
    stream: &mut S,
    next: &mut NextRequest,
    timeouts: &crate::serve::ConnectionTimeouts,
) -> Result<bool, NetError> {
    attach_zoning_for_analysis_on(stream, next, timeouts, SystemClock)
}

/// [`attach_zoning_for_analysis`] with the deadline of the refusal read against `clock`.
pub(super) fn attach_zoning_for_analysis_on<S: Write + TimeoutWrite, C: Clock>(
    stream: &mut S,
    next: &mut NextRequest,
    timeouts: &crate::serve::ConnectionTimeouts,
    clock: C,
) -> Result<bool, NetError> {
    let (request_id, scene) = match next {
        NextRequest::TiltCurves(r) => (r.request_id, &mut r.scene),
        NextRequest::RiRange(r) => (r.request_id, &mut r.scene),
        NextRequest::PatternScore(r) => (r.request_id, &mut r.scene),
        _ => return Ok(true),
    };
    let Err(message) = crate::serve::zoning::attach_to_render(request_id, scene) else {
        return Ok(true);
    };
    tracing::info!(request_id, %message, "refusing an analysis request");
    let error = ErrorMsg {
        code: VALIDATION_FAILED_CODE,
        message,
        request_id: Some(request_id),
    };
    // The refusal is one reply under one deadline for the whole of it, in the envelope of the
    // request's own kind.
    timeouts.write_reply_on(stream, 0, clock, "analysis refusal", |mut out| match next {
        NextRequest::TiltCurves(_) => pleochroma_net::messages::write_single_reply(
            &mut out,
            &pleochroma_net::messages::TiltCurvesResponse::Error(error),
        ),
        NextRequest::RiRange(_) => pleochroma_net::messages::write_single_reply(
            &mut out,
            &pleochroma_net::messages::RiRangeResponse::Error(error),
        ),
        _ => pleochroma_net::messages::write_single_reply(
            &mut out,
            &pleochroma_net::messages::PatternScoreResponse::Error(error),
        ),
    })?;
    Ok(false)
}

/// Validates and streams one `RenderRequest` on the own lane; returns the client's
/// already-pipelined next `RenderRequest`, if `run_stream` pulled one off the wire.
fn serve_one_render<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    mut request: RenderRequest,
    ctx: &RequestContext<'_>,
) -> Result<Option<RenderRequest>, NetError> {
    // Display frames need the coordinator's tone-map and denoise path, which a plain worker
    // lacks.
    if request.stream.transfer_mode == TransferMode::DisplayOnly {
        refuse_unsupported(
            stream,
            &ctx.timeouts.standing_replies(),
            &format!(
                "TransferMode::DisplayOnly (request_id={})",
                request.request_id
            ),
            request.request_id,
        )?;
        return Ok(None);
    }

    // The zones the viewer sent ahead of this request were re-attached to its scene by
    // `serve_requests` (`attach_zoning_on_coordinator`), before the HDR map was resolved.
    // `render_refusal` clamps `request.stream` in place.
    if let Some(refusal) = render_refusal(
        &request.scene,
        request.first_sample,
        request.samples,
        &mut request.stream,
    ) {
        ctx.timeouts.standing_replies().write_error(
            stream,
            refusal.code,
            refusal.message,
            request.request_id,
        )?;
        return Ok(None);
    }

    // Runs the tracer on its own thread (never touching `stream`) and this thread as
    // the emitter -- see `stream_emit`'s module docs. The tracer thread runs inside
    // `catch_unwind`, surfaced here as [`StreamOutcome::TracePanicked`].
    let started = std::time::Instant::now();
    let (outcome, next) = stream_emit::run_stream(
        stream,
        &request,
        ctx.threads,
        ctx.gpu,
        ctx.compute_mode,
        (ctx.payload_encoding, ctx.link),
        &ctx.timeouts,
    )?;
    // The emitter leaves the write bound off when it ends; the error reply below and every
    // later reply are written under the connection's standing bound again.
    ctx.timeouts.arm_standing_write(stream);
    // The one line a request that SUCCEEDS leaves on the console: without it "went
    // quiet" cannot tell "stopped being asked" from "stopped answering".
    tracing::info!(
        request_id = request.request_id,
        intent = ?request.intent,
        size = %format_args!("{}x{}", request.scene.width, request.scene.height),
        samples = request.samples,
        route = "plain worker",
        elapsed = ?started.elapsed(),
        %outcome,
        "worker: served a render request"
    );
    answer_outcome(stream, outcome, &request, &ctx.timeouts)?;
    Ok(next)
}

/// Writes the one `ERROR` a stream that did not complete ends with; a completed one gets none.
///
/// A panicked tracer or a failed producer is not a fault of the connection: only a failed write
/// is an `Err`, so the request loop goes on to the next request.
fn answer_outcome<S: Write + TimeoutWrite>(
    stream: &mut S,
    outcome: StreamOutcome,
    request: &RenderRequest,
    timeouts: &crate::serve::ConnectionTimeouts,
) -> Result<(), NetError> {
    let error = match outcome {
        StreamOutcome::Completed => return Ok(()),
        StreamOutcome::TracePanicked => {
            tracing::warn!(
                "tracing panicked for a request that passed validation (request_id={}, first_sample={}, samples={})",
                request.request_id,
                request.first_sample,
                request.samples
            );
            ErrorMsg {
                code: TRACE_PANIC_CODE,
                message: "internal error while tracing this request".to_string(),
                request_id: Some(request.request_id),
            }
        }
        // `stream_emit::run_stream` already stamped this error's `request_id`.
        StreamOutcome::Failed(error) => error,
    };
    timeouts.standing_replies().write_error(
        stream,
        error.code,
        error.message,
        request.request_id,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
