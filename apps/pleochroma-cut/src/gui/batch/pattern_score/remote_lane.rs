//! [`RemoteScorer`]: the render server as the final scorer of a Design Paths run.
//!
//! It follows the RI range batch's remote lane (`gui::batch::ri_range::remote`): a fresh one-shot
//! connection per request (so nothing is pipelined behind an unrelated request on the same socket, and
//! the scorer needs no lock: it is `Sync` because it holds only the server's settings and two flags),
//! the stone and its material carried in a `SceneState` (planes, tools and frosting as the tilt and RI
//! range requests carry them), one reply awaited under a deadline, and a Cancel that shuts the socket
//! down instead of waiting for the reply.
//!
//! # Failure policy (blueprint 7.4)
//!
//! A request that fails is sent once more. A failure is a connection or handshake that did not work, a
//! worker without render capacity, a reply that did not come in time or does not decode, an error
//! reply, a reply `validate_for` refuses (another model version, another range, a figure that is not a
//! number) and a `Cancelled` reply nobody asked for. An error reply that refuses this one stone for good
//! (`UNSUPPORTED_REQUEST`, `VALIDATION_FAILED`, `TRACE_PANIC`) is not sent again: the same request would
//! be refused the same way. When the second try fails too, [`FinalScorer::measure`] answers
//! `Err(ScoreFailure::Unavailable)`, and the scorer answers the same without a connection for every
//! stone after it: the whole final stage is then scored again on this computer, never mixed (one place
//! per run). The search tells the scorer it gave it up ([`FinalScorer::gave_up`]); the app reads the
//! fact with [`RemoteScorer::gave_up_seen`] to show "Render Server did not answer. Scored on this
//! computer.".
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
    bridge::remote::remote_render,
    settings::{RemoteEndpoint, WorkerSettings},
};
use pleochroma::{
    color::metrics::{GemOpticalMetrics, PATTERN_MODEL_VERSION, PatternRequest, TiltWindow},
    geometry::{GpuFacetPlane, finishes_wire_form},
    optics::{fluorescence::Fluorescence, materials::GemMaterial, raytracer::DEFAULT_MAX_BOUNCES},
};
use pleochroma_cut_core::{
    explore::{
        GatedStone, ScoredOn, TableUpFigures,
        score::{FinalScorer, ScoreFailure},
        sense::{DARK_POCKET_MIN_POSES, MeasuredFigures},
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
    io::Read,
    net::{Shutdown, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};
use tracing::warn;

/// A fixed request id for every request: each one opens its OWN fresh one-shot connection, so nothing
/// is ever pipelined behind an unrelated request on the same socket (as for the RI range).
const PATTERN_SCORE_REQUEST_ID: u32 = 1;

/// How many times one stone is sent before the scorer gives up on it: the request and one retry.
const ATTEMPTS: usize = 2;

/// How long a request waits for the worker's reply before it counts as failed.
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

/// How often a waiting request looks at the run's cancel hook.
const CANCEL_WATCH_SLICE: Duration = Duration::from_millis(100);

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

    /// Whether the search gave this scorer up, so the app's Paths lane shows "Render Server did not
    /// answer. Scored on this computer.".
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
        let request = pattern_score_request(
            PATTERN_SCORE_REQUEST_ID,
            stone,
            material,
            tilt_rating_range_deg,
        );
        let scored = run_attempts(cancel, || fetch_once(&self.worker, &request, cancel)).and_then(
            |result| {
                measured_from_result(&result).map_err(|why| {
                    warn!("Paths remote scoring: the worker's figures are not usable ({why})");
                    ScoreFailure::Unavailable
                })
            },
        );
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
            "Paths remote scoring: render server {} did not answer; the final stage is scored again \
             on this computer",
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
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "the plane offset is narrowed to f32 for the tracer, the precision `SensedStone` uses"
)]
pub fn pattern_score_request(
    request_id: u32,
    stone: &GatedStone,
    material: &GemMaterial,
    tilt_rating_range_deg: u16,
) -> PatternScoreRequest {
    let design = &stone.design;
    let flat = design.planes_from_solved(&stone.solved);
    let tools = design.tools_for_scoring(&flat);
    let planes: Vec<GpuFacetPlane> = flat
        .iter()
        .map(|&(normal, offset)| GpuFacetPlane::new(normal.as_vec3(), -offset as f32))
        .collect();
    // The design's own finishes, in the form the wire holds; the worker rebuilds the same list.
    let finishes = design.facet_finishes_from_solved(&stone.solved, &planes);
    let (girdle_frosted, frosted_planes) = finishes_wire_form(&planes, &finishes);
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
        planes,
        girdle_frosted,
        backdrop: 0.0,
        environment: pleochroma_net::scene::SceneEnvironment::Studio,
        surface_glare: 1.0,
        tools,
        fluorescence: Fluorescence::default(),
        head_shadow_deg: 16.0,
        frosted_planes,
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
    };
    PatternScoreRequest {
        request_id,
        scene,
        model_version: PATTERN_MODEL_VERSION,
        tilt_rating_range_deg,
        rock: PatternRequest::rock(),
        second: PatternRequest::second_grid(),
        dark_pocket_min_poses: u8::try_from(DARK_POCKET_MIN_POSES)
            .unwrap_or(MAX_DARK_POCKET_MIN_POSES),
    }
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

