//! Scoring a result's states: a state is solved once, and a rival whose `Full` sweep a
//! cancellation stops scores nothing.

mod certification;
mod fallback;
mod gates;
mod reversion;
mod stepped;

use super::*;
use crate::{
    manufacturability::{DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, check_manufacturability},
    meet_preservation::MeetPreservationBaseline,
    optimize::{
        candidate::{BaselineWarningCounts, preform_volume},
        constrained::FeasibleSpace,
        objective::{CANONICAL_LIGHTING_PRESET, ObjectiveWeights, full_sweep_runs},
        options::OptimizeOptions,
        space::SearchSpace,
        tests::{
            fixtures::{brilliant, uncertified_candidate},
            open_carve::open_carve_design,
        },
    },
};
use pleochroma::optics::materials::GemMaterial;
use std::{
    cell::Cell,
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// What `score_state` and `build_result` borrow: a baseline captured on the brilliant and the
/// fixed settings of a default run.
struct Scene {
    design: Design,
    preservation: Arc<MeetPreservationBaseline>,
    material: GemMaterial,
    weights: ObjectiveWeights,
    warnings: BaselineWarningCounts,
    space: SearchSpace,
}

impl Scene {
    fn new() -> Self {
        Self::of(brilliant())
    }

    /// A scene whose baseline is captured on `design` itself.
    fn of(design: Design) -> Self {
        let options = OptimizeOptions::default();
        let preservation =
            Arc::new(MeetPreservationBaseline::capture(&design).expect("the brilliant captures"));
        let solved = design.solve().expect("the brilliant solves");
        let warnings = BaselineWarningCounts::count(&check_manufacturability(
            &design,
            &solved,
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        ));
        let mut space = SearchSpace::new(&options, BTreeMap::new());
        space.feasible = Some(FeasibleSpace {
            baseline: preservation.clone(),
            free: Vec::new(),
            masts: Vec::new(),
            policy: options.preservation_policy,
            turn_request: None,
        });
        Self {
            design,
            preservation,
            material: GemMaterial::diamond(),
            weights: ObjectiveWeights::default(),
            warnings,
            space,
        }
    }

    fn context(&self) -> SearchContext<'_> {
        SearchContext {
            cancel: None,
            material: &self.material,
            weights: &self.weights,
            baseline_warnings: &self.warnings,
            lighting: CANONICAL_LIGHTING_PRESET,
            space: &self.space,
            guard: None,
            shape_target: None,
            pattern_term: None,
            preform_volume: preform_volume(&self.design),
            look_gate: None,
            look_badges: None,
        }
    }

    /// A baseline whose score every state passes (nothing here is scored against it).
    fn baseline(&self) -> Baseline {
        Baseline {
            preservation: self.preservation.clone(),
            facts: self
                .preservation
                .validate(&self.design, OptimizeOptions::default().preservation_policy)
                .expect("the brilliant validates against its own capture"),
            before: ObjectiveComponents {
                windowing_pct: 0.0,
                extinction_pct: 0.0,
                tilt_brilliance_pct: 0.0,
            },
            before_score: f32::MAX,
            before_score_fast: f32::MAX,
            before_yield_loss_pct: 0.0,
            tone_before: None,
            warnings: self.warnings,
            free: Vec::new(),
            anchors: BTreeMap::new(),
            guard: None,
            look: None,
        }
    }
}

/// The final scoring refuses a state whose carve stops closing when the baseline's carve
/// closed, and scores it when none was recorded (so the carve gate alone refuses it; deleting
/// `carve_regressed` in `score_state` fails the first assertion). The baseline is captured on
/// the open-carve design itself, so the meet gate passes it.
#[test]
fn the_final_scoring_refuses_a_state_whose_carve_stops_closing() {
    let open = open_carve_design();
    let scene = Scene::of(open.clone());
    let hooks = SearchHooks::default();
    let ctx = scene.context();
    assert!(
        score_state(&open, &ctx, &hooks, 0)
            .expect("the workers start")
            .is_some(),
        "with no carve recorded nothing else refuses the state"
    );
    let closed_at_start = scene.warnings.with_carve_closed(true);
    let ctx = SearchContext {
        baseline_warnings: &closed_at_start,
        ..scene.context()
    };
    assert!(
        score_state(&open, &ctx, &hooks, 0)
            .expect("the workers start")
            .is_none(),
        "a carve that closed at the start must keep closing"
    );
}

