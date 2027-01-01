//! `TILT_CURVES`: a single-request, single-response analytic tilt-performance sweep.
//!
//! Contrast with `RENDER`'s progressive stream (`crate::stream_emit`). The wire types are
//! documented in `pleochroma_net::messages::tilt`.
//!
//! [`handle_tilt_curves_request`] is the one entry point, called from
//! `super::connection`'s request loop where `RenderRequest` instead calls
//! `crate::stream_emit::run_stream`.
//!
//! # One reply at the end, on a scoped thread
//!
//! A `TiltCurvesRequest` returns the complete curves in one reply. The sweep runs on a scoped
//! thread, like the RI range trace and the pattern score, with the scaffolding they share
//! (`super::analysis`). The thread holds one CPU permit of the process-wide pool
//! (`render_core::hold_cpu_threads`) while the connection thread polls the socket. It traces
//! the axes separately, on that one thread.
//!
//! # Figure model
//!
//! The request names the figure model its curves are for
//! (`TiltCurvesRequest::model_version`). A worker that runs another refuses it with
//! `UNSUPPORTED_REQUEST` before the scene is validated, so no curve of one model is stored as
//! one of another.
//!
//! # Cancellation
//!
//! The connection thread polls the socket for a `CANCEL` of this `request_id`
//! ([`poll_for_cancel`], every `analysis::CANCEL_POLL_INTERVAL`) and raises a flag the sweep reads
//! before each of its poses (`sweep_axes`). A `CANCEL` therefore takes effect within one pose,
//! also during the last axis; the answer is [`TiltCurvesResponse::Cancelled`]. A peer that hangs
//! up raises the flag too and gets no reply.
//!
//! # `ComputeMode` plays no role here
//!
//! `evaluate_full_axis_profile_at_azimuth` is a CPU-only analytic sweep with no GPU
//! kernel; `--only-gpu`/`--only-cpu` have nothing to change, so
//! [`handle_tilt_curves_request`] deliberately takes no `ComputeMode` parameter.
//!
//! # Lighting
//!
//! The sweep takes no lighting: it rates under the tilt standard, as the desktop's does. The
//! scene's `lighting_preset`, `light_yaw`, `light_pitch` and `exposure` are ignored, as the wire
//! module says, so a client with other preview lighting cannot store non-standard curves as
//! standard ones.
//!
//! # Frosting
//!
//! The sweep honours the scene's facet finishes: `girdle_frosted` and `frosted_planes` are
//! resolved by `crate::render_core::resolve_facet_finishes`, the function a `RENDER` of the
//! same scene uses, and handed to the sweep as a `FinishedStone`. A frosted design's curves
//! therefore differ from its polished ones; a scene with neither field set sweeps exactly as
//! it always did.
//!
//! # No pipelining
//!
//! Only one `TiltCurvesRequest` may be outstanding per connection (unlike
//! `RenderRequest`, which `run_stream` accepts pipelined as an implicit cancel).
//! [`poll_for_cancel`] answers anything else pipelined mid-computation (a `PONG`, or a refusal
//! naming the request). A client wanting concurrent tilt-curve requests opens more than one
//! connection.

use super::{
    ConnectionTimeouts,
    analysis::{self, Replies},
    library::LibraryHandle,
};
use crate::{
    blocks::clock::{Clock, SystemClock},
    stream_emit::{TimeoutRead, TimeoutWrite},
    validate,
};
use pleochroma::color::metrics::FIGURE_MODEL_VERSION;
use pleochroma_net::messages::{
    AxisTiltCurves, NetError, TILT_CURVE_AXIS_COUNT, TiltCurvesRequest, TiltCurvesResponse,
    TiltCurvesResult, error_codes,
};
use std::{
    io::{Read, Write},
    sync::atomic::Ordering,
    time::Duration,
};

/// How long [`poll_for_cancel`] waits, per check, for a `CANCEL` already in the socket's receive
/// buffer.
///
/// Short and non-looping: the caller polls again after its own pause, so one check only needs to
/// catch what arrived since the previous one.
const CANCEL_POLL_TIMEOUT: Duration = Duration::from_millis(5);

