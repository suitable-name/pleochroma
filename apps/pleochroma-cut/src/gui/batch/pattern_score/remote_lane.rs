//! [`RemoteScorer`]: the render server as the final scorer of a Design Paths run.
//!
//! It follows the RI range batch's remote lane (`gui::batch::ri_range::remote`): a fresh one-shot
//! connection per request (so nothing is pipelined behind an unrelated request on the same socket, and
//! the scorer needs no lock: it is `Sync` because it holds only the server's settings and two flags),
//! the stone and its material carried in a `SceneState` (planes, tools and frosting as the tilt and RI
//! range requests carry them), one reply awaited under a deadline, and a Cancel that shuts the socket
//! down instead of waiting for the reply.
//!
//! # Failure policy
//!
//! A request that fails is sent once more, within the one deadline of the request; a try that ended
//! on the deadline is not repeated. A failure is a connection or handshake that did not work, a
//! worker without render capacity, a reply that did not come in time or does not decode, an error
//! reply, a reply `validate_for` refuses (another model version, another range, a figure that is not a
//! number) and a `Cancelled` reply nobody asked for. An error reply that refuses this one stone for good
//! (`UNSUPPORTED_REQUEST`, `VALIDATION_FAILED`, `TRACE_PANIC`) is not sent again: the same request would
//! be refused the same way. When the second try fails too, [`FinalScorer::measure`] answers
//! `Err(ScoreFailure::Unavailable)`, and the scorer answers the same without a connection for every
//! stone after it: the whole final stage is then scored again on this computer, never mixed (one place
//! per run). The search tells the scorer it gave it up ([`FinalScorer::gave_up`]); the app reads the
//! fact with [`RemoteScorer::gave_up_seen`] to show "Render Server could not score the paths.
//! Scored on this computer.".
//!
//! A stone whose solve gives no valid planes is no failure of the server: it is not sent, `measure`
//! answers `Err(ScoreFailure::InvalidStone)`, and the scorer goes on.
//!
//! A render server that runs another figure model refuses the request (`UNSUPPORTED_REQUEST`).
//! That is one of the failures above: not a cancel and no verdict on the design. The final stage is then scored on this computer.
//!
//! # What the request carries
//!
//! The solved stone of the finalist as `measure_stone` measures it: the planes of
//! `Design::planes_from_solved`, narrowed to `f32` as the tracer takes them, the concave tools of
//! `Design::tools_for_scoring`, and the frosting as the wire holds it (`finishes_wire_form` of the
//! design's own finishes, which the worker rebuilds into the same list). The material is the one the
//! run rates, the rating range is the run's, the two pattern requests and the dark-pocket pose count are
//! the ones `measure_stone` uses. Every other field of the scene is a placeholder the worker ignores
//! and still validates.