#[test]
fn scoring_a_state_solves_it_once_and_a_cancelled_sweep_scores_nothing() {
    let scene = Scene::new();
    let ctx = scene.context();
    let solves = Design::solve_call_count();
    let sweeps = full_sweep_runs::count();
    let scored =
        score_state(&scene.design, &ctx, &SearchHooks::default(), 0).expect("the workers start");
    assert!(scored.is_some(), "an uncancelled state is scored");
    assert_eq!(
        Design::solve_call_count() - solves,
        1,
        "the validating solve is the only solve (two before the reuse)"
    );
    assert_eq!(full_sweep_runs::count() - sweeps, 1, "one Full sweep ran");

    let cancel = AtomicBool::new(true);
    let hooks = SearchHooks {
        cancel: Some(&cancel),
        on_progress: None,
        on_start: None,
    };
    let sweeps = full_sweep_runs::count();
    assert!(
        score_state(&scene.design, &ctx, &hooks, 0)
            .expect("the workers start")
            .is_none(),
        "a cancelled scoring scores nothing"
    );
    assert_eq!(full_sweep_runs::count(), sweeps, "no sweep ran");
}

/// A cancel raised as the end point's scoring starts stops that scoring too (no
/// uninterruptible sweep after Cancel): the run ends cancelled with no candidate and reports
/// the design unchanged, whatever the end point would have scored.
#[test]
fn a_cancel_during_the_end_points_scoring_stops_it_and_returns_the_design_unchanged() {
    let scene = Scene::new();
    let ctx = scene.context();
    let baseline = scene.baseline();
    let cancel = AtomicBool::new(false);
    let on_progress = |_: usize, stage: SearchStage| {
        if stage == SearchStage::FinalFull {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let hooks = SearchHooks {
        cancel: Some(&cancel),
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let mut end_point = scene.design.clone();
    end_point.tiers[0].angle_deg += 0.01;
    assert!(changes_something(&scene.design, &end_point));

    let sweeps = full_sweep_runs::count();
    let (result, evidence) = build_result(&ResultInputs {
        design: &scene.design,
        current: &end_point,
        rivals: &[],
        keep: 1,
        ctx: &ctx,
        baseline: &baseline,
        hooks: &hooks,
        summary: &quiet_summary(),
    })
    .expect("the workers start");
    assert_eq!(
        full_sweep_runs::count(),
        sweeps,
        "no sweep ran after the cancel"
    );
    assert!(result.outcome.cancelled, "the run says it was cancelled");
    assert!(result.candidates.is_empty() && evidence.is_empty());
    assert!(result.outcome.changes.is_empty(), "the design is unchanged");
    assert_eq!(
        result.outcome.after_score.to_bits(),
        result.outcome.before_score.to_bits()
    );
}

/// The result names the start of the candidate it returns as best, which the `Full` gate
/// may take from another start than the `Fast` best, and reports the polish gain only when
/// that candidate is the end point the polish belongs to.
#[test]
fn the_result_names_the_start_of_its_best_candidate_and_the_polish_gain_follows_the_end_point() {
    let scene = Scene::new();
    let ctx = scene.context();
    let baseline = scene.baseline();
    let mut summary = quiet_summary();
    summary.starts_run = 4;
    summary.best_start = 0;
    summary.polish_improvement = 0.5;
    let candidate = uncertified_candidate(
        vec![AngleChange {
            index: 0,
            from_deg: 50.0,
            to_deg: 51.0,
        }],
        Vec::new(),
        baseline.before,
        1.0,
    );
    let finished = |end_point_score: Option<f32>| Finish {
        ctx: &ctx,
        baseline: &baseline,
        summary: &summary,
        cancelled: false,
        tone_goal: None,
        end_point_score,
        best_start: 3,
    };
    let rival_best = ranked_result(vec![candidate.clone()], &finished(None));
    assert_eq!(rival_best.best_start, 3, "the best candidate's own start");
    assert_eq!(
        rival_best.outcome.polish_improvement.to_bits(),
        0.0_f32.to_bits(),
        "a candidate of another start did not come from the polished end point"
    );
    let end_point_best = ranked_result(vec![candidate], &finished(Some(1.0)));
    assert_eq!(
        end_point_best.outcome.polish_improvement.to_bits(),
        0.5_f32.to_bits(),
        "the end point itself keeps its polish gain"
    );
}

/// The tone guarantee itself, not only what a run happens to return: a state whose
/// tone moved against the goal never qualifies, and an unweighted or unmeasured tone passes.
#[test]
fn the_tone_guarantee_refuses_a_move_against_the_goal_and_passes_what_is_unmeasured() {
    let tone = |l_star: f32, chroma: f32| {
        Some(FaceUpTone {
            l_star,
            chroma,
            ..FaceUpTone::NONE
        })
    };
    let lighter = Some(ToneGoal::Lighter);
    assert!(!tone_gate_passes(
        lighter,
        tone(50.0, 10.0),
        tone(40.0, 10.0)
    ));
    assert!(tone_gate_passes(
        lighter,
        tone(50.0, 10.0),
        tone(60.0, 10.0)
    ));
    let deeper = Some(ToneGoal::Deeper);
    assert!(!tone_gate_passes(
        deeper,
        tone(50.0, 30.0),
        tone(50.0, 20.0)
    ));
    assert!(tone_gate_passes(deeper, tone(50.0, 30.0), tone(50.0, 35.0)));
    assert!(tone_gate_passes(None, tone(50.0, 30.0), tone(10.0, 1.0)));
    assert!(tone_gate_passes(lighter, None, tone(10.0, 1.0)));
    assert!(tone_gate_passes(lighter, tone(50.0, 10.0), None));
}

fn quiet_summary() -> SearchRunSummary {
    SearchRunSummary {
        evaluations: 0,
        cancelled: false,
        polish_evaluations: 0,
        polish_improvement: 0.0,
        starts_run: 1,
        best_start: 0,
        end_score: 0.0,
    }
}

#[test]
fn a_rival_stopped_by_a_cancellation_is_dropped() {
    let scene = Scene::new();
    let ctx = scene.context();
    let baseline = scene.baseline();
    let summary = quiet_summary();

    // The end point changes nothing, so it is not scored and the rival's scoring is the
    // first `FinalFull` report: the flag rises as it starts.
    let cancel = AtomicBool::new(false);
    let reports = Cell::new(0_usize);
    let on_progress = |_: usize, stage: SearchStage| {
        if stage == SearchStage::FinalFull {
            reports.set(reports.get() + 1);
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let hooks = SearchHooks {
        cancel: Some(&cancel),
        on_progress: Some(&on_progress),
        on_start: None,
    };

    let rivals = [Rival {
        design: scene.design.clone(),
        start: 0,
        screen_score: f32::NEG_INFINITY,
    }];
    let sweeps = full_sweep_runs::count();
    let (result, _) = build_result(&ResultInputs {
        design: &scene.design,
        current: &scene.design,
        rivals: &rivals,
        keep: 1,
        ctx: &ctx,
        baseline: &baseline,
        hooks: &hooks,
        summary: &summary,
    })
    .expect("the workers start");
    assert_eq!(
        full_sweep_runs::count() - sweeps,
        0,
        "the stopped rival's sweep scored nothing and the unchanged end point was not scored"
    );
    assert_eq!(reports.get(), 1, "the rival's scoring did start");
    assert!(result.outcome.cancelled);
    assert_eq!(result.candidates, [] as [OptimizeCandidate; 0]);
}

/// An end point that changes nothing is the start itself and is never scored (no
/// solve, no sweep, no `FinalFull` report).
#[test]
fn an_end_point_that_changes_nothing_is_not_scored() {
    let scene = Scene::new();
    let ctx = scene.context();
    let baseline = scene.baseline();
    let reports = Cell::new(0_usize);
    let on_progress = |_: usize, stage: SearchStage| {
        if stage == SearchStage::FinalFull {
            reports.set(reports.get() + 1);
        }
    };
    let hooks = SearchHooks {
        cancel: None,
        on_progress: Some(&on_progress),
        on_start: None,
    };

    let solves = Design::solve_call_count();
    let sweeps = full_sweep_runs::count();
    let (result, evidence) = build_result(&ResultInputs {
        design: &scene.design,
        current: &scene.design,
        rivals: &[],
        keep: 1,
        ctx: &ctx,
        baseline: &baseline,
        hooks: &hooks,
        summary: &quiet_summary(),
    })
    .expect("the workers start");
    assert!(evidence.is_empty(), "no candidate, so no evidence");
    assert_eq!(full_sweep_runs::count(), sweeps, "no Full sweep ran");
    assert_eq!(Design::solve_call_count(), solves, "nothing was solved");
    assert_eq!(reports.get(), 0, "no scoring was reported");
    assert!(result.candidates.is_empty(), "no candidate is reported");
    assert!(result.outcome.changes.is_empty(), "no angle changes");
}
