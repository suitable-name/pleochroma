//! The Design Paths jobs through the solve handler: a look at the lesson design, a Quick run
//! with its paths' masts, a stopped run, the carat weights of a custom material and the postcard
//! round trip of the explore messages.

use std::{
    cell::{Cell, RefCell},
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use pleochroma::{
    geometry::meet_solver::{MeetConstraint, SolvedTier},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    Design,
    explore::{EXPLORE_MODEL_VERSION, ExploreProgress, ExploreStage, PathId, sense_design},
};
use pleochroma_editor::{
    EditorSession,
    explore_view::{RunForm, RunSize, run_material, stage_code},
    guide::lesson_start_spec,
    solve_policy::design_to_gpu_planes_from_solved,
};

use super::{ExploreParams, ExploredData, FurtherFrom, SenseParams, SensedData};
use crate::{
    protocol::{
        FromWorker, PROTOCOL_VERSION, ToWorker, WorkerRole, decode_from_worker, decode_to_worker,
        encode_from_worker, encode_to_worker,
    },
    solve::{
        JobProgress, SolveHooks, SolveRequest, SolveResponse, design_to_toml, handle_solve,
        handle_solve_with,
    },
    worker::WorkerHandler,
};

/// The Rich Teaching Design's template index: the design the Explore Paths lesson starts from.
const RICH: i32 = 5;

/// The Rich Teaching Design, as the guide's lessons start from it.
fn rich_design() -> Design {
    EditorSession::from_template(lesson_start_spec(RICH), RICH).design
}

/// The material the worker rates the rich design in: the design's own selection.
fn rich_material(design: &Design) -> GemMaterial {
    run_material(design, &design.material, &[]).expect("the rich design's material resolves")
}

/// The Quick form's run of the rich design through the worker, shared by the tests that need
/// a finished result.
fn quick_explored() -> &'static ExploredData {
    static RUN: OnceLock<ExploredData> = OnceLock::new();
    RUN.get_or_init(|| {
        let design = rich_design();
        let toml = design_to_toml(&design).expect("the rich design encodes");
        let form = RunForm::new(RunSize::Quick);
        let response = handle_solve(
            &toml,
            &SolveRequest::ExplorePaths {
                params: ExploreParams {
                    config: form.config(),
                    options: form.options(),
                    further: None,
                    specific_gravity: None,
                },
                custom_materials: Vec::new(),
            },
        );
        let SolveResponse::ExploredPaths(data) = response else {
            panic!("expected explored paths, got {response:?}");
        };
        *data
    })
}

#[test]
fn the_worker_senses_the_lesson_design() {
    let design = rich_design();
    let toml = design_to_toml(&design).expect("the rich design encodes");
    let response = handle_solve(
        &toml,
        &SolveRequest::ExploreSense {
            params: SenseParams {
                tilt_rating_deg: 30,
                specific_gravity: None,
            },
            custom_materials: Vec::new(),
        },
    );
    let SolveResponse::ExploreSensed(data) = response else {
        panic!("expected a sensing result, got {response:?}");
    };
    let SensedData { sense } = *data;
    let material = rich_material(&design);
    let direct = sense_design(&design, &material, None, 30, None, &|| false)
        .expect("the rich design can be sensed");
    assert_eq!(sense.weaknesses, direct.weaknesses);
}

/// The masts `design`'s own full solve gives, tier by tier.
fn solved_alone(design: &Design) -> Vec<f64> {
    design
        .solve()
        .expect("the design solves")
        .iter()
        .map(|tier| tier.mast)
        .collect()
}

/// Whether `masts` are the masts of `design`'s own solve.
fn belongs_to(design: &Design, masts: &[SolvedTier]) -> bool {
    let expected = solved_alone(design);
    expected.len() == masts.len()
        && expected
            .iter()
            .zip(masts)
            .all(|(expected, tier)| (expected - tier.mast).abs() <= 1e-12)
}

