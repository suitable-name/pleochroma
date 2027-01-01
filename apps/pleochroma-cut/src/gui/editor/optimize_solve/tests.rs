use super::*;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    AngleChange, ConstraintTier, MaterialSelection, MissingAnchor, ObjectiveComponents,
    OptimizeOutcome, PreformSpec,
};
use pleochroma_editor::{
    material_lookup::design_stone_material,
    optimize_view::{RangeInput, RunForm, Toggle, Toggles, read_run_form},
    solve_policy::design_to_gpu_planes_from_solved,
};
use std::{collections::BTreeSet, thread};

#[test]
fn the_start_prefix_is_dropped_during_polish_and_kept_for_coordinate() {
    let start = Some(StartProgress {
        index: 2,
        count: 5,
        best_fast_score: 1.0,
    });
    assert!(start_for_stage(SearchStage::Coordinate, start).is_some());
    assert!(start_for_stage(SearchStage::Screening, start).is_some());
    assert!(start_for_stage(SearchStage::Polish, start).is_none());
    assert!(start_for_stage(SearchStage::FinalFull, start).is_none());
}

fn dummy_outcome(changed: bool) -> OptimizeOutcome {
    let components = ObjectiveComponents {
        windowing_pct: 10.0,
        extinction_pct: 10.0,
        tilt_brilliance_pct: 80.0,
    };
    OptimizeOutcome {
        provenance: None,
        before: components,
        before_score: 10.0,
        before_yield_loss_pct: 0.0,
        after: components,
        after_score: 10.0,
        after_yield_loss_pct: 0.0,
        evaluations: 4,
        changes: if changed {
            vec![AngleChange {
                index: 0,
                from_deg: 30.0,
                to_deg: 31.0,
            }]
        } else {
            Vec::new()
        },
        cancelled: false,
        polish_evaluations: 0,
        polish_improvement: 0.0,
    }
}

pub(super) fn dummy_result(changed: bool) -> OptimizeResult {
    OptimizeResult {
        outcome: dummy_outcome(changed),
        mast_changes: Vec::new(),
        candidates: Vec::new(),
        tone_before: None,
        tone_goal: None,
        lighting: pleochroma_cut_core::CANONICAL_LIGHTING_PRESET,
        starts_run: 1,
        best_start: 0,
        keep_look: false,
    }
}

fn searched(changed: bool, lanes: usize) -> SearchedRun {
    SearchedRun {
        result: dummy_result(changed),
        lanes,
    }
}

/// The start report is one value; a reader sees the whole latest report, never a mix of two.
#[test]
fn start_cell_publishes_the_whole_latest_report() {
    let cell = StartCell::default();
    assert!(cell.load().is_none());
    for (index, score) in [(0_usize, 0.5_f32), (1, 1.5), (2, 2.5)] {
        cell.store(StartProgress {
            index,
            count: 7,
            best_fast_score: score,
        });
        let seen = cell.load().expect("a report was stored");
        assert_eq!(seen.index, index);
        assert_eq!(seen.count, 7);
        assert_eq!(seen.best_fast_score.to_bits(), score.to_bits());
    }
}

/// A reader never sees a mix of two reports while a writer publishes new ones. Every report has
/// index == count == score, so any torn read shows two of the three apart.
#[test]
fn start_cell_never_shows_a_mix_of_two_reports_to_a_concurrent_reader() {
    const REPORTS: usize = 20_000;
    let cell = StartCell::default();
    let done = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            for n in 1..=REPORTS {
                cell.store(StartProgress {
                    index: n,
                    count: n,
                    best_fast_score: n as f32,
                });
            }
            done.store(true, Ordering::SeqCst);
        });
        let mut last = 0_usize;
        let mut reads = 0_usize;
        loop {
            let finished = done.load(Ordering::SeqCst);
            if let Some(seen) = cell.load() {
                assert_eq!(seen.index, seen.count, "index and count of two reports");
                assert_eq!(
                    seen.best_fast_score.to_bits(),
                    (seen.index as f32).to_bits(),
                    "score of another report"
                );
                assert!(seen.index >= last, "a report older than one already seen");
                last = seen.index;
                reads += 1;
            }
            if finished {
                break;
            }
        }
        assert_eq!(
            last, REPORTS,
            "the final report is the one a reader ends on"
        );
        assert!(reads > 0);
    });
}

/// A panicking worker is reported with its message instead of unwinding past the code that stops
/// the ticker and delivers the outcome.
#[test]
fn catch_worker_turns_a_panic_into_its_message() {
    let caught = catch_worker(|| -> u32 { panic!("worker blew up") });
    assert_eq!(caught, Err("worker blew up".to_string()));
    assert_eq!(catch_worker(|| 5_u32), Ok(5));
}