use crate::{
    gui::{
        batch::remote_phases::{Phases, connect, watched},
        thread_start::refusal_sentence,
    },
    settings::{RemoteEndpoint, WorkerSettings},
};
use pleochroma::{
    color::metrics::{
        FIGURE_MODEL_VERSION, GemOpticalMetrics, PATTERN_MODEL_VERSION, PatternRequest, TiltWindow,
    },
    geometry::finishes_wire_form,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{DEFAULT_HEAD_SHADOW_DEG, DEFAULT_MAX_BOUNCES},
    },
};
use pleochroma_cut_core::{
    explore::{
        GatedStone, ScoredOn, TableUpFigures,
        score::{FinalScorer, ScoreFailure},
        sense::{DARK_POCKET_MIN_POSES, MeasuredFigures, SensedStone, StoneFault},
    },
    optimize::{CANONICAL_LIGHT_PITCH, CANONICAL_LIGHT_YAW, CANONICAL_LIGHTING_PRESET},
};
use pleochroma_net::{
    SceneState,
    messages::{
        ErrorMsg, MAX_DARK_POCKET_MIN_POSES, PatternScoreRequest, PatternScoreResponse,
        PatternScoreResult, error_codes,
        ri_range::{COORDINATOR_TRACE_TIMEOUT, COORDINATOR_WORKER_WAIT},
    },
};
use std::{
    io::{Read, Write},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use tracing::warn;

/// A fixed request id for every request: each one opens its OWN fresh one-shot connection, so nothing
/// is ever pipelined behind an unrelated request on the same socket (as for the RI range).
const PATTERN_SCORE_REQUEST_ID: u32 = 1;

/// How many times one stone is sent before the scorer gives up on it: the request and one retry.
const ATTEMPTS: usize = 2;

/// How long a request may take, its retry included, before the final stage is scored on this computer.
///
/// Longer than everything a coordinator in between can take before it answers: its wait for an idle
/// worker plus its own measuring timeout (the RI range's, which a pattern score shares). A lost joined
/// worker is then reported by the coordinator (`ALL_WORKERS_LOST`) before this deadline passes, not cut
/// off by it.
pub const PATTERN_SCORE_REPLY_DEADLINE: Duration = COORDINATOR_TRACE_TIMEOUT
    .saturating_add(COORDINATOR_WORKER_WAIT)
    .saturating_add(Duration::from_secs(30));

// The client waits longer than a coordinator can, so a lost joined worker is answered, not cut off.
const _: () = assert!(
    PATTERN_SCORE_REPLY_DEADLINE.as_secs()
        > COORDINATOR_TRACE_TIMEOUT.as_secs() + COORDINATOR_WORKER_WAIT.as_secs()
);

/// The render server as the final scorer of one Design Paths run.
///
/// Make one per run (see [`Self::from_endpoint`]): once a stone could not be scored remotely, the
/// scorer answers `Unavailable` for every stone after it, because the run's final scoring happens in
/// one place only.
#[derive(Debug)]
pub struct RemoteScorer {
    /// The server's connection settings.
    worker: WorkerSettings,
    /// The name the app shows for the server.
    name: String,
    /// Set when a stone could not be scored remotely; later stones are not sent.
    failed: AtomicBool,
    /// Set when the search gave this scorer up ([`FinalScorer::gave_up`]).
    gave_up: AtomicBool,
}

impl RemoteScorer {
    /// The scorer for the render server the app has set, or `None` when none is set.
    ///
    /// `endpoint` is `AppSettings::remote` as the RI range batch's caller reads it (the `remote_worker()`
    /// of the settings snapshot holds its `connection`). "Set" means it names an address; whether the
    /// server answers is found out by the first request, which falls back as the failure policy says.
    #[must_use]
    pub fn from_endpoint(endpoint: Option<&RemoteEndpoint>) -> Option<Self> {
        let endpoint = endpoint?;
        if endpoint.endpoint_addresses().is_empty() {
            return None;
        }
        Some(Self::new(
            endpoint.connection.clone(),
            endpoint.display_name(),
        ))
    }

    /// The scorer for `worker`, shown as `name`.
    #[must_use]
    pub const fn new(worker: WorkerSettings, name: String) -> Self {
        Self {
            worker,
            name,
            failed: AtomicBool::new(false),
            gave_up: AtomicBool::new(false),
        }
    }

    /// The name of the server as the app shows it.
    #[must_use]
    pub fn server_name(&self) -> &str {
        &self.name
    }

    /// Whether the search gave this scorer up, so the app's Paths lane shows "Render Server could
    /// not score the paths. Scored on this computer.".
    #[must_use]
    pub fn gave_up_seen(&self) -> bool {
        self.gave_up.load(Ordering::Relaxed)
    }
}

impl FinalScorer for RemoteScorer {
    fn measure(
        &self,
        stone: &GatedStone,
        material: &GemMaterial,
        tilt_rating_range_deg: u16,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<MeasuredFigures, ScoreFailure> {
        if cancel() {
            return Err(ScoreFailure::Cancelled);
        }
        if self.failed.load(Ordering::Relaxed) {
            return Err(ScoreFailure::Unavailable);
        }
        // A stone that cannot be measured drops out of the run; the server keeps scoring.
        let request = pattern_score_request(
            PATTERN_SCORE_REQUEST_ID,
            stone,
            material,
            tilt_rating_range_deg,
        )
        .map_err(|why| {
            warn!("Paths remote scoring: the stone cannot be sent ({why})");
            ScoreFailure::InvalidStone
        })?;
        // One deadline for the request and its retry.
        let deadline = Instant::now() + PATTERN_SCORE_REPLY_DEADLINE;
        let scored = run_attempts(cancel, deadline, |deadline| {
            fetch_once(&self.worker, &request, deadline, cancel)
        })
        .and_then(|result| {
            measured_from_result(&result).map_err(|why| {
                warn!("Paths remote scoring: the worker's figures are not usable ({why})");
                ScoreFailure::Unavailable
            })
        });
        if scored == Err(ScoreFailure::Unavailable) {
            self.failed.store(true, Ordering::Relaxed);
        }
        scored
    }

    fn place(&self) -> ScoredOn {
        ScoredOn::Worker(self.name.clone())
    }

    fn gave_up(&self) {
        warn!(
            "Paths remote scoring: render server {} could not score the final stage; it is scored \
             again on this computer",
            self.name
        );
        self.gave_up.store(true, Ordering::Relaxed);
    }
}

/// The `PATTERN_SCORE` request for one finalist.
///
/// The stone is the one `explore::sense::measure_stone` measures for `stone`: its solved planes (as the
/// tracer's `GpuFacetPlane`s), its concave tools and its frosting, in `material` and under the run's
/// `tilt_rating_range_deg`. The two pattern requests and the dark-pocket pose count are those of
/// `measure_stone`. Only those fields count on the worker; every other field of the scene is a
/// placeholder, the same legal one the tilt and RI range requests use.
///
/// # Errors
///
/// The [`StoneFault`] of a stone that cannot be measured; no request is built for it.
pub fn pattern_score_request(
    request_id: u32,
    stone: &GatedStone,
    material: &GemMaterial,
    tilt_rating_range_deg: u16,
) -> Result<PatternScoreRequest, StoneFault> {
    let sensed = SensedStone::of_gated(stone)?;
    let finished = sensed.finished();
    let geometry = finished.geometry();
    // The design's own finishes, in the form the wire holds; the worker rebuilds the same list.
    let (girdle_frosted, frosted_planes) =
        finishes_wire_form(geometry.planes, finished.finishes());
    let scene = SceneState {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        // Ignored by the `PATTERN_SCORE` handler; `1` is a legal placeholder, not a render target.
        width: 1,
        height: 1,
        yaw: 0.0,
        camera_roll: 0.0,
        camera_pan: [0.0, 0.0],
        // The figures are a property of the stone as designed: never the Stone Pose.
        stone_pose: [0.0, 0.0, 0.0],
        stone_shadow: false,
        tray_reflection: 0.0,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        estimator: pleochroma::optics::raytracer::default_estimator(),
        pitch: 0.0,
        distance: 1.0,
        // The worker rates under the grading tray whatever the scene says; the scene carries the
        // grading tray anyway.
        light_yaw: CANONICAL_LIGHT_YAW,
        light_pitch: CANONICAL_LIGHT_PITCH,
        exposure: 1.0,
        max_bounces: DEFAULT_MAX_BOUNCES,
        lighting_preset: CANONICAL_LIGHTING_PRESET,
        material: material.clone(),
        planes: geometry.planes.to_vec(),
        girdle_frosted,
        backdrop: 0.0,
        environment: pleochroma_net::scene::SceneEnvironment::Studio,
        surface_glare: 1.0,
        tools: geometry.tools.to_vec(),
        fluorescence: Fluorescence::default(),
        head_shadow_deg: DEFAULT_HEAD_SHADOW_DEG,
        frosted_planes,
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
    };
    Ok(PatternScoreRequest {
        request_id,
        scene,
        model_version: PATTERN_MODEL_VERSION,
        figure_model_version: FIGURE_MODEL_VERSION,
        tilt_rating_range_deg,
        rock: PatternRequest::rock(),
        second: PatternRequest::second_grid(),
        dark_pocket_min_poses: u8::try_from(DARK_POCKET_MIN_POSES)
            .unwrap_or(MAX_DARK_POCKET_MIN_POSES),
    })
}

/// The figures of a worker's reply as `MeasuredFigures`, the value `measure_stone` returns.
///
/// The reply is expected to have passed `PatternScoreResult::validate_for`.
///
/// # Errors
///
/// A sentence when the reply's tilt window is not well formed.
pub fn measured_from_result(result: &PatternScoreResult) -> Result<MeasuredFigures, String> {
    let tilt = TiltWindow::try_from(&result.tilt)?;
    Ok(MeasuredFigures {
        table_up: TableUpFigures::from(GemOpticalMetrics::from(result.table_up)),
        pattern: result.figures,
        pattern_second_grid: result.second_figures,
        dark_pocket_pct: result.dark_pocket_pct,
        tilt,
        region_lightness: result.region_lightness,
    })
}

/// What one try of one request came to.
#[derive(Debug, Clone, PartialEq)]
enum Attempt {
    /// The worker's figures, checked against the request.
    Scored(Box<PatternScoreResult>),
    /// The run was cancelled while the request was out.
    Cancelled,
    /// The try failed. `retry` is whether sending the request again can help.
    Failed {
        /// The reason, for the log.
        why: String,
        /// `false` for a refusal that would come back the same.
        retry: bool,
    },
}

/// Runs `once` up to [`ATTEMPTS`] times: the request and one retry after a failure that can change,
/// while `deadline` has not passed. Every try gets the same `deadline`.
fn run_attempts(
    cancel: &(dyn Fn() -> bool + Sync),
    deadline: Instant,
    mut once: impl FnMut(Instant) -> Attempt,
) -> Result<Box<PatternScoreResult>, ScoreFailure> {
    for attempt in 1..=ATTEMPTS {
        match once(deadline) {
            Attempt::Scored(result) => return Ok(result),
            Attempt::Cancelled => return Err(ScoreFailure::Cancelled),
            Attempt::Failed { why, retry } => {
                warn!("Paths remote scoring: attempt {attempt} of {ATTEMPTS} failed ({why})");
                if cancel() {
                    return Err(ScoreFailure::Cancelled);
                }
                if !retry || Instant::now() >= deadline {
                    break;
                }
            }
        }
    }
    Err(ScoreFailure::Unavailable)
}

/// Whether an error reply's `code` refuses this one stone in a way a second request would not change.
const fn is_final_refusal(code: u32) -> bool {
    matches!(
        code,
        error_codes::VALIDATION_FAILED
            | error_codes::TRACE_PANIC
            | error_codes::UNSUPPORTED_REQUEST
    )
}

/// Reads a worker's reply as an [`Attempt`].
///
/// A reply is taken only when `PatternScoreResult::validate_for` accepts it for this request: the same
/// request id, the same model version, the same range, figures that are numbers. Any other is a failed
/// try, so figures of another model or range are never used. A `Cancelled` reply is a failure too: the
/// worker only cancels on a request of ours, and a run that cancels is told by its own hook.
fn reply_from(response: PatternScoreResponse, request: &PatternScoreRequest) -> Attempt {
    match response {
        PatternScoreResponse::Scored(result) => match result.validate_for(request) {
            Ok(()) => Attempt::Scored(result),
            Err(reason) => Attempt::Failed {
                why: format!("the worker's figures are not usable: {reason}"),
                retry: true,
            },
        },
        PatternScoreResponse::Cancelled { .. } => Attempt::Failed {
            why: "the worker cancelled the request".to_string(),
            retry: true,
        },
        PatternScoreResponse::Error(ErrorMsg { code, message, .. }) => Attempt::Failed {
            why: format!("the worker refused the request (code {code}): {message}"),
            retry: !is_final_refusal(code),
        },
    }
}

/// Sends `request` to `worker` on a fresh connection and waits for the answer.
///
/// It blocks until the worker answers, `deadline` (over connect, handshake, send and reply) passes,
/// or `cancel` says so; `cancel` is also checked up front. A watcher started
/// before the connection is tried shuts the attempt's socket down on either, in any phase
/// (`gui::batch::remote_phases`); a TCP connect that has not produced a socket yet ends within the
/// connect timeout. Every shortfall (no connection, a refused handshake, a worker without render
/// capacity, a bad reply, a timeout) is an [`Attempt::Failed`] carrying the reason.
fn fetch_once(
    worker: &WorkerSettings,
    request: &PatternScoreRequest,
    deadline: Instant,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Attempt {
    if cancel() {
        return Attempt::Cancelled;
    }
    watched(cancel, deadline, |phases| {
        attempt_in_phases(worker, request, phases)
    })
    .unwrap_or_else(|error| Attempt::Failed {
        why: refusal_sentence("The request could not be watched", &error),
        retry: true,
    })
}

/// [`fetch_once`]'s attempt, run under its watcher.
fn attempt_in_phases(
    worker: &WorkerSettings,
    request: &PatternScoreRequest,
    phases: &Phases<'_>,
) -> Attempt {
    let (mut stream, welcome) = match connect(worker, phases) {
        Ok(connection) => connection,
        Err(error) => return stopped(phases, format!("could not connect: {error}")),
    };
    // `tilt_curves` tracks `render.is_some()`: the worker can take render-feature requests.
    if !welcome.tilt_curves {
        return Attempt::Failed {
            why: "the worker has no render capacity".to_string(),
            retry: false,
        };
    }
    // The per-read timeout is the backstop of a watcher that cannot run; the deadline is the rule.
    if let Err(error) = stream
        .sock
        .set_read_timeout(Some(PATTERN_SCORE_REPLY_DEADLINE))
    {
        return stopped(phases, format!("could not set the reply deadline: {error}"));
    }
    exchange(&mut stream, welcome.zoning, request, phases)
}

/// A step that failed with `why`: the run's cancel when it was raised, a failed try otherwise.
fn stopped(phases: &Phases<'_>, why: String) -> Attempt {
    if phases.cancelled() {
        Attempt::Cancelled
    } else {
        Attempt::Failed { why, retry: true }
    }
}

/// Sends `request` over `stream` and reads the answer as an [`Attempt`].
///
/// `peer_zoning` is the worker's `WELCOME` capability: a zoned material's zones go ahead of the
/// request, and a worker that cannot take them refuses it unsent (it would measure the base
/// material). The connection `stream` writes to is under `phases`' watcher, which a raised cancel or
/// the passing of the deadline shuts down.
fn exchange<S: Read + Write>(
    stream: &mut S,
    peer_zoning: bool,
    request: &PatternScoreRequest,
    phases: &Phases<'_>,
) -> Attempt {
    if let Err(error) =
        pleochroma_net::client::send_pattern_score_request_for_peer(stream, request, peer_zoning)
    {
        if phases.cancelled() {
            return Attempt::Cancelled;
        }
        // A worker that cannot take the zones refuses the same way every time.
        return Attempt::Failed {
            why: format!("could not send the request: {error}"),
            retry: !matches!(error, pleochroma_net::client::ClientError::PeerLacksZoning),
        };
    }
    let response = pleochroma_net::client::recv_pattern_score_response(stream);
    if phases.cancelled() {
        return Attempt::Cancelled;
    }
    match response {
        Ok(response) => reply_from(response, request),
        Err(error) => Attempt::Failed {
            why: format!("no usable reply: {error}"),
            retry: true,
        },
    }
}

#[cfg(test)]
mod tests;
