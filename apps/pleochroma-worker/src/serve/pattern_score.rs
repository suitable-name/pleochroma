//! `PATTERN_SCORE`: the final scoring of one solved Design Paths candidate, measured on this worker.
//!
//! The wire types are documented in `pleochroma_net::messages::pattern`. [`handle_pattern_score_request`]
//! answers one request with exactly what the desktop's own `explore::sense::measure_stone` would have
//! measured from the same stone, so a number means the same thing wherever it was traced. It is called
//! from `super::connection`'s request loop beside `handle_ri_range_request`, whose shape it follows: one
//! request, one reply, run inline on the connection thread, no pipelining.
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
//! The environment is `cut-core`'s `canonical_environment()`: the grading preset
//! (`LightingPreset::IsoHemisphere`) at the canonical light pose, rebuilt here from the same three
//! numbers ([`CANONICAL_LIGHT_YAW`], [`CANONICAL_LIGHT_PITCH`] and the unit exposure). The scene's own
//! lighting, camera and pose are ignored, as the wire module says. A change to `measure_stone`, to
//! `canonical_environment` or to `MaterialFacts::absorbs` must be carried over here.
//!
//! # Cancellation
//!
//! The measurement runs on a scoped thread while the connection thread polls the socket for a `CANCEL`
//! of this `request_id` ([`poll_for_cancel`], every [`CANCEL_POLL_INTERVAL`]) and raises the flag. The
//! flag is read before each stage and between the poses of the stacks, so a cancel is seen between the
//! stacks; the answer is then [`PatternScoreResponse::Cancelled`]. A peer that hangs up raises it too
//! and gets no reply.
//!
//! # Model version
//!
//! The request names the `PATTERN_MODEL_VERSION` its sender scores under. A worker whose model differs
//! refuses with `UNSUPPORTED_REQUEST` before anything is traced, because figures of another model must
//! never be mixed into one run.
//!
//! # Threads
//!
//! The pose sweeps run on threads of their own, so the measurement takes [`SCORE_THREADS`] of the
//! process-wide CPU thread permits (`render_core::hold_cpu_threads`) before it starts and holds them
//! until it ends, as the RI range trace does. A `CANCEL` still ends the wait for permits.

use super::{CancelPoll, poll_for_cancel};
use crate::{render_core, stream_emit::TimeoutRead, validate};
use pleochroma::{
    color::metrics::{
        FinishedStone, PATTERN_MODEL_VERSION, dark_pocket_pct,
        evaluate_gem_optical_metrics_finished, evaluate_pattern_stack_finished,
        evaluate_region_lightness_finished, evaluate_tilt_window_finished_threaded,
        pattern_figures,
    },
    geometry::StoneGeometry,
    optics::{
        materials::GemMaterial,
        raytracer::{EnvironmentSource, LightingPreset},
    },
};
use pleochroma_net::messages::{
    ErrorMsg, NetError, PatternScoreRequest, PatternScoreResponse, PatternScoreResult,
    TableUpMetrics, TiltWindowEntries, error_codes,
};
use std::{
    io::{Read, Write},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

/// How often the connection thread looks for a `CANCEL` while the measurement runs.
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(25);

/// The CPU thread permits a measurement holds, and the thread count it hands to the pose sweeps.
///
/// The machine's parallelism, at most 16 (`pleochroma`'s `pose_batch`), as for the RI range trace.
pub const SCORE_THREADS: usize = 16;

/// The light yaw of the grading tray: `pleochroma_cut_core::optimize::CANONICAL_LIGHT_YAW`.
const CANONICAL_LIGHT_YAW: f32 = 0.85;

/// The light pitch of the grading tray: `pleochroma_cut_core::optimize::CANONICAL_LIGHT_PITCH`.
const CANONICAL_LIGHT_PITCH: f32 = 0.95;

/// The grading preset: `pleochroma_cut_core::optimize::CANONICAL_LIGHTING_PRESET`.
const CANONICAL_LIGHTING_PRESET: LightingPreset = LightingPreset::IsoHemisphere;

/// The environment every measurement runs under: `pleochroma_cut_core::optimize::canonical_environment`.
const fn canonical_environment() -> EnvironmentSource<'static> {
    CANONICAL_LIGHTING_PRESET.studio(1.0, CANONICAL_LIGHT_YAW, CANONICAL_LIGHT_PITCH)
}

/// Whether `material` absorbs visible light, as `pleochroma_cut_core::explore::MaterialFacts::absorbs`
/// reads it.
const fn absorbs(material: &GemMaterial) -> bool {
    !material.absorption.o_ray.is_empty() || !material.absorption.e_ray.is_empty()
}