/// A tick delivered after a Cancel must not paint.
#[test]
fn a_tick_delivered_after_a_cancel_does_not_paint() {
    let flag = AtomicBool::new(false);
    assert!(tick_may_paint(&flag));
    flag.store(true, Ordering::Relaxed);
    assert!(!tick_may_paint(&flag));
}

// --- OptimizeSolveHandle::cancel ---

#[test]
fn cancel_sets_the_flag_the_worker_and_ticker_threads_poll() {
    let flag = Arc::new(AtomicBool::new(false));
    let handle = OptimizeSolveHandle {
        cancel: Arc::clone(&flag),
    };
    assert!(!flag.load(Ordering::Relaxed));
    handle.cancel();
    assert!(flag.load(Ordering::Relaxed));
}

// --- run_outcome_for ---

#[test]
fn run_outcome_for_reports_failed_regardless_of_cancelled_when_the_design_does_not_solve() {
    // A `MissingAnchor` can happen whether or not the user also cancelled: a solve failure
    // takes priority since there is no partial search outcome to report at all.
    let error = DesignSolveError::MissingAnchor(MissingAnchor {
        blocks: vec![pleochroma::geometry::meet_solver::Block::Crown],
    });
    for cancelled in [true, false] {
        let outcome = run_outcome_for(cancelled, Err(RunFailure::Solve(error.clone())));
        assert!(matches!(outcome, OptimizeRunOutcome::Failed { .. }));
    }
}

/// An unusable material reaches the screen as its own outcome with the editor's sentence,
/// cancelled or not, never as a solve failure or a result.
#[test]
fn run_outcome_for_reports_a_refused_material_with_its_sentence() {
    for cancelled in [true, false] {
        let outcome = run_outcome_for(cancelled, Err(RunFailure::Material("no".to_owned())));
        assert!(matches!(
            outcome,
            OptimizeRunOutcome::Refused { message } if message == "no"
        ));
    }
}

/// Settings that cannot be run are refused with their sentence, and a finished search keeps its
/// lanes.
#[test]
fn run_outcome_for_reports_unusable_settings_with_their_sentence() {
    for cancelled in [true, false] {
        let outcome = run_outcome_for(
            cancelled,
            Err(RunFailure::Settings("no angle".to_owned())),
        );
        assert!(matches!(
            outcome,
            OptimizeRunOutcome::Refused { message } if message == "no angle"
        ));
    }
    for cancelled in [true, false] {
        let run = match run_outcome_for(cancelled, Ok(searched(true, 3))) {
            OptimizeRunOutcome::Cancelled { run } if cancelled => run,
            OptimizeRunOutcome::Completed { run } if !cancelled => run,
            _ => panic!("expected a finished search, cancelled {cancelled}"),
        };
        assert_eq!(run.lanes, 3);
        assert_eq!(run.result.outcome.changes.len(), 1);
    }
}

#[test]
fn run_outcome_for_preserves_the_real_partial_result_when_cancelled() {
    let outcome = run_outcome_for(true, Ok(searched(true, 1)));
    match outcome {
        OptimizeRunOutcome::Cancelled { run } => {
            assert_eq!(run.result.outcome.changes.len(), 1);
            assert_eq!(run.result.outcome.evaluations, 4);
        }
        _ => panic!("expected Cancelled"),
    }
}

#[test]
fn run_outcome_for_reports_completed_when_not_cancelled() {
    let outcome = run_outcome_for(false, Ok(searched(false, 1)));
    assert!(matches!(outcome, OptimizeRunOutcome::Completed { .. }));
}

/// A cancel that stopped the baseline before any search result exists is a cancel, not an error
/// toast ("Meet-preserving search was cancelled"), in every stage that saw the flag.
#[test]
fn run_outcome_for_reports_a_cancelled_stop_as_cancelled_not_failed() {
    let stop_errors = [
        DesignSolveError::Preservation(
            pleochroma_cut_core::meet_preservation::PreservationViolation::Cancelled,
        ),
        DesignSolveError::Solve(pleochroma::geometry::meet_solver::SolveError::Cancelled),
    ];
    for error in stop_errors {
        let outcome = run_outcome_for(true, Err(RunFailure::Solve(error.clone())));
        assert!(
            matches!(outcome, OptimizeRunOutcome::CancelledBeforeResult),
            "{error:?}"
        );
        let not_cancelled = run_outcome_for(false, Err(RunFailure::Solve(error)));
        assert!(matches!(not_cancelled, OptimizeRunOutcome::Failed { .. }));
    }
}

// The hinge measurement itself (`prepare_anchor_hinges`) is shared with the command line and is
// tested in `pleochroma_editor::optimize_view`.

// --- the worker's preparation ---