/// The CPU thread permits a sweep asks for: it runs on one thread.
const TILT_THREADS: usize = 1;

/// The reply family of a `TILT_CURVES` request. A thread the system refuses gets
/// `NO_RENDER_CAPACITY`.
const REPLIES: Replies<TiltCurvesResponse, TiltCurvesResult> = Replies {
    what: "tilt-curves computation",
    cancelled: |request_id| TiltCurvesResponse::Cancelled { request_id },
    error: TiltCurvesResponse::Error,
    done: |result| TiltCurvesResponse::Curves(Box::new(result)),
    panic_message: "internal error while computing tilt-performance curves",
    no_result_message: "the tilt-performance sweep ended without a result",
};

/// What one [`poll_for_cancel`] check found.
pub enum CancelPoll {
    /// Nothing pending within the poll window.
    Pending,
    /// A `CANCEL` for this exact `request_id`.
    Cancelled,
    /// The peer closed the connection.
    Closed,
}

/// Checks whether a `CANCEL` for `request_id` is already sitting on `stream`'s socket
/// buffer, without blocking longer than [`CANCEL_POLL_TIMEOUT`].
///
/// Mirrors `crate::stream_emit`'s private `poll_for_client_message`. The first byte is awaited
/// with `pleochroma_net::framing::poll_frame`, so a timeout can only land before a message
/// starts (it counts `WriteZero` too, which a TLS stream reports for a timeout). Once a byte
/// is seen, the rest is read under `FRAME_REMAINDER_TIMEOUT` (bounded by
/// `MAX_CONTROL_FRAME_LEN`), where a timeout is a protocol error.
///
/// Anything besides a matching `CANCEL` gives [`CancelPoll::Pending`] after it was answered
/// (the analysis requests support no pipelining, but nothing goes unanswered): a `PING` gets its
/// `PONG`, a request is refused in its own reply family with `REQUEST_IN_FLIGHT` and its id, an
/// `ASSET` or `CONTRIBUTION` has its payload frame consumed so the stream stays in sync, and a
/// `ZoningPayload` is stashed for the request behind this one.
/// A library request is served at once or refused, as `library` says (an analysis request
/// serves it, a live pass refuses it).
///
/// # Errors
///
/// Returns [`NetError`] for a transport-level failure other than the tolerated timeout.
pub fn poll_for_cancel<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request_id: u32,
    library: super::connection::LibraryMode<'_>,
    replies: &super::ReplyWrites,
) -> Result<CancelPoll, NetError> {
    // Once a byte of a message has arrived the rest of it is read under a bounded timeout, not
    // `None` (see this function's own doc comment).
    let frame = crate::poll::poll_control_frame(
        stream,
        replies,
        CANCEL_POLL_TIMEOUT,
        crate::stream_emit::FRAME_REMAINDER_TIMEOUT,
        TimeoutRead::set_read_timeout,
    );
    let payload = match frame {
        Ok(None) => return Ok(CancelPoll::Pending),
        Ok(Some(payload)) => payload,
        Err(pleochroma_net::framing::FramingError::Io(e))
            if e.kind() == std::io::ErrorKind::UnexpectedEof =>
        {
            return Ok(CancelPoll::Closed);
        }
        Err(e) => return Err(NetError::Framing(e)),
    };

    let msg: pleochroma_net::messages::ClientMessage =
        pleochroma_net::messages::decode_control_frame(&payload)?;
    Ok(match msg {
        pleochroma_net::messages::ClientMessage::Cancel(c) if c.request_id == request_id => {
            CancelPoll::Cancelled
        }
        // Anything else is answered, never dropped (see the function's own doc comment).
        other => {
            super::connection::answer_in_flight(stream, other, library, replies)?;
            CancelPoll::Pending
        }
    })
}