/// Measures the stone of `request` under the grading tray, `None` only when `cancel` stopped the work.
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
    // The finishes a `RENDER` of this scene would use: the authored frosting and the girdle toggle.
    let finishes = render_core::resolve_facet_finishes(scene);
    let stone = FinishedStone::new(
        StoneGeometry {
            planes: &scene.planes,
            tools: &scene.tools,
        },
        &finishes,
    );
    let stopped = || cancel.load(Ordering::Relaxed);
    let stop: &(dyn Fn() -> bool + Sync) = &stopped;
    let threads = Some(max_threads);

    if stop() {
        return None;
    }
    let environment = canonical_environment();
    let table_up = evaluate_gem_optical_metrics_finished(
        stone,
        material,
        0.0,
        90.0_f32.to_radians(),
        environment,
    );
    let first = evaluate_pattern_stack_finished(
        stone,
        material,
        environment,
        &request.rock,
        threads,
        stop,
    )?;
    let figures = pattern_figures(&first);
    let pocket = dark_pocket_pct(&first, usize::from(request.dark_pocket_min_poses));
    let second = evaluate_pattern_stack_finished(
        stone,
        material,
        environment,
        &request.second,
        threads,
        stop,
    )?;
    let second_figures = pattern_figures(&second);
    if stop() {
        return None;
    }
    let tilt = evaluate_tilt_window_finished_threaded(
        stone,
        material,
        environment,
        threads,
        request.tilt_rating_range_deg,
        cancel,
    )?;
    let region_lightness = if absorbs(material) {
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

/// Why the connection thread stopped waiting for the measurement.
enum Wait {
    /// The measurement ended by itself.
    Finished,
    /// A `CANCEL` for this request arrived.
    Cancelled,
    /// The peer hung up.
    Closed,
    /// The socket failed.
    Failed(NetError),
}

/// Handles one `PatternScoreRequest`: measures the stone and writes one [`PatternScoreResponse`].
///
/// Refuses a request of another `PATTERN_MODEL_VERSION` with `UNSUPPORTED_REQUEST`; a scene that fails
/// [`validate::validate_scene`] or fields that fail `PatternScoreRequest::validate_fields` with
/// `super::connection::VALIDATION_FAILED_CODE`; a panic of the measurement with
/// `super::connection::TRACE_PANIC_CODE`.
///
/// Restores `stream`'s read timeout to `None` (blocking) on every return path, as
/// [`super::handle_ri_range_request`] does, since [`poll_for_cancel`] leaves a short one.
///
/// # Errors
///
/// Returns [`NetError`] for a transport-level failure while polling for `CANCEL` or writing the
/// reply. A refusal or a caught panic is NOT an error return: each is reported as
/// `PatternScoreResponse::Error` and this returns `Ok(())`.
pub fn handle_pattern_score_request<S: Read + Write + TimeoutRead>(
    stream: &mut S,
    request: &PatternScoreRequest,
) -> Result<(), NetError> {
    let result = handle_inner(stream, request);
    let _ = stream.set_read_timeout(None);
    result
}

/// Answers a wait that did not end with a finished measurement.
///
/// Returns `None` for [`Wait::Finished`], where the caller answers with the figures.
fn answer_unfinished<S: Write>(
    stream: &mut S,
    request: &PatternScoreRequest,
    wait: Wait,
) -> Option<Result<(), NetError>> {
    match wait {
        Wait::Closed => Some(Ok(())),
        Wait::Failed(error) => Some(Err(error)),
        Wait::Cancelled => {
            tracing::debug!("request_id={}: CANCEL honored", request.request_id);
            Some(pleochroma_net::messages::write_message(
                stream,
                &PatternScoreResponse::Cancelled {
                    request_id: request.request_id,
                },
            ))
        }
        Wait::Finished => None,
    }
}

/// The work [`handle_pattern_score_request`] wraps; the timeout restore lives in the wrapper.
fn handle_inner<S: Read + Write + TimeoutRead>(
    stream: &mut S,
    request: &PatternScoreRequest,
) -> Result<(), NetError> {
    let refuse = |stream: &mut S, code: u32, message: String| {
        pleochroma_net::messages::write_message(
            stream,
            &PatternScoreResponse::Error(ErrorMsg {
                code,
                message,
                request_id: Some(request.request_id),
            }),
        )
    };
    if request.model_version != PATTERN_MODEL_VERSION {
        return refuse(
            stream,
            error_codes::UNSUPPORTED_REQUEST,
            format!(
                "this worker scores patterns under model version {PATTERN_MODEL_VERSION}, not \
                 the requested {}",
                request.model_version
            ),
        );
    }
    if let Err(message) = validate::validate_scene(&request.scene) {
        return refuse(stream, super::connection::VALIDATION_FAILED_CODE, message);
    }
    if let Err(message) = request.validate_fields() {
        return refuse(stream, super::connection::VALIDATION_FAILED_CODE, message);
    }

    let cancel = AtomicBool::new(false);
    let (wait, measured) = thread::scope(|scope| {
        let work = scope.spawn(|| {
            // `None` only when a cancel arrived while waiting for permits.
            let _threads = render_core::hold_cpu_threads(SCORE_THREADS, &cancel)?;
            measure_request(request, SCORE_THREADS, &cancel)
        });
        let wait = loop {
            if work.is_finished() {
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
        (wait, work.join())
    });

    if let Some(outcome) = answer_unfinished(stream, request, wait) {
        return outcome;
    }
    match measured {
        Ok(Some(result)) => pleochroma_net::messages::write_message(
            stream,
            &PatternScoreResponse::Scored(Box::new(result)),
        ),
        // The measurement (and the wait for permits) gives `None` only for a raised cancel flag,
        // which this path never raised.
        Ok(None) => refuse(
            stream,
            super::connection::TRACE_PANIC_CODE,
            "the pattern scoring ended without a result".to_string(),
        ),
        Err(_) => {
            tracing::warn!(
                "pattern scoring panicked for a request that passed validation (request_id={})",
                request.request_id
            );
            refuse(
                stream,
                super::connection::TRACE_PANIC_CODE,
                "internal error while scoring the pattern".to_string(),
            )
        }
    }
}