/// A design that names a built-in sapphire in a body color: the material is explicit, so the run
/// never depends on the schedule's index.
fn coloured_sapphire(mut design: Design) -> Design {
    design.material = MaterialSelection {
        name: Some(GemMaterial::sapphire().name),
        body_color_override: Some(
            pleochroma::optics::materials::body_color::BODY_COLOR_PRESETS[1].absorption_rgb,
        ),
        ..MaterialSelection::none()
    };
    design
}

/// A design with cut facets: `EditorSession::fresh()` is the empty startup design (a bare
/// preform), which the rating refuses with "There are no facets to measure.", so the sizing tests
/// start from the first template, a solved round brilliant. Its tiers are 0 Pavilion Main,
/// 1 Girdle, 2 Lower Girdle, 3 Culet, 4 Upper Girdle, 5 Crown Main, 6 Star, 7 Table.
fn cut_design() -> Design {
    let template = &pleochroma_cut_core::templates::TEMPLATES[0];
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        template.schedule_meta(),
        template.tiers(),
    )
}

/// The draft of the tab's form with preset 0, budget 200, 8 starts, seed 0 and 3 candidates.
fn draft(
    design: &Design,
    vary: bool,
    only: Option<&BTreeSet<usize>>,
    ranges: &[RangeInput],
) -> RunDraft {
    let form = RunForm {
        preset_index: 0,
        weight_windowing: "1.0",
        weight_extinction: "1.0",
        weight_tilt_brilliance: "1.0",
        yield_weight: 0.0,
        tone: 0.0,
        weight_lively: 0.0,
        toggles: Toggles::NONE.with(Toggle::VaryAnchored, vary),
        budget_text: "200",
        starts: 8,
        seed_text: "0",
        candidates: 3,
        ranges,
    };
    read_run_form(design, &form, only).expect("the form reads")
}

/// The material the worker rates `design` with, under a run that varies the anchored tiers.
fn worker_material(design: &Design) -> GemMaterial {
    prepare_run_inputs(design, &[], draft(design, true, None, &[]), 8)
        .expect("the fresh design solves")
        .material
}

#[test]
fn the_worker_plans_inside_the_selection() {
    let design = coloured_sapphire(cut_design());
    let crown = BTreeSet::from([5]);
    let selected = prepare_run_inputs(&design, &[], draft(&design, true, Some(&crown), &[]), 8)
        .expect("the selected run prepares");
    assert_eq!(selected.plan.movable_tiers, 1);
    assert_eq!(
        selected
            .plan
            .options
            .angle_bounds
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        [5]
    );
    assert_eq!(selected.lanes, planned_lanes(&selected.plan.config, 1, 8));

    let all = prepare_run_inputs(&design, &[], draft(&design, true, None, &[]), 8)
        .expect("the whole run prepares");
    assert!(all.plan.movable_tiers > 1);
    assert_eq!(
        all.lanes,
        planned_lanes(&all.plan.config, all.plan.movable_tiers, 8)
    );
}

