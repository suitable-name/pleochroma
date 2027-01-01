use super::*;
use pleochroma::{
    color::metrics::{
        FIGURE_MODEL_VERSION, FinishedStone, canonical_environment,
        evaluate_gem_optical_metrics_finished,
    },
    geometry::{StoneGeometry, facet_finishes_with_frosted},
};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    explore::{
        BaseAnalysis, GateRules, MoveFamily, check_stone,
        score::LocalScorer,
        sense::{SensedStone, measure_stone},
    },
};
use pleochroma_net::messages::{TableUpMetrics, TiltWindowEntries};
use pleochroma_rules::{Fact, Rel, check_facts, values_after};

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
        BaseAnalysis::build(&design, &material, None).expect("the brilliant solves and closes");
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
    let request = pattern_score_request(7, &stone, &material, 30).expect("aligned masts");
    assert_eq!(request.request_id, 7);
    assert_eq!(request.model_version, PATTERN_MODEL_VERSION);
    assert_eq!(request.figure_model_version, FIGURE_MODEL_VERSION);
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

/// A stone with a plane the typed entry refuses builds no request (never a
/// NaN normal on the wire, never an empty plane list the worker would refuse and poison the
/// scorer with).
#[test]
fn a_degenerate_plane_builds_no_request() {
    let (mut stone, material) = gated_brilliant();
    assert!(pattern_score_request(1, &stone, &material, TEST_RANGE_DEG).is_ok());
    stone.solved[0].mast = f64::NAN;
    let refused = pattern_score_request(1, &stone, &material, TEST_RANGE_DEG);
    assert!(refused.is_err(), "{refused:?}");
}

/// The remote and the local scorer refuse the same stones, and no connection is tried for them.
#[test]
fn both_scorers_refuse_the_same_stones() {
    let (sound, material) = gated_brilliant();
    let mut short = sound.clone();
    short.solved.pop();
    let mut broken = sound.clone();
    broken.solved[0].mast = f64::NAN;
    let scorer = RemoteScorer::new(WorkerSettings::default(), "Studio PC".to_string());
    for stone in [&short, &broken] {
        assert_eq!(
            scorer.measure(stone, &material, TEST_RANGE_DEG, &never),
            Err(ScoreFailure::InvalidStone)
        );
        assert_eq!(
            LocalScorer.measure(stone, &material, TEST_RANGE_DEG, &never),
            Err(ScoreFailure::InvalidStone)
        );
    }
    assert!(pattern_score_request(1, &sound, &material, TEST_RANGE_DEG).is_ok());
    assert!(!scorer.failed.load(Ordering::Relaxed));
    assert!(!scorer.gave_up_seen());
}

/// A design with a frosted girdle sends the toggle, which the worker rebuilds into the same
/// finishes the local scoring uses.
#[test]
fn a_frosted_girdle_travels_as_the_toggle() {
    let (mut stone, material) = gated_brilliant();
    stone.design.render_effects.girdle_frosted = true;
    let request =
        pattern_score_request(1, &stone, &material, TEST_RANGE_DEG).expect("aligned masts");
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

/// The table-up pass a worker takes its metrics from: the pose face up under the grading tray,
/// with the four figure groups.
fn table_up_of(stone: FinishedStone<'_>, material: &GemMaterial) -> GemOpticalMetrics {
    evaluate_gem_optical_metrics_finished(
        stone,
        material,
        0.0,
        90.0_f32.to_radians(),
        canonical_environment(),
    )
}

/// The `PatternScoreResult` a worker would send for `measured` and the table-up pass `table_up`
/// (what `serve::pattern_score` of the worker builds from the same figures).
fn result_of(
    request_id: u32,
    measured: &MeasuredFigures,
    table_up: GemOpticalMetrics,
) -> PatternScoreResult {
    PatternScoreResult {
        request_id,
        model_version: PATTERN_MODEL_VERSION,
        figures: measured.pattern,
        second_figures: measured.pattern_second_grid,
        dark_pocket_pct: measured.dark_pocket_pct,
        region_lightness: measured.region_lightness,
        table_up: TableUpMetrics::from(table_up),
        tilt: TiltWindowEntries::from(&measured.tilt),
    }
}

/// Equality with `measure_stone` where both crates are visible: the stone the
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

    let request =
        pattern_score_request(3, &stone, &material, TEST_RANGE_DEG).expect("aligned masts");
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

    let table_up = table_up_of(sensed.finished(), &material);
    let result = result_of(request.request_id, &local, table_up);
    assert_eq!(result.validate_for(&request), Ok(()));
    assert_eq!(measured_from_result(&result), Ok(local));
    // The four groups of the measured pose come back with their bits.
    let back = GemOpticalMetrics::from(result.table_up);
    assert!(
        back.budget
            .is_some_and(|budget| budget.brilliance_pct > 0.0)
    );
    assert_eq!(back.active_energy, table_up.active_energy);
    assert_eq!(back.budget, table_up.budget);
    assert_eq!(back.appearance, table_up.appearance);
    assert_eq!(back.ladder, table_up.ladder);
}

