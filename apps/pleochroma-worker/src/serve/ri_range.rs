//! `RI_RANGE`: a single-request, single-response trace of one design's refractive-index range.
//!
//! The wire types are documented in `pleochroma_net::messages::ri_range`. [`handle_ri_range_request`]
//! runs `pleochroma_editor::ri_range::compute`, the function the desktop batch runs locally, so a
//! range is the same wherever it is traced. It is called from `super::connection`'s request loop
//! beside `handle_tilt_curves_request`, whose shape it follows: one request, one reply, no
//! pipelining. The scaffolding all three analysis requests share (the scoped thread, the permits,
//! the `CANCEL` poll, the replies) is `super::analysis`.
//!
//! # Cancellation
//!
//! The trace is about 350 pose evaluations, so it checks a cancel flag before every pose. It runs
//! on a scoped thread while the connection thread polls the socket for a `CANCEL` of this
//! `request_id` and raises the flag; the answer is then [`RiRangeResponse::Cancelled`]. A peer
//! that hangs up raises it too and gets no reply.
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

use super::{
    ConnectionTimeouts,
    analysis::{self, Replies},
    library::LibraryHandle,
};
use crate::{
    blocks::clock::{Clock, SystemClock},
    render_core,
    stream_emit::{TimeoutRead, TimeoutWrite},
    validate,
};
use pleochroma::{color::metrics::FinishedStone, geometry::StoneGeometry};
use pleochroma_editor::ri_range::{THRESHOLD_VERSION, compute};
use pleochroma_net::messages::{
    NetError, RiRangeRequest, RiRangeResponse, RiRangeResult, error_codes,
};
use std::{
    io::{Read, Write},
    sync::atomic::AtomicBool,
};

/// The CPU thread permits a trace asks for: the pose sweep it runs spreads over up to this many
/// threads (`pleochroma`'s `pose_batch` caps its fan-out at 16). The pool grants no more than it
/// has.
const TRACE_THREADS: usize = 16;

/// The reply family of an `RI_RANGE` request.
const REPLIES: Replies<RiRangeResponse, RiRangeResult> = Replies {
    what: "RI range computation",
    cancelled: |request_id| RiRangeResponse::Cancelled { request_id },
    error: RiRangeResponse::Error,
    done: RiRangeResponse::Range,
    panic_message: "internal error while tracing the RI range",
    no_result_message: "the RI range trace ended without a result",
};

/// Handles one `RiRangeRequest`: traces the range and writes one [`RiRangeResponse`].
///
/// Validates with [`validate::validate_scene`], as `RenderRequest` and `TiltCurvesRequest` do. A
/// rejected scene gets [`RiRangeResponse::Error`] with `super::connection::VALIDATION_FAILED_CODE`;
/// a different threshold version gets one with `UNSUPPORTED_REQUEST`; a panic of the trace gets
/// one with `super::connection::TRACE_PANIC_CODE`.
///
/// The `CANCEL` poll leaves a short read timeout on `stream`: the request loop arms its own
/// before the next message.
///
/// # Errors
///
/// Returns [`NetError`] for a transport-level failure while polling for `CANCEL` or writing the
/// reply. A validation failure, a refused version or a caught panic is NOT an error return: each
/// is reported as `RiRangeResponse::Error` and this returns `Ok(())`.
pub fn handle_ri_range_request<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: &RiRangeRequest,
    library: Option<&LibraryHandle>,
    timeouts: &ConnectionTimeouts,
) -> Result<(), NetError> {
    handle_inner(stream, request, library, (timeouts, SystemClock))
}

/// [`handle_ri_range_request`] with the reply deadline read against the clock of `deadline`.
pub(super) fn handle_inner<S, C>(
    stream: &mut S,
    request: &RiRangeRequest,
    library: Option<&LibraryHandle>,
    deadline: (&ConnectionTimeouts, C),
) -> Result<(), NetError>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    C: Clock,
{
    let request_id = request.request_id;
    if request.threshold_version != THRESHOLD_VERSION {
        return analysis::refuse(
            stream,
            request_id,
            &REPLIES,
            error_codes::UNSUPPORTED_REQUEST,
            format!(
                "this worker traces RI ranges under thresholds version {THRESHOLD_VERSION}, not \
                 the requested {}",
                request.threshold_version
            ),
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

    let outcome = analysis::run(
        stream,
        request_id,
        (library, deadline.0),
        TRACE_THREADS,
        |_granted, cancel| trace_range(request, cancel),
    );
    analysis::answer(stream, request_id, &REPLIES, outcome, deadline)
}

/// Traces the range of `request`'s stone, `None` only when `cancel` stopped the work.
///
/// The range is a property of the stone as designed: the stone, its tools and its authored
/// frosting (the finishes a `RENDER` of this scene would use), and the design's own index. The
/// request is expected to have passed `validate_scene`.
pub(super) fn trace_range(request: &RiRangeRequest, cancel: &AtomicBool) -> Option<RiRangeResult> {
    let scene = &request.scene;
    #[cfg(test)]
    analysis::note_material(&scene.material);
    let finishes = render_core::resolve_facet_finishes(scene);
    let stone = FinishedStone::new(
        StoneGeometry {
            planes: &scene.planes,
            tools: &scene.tools,
        },
        &finishes,
    );
    let n0 = f64::from(scene.material.dispersion.n_d());
    compute(stone, n0, cancel).map(|range| RiRangeResult {
        request_id: request.request_id,
        n_low: range.n_low,
        n_high: range.n_high,
        threshold_version: range.threshold_version,
    })
}