#[test]
fn each_reason_against_a_run_is_named_in_its_order() {
    let refused = |design: &Design, draft: RunDraft| {
        prepare_run_inputs(design, &[], draft, 8).expect_err("refused")
    };

    let mut unanchored = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    unanchored.tiers.push(ConstraintTier {
        angle_deg: 30.0,
        name: "A".to_owned(),
        indices: vec![0.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    let failure = refused(&unanchored, draft(&unanchored, false, None, &[]));
    assert!(
        matches!(
            failure,
            RunFailure::Solve(DesignSolveError::MissingAnchor(_))
        ),
        "{failure:?}"
    );

    // The material is named before "nothing can move".
    let mut unknown = coloured_sapphire(cut_design());
    unknown.material.name = Some("No Such Gem".to_owned());
    let expected = design_stone_material(&unknown, &[])
        .expect_err("the editor refuses this selection")
        .sentence();
    let failure = refused(&unknown, draft(&unknown, false, None, &[]));
    assert!(
        matches!(&failure, RunFailure::Material(text) if *text == expected),
        "{failure:?}"
    );

    let pinned = coloured_sapphire(cut_design());
    let held = draft(&pinned, false, None, &[]);
    let (_, sentence) = optimize_availability(&pinned, 200, &held.options);
    let failure = refused(&pinned, held);
    assert!(
        matches!(&failure, RunFailure::Settings(text) if *text == sentence),
        "{failure:?}"
    );

    let mut followed = coloured_sapphire(cut_design());
    followed.ensure_tier_ids();
    let old = draft(&followed, true, Some(&BTreeSet::from([5])), &[]);
    let relation = followed
        .parse_relation("[Pavilion Main] - 6.5")
        .expect("reads");
    let crown = followed.tier_ids[5];
    followed.tier_relations.insert(crown, relation);
    let failure = refused(&followed, old);
    assert!(
        matches!(
            &failure,
            RunFailure::Settings(text) if text
                == "None of the selected tiers can change. Select another tier, or untick Only Selected Tiers."
        ),
        "{failure:?}"
    );
}

#[test]
fn optimize_job_sizes_the_material_by_the_girdle_diameter() {
    let mut design = coloured_sapphire(cut_design());
    let unsized_material = worker_material(&design);
    let face_up = f64::from(pleochroma::render_setup::MODEL_UNIT_FACE_UP_PATH);
    // A per-model-unit scale is `(mm / 7) / K * (REFERENCE_MODEL_WIDTH / w)`. The measured width
    // `w` (near the reference 2.0) sets the expectation, not a bare `1 / K`.
    let solved = design.solve().expect("the fresh design solves");
    let planes = design_to_gpu_planes_from_solved(&design, &solved);
    let width =
        pleochroma::render_setup::measure_model_width(&planes).expect("the fresh design measures");
    let ratio = pleochroma::render_setup::REFERENCE_MODEL_WIDTH / width;
    let close = |actual: f32, wanted: f64| (f64::from(actual) - wanted).abs() <= 1e-6 * wanted;
    // No girdle width: the unset size is the 7 mm the color was tuned for, so `7 / 7`.
    assert!(
        close(unsized_material.absorption_path_scale, ratio / face_up),
        "{}",
        unsized_material.absorption_path_scale
    );

    design.girdle_diameter_mm = Some(6.5);
    let sized = worker_material(&design);
    // A per-model-unit color is tuned for 7 mm: 6.5 mm renders 6.5/7 as dense, on top of the
    // face-up calibration `1 / K` and the width rescale.
    assert!(
        close(sized.absorption_path_scale, 6.5 / 7.0 / face_up * ratio),
        "{}",
        sized.absorption_path_scale
    );
}

#[test]
fn a_patterned_stone_is_sized_by_the_model_width_even_without_a_girdle_diameter() {
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};
    let mut design = coloured_sapphire(cut_design());
    // The pattern's zones are per-mm, so the stone is sized like a per-mm material although the
    // base material above is per-model-unit.
    let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    for at in pattern.unsolved_colors() {
        assert!(pattern.set_color_bands(at, vec![[480.0, 2100.0, 0.22], [620.0, 38.0, 0.05]]));
    }
    design.material.color_pattern_override = Some(pattern);
    design.girdle_diameter_mm = None;

    let solved = design.solve().expect("the fresh design solves");
    let planes = design_to_gpu_planes_from_solved(&design, &solved);
    let expected = design_stone_material(&design, &[])
        .expect("the sapphire resolves")
        .rated(&design, &planes);
    let got = worker_material(&design);
    assert!(
        (got.absorption_path_scale - expected.absorption_path_scale).abs() < 1e-7,
        "{} against {}",
        got.absorption_path_scale,
        expected.absorption_path_scale
    );
    // Not the per-model-unit scale the unpatterned base would have got.
    let model_unit = 1.0 / pleochroma::render_setup::MODEL_UNIT_FACE_UP_PATH;
    assert!((got.absorption_path_scale - model_unit).abs() > 1e-6);
}

// --- an unusable material is refused ---

/// A design that names nothing and whose schedule index matches no listed material is not rated
/// as diamond; the run is refused with the editor's own sentence.
#[test]
fn optimize_run_refuses_a_design_with_no_material_instead_of_rating_diamond() {
    let mut design = pleochroma_editor::EditorSession::fresh().design;
    design.material = MaterialSelection::none();
    design.meta.refractive_index = 5.0;
    let refused = prepare_run_inputs(&design, &[], draft(&design, true, None, &[]), 8)
        .expect_err("no material means no run");
    let expected = design_stone_material(&design, &[])
        .expect_err("the editor refuses this selection")
        .sentence();
    assert!(matches!(refused, RunFailure::Material(message) if message == expected));
}

/// A named material missing from the catalog and an index that cannot be traced are each
/// refused, not replaced by another material.
#[test]
fn optimize_run_refuses_an_unknown_name_and_an_untraceable_index() {
    let base = coloured_sapphire(pleochroma_editor::EditorSession::fresh().design);
    let mut unknown = base.clone();
    unknown.material.name = Some("No Such Gem".to_owned());
    let mut untraceable = base;
    untraceable.material.name = None;
    untraceable.material.refractive_index_override = Some(0.5);
    for design in [unknown, untraceable] {
        let refused = prepare_run_inputs(&design, &[], draft(&design, true, None, &[]), 8)
            .expect_err("an unusable material is refused");
        let expected = design_stone_material(&design, &[])
            .expect_err("the editor refuses this selection")
            .sentence();
        assert!(matches!(refused, RunFailure::Material(message) if message == expected));
    }
}
