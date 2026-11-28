//! `RI_RANGE`: a single-request, single-response trace of one design's refractive-index range.
//!
//! The wire types are documented in `pleochroma_net::messages::ri_range`. [`handle_ri_range_request`]
//! runs `pleochroma_editor::ri_range::compute`, the function the desktop batch runs locally, so a
//! range is the same wherever it is traced. It is called from `super::connection`'s request loop
//! beside `handle_tilt_curves_request`, whose shape it follows: one request, one reply, run inline
//! on the connection thread, no pipelining.
//!
//! # Cancellation
//!
//! The trace is about 350 pose evaluations, so unlike the tilt sweep's four checkpoints it checks a
//! cancel flag before every pose. It runs on a scoped thread while the connection thread polls the
//! socket for a `CANCEL` of this `request_id` ([`poll_for_cancel`], every
//! [`CANCEL_POLL_INTERVAL`]) and raises the flag; the answer is then
//! [`RiRangeResponse::Cancelled`]. A peer that hangs up raises it too and gets no reply.
//!
//! # Thresholds
//!
//! The request names the `THRESHOLD_VERSION` its sender stores the range under. A worker whose
//! thresholds differ refuses it with `UNSUPPORTED_REQUEST` instead of returning a range of other
//! limits (the sender then traces the design itself).
//!
//! # Threads
//!
//! The pose sweep of one trace runs on threads of its own, so the trace takes its share of the
//! process-wide CPU thread permits (`render_core::hold_cpu_threads`, the pool live renders draw
//! from) before it starts and holds them until it ends. Concurrent traces and renders therefore
//! queue instead of oversubscribing the cores; a `CANCEL` still ends the wait for permits.
//!
//! # `ComputeMode` plays no role here
//!
//! The trace is a CPU-only analytic metric with no GPU kernel, so (like the tilt handler) the
//! handler takes no `ComputeMode`.

