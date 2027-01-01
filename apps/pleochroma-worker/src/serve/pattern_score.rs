//! `PATTERN_SCORE`: the final scoring of one solved Design Paths candidate, measured on this worker.
//!
//! The wire types are documented in `pleochroma_net::messages::pattern`. [`handle_pattern_score_request`]
//! answers one request with exactly what the desktop's own `explore::sense::measure_stone` would have
//! measured from the same stone, so a number means the same thing wherever it was traced. It is called
//! from `super::connection`'s request loop beside `handle_ri_range_request`, whose shape it follows: one
//! request, one reply, no pipelining. The scaffolding all three analysis requests share (the scoped
//! thread, the permits, the `CANCEL` poll, the replies) is `super::analysis`.
//!
//! # The measurement mirrors `measure_stone`
//!
//! This crate cannot depend on `pleochroma-cut-core`, so [`measure_request`] calls the same
//! `pleochroma::color::metrics` functions as `pleochroma_cut_core::explore::sense::measure_stone`, with
//! the same arguments in the same order, under the grading tray:
//!
//! 1. the table-up full pass (`evaluate_gem_optical_metrics_finished`, camera yaw 0, pitch 90 degrees);
//! 2. the rock stack of the request's first grid (`evaluate_pattern_stack_finished`), its figures
//!    (`pattern_figures`) and its dark pocket (`dark_pocket_pct`, with the request's pose count);
//! 3. the rock stack of the second grid, its figures only;
//! 4. the tilt window of the request's range (`evaluate_tilt_window_finished_threaded`);
//! 5. for an absorbing material, the lightness of the center, mid and rim
//!    (`evaluate_region_lightness_finished`).
//!
//! The environment is `pleochroma::color::metrics::canonical_environment()`: the grading preset
//! (`LightingPreset::IsoHemisphere`) at the canonical light pose. It is the one definition the
//! desktop's `cut-core` re-exports, not a copy; the tilt window takes no lighting. The scene's
//! own lighting, camera and pose are ignored, as the wire module says. A change to
//! `measure_stone` must be carried over here; whether a stone absorbs is `GemMaterial::absorbs`,
//! the one definition `MaterialFacts` reads too.
//!
//! # Cancellation
//!
//! The measurement runs on a scoped thread while the connection thread polls the socket for a `CANCEL`
//! of this `request_id` and raises the flag. The flag is read before each stage and between the poses of the stacks, so a cancel is seen between the
//! stacks; the answer is then [`PatternScoreResponse::Cancelled`]. A peer that hangs up raises it too
//! and gets no reply.
//!
//! # Model version
//!
//! The request names the `PATTERN_MODEL_VERSION` its sender scores under and, separately, its figure
//! model. A worker whose number differs in either refuses with `UNSUPPORTED_REQUEST` before the scene
//! is looked at, because figures of another model must never be mixed into one run
//! ([`version_refusal`]).
//!
//! # Threads
//!
//! The pose sweeps run on threads of their own, so the measurement asks for [`SCORE_THREADS`] of the
//! process-wide CPU thread permits (`render_core::hold_cpu_threads`) before it starts and holds what
//! the pool grants until it ends, as the RI range trace does. The sweeps are handed exactly the
//! granted count, never more, so a busy pool narrows them instead of oversubscribing the cores. A
//! `CANCEL` still ends the wait for permits.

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
use pleochroma::{
    color::metrics::{
        FIGURE_MODEL_VERSION, FinishedStone, PATTERN_MODEL_VERSION, StoneOutline,
        canonical_environment, dark_pocket_pct, evaluate_gem_optical_metrics_finished,
        evaluate_pattern_stack_finished, evaluate_region_lightness_finished,
        evaluate_tilt_window_finished_threaded, pattern_figures,
    },
    geometry::StoneGeometry,
    optics::raytracer::camera::FACE_UP_PITCH,
};
use pleochroma_net::messages::{
    NetError, PatternScoreRequest, PatternScoreResponse, PatternScoreResult, TableUpMetrics,
    TiltWindowEntries, error_codes,
};
use std::{
    io::{Read, Write},
    sync::atomic::{AtomicBool, Ordering},
};

/// The CPU thread permits a measurement asks for (the pool grants no more than it has).
///
/// The pose sweeps are handed the count the pool granted, not this one: see [`handle_inner`].
pub const SCORE_THREADS: usize = 16;

/// The reply family of a `PATTERN_SCORE` request.
const REPLIES: Replies<PatternScoreResponse, PatternScoreResult> = Replies {
    what: "pattern scoring",
    cancelled: |request_id| PatternScoreResponse::Cancelled { request_id },
    error: PatternScoreResponse::Error,
    done: |result| PatternScoreResponse::Scored(Box::new(result)),
    panic_message: "internal error while scoring the pattern",
    no_result_message: "the pattern scoring ended without a result",
};

/// Why this worker does not score `request`; `None` when it may.
///
/// The pattern model and the figure model the request names must be this worker's.
#[must_use]
pub fn version_refusal(request: &PatternScoreRequest) -> Option<String> {
    request.validate_versions(FIGURE_MODEL_VERSION).err()
}