/// A render server that runs another model refuses the request. The run reads that as a server that cannot score: not as a cancel and not as a
/// failed design.
#[test]
fn a_workers_model_refusal_is_not_a_cancel() {
    let (stone, material) = gated_brilliant();
    let request = pattern_score_request(5, &stone, &material, 1).expect("aligned masts");
    let far = Instant::now() + Duration::from_secs(3600);
    let outcome = run_attempts(&never, far, |_| {
        reply_from(
            PatternScoreResponse::Error(ErrorMsg {
                code: error_codes::UNSUPPORTED_REQUEST,
                message: "this worker scores no pattern".to_string(),
                request_id: Some(5),
            }),
            &request,
        )
    });
    assert_eq!(outcome, Err(ScoreFailure::Unavailable));
}

/// A good reply for `request_id`: the figures of the brilliant under a window of one degree.
fn scored(request_id: u32) -> PatternScoreResponse {
    let (stone, material) = gated_brilliant();
    let planes = stone.design.planes_from_solved(&stone.solved);
    let sensed = SensedStone::of(&stone.design, &stone.solved, &planes);
    let measured = measure_stone(sensed.finished(), &material, 1, Some(1), &never)
        .expect("nothing cancelled the measurement");
    let table_up = table_up_of(sensed.finished(), &material);
    PatternScoreResponse::Scored(Box::new(result_of(request_id, &measured, table_up)))
}

/// A reply is taken only for this request, under this model and this range; an error reply, a
/// foreign id, another model and another range fall short, and the refusals that would come back
/// the same are not retried.
#[test]
fn a_reply_is_taken_only_for_this_request_model_and_range() {
    let (stone, material) = gated_brilliant();
    let request = pattern_score_request(5, &stone, &material, 1).expect("aligned masts");

    let Attempt::Scored(result) = reply_from(scored(5), &request) else {
        panic!("a reply for this request is taken");
    };
    assert_eq!(result.request_id, 5);

    // Another request id, and another range (the helper's window is one degree).
    assert!(matches!(
        reply_from(scored(6), &request),
        Attempt::Failed { retry: true, .. }
    ));
    let wide = pattern_score_request(5, &stone, &material, 30).expect("aligned masts");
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

/// The stone on the wire is the stone the local scorer measures, bit for bit, and the scene
/// carries the tracer's head shadow and bounce limit.
#[test]
fn the_request_carries_the_local_scorers_planes_bit_for_bit() {
    let (mut stone, material) = gated_brilliant();
    stone.design.render_effects.girdle_frosted = true;
    let request =
        pattern_score_request(1, &stone, &material, TEST_RANGE_DEG).expect("aligned masts");
    let sensed = SensedStone::of_gated(&stone).expect("a sound stone");
    let local = sensed.finished().geometry();
    let scene = &request.scene;

    assert_eq!(scene.planes.len(), local.planes.len());
    for (sent, held) in scene.planes.iter().zip(local.planes) {
        assert_eq!(sent.normal.map(f32::to_bits), held.normal.map(f32::to_bits));
        assert_eq!(sent.d.to_bits(), held.d.to_bits());
    }
    assert_eq!(scene.tools.as_slice(), local.tools);
    let finishes =
        facet_finishes_with_frosted(&scene.planes, scene.girdle_frosted, &scene.frosted_planes);
    assert_eq!(finishes.as_slice(), sensed.finished().finishes());
    assert_eq!(
        scene.head_shadow_deg.to_bits(),
        DEFAULT_HEAD_SHADOW_DEG.to_bits()
    );
    assert_eq!(scene.max_bounces, DEFAULT_MAX_BOUNCES);
}

/// The minutes the manual names for a silent server are those of the reply deadline.
#[test]
fn the_manual_names_the_deadline() {
    let chapter = pleochroma_rules::flat(include_str!(
        "../../../../../docs/manual/31-design-paths.md"
    ));
    check_facts(&[Fact {
        row: "reply deadline",
        file: "docs/manual/31-design-paths.md",
        stated: values_after(&chapter, "the server gives no answer for about "),
        rel: Rel::Equal,
        code: vec![(PATTERN_SCORE_REPLY_DEADLINE.as_secs() / 60).to_string()],
    }]);
}

mod transport;
mod zoning;