use super::{CancelPoll, poll_for_cancel};
use crate::{render_core, stream_emit::TimeoutRead, validate};
use pleochroma::{color::metrics::FinishedStone, geometry::StoneGeometry};
use pleochroma_editor::ri_range::{THRESHOLD_VERSION, compute};
use pleochroma_net::messages::{
    ErrorMsg, NetError, RiRangeRequest, RiRangeResponse, RiRangeResult, error_codes,
};
use std::{
    io::{Read, Write},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

/// How often the connection thread looks for a `CANCEL` while the trace runs.
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(25);

/// The CPU thread permits a trace holds: the pose sweep it runs spreads over up to this many
/// threads (the machine's parallelism, at most 16; `pleochroma`'s `pose_batch`).
const TRACE_THREADS: usize = 16;

/// Why the connection thread stopped waiting for the trace.
enum Wait {
    /// The trace ended by itself.
    Finished,
    /// A `CANCEL` for this request arrived.
    Cancelled,
    /// The peer hung up.
    Closed,
    /// The socket failed.
    Failed(NetError),
}

/// Handles one `RiRangeRequest`: traces the range and writes one [`RiRangeResponse`].
///
/// Validates with [`validate::validate_scene`], as `RenderRequest` and `TiltCurvesRequest` do. A
/// rejected scene gets [`RiRangeResponse::Error`] with `super::connection::VALIDATION_FAILED_CODE`;
/// a different threshold version gets one with `UNSUPPORTED_REQUEST`; a panic of the trace gets
/// one with `super::connection::TRACE_PANIC_CODE`.
///
/// Restores `stream`'s read timeout to `None` (blocking) on every return path, as
/// [`super::handle_tilt_curves_request`] does, since [`poll_for_cancel`] leaves a short one.
///
/// # Errors
///
/// Returns [`NetError`] for a transport-level failure while polling for `CANCEL` or writing the
/// reply. A validation failure, a refused version or a caught panic is NOT an error return: each
/// is reported as `RiRangeResponse::Error` and this returns `Ok(())`.
pub fn handle_ri_range_request<S: Read + Write + TimeoutRead>(
    stream: &mut S,
    request: &RiRangeRequest,
) -> Result<(), NetError> {
    let result = handle_inner(stream, request);
    let _ = stream.set_read_timeout(None);
    result
}

/// Answers a wait that did not end with a finished trace.
///
/// Returns `None` for [`Wait::Finished`], where the caller answers with the traced range.
fn answer_unfinished<S: Write>(
    stream: &mut S,
    request: &RiRangeRequest,
    wait: Wait,
) -> Option<Result<(), NetError>> {
    match wait {
        Wait::Closed => Some(Ok(())),
        Wait::Failed(error) => Some(Err(error)),
        Wait::Cancelled => {
            tracing::debug!("request_id={}: CANCEL honored", request.request_id);
            Some(pleochroma_net::messages::write_message(
                stream,
                &RiRangeResponse::Cancelled {
                    request_id: request.request_id,
                },
            ))
        }
        Wait::Finished => None,
    }
}

/// The work [`handle_ri_range_request`] wraps; the timeout restore lives in the wrapper.
fn handle_inner<S: Read + Write + TimeoutRead>(
    stream: &mut S,
    request: &RiRangeRequest,
) -> Result<(), NetError> {
    let refuse = |stream: &mut S, code: u32, message: String| {
        pleochroma_net::messages::write_message(
            stream,
            &RiRangeResponse::Error(ErrorMsg {
                code,
                message,
                request_id: Some(request.request_id),
            }),
        )
    };
    if request.threshold_version != THRESHOLD_VERSION {
        return refuse(
            stream,
            error_codes::UNSUPPORTED_REQUEST,
            format!(
                "this worker traces RI ranges under thresholds version {THRESHOLD_VERSION}, not \
                 the requested {}",
                request.threshold_version
            ),
        );
    }
    if let Err(message) = validate::validate_scene(&request.scene) {
        return refuse(stream, super::connection::VALIDATION_FAILED_CODE, message);
    }

    // The range is a property of the stone as designed: the stone, its tools and its authored
    // frosting (the finishes a `RENDER` of this scene would use), and the design's own index.
    let scene = &request.scene;
    let finishes = render_core::resolve_facet_finishes(scene);
    let n0 = f64::from(scene.material.dispersion.n_d());
    let cancel = AtomicBool::new(false);

    let (wait, traced) = thread::scope(|scope| {
        let trace = scope.spawn(|| {
            // `None` only when a cancel arrived while waiting for permits.
            let _threads = render_core::hold_cpu_threads(TRACE_THREADS, &cancel)?;
            compute(
                FinishedStone::new(
                    StoneGeometry {
                        planes: &scene.planes,
                        tools: &scene.tools,
                    },
                    &finishes,
                ),
                n0,
                &cancel,
            )
        });
        let wait = loop {
            if trace.is_finished() {
                break Wait::Finished;
            }
            match poll_for_cancel(stream, request.request_id) {
                Ok(CancelPoll::Pending) => thread::sleep(CANCEL_POLL_INTERVAL),
                Ok(CancelPoll::Cancelled) => break Wait::Cancelled,
                Ok(CancelPoll::Closed) => break Wait::Closed,
                Err(error) => break Wait::Failed(error),
            }
        };
        if !matches!(wait, Wait::Finished) {
            cancel.store(true, Ordering::Relaxed);
        }
        (wait, trace.join())
    });

    if let Some(outcome) = answer_unfinished(stream, request, wait) {
        return outcome;
    }
    match traced {
        Ok(Some(range)) => pleochroma_net::messages::write_message(
            stream,
            &RiRangeResponse::Range(RiRangeResult {
                request_id: request.request_id,
                n_low: range.n_low,
                n_high: range.n_high,
                threshold_version: range.threshold_version,
            }),
        ),
        // `compute` (and the wait for permits) gives `None` only for a raised cancel flag, which
        // this path never raised.
        Ok(None) => refuse(
            stream,
            super::connection::TRACE_PANIC_CODE,
            "the RI range trace ended without a result".to_string(),
        ),
        Err(_) => {
            tracing::warn!(
                "RI range computation panicked for a request that passed validation \
                 (request_id={})",
                request.request_id
            );
            refuse(
                stream,
                super::connection::TRACE_PANIC_CODE,
                "internal error while tracing the RI range".to_string(),
            )
        }
    }
}