/// Measures the stone of `request` under the grading tray, `None` when `cancel` stopped the work.
///
/// This is `pleochroma_cut_core::explore::sense::measure_stone` for a stone that arrives as a scene:
/// see the module docs for the stages. The request's `rock` and `second` pattern requests, its
/// `dark_pocket_min_poses` and its `tilt_rating_range_deg` are used as asked; the request is expected
/// to have passed `validate_fields` and the scene `validate_scene`.
///
/// The stages poll `cancel` before each stage and between the poses of the stacks; the tilt window
/// polls it between small batches of poses.
pub fn measure_request(
    request: &PatternScoreRequest,
    max_threads: usize,
    cancel: &AtomicBool,
) -> Option<PatternScoreResult> {
    let scene = &request.scene;
    let material = &scene.material;
    #[cfg(test)]
    analysis::note_material(material);
    // The finishes a `RENDER` of this scene would use: the authored frosting and the girdle toggle.
    let finishes = render_core::resolve_facet_finishes(scene);
    let stone = FinishedStone::new(
        StoneGeometry {
            planes: &scene.planes,
            tools: &scene.tools,
        },
        &finishes,
    );
    // The table-up figures, both pattern stacks and the tilt window rate this one stone: its
    // outline is measured once.
    let outline = StoneOutline::measure(&scene.planes);
    let stone = stone.with_outline(&outline);
    let stopped = || cancel.load(Ordering::Relaxed);
    let stop: &(dyn Fn() -> bool + Sync) = &stopped;
    let threads = Some(max_threads);

    if stop() {
        return None;
    }
    let environment = canonical_environment();
    let table_up =
        evaluate_gem_optical_metrics_finished(stone, material, 0.0, FACE_UP_PITCH, environment);
    let first = evaluate_pattern_stack_finished(stone, material, &request.rock, threads, stop)?;
    let figures = pattern_figures(&first);
    let pocket = dark_pocket_pct(&first, usize::from(request.dark_pocket_min_poses));
    let second = evaluate_pattern_stack_finished(stone, material, &request.second, threads, stop)?;
    let second_figures = pattern_figures(&second);
    if stop() {
        return None;
    }
    let tilt = evaluate_tilt_window_finished_threaded(
        stone,
        material,
        threads,
        request.tilt_rating_range_deg,
        cancel,
    )?;
    let region_lightness = if material.absorbs() {
        if stop() {
            return None;
        }
        Some(evaluate_region_lightness_finished(
            stone,
            material,
            environment,
            threads,
            stop,
        )?)
    } else {
        None
    };
    Some(PatternScoreResult {
        request_id: request.request_id,
        model_version: PATTERN_MODEL_VERSION,
        figures,
        second_figures,
        dark_pocket_pct: pocket,
        region_lightness,
        table_up: TableUpMetrics::from(table_up),
        tilt: TiltWindowEntries::from(&tilt),
    })
}

/// Handles one `PatternScoreRequest`: measures the stone and writes one [`PatternScoreResponse`].
///
/// Refuses what [`version_refusal`] names with `UNSUPPORTED_REQUEST`; a scene that fails
/// [`validate::validate_scene`] or fields that fail `PatternScoreRequest::validate_fields` with
/// `super::connection::VALIDATION_FAILED_CODE`; a panic of the measurement with
/// `super::connection::TRACE_PANIC_CODE`.
///
/// The `CANCEL` poll leaves a short read timeout on `stream`: the request loop arms its own
/// before the next message.
///
/// # Errors
///
/// Returns [`NetError`] for a transport-level failure while polling for `CANCEL` or writing the
/// reply. A refusal or a caught panic is NOT an error return: each is reported as
/// `PatternScoreResponse::Error` and this returns `Ok(())`.
pub fn handle_pattern_score_request<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: &PatternScoreRequest,
    library: Option<&LibraryHandle>,
    timeouts: &ConnectionTimeouts,
) -> Result<(), NetError> {
    handle_inner(stream, request, library, (timeouts, SystemClock))
}

/// [`handle_pattern_score_request`] with the reply deadline read against the clock of `deadline`.
pub(super) fn handle_inner<S, C>(
    stream: &mut S,
    request: &PatternScoreRequest,
    library: Option<&LibraryHandle>,
    deadline: (&ConnectionTimeouts, C),
) -> Result<(), NetError>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    C: Clock,
{
    let request_id = request.request_id;
    let clock = &deadline.1;
    let refuse = |stream: &mut S, code: u32, message: String| {
        analysis::refuse(
            stream,
            request_id,
            &REPLIES,
            code,
            message,
            (deadline.0, clock),
        )
    };
    if let Some(message) = version_refusal(request) {
        return refuse(stream, error_codes::UNSUPPORTED_REQUEST, message);
    }
    if let Err(message) = validate::validate_scene(&request.scene) {
        return refuse(stream, super::connection::VALIDATION_FAILED_CODE, message);
    }
    if let Err(message) = request.validate_fields() {
        return refuse(stream, super::connection::VALIDATION_FAILED_CODE, message);
    }

    // The sweeps get the count of permits the pool granted: asking for `SCORE_THREADS` and then
    // running that many regardless would oversubscribe a busy pool.
    let outcome = analysis::run(
        stream,
        request_id,
        (library, deadline.0),
        SCORE_THREADS,
        |granted, cancel| measure_request(request, granted, cancel),
    );
    analysis::answer(stream, request_id, &REPLIES, outcome, deadline)
}

#[cfg(test)]
mod tests;