/// Handles one `TiltCurvesRequest`: computes all [`TILT_CURVE_AXIS_COUNT`] axes and writes
/// one [`TiltCurvesResponse`], never a stream.
///
/// See the module docs for the threading and cancellation designs.
///
/// A request for another figure model gets `UNSUPPORTED_REQUEST` first. Then it validates with
/// [`validate::validate_scene`], as `RenderRequest` does. A rejected scene
/// gets [`TiltCurvesResponse::Error`] with `super::connection::VALIDATION_FAILED_CODE`. A panic
/// of the sweep on a validation-passing scene is reported as [`TiltCurvesResponse::Error`] with
/// `super::connection::TRACE_PANIC_CODE` instead of dropping the connection; a thread the
/// system refuses gets `NO_RENDER_CAPACITY`.
///
/// [`poll_for_cancel`] leaves a short read timeout on `stream`: the request loop arms its own
/// before the next message.
///
/// # Errors
///
/// Returns [`NetError`] for a transport-level failure while polling for `CANCEL` or
/// writing the reply. A validation failure or caught panic is NOT an error return: both
/// are reported as `TiltCurvesResponse::Error` and this returns `Ok(())`.
pub fn handle_tilt_curves_request<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: &TiltCurvesRequest,
    library: Option<&LibraryHandle>,
    timeouts: &ConnectionTimeouts,
) -> Result<(), NetError> {
    handle_tilt_curves_request_inner(stream, request, library, (timeouts, SystemClock))
}

/// Sweeps `stone` along each of `azimuths`, one [`AxisTiltCurves`] per azimuth, under the tilt
/// standard.
///
/// `keep_going` is asked before every pose of every axis (181 per axis) and ends the sweep with
/// `None` as soon as it answers `false`, so a `CANCEL` is seen within one pose, also during the
/// last axis. `threads` is the count of CPU thread permits held for the sweep.
pub(super) fn sweep_axes(
    stone: pleochroma::color::metrics::FinishedStone<'_>,
    material: &pleochroma::optics::materials::GemMaterial,
    azimuths: &[f32],
    threads: usize,
    keep_going: &mut dyn FnMut() -> bool,
) -> Result<Option<Vec<AxisTiltCurves>>, pleochroma::color::metrics::WorkerSpawnError> {
    #[cfg(test)]
    analysis::note_material(material);
    let mut axes = Vec::with_capacity(azimuths.len());
    for &azimuth_deg in azimuths {
        let Some((brilliance_pct, extinction_pct, windowing_pct)) =
            pleochroma::color::metrics::evaluate_full_axis_profile_at_azimuth_stepped_finished_threaded(
                stone,
                material,
                azimuth_deg,
                Some(threads),
                keep_going,
            )?
        else {
            return Ok(None);
        };
        axes.push(AxisTiltCurves::from_arrays(
            brilliance_pct,
            extinction_pct,
            windowing_pct,
        ));
    }
    Ok(Some(axes))
}