/// Every design of `data` has its own solved masts, tier by tier and as the Viewer draws them.
fn assert_masts_of_their_own(base: &Design, data: &ExploredData) {
    let base_masts = data.base_masts.as_deref().expect("the base is solved");
    assert!(belongs_to(base, base_masts), "the base's masts");
    assert_eq!(data.path_masts.len(), data.result.paths.len());
    for (path, masts) in data.result.paths.iter().zip(&data.path_masts) {
        let masts = masts.as_deref().expect("a path of the run is solved");
        assert!(
            belongs_to(&path.design, masts),
            "the masts of {:?}",
            path.id
        );
        let independent = path.design.solve().expect("solves");
        assert_eq!(
            design_to_gpu_planes_from_solved(&path.design, masts),
            design_to_gpu_planes_from_solved(&path.design, &independent),
            "the candidate's planes"
        );
    }
}

/// Fails when a path is answered without masts, or with the masts of
/// another design (the base's, or another path's of the same length).
#[test]
fn a_quick_run_answers_paths_with_their_masts() {
    let design = rich_design();
    // Through the wire, as the page receives it.
    let reply = FromWorker::SolveResult {
        job_id: 1,
        response: Box::new(SolveResponse::ExploredPaths(Box::new(
            quick_explored().clone(),
        ))),
        elapsed_ms: 1.0,
    };
    let decoded =
        decode_from_worker(&encode_from_worker(&reply).expect("encodes")).expect("decodes");
    let FromWorker::SolveResult { response, .. } = decoded else {
        panic!("a solve result, got {decoded:?}");
    };
    let SolveResponse::ExploredPaths(data) = *response else {
        panic!("explored paths, got {response:?}");
    };
    assert!(!data.result.paths.is_empty(), "the lesson design has paths");
    assert_masts_of_their_own(&design, &data);

    // The association matters: some design of equal length has other depths, and its masts are
    // not another one's.
    let base_masts = data.base_masts.as_deref().expect("the base is solved");
    let other = data
        .result
        .paths
        .iter()
        .zip(&data.path_masts)
        .find_map(|(path, masts)| {
            let masts = masts.as_deref()?;
            (masts.len() == base_masts.len() && !belongs_to(&design, masts))
                .then_some((path, masts))
        });
    let (path, masts) = other.expect("a path of the base's length with other depths");
    assert!(!belongs_to(&path.design, base_masts), "swapped to the path");
    assert!(!belongs_to(&design, masts), "swapped to the base");
}

/// A design that does not solve is answered `None`, the others are
/// not affected.
#[test]
fn an_unsolvable_path_alone_is_answered_without_masts() {
    let design = rich_design();
    let mut data = quick_explored().clone();
    let path = data
        .result
        .paths
        .first_mut()
        .expect("the lesson design has paths");
    for tier in &mut path.design.tiers {
        tier.constraint = MeetConstraint::MeetExisting;
    }
    path.design.tier_targets.clear();
    assert!(path.design.solve().is_err(), "no anchor, no solve");
    let cancel = AtomicBool::new(false);
    let (base, paths) = super::solve_run_masts(&design, &data.result, &SolveHooks::quiet(&cancel));
    assert!(base.is_some());
    assert_eq!(paths.first().map(Option::is_none), Some(true));
    assert!(paths.iter().skip(1).all(Option::is_some));
}