/// Runs `once` up to [`ATTEMPTS`] times: the request and one retry after a failure that can change.
fn run_attempts(
    cancel: &(dyn Fn() -> bool + Sync),
    mut once: impl FnMut() -> Attempt,
) -> Result<Box<PatternScoreResult>, ScoreFailure> {
    for attempt in 1..=ATTEMPTS {
        match once() {
            Attempt::Scored(result) => return Ok(result),
            Attempt::Cancelled => return Err(ScoreFailure::Cancelled),
            Attempt::Failed { why, retry } => {
                warn!("Paths remote scoring: attempt {attempt} of {ATTEMPTS} failed ({why})");
                if cancel() {
                    return Err(ScoreFailure::Cancelled);
                }
                if !retry {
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

/// Waits for the reply on `reader`, and shuts `socket` (the same connection) down as soon as `cancel`
/// says so, which ends the blocking read at once.
///
/// The worker sees the hang-up, stops measuring and sends nothing. A reader that was given a read
/// timeout reports it as an error here, after [`PATTERN_SCORE_REPLY_DEADLINE`].
fn read_reply<R: Read>(
    reader: &mut R,
    socket: &TcpStream,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<PatternScoreResponse, pleochroma_net::client::ClientError> {
    let finished = AtomicBool::new(false);
    thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            while !finished.load(Ordering::Relaxed) {
                if cancel() {
                    let _ = socket.shutdown(Shutdown::Both);
                    return;
                }
                thread::park_timeout(CANCEL_WATCH_SLICE);
            }
        });
        let reply = pleochroma_net::client::recv_pattern_score_response(reader);
        finished.store(true, Ordering::Relaxed);
        watcher.thread().unpark();
        reply
    })
}

/// Sends `request` to `worker` on a fresh connection and waits for the answer.
///
/// It blocks until the worker answers, the reply deadline passes, or `cancel` says so; `cancel` is also
/// checked up front. Every shortfall (no connection, a refused handshake, a worker without render
/// capacity, a bad reply, a timeout) is an [`Attempt::Failed`] carrying the reason.
fn fetch_once(
    worker: &WorkerSettings,
    request: &PatternScoreRequest,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Attempt {
    let failed = |why: String| Attempt::Failed { why, retry: true };
    if cancel() {
        return Attempt::Cancelled;
    }
    let (mut stream, welcome) = match remote_render::connect_and_handshake(worker) {
        Ok(connection) => connection,
        Err(error) => return failed(format!("could not connect: {error}")),
    };
    // `tilt_curves` tracks `render.is_some()`: the worker can take render-feature requests.
    if !welcome.tilt_curves {
        return Attempt::Failed {
            why: "the worker has no render capacity".to_string(),
            retry: false,
        };
    }
    if let Err(error) = pleochroma_net::client::send_pattern_score_request(&mut stream, request) {
        return failed(format!("could not send the request: {error}"));
    }
    let socket = match stream.sock.try_clone() {
        Ok(socket) => socket,
        Err(error) => return failed(format!("could not watch the socket: {error}")),
    };
    if let Err(error) = stream
        .sock
        .set_read_timeout(Some(PATTERN_SCORE_REPLY_DEADLINE))
    {
        return failed(format!("could not set the reply deadline: {error}"));
    }
    let response = read_reply(&mut stream, &socket, cancel);
    if cancel() {
        return Attempt::Cancelled;
    }
    match response {
        Ok(response) => reply_from(response, request),
        Err(error) => failed(format!("no usable reply: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::{
        color::metrics::FinishedStone,
        geometry::{StoneGeometry, facet_finishes_with_frosted},
    };
    use pleochroma_cut_core::{
        ConstraintTier, Design, PreformSpec, ScheduleMeta,
        explore::{
            BaseAnalysis, GateRules, MoveFamily, check_stone,
            sense::{SensedStone, measure_stone},
        },
    };
    use pleochroma_net::messages::{TableUpMetrics, TiltWindowEntries};
    use std::{cell::Cell, net::TcpListener, time::Instant};

    /// The range the tests rate, short so the traces stay quick.
    const TEST_RANGE_DEG: u16 = 3;

    fn never() -> bool {
        false
    }

    /// A standard round brilliant that passed the gate, in diamond.
    fn gated_brilliant() -> (GatedStone, GemMaterial) {
        let material = GemMaterial::diamond();
        let design = Design::new(
            PreformSpec::block(2.0, 1.0, 4.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let base =
            BaseAnalysis::build(&design, &material).expect("the brilliant solves and closes");
        let stone = check_stone(&base, &base.design, MoveFamily::Crown, GateRules::default())
            .expect("the base passes its own gate");
        (stone, material)
    }

    fn endpoint(name: &str, address: &str) -> RemoteEndpoint {
        RemoteEndpoint::new(WorkerSettings {
            name: name.to_string(),
            address: address.to_string(),
            ..WorkerSettings::default()
        })
    }

    /// No endpoint, or one without an address, is no render server; a set one is shown by its name,
    /// else by its address.
    #[test]
    fn a_scorer_exists_only_for_a_render_server_that_is_set() {
        assert!(RemoteScorer::from_endpoint(None).is_none());
        assert!(RemoteScorer::from_endpoint(Some(&RemoteEndpoint::default())).is_none());

        let named = RemoteScorer::from_endpoint(Some(&endpoint("Studio PC", "10.0.0.7:7000")))
            .expect("an endpoint with an address");
        assert_eq!(named.server_name(), "Studio PC");
        assert_eq!(named.place(), ScoredOn::Worker("Studio PC".to_string()));

        let unnamed = RemoteScorer::from_endpoint(Some(&endpoint("", "10.0.0.7:7000")))
            .expect("an endpoint with an address");
        assert_eq!(
            unnamed.place(),
            ScoredOn::Worker("10.0.0.7:7000".to_string())
        );
    }

    /// The scorer records that the search gave it up, and not before.
    #[test]
    fn giving_the_scorer_up_is_recorded() {
        let scorer = RemoteScorer::new(WorkerSettings::default(), "Studio PC".to_string());
        assert!(!scorer.gave_up_seen());
        scorer.gave_up();
        assert!(scorer.gave_up_seen());
    }

    /// A raised cancel hook is answered before any connection is tried, and a scorer that already
    /// failed answers `Unavailable` without one.
    #[test]
    fn a_cancelled_or_failed_scorer_does_not_connect() {
        let (stone, material) = gated_brilliant();
        let scorer = RemoteScorer::new(WorkerSettings::default(), "Studio PC".to_string());
        assert_eq!(
            scorer.measure(&stone, &material, TEST_RANGE_DEG, &|| true),
            Err(ScoreFailure::Cancelled)
        );
        scorer.failed.store(true, Ordering::Relaxed);
        assert_eq!(
            scorer.measure(&stone, &material, TEST_RANGE_DEG, &never),
            Err(ScoreFailure::Unavailable)
        );
    }

    /// The request carries the stone as `measure_stone` takes it, the run's range and the model it
    /// was built for, and passes the worker's own field checks.
    #[test]
    fn the_request_is_built_from_the_gated_stone() {
        let (stone, material) = gated_brilliant();
        let request = pattern_score_request(7, &stone, &material, 30);
        assert_eq!(request.request_id, 7);
        assert_eq!(request.model_version, PATTERN_MODEL_VERSION);
        assert_eq!(request.tilt_rating_range_deg, 30);
        assert_eq!(request.rock, PatternRequest::rock());
        assert_eq!(request.second, PatternRequest::second_grid());
        assert_eq!(
            usize::from(request.dark_pocket_min_poses),
            DARK_POCKET_MIN_POSES
        );
        assert_eq!(request.validate_fields(), Ok(()));
        let flat = stone.design.planes_from_solved(&stone.solved);
        assert_eq!(request.scene.planes.len(), flat.len());
        assert_eq!(request.scene.tools, stone.design.tools_for_scoring(&flat));
        assert_eq!(request.scene.stone_pose, [0.0, 0.0, 0.0]);
        // A polished design carries no frosting at all.
        assert!(!request.scene.girdle_frosted);
        assert_eq!(request.scene.frosted_planes, [] as [u32; 0]);
    }

    /// A design with a frosted girdle sends the toggle, which the worker rebuilds into the same
    /// finishes the local scoring uses.
    #[test]
    fn a_frosted_girdle_travels_as_the_toggle() {
        let (mut stone, material) = gated_brilliant();
        stone.design.render_effects.girdle_frosted = true;
        let request = pattern_score_request(1, &stone, &material, TEST_RANGE_DEG);
        assert!(request.scene.girdle_frosted);
        let local = stone
            .design
            .facet_finishes_from_solved(&stone.solved, &request.scene.planes);
        let rebuilt = facet_finishes_with_frosted(
            &request.scene.planes,
            request.scene.girdle_frosted,
            &request.scene.frosted_planes,
        );
        assert_eq!(rebuilt, local);
    }

    /// The `PatternScoreResult` a worker would send for `measured` (what `serve::pattern_score` of the
    /// worker builds from the same figures).
    fn result_of(request_id: u32, measured: &MeasuredFigures) -> PatternScoreResult {
        let table_up = &measured.table_up;
        PatternScoreResult {
            request_id,
            model_version: PATTERN_MODEL_VERSION,
            figures: measured.pattern,
            second_figures: measured.pattern_second_grid,
            dark_pocket_pct: measured.dark_pocket_pct,
            region_lightness: measured.region_lightness,
            table_up: TableUpMetrics::from(GemOpticalMetrics {
                brilliance_pct: table_up.brilliance_pct,
                fire_index: table_up.fire_index,
                scintillation_pct: table_up.scintillation_pct,
                windowing_pct: table_up.windowing_pct,
                extinction_pct: table_up.extinction_pct,
                doubling_arcmin: table_up.doubling_arcmin,
                aset: table_up.aset,
                measured: true,
                fire_and_scintillation_measured: table_up.fire_and_scintillation_measured,
            }),
            tilt: TiltWindowEntries::from(&measured.tilt),
        }
    }

    /// Equality with `measure_stone` where both crates are visible (blueprint 7.4): the stone the
    /// request carries measures to exactly what the gated stone itself measures, and the figures
    /// survive the wire form of a reply unchanged. The worker's handler measures the request's stone
    /// with the same `pleochroma` functions in the same order (its own tests pin that it answers what
    /// its measuring function gives), so a local and a loopback-worker scoring agree.
    #[test]
    fn the_request_stone_measures_as_the_gated_stone_and_its_reply_converts_back() {
        let (stone, material) = gated_brilliant();
        let flat = stone.design.planes_from_solved(&stone.solved);
        let sensed = SensedStone::of(&stone.design, &stone.solved, &flat);
        let local = measure_stone(
            sensed.finished(),
            &material,
            TEST_RANGE_DEG,
            Some(2),
            &never,
        )
        .expect("nothing cancelled the measurement");

        let request = pattern_score_request(3, &stone, &material, TEST_RANGE_DEG);
        let scene = &request.scene;
        let finishes =
            facet_finishes_with_frosted(&scene.planes, scene.girdle_frosted, &scene.frosted_planes);
        let from_scene = measure_stone(
            FinishedStone::new(
                StoneGeometry {
                    planes: &scene.planes,
                    tools: &scene.tools,
                },
                &finishes,
            ),
            &scene.material,
            request.tilt_rating_range_deg,
            Some(2),
            &never,
        )
        .expect("nothing cancelled the measurement");
        assert_eq!(
            from_scene, local,
            "the request carries the stone that is measured"
        );

        let result = result_of(request.request_id, &local);
        assert_eq!(result.validate_for(&request), Ok(()));
        assert_eq!(measured_from_result(&result), Ok(local));
    }

    /// A good reply for `request_id`: the figures of the brilliant under a window of one degree.
    fn scored(request_id: u32) -> PatternScoreResponse {
        let (stone, material) = gated_brilliant();
        let planes = stone.design.planes_from_solved(&stone.solved);
        let sensed = SensedStone::of(&stone.design, &stone.solved, &planes);
        let measured = measure_stone(sensed.finished(), &material, 1, Some(1), &never)
            .expect("nothing cancelled the measurement");
        PatternScoreResponse::Scored(Box::new(result_of(request_id, &measured)))
    }

    /// A reply is taken only for this request, under this model and this range; an error reply, a
    /// foreign id, another model and another range fall short, and the refusals that would come back
    /// the same are not retried.
    #[test]
    fn a_reply_is_taken_only_for_this_request_model_and_range() {
        let (stone, material) = gated_brilliant();
        let request = pattern_score_request(5, &stone, &material, 1);

        let Attempt::Scored(result) = reply_from(scored(5), &request) else {
            panic!("a reply for this request is taken");
        };
        assert_eq!(result.request_id, 5);

        // Another request id, and another range (the helper's window is one degree).
        assert!(matches!(
            reply_from(scored(6), &request),
            Attempt::Failed { retry: true, .. }
        ));
        let wide = pattern_score_request(5, &stone, &material, 30);
        assert!(matches!(
            reply_from(scored(5), &wide),
            Attempt::Failed { retry: true, .. }
        ));

        // Another model version.
        let mut other_model = request.clone();
        other_model.model_version += 1;
        assert!(matches!(
            reply_from(scored(5), &other_model),
            Attempt::Failed { retry: true, .. }
        ));

        assert!(matches!(
            reply_from(PatternScoreResponse::Cancelled { request_id: 5 }, &request),
            Attempt::Failed { retry: true, .. }
        ));
        for (code, retry) in [
            (error_codes::UNSUPPORTED_REQUEST, false),
            (error_codes::VALIDATION_FAILED, false),
            (error_codes::TRACE_PANIC, false),
            (error_codes::NO_RENDER_CAPACITY, true),
            (error_codes::ALL_WORKERS_LOST, true),
            (9_999, true),
        ] {
            let answer = reply_from(
                PatternScoreResponse::Error(ErrorMsg {
                    code,
                    message: "x".to_string(),
                    request_id: Some(5),
                }),
                &request,
            );
            assert!(
                matches!(&answer, Attempt::Failed { retry: r, .. } if *r == retry),
                "code {code}: {answer:?}"
            );
        }
    }

    fn failed(retry: bool) -> Attempt {
        Attempt::Failed {
            why: "no".to_string(),
            retry,
        }
    }

    /// A failed request is sent once more and then given up on; a refusal that would come back the same
    /// is not sent again; a success needs no second try; a cancel ends the run of tries.
    #[test]
    fn a_failed_request_is_retried_once_then_given_up() {
        let tries = Cell::new(0_usize);
        let outcome = run_attempts(&never, || {
            tries.set(tries.get() + 1);
            failed(true)
        });
        assert_eq!(outcome, Err(ScoreFailure::Unavailable));
        assert_eq!(tries.get(), ATTEMPTS);
        assert_eq!(ATTEMPTS, 2, "the request and one retry");

        tries.set(0);
        let outcome = run_attempts(&never, || {
            tries.set(tries.get() + 1);
            failed(false)
        });
        assert_eq!(outcome, Err(ScoreFailure::Unavailable));
        assert_eq!(tries.get(), 1, "a final refusal is not sent again");

        tries.set(0);
        let outcome = run_attempts(&never, || {
            tries.set(tries.get() + 1);
            if tries.get() == 1 {
                failed(true)
            } else {
                match scored(1) {
                    PatternScoreResponse::Scored(result) => Attempt::Scored(result),
                    other => panic!("{other:?}"),
                }
            }
        });
        assert!(outcome.is_ok(), "the retry went through");
        assert_eq!(tries.get(), 2);

        tries.set(0);
        let outcome = run_attempts(&never, || {
            tries.set(tries.get() + 1);
            Attempt::Cancelled
        });
        assert_eq!(outcome, Err(ScoreFailure::Cancelled));
        assert_eq!(tries.get(), 1);

        // A failure that arrives with the cancel raised is the run's cancel, not the server's.
        let outcome = run_attempts(&|| true, || failed(true));
        assert_eq!(outcome, Err(ScoreFailure::Cancelled));
    }

    /// The request survives the wire, in the envelope the worker reads.
    #[test]
    fn the_request_round_trips_on_the_wire() {
        let (stone, material) = gated_brilliant();
        let request = pattern_score_request(3, &stone, &material, TEST_RANGE_DEG);
        let mut buf = Vec::new();
        pleochroma_net::client::send_pattern_score_request(&mut buf, &request).unwrap();
        let decoded: pleochroma_net::messages::ClientMessage =
            pleochroma_net::messages::read_control_message(&mut std::io::Cursor::new(buf)).unwrap();
        let pleochroma_net::messages::ClientMessage::PatternScore(decoded) = decoded else {
            panic!("expected a pattern score request");
        };
        assert_eq!(*decoded, request);
    }

    /// A loopback pair: the client end and the server end of one connection.
    fn loopback() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        (client, server)
    }

    /// The reply the worker sends is read back.
    #[test]
    fn read_reply_returns_what_the_worker_sends() {
        let (mut client, mut server) = loopback();
        let socket = client.try_clone().unwrap();
        let reply = PatternScoreResponse::Cancelled { request_id: 1 };
        pleochroma_net::messages::write_message(&mut server, &reply).unwrap();
        let response = read_reply(&mut client, &socket, &never).unwrap();
        assert_eq!(response, reply);
    }

    /// A cancel ends the wait at once, though the worker never answers: the read fails and the lane is
    /// free.
    #[test]
    fn a_cancel_ends_a_wait_the_worker_never_answers() {
        let (mut client, _server) = loopback();
        let socket = client.try_clone().unwrap();
        let started = Instant::now();
        let response = read_reply(&mut client, &socket, &|| {
            started.elapsed() > Duration::from_millis(200)
        });
        assert!(response.is_err(), "the shut-down socket ends the read");
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the wait ended on the cancel, not on a deadline"
        );
    }

    /// A read timeout (the reply deadline, set on the real stream) is an error, not a hang.
    #[test]
    fn a_reply_that_never_comes_times_out_as_an_error() {
        let (mut client, _server) = loopback();
        client
            .set_read_timeout(Some(Duration::from_millis(150)))
            .unwrap();
        let socket = client.try_clone().unwrap();
        assert!(read_reply(&mut client, &socket, &never).is_err());
    }
}