/// [`handle_tilt_curves_request`] with the reply deadline read against the clock of `deadline`.
pub(super) fn handle_tilt_curves_request_inner<S, C>(
    stream: &mut S,
    request: &TiltCurvesRequest,
    library: Option<&LibraryHandle>,
    deadline: (&ConnectionTimeouts, C),
) -> Result<(), NetError>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    C: Clock,
{
    let request_id = request.request_id;
    if let Err(message) = request.validate(FIGURE_MODEL_VERSION) {
        return analysis::refuse(
            stream,
            request_id,
            &REPLIES,
            error_codes::UNSUPPORTED_REQUEST,
            message,
            deadline,
        );
    }
    if let Err(message) = validate::validate_scene(&request.scene) {
        return analysis::refuse(
            stream,
            request_id,
            &REPLIES,
            super::connection::VALIDATION_FAILED_CODE,
            message,
            deadline,
        );
    }

    debug_assert_eq!(
        pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG.len(),
        TILT_CURVE_AXIS_COUNT,
        "pleochroma's PROFILE_AZIMUTHS_DEG and pleochroma-net's independently-pinned \
         TILT_CURVE_AXIS_COUNT must agree -- see pleochroma_net::messages::tilt's module doc \
         comment for why the two are pinned separately rather than sharing one constant"
    );

    // The curves belong to the stone as designed: the sweep never reads the scene's pose, like
    // the shadow and the reflection, which a tilt request does not carry into it either.
    let scene = &request.scene;
    // The finishes the render of this scene would use (girdle toggle plus authored frosting;
    // empty for a polished design), so a frosted design's curves are the frosted stone's.
    let finishes = crate::render_core::resolve_facet_finishes(scene);

    // Why the sweep gave no result when it was not cancelled: a pose worker thread that could
    // not be started. It goes to the client as the refusal of a missing thread.
    let spawn_failure = std::sync::Mutex::new(None::<String>);
    let outcome = analysis::run(
        stream,
        request_id,
        (library, deadline.0),
        TILT_THREADS,
        |granted, cancel| {
            // One stone, one sweep per azimuth: its outline is measured once.
            let outline = pleochroma::color::metrics::StoneOutline::measure(&scene.planes);
            let stone = pleochroma::color::metrics::FinishedStone::new(
                pleochroma::geometry::StoneGeometry {
                    planes: &scene.planes,
                    tools: &scene.tools,
                },
                &finishes,
            )
            .with_outline(&outline);
            let axes = sweep_axes(
                stone,
                &scene.material,
                &pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG,
                granted,
                &mut || !cancel.load(Ordering::Relaxed),
            );
            let axes = match axes {
                Ok(Some(axes)) => axes,
                Ok(None) => {
                    tracing::debug!(
                        "request_id={request_id}: stopped by a cancel during the sweep"
                    );
                    return None;
                }
                Err(error) => {
                    tracing::error!("request_id={request_id}: the tilt sweep did not run: {error}");
                    *crate::blocks::lock::lock(&spawn_failure) =
                        Some(error.to_string());
                    return None;
                }
            };
            let axes: [AxisTiltCurves; TILT_CURVE_AXIS_COUNT] =
                axes.try_into().unwrap_or_else(|v: Vec<_>| {
                    unreachable!(
                        "exactly TILT_CURVE_AXIS_COUNT={TILT_CURVE_AXIS_COUNT} axes were \
                         pushed above, got {}",
                        v.len()
                    )
                });
            Some(TiltCurvesResult { request_id, axes })
        },
    );
    let outcome = name_failure(outcome, crate::blocks::lock::into_inner(spawn_failure));
    analysis::answer(stream, request_id, &REPLIES, outcome, deadline)
}

/// The outcome of a sweep whose own threads were refused is the refusal, not a missing result.
fn name_failure<T>(
    outcome: analysis::Outcome<T>,
    failure: Option<String>,
) -> analysis::Outcome<T> {
    match (outcome, failure) {
        (analysis::Outcome::NoResult, Some(error)) => analysis::Outcome::NotStarted(error),
        (outcome, _) => outcome,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use analysis::Outcome;
    use pleochroma_net::messages::ErrorMsg;

    #[test]
    fn a_tilt_sweep_without_threads_is_no_failure_of_the_design() {
        let error = || "no threads".to_owned();

        let refused: Outcome<TiltCurvesResult> = name_failure(Outcome::NoResult, Some(error()));
        assert!(
            matches!(&refused, Outcome::NotStarted(reason) if reason == "no threads"),
            "{refused:?}"
        );
        let no_failure = name_failure::<u8>(Outcome::NoResult, None);
        assert!(matches!(no_failure, Outcome::NoResult), "{no_failure:?}");
        let cancelled = name_failure::<u8>(Outcome::Cancelled, Some(error()));
        assert!(matches!(cancelled, Outcome::Cancelled), "{cancelled:?}");
        let done = name_failure(Outcome::Done(5), None);
        assert!(matches!(done, Outcome::Done(5)), "{done:?}");

        let mut out = Vec::new();
        analysis::answer(
            &mut out,
            7,
            &REPLIES,
            refused,
            (&ConnectionTimeouts::default(), SystemClock),
        )
        .expect("a vector takes it");
        let reply: TiltCurvesResponse = crate::test_support::wire::read_reply(&mut out.as_slice());
        let TiltCurvesResponse::Error(ErrorMsg { code, message, .. }) = reply else {
            panic!("expected a refusal, got {reply:?}");
        };
        assert_eq!(code, error_codes::NO_RENDER_CAPACITY);
        assert!(message.contains("tilt-curves computation"), "{message}");
    }
}