/// A stop as the run chooses its paths keeps them, and each and the
/// base still have their own solved masts. Fails when the stop flag reaches those solves (every
/// mast list is `None`).
#[test]
fn a_stop_while_choosing_keeps_usable_paths() {
    let design = rich_design();
    let toml = design_to_toml(&design).expect("the rich design encodes");
    let cancel = AtomicBool::new(false);
    let choosing = u32::try_from(stage_code(ExploreStage::Choosing)).expect("a small code");
    let on_job = |progress: JobProgress| {
        if progress.stage == choosing {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let form = RunForm::new(RunSize::Quick);
    let response = handle_solve_with(
        &toml,
        &SolveRequest::ExplorePaths {
            params: ExploreParams {
                config: form.config(),
                options: form.options(),
                further: None,
                specific_gravity: None,
            },
            custom_materials: Vec::new(),
        },
        &SolveHooks {
            on_job: &on_job,
            ..SolveHooks::quiet(&cancel)
        },
    );
    let SolveResponse::ExploredPaths(data) = response else {
        panic!("expected explored paths, got {response:?}");
    };
    assert!(cancel.load(Ordering::Relaxed), "the run reached Choosing");
    assert!(data.result.stopped_early);
    assert!(!data.result.paths.is_empty(), "the finished paths stay");
    assert_masts_of_their_own(&design, &data);
}

/// The recovery after a stop is bounded. The base is solved, and the
/// paths past the budget are left unsolved.
#[test]
fn the_recovery_after_a_stop_is_bounded() {
    let design = rich_design();
    let data = quick_explored();
    let cancel = AtomicBool::new(true);
    let readings = AtomicUsize::new(0);
    // Each reading is 15 s later than the one before: the first path is inside the budget
    // (15 s), every later one is past it.
    let now = || {
        let reading = u32::try_from(readings.fetch_add(1, Ordering::Relaxed)).expect("a few");
        15_000.0 * f64::from(reading)
    };
    assert!(data.result.paths.len() >= 2, "a run with two paths or more");
    let (base, paths) = super::solve_run_masts(
        &design,
        &data.result,
        &SolveHooks {
            now_ms: &now,
            ..SolveHooks::quiet(&cancel)
        },
    );
    assert!(base.is_some(), "the base does not count against the budget");
    assert_eq!(paths.first().map(Option::is_some), Some(true));
    assert!(paths.iter().skip(1).all(Option::is_none));
}

#[test]
fn a_cancelled_run_stops_early() {
    let design = rich_design();
    let toml = design_to_toml(&design).expect("the rich design encodes");
    let cancel = AtomicBool::new(false);
    let reports = AtomicUsize::new(0);
    let on_job = |_progress: JobProgress| {
        if reports.fetch_add(1, Ordering::Relaxed) + 1 == 3 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let form = RunForm::new(RunSize::Quick);
    let response = handle_solve_with(
        &toml,
        &SolveRequest::ExplorePaths {
            params: ExploreParams {
                config: form.config(),
                options: form.options(),
                further: None,
                specific_gravity: None,
            },
            custom_materials: Vec::new(),
        },
        &SolveHooks {
            on_job: &on_job,
            ..SolveHooks::quiet(&cancel)
        },
    );
    let SolveResponse::ExploredPaths(data) = response else {
        panic!("expected explored paths, got {response:?}");
    };
    assert!(data.result.stopped_early);
    assert!(reports.load(Ordering::Relaxed) >= 3);
}

/// The custom material of the weight tests; no built-in table knows it.
const CUSTOM: &str = "Test Garnet";

/// The rich design, 10 mm wide, in [`CUSTOM`].
fn custom_design() -> Design {
    let mut design = rich_design();
    design.girdle_diameter_mm = Some(10.0);
    design.material.name = Some(CUSTOM.to_owned());
    design
}

/// The session's custom materials: quartz's optics under the name [`CUSTOM`].
///
/// The lesson design's pavilion (40 degrees) lies under quartz's critical angle (40.4), the
/// fault a run has paths for. A high-index material (critical angle 34.6 for sapphire) has
/// no such fault in it.
fn custom_materials() -> Vec<GemMaterial> {
    let mut gem = GemMaterial::by_name("Quartz").expect("quartz is built in");
    gem.name = CUSTOM.into();
    vec![gem]
}

/// The weight `design` has at a specific gravity of 5: `volume in mm3 * 5 / 200`.
fn weight_at_five(design: &Design) -> f64 {
    let solved = design.solve().expect("the design solves");
    let volume = design
        .yield_report(&solved)
        .finished_volume_mm3
        .expect("a sized closed stone has a volume");
    volume * 5.0 / 200.0
}

fn assert_weight(actual: Option<f64>, design: &Design) {
    let expected = weight_at_five(design);
    assert!(
        actual.is_some_and(|weight| (weight - expected).abs() <= 1e-9 * expected),
        "{actual:?} {expected}"
    );
}

/// A Quick run of [`custom_design`] through the solve handler.
fn explore_custom(
    further: Option<Box<FurtherFrom>>,
    specific_gravity: Option<f64>,
) -> ExploredData {
    let toml = design_to_toml(&custom_design()).expect("the design encodes");
    let form = RunForm::new(RunSize::Quick);
    let response = handle_solve(
        &toml,
        &SolveRequest::ExplorePaths {
            params: ExploreParams {
                config: form.config(),
                options: form.options(),
                further,
                specific_gravity,
            },
            custom_materials: custom_materials(),
        },
    );
    let SolveResponse::ExploredPaths(data) = response else {
        panic!("expected explored paths, got {response:?}");
    };
    *data
}

/// Fails while the browser's jobs carry no specific gravity or the handler does not hand
/// it to the run (the custom stone, its paths and the further level weigh nothing).
#[test]
fn the_worker_weighs_a_custom_material_with_the_gravity_the_job_carries() {
    let gravity = Some(5.0);
    let data = explore_custom(None, gravity);
    assert_weight(
        data.result.base.figures.shape.carat_weight,
        &custom_design(),
    );
    assert!(!data.result.paths.is_empty(), "the lesson design has paths");
    for path in &data.result.paths {
        assert_weight(path.figures.shape.carat_weight, &path.design);
    }

    let from = data.result.paths[0].clone();
    let further = FurtherFrom {
        result: data.result,
        path: from.id,
    };
    let next = explore_custom(Some(Box::new(further)), gravity);
    assert_weight(next.result.base.figures.shape.carat_weight, &from.design);
    for path in &next.result.paths {
        assert_weight(path.figures.shape.carat_weight, &path.design);
    }

    let toml = design_to_toml(&custom_design()).expect("the design encodes");
    let look = |specific_gravity: Option<f64>| {
        let response = handle_solve(
            &toml,
            &SolveRequest::ExploreSense {
                params: SenseParams {
                    tilt_rating_deg: 30,
                    specific_gravity,
                },
                custom_materials: custom_materials(),
            },
        );
        let SolveResponse::ExploreSensed(data) = response else {
            panic!("expected a sensing result, got {response:?}");
        };
        data.sense.inputs.figures.shape.carat_weight
    };
    assert_weight(look(gravity), &custom_design());
    assert_eq!(look(None), None, "no gravity, no weight");
}

/// The Worker reports the shared progress. A late smaller count
/// moves neither the bar nor the line, and a new stage starts its own fraction. Fails when the
/// line is made from the raw event ("2 of 4") or the bar keeps the old stage's high count.
#[test]
fn the_reports_follow_the_shared_stage_local_progress() {
    let seen = RefCell::new(Vec::new());
    let on_job = |report: JobProgress| seen.borrow_mut().push((report.message, report.fraction));
    let reporting = super::RunReporting::new(&on_job);
    for (stage, done, total) in [
        (ExploreStage::Trying, 1, 4),
        (ExploreStage::Trying, 3, 4),
        (ExploreStage::Trying, 2, 4),
        (ExploreStage::Refining, 1, 5),
    ] {
        reporting.report(ExploreProgress {
            stage,
            family: None,
            done,
            total,
            step: 1,
            steps: 1,
        });
    }
    let expected = [
        ("Trying moves: 1 of 4", 0.25),
        ("Trying moves: 3 of 4", 0.75),
        ("Trying moves: 3 of 4", 0.75),
        ("Refining 1 of 5", 0.2),
    ]
    .map(|(message, fraction)| (message.to_owned(), Some(fraction)));
    assert_eq!(*seen.borrow(), expected);
}

fn further_through_wire(design: &Design, from: FurtherFrom) -> (SolveResponse, bool) {
    let mut handler = WorkerHandler::new();
    let ready = handler.handle(
        ToWorker::Init {
            protocol_version: PROTOCOL_VERSION,
            role: WorkerRole::Solve,
            worker_index: 1,
        },
        &|| 0.0,
    );
    assert!(matches!(ready, Some(FromWorker::Ready { .. })));

    let form = RunForm::new(RunSize::Quick);
    let request = ToWorker::Solve {
        job_id: 7,
        design_toml: design_to_toml(design).expect("the design encodes"),
        request: SolveRequest::ExplorePaths {
            params: ExploreParams {
                config: form.config(),
                options: form.options(),
                further: Some(Box::new(from)),
                specific_gravity: None,
            },
            custom_materials: Vec::new(),
        },
    };
    let bytes = encode_to_worker(&request).expect("encodes");
    let received = decode_to_worker(&bytes).expect("decodes");
    let progress = Cell::new(false);
    let reply = handler
        .handle_streaming(received, &|| 0.0, &|message| {
            assert!(matches!(message, FromWorker::Progress { job_id: 7, .. }));
            progress.set(true);
        })
        .expect("the run answers");
    let bytes = encode_from_worker(&reply).expect("encodes");
    let decoded = decode_from_worker(&bytes).expect("decodes");
    let FromWorker::SolveResult {
        job_id: 7,
        response,
        ..
    } = decoded
    else {
        panic!("a result of the requested job, got {decoded:?}");
    };
    (*response, progress.get())
}

#[test]
fn further_checks_the_earlier_model_before_preparing_the_design() {
    let design = rich_design();
    let mut result = quick_explored().result.clone();
    assert_eq!(result.model_version, EXPLORE_MODEL_VERSION);
    let path = result.paths.first_mut().expect("a path to continue");
    // Continue on the teaching design so the Quick run still has moves to try.
    path.design = design.clone();
    path.figures = result.base.figures.clone();
    let path = path.id;
    let current = FurtherFrom { result, path };

    let mut stale = current.clone();
    stale.result.model_version = EXPLORE_MODEL_VERSION - 1;
    // Version preflight must win even when material preparation would also fail.
    let mut unresolved = design.clone();
    unresolved.material.name = Some("Unobtainium".to_owned());
    let (refused, progress) = further_through_wire(&unresolved, stale);
    assert!(!progress);
    assert!(matches!(
        refused,
        SolveResponse::AnalysisFailed { message, .. }
            if message == "The earlier result used a different Design Paths model. Choose Explore Paths to run again."
    ));

    let mut missing = current.clone();
    missing.result.paths.clear();
    let (refused, progress) = further_through_wire(&design, missing);
    assert!(!progress);
    assert!(matches!(
        refused,
        SolveResponse::AnalysisFailed { message, .. } if message == "That path is no longer in the result."
    ));

    let (continued, progress) = further_through_wire(&design, current);
    let SolveResponse::ExploredPaths(data) = continued else {
        panic!("explored paths, got {continued:?}");
    };
    assert!(progress);
    assert_eq!(data.result.model_version, EXPLORE_MODEL_VERSION);
    assert!(!data.result.paths.is_empty(), "the path was continued");
    assert!(data.result.paths.iter().all(|child| child.parent == Some(path)));
}

#[test]
fn the_explore_messages_round_trip() {
    let data = quick_explored();
    let path = data.result.paths.first().map_or(PathId(0), |path| path.id);
    let design = rich_design();
    let toml = design_to_toml(&design).expect("the rich design encodes");
    let form = RunForm::new(RunSize::Standard);
    let message = ToWorker::Solve {
        job_id: 5,
        design_toml: toml,
        request: SolveRequest::ExplorePaths {
            params: ExploreParams {
                config: form.config(),
                options: form.options(),
                further: Some(Box::new(FurtherFrom {
                    result: data.result.clone(),
                    path,
                })),
                specific_gravity: Some(5.0),
            },
            custom_materials: Vec::new(),
        },
    };
    let bytes = encode_to_worker(&message).expect("encodes");
    assert_eq!(decode_to_worker(&bytes).expect("decodes"), message);

    let reply = FromWorker::SolveResult {
        job_id: 5,
        response: Box::new(SolveResponse::ExploredPaths(Box::new(data.clone()))),
        elapsed_ms: 1.0,
    };
    let bytes = encode_from_worker(&reply).expect("encodes");
    assert_eq!(decode_from_worker(&bytes).expect("decodes"), reply);
}
