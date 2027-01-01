//! The settings, the estimate, the bounds, the errors and the probe.

use super::*;

// --- Settings, estimate and bounds ---

#[test]
fn the_default_settings_are_balanced_six_degrees_three_hundred_steps_three_options() {
    let settings = SearchSettings::default();
    assert_eq!(settings.preset, ObjectivePreset::Balanced);
    assert!((settings.range_deg - 6.0).abs() < 1e-12);
    assert_eq!(settings.evaluations, 300);
    assert_eq!(settings.keep, 3);
    assert_eq!(settings.seed, 0);
}

#[test]
fn a_choice_past_the_end_of_a_list_is_handled() {
    let settings = SearchSettings::from_choices(99, 99, 99);
    assert_eq!(settings.preset, ObjectivePreset::Balanced);
    assert!((settings.range_deg - 15.0).abs() < 1e-12);
    assert_eq!(settings.evaluations, 800);
    let third = SearchSettings::from_choices(2, 0, 0);
    assert_eq!(third.preset, ObjectivePreset::LowWindowing);
    assert!((third.range_deg - 3.0).abs() < 1e-12);
    assert_eq!(third.evaluations, 100);
}

#[test]
fn the_grading_tray_keeps_the_chosen_objective_seed_and_budget() {
    let settings = SearchSettings {
        seed: 17,
        ..SearchSettings::from_choices(2, 0, 0)
    };
    let config = settings.config();
    assert_eq!(
        config.lighting,
        pleochroma_cut_core::CANONICAL_LIGHTING_PRESET
    );
    assert_eq!(config.weights, ObjectivePreset::LowWindowing.weights());
    assert_eq!(config.seed, 17);
    assert_eq!(config.max_evaluations, 100);
}

#[test]
fn the_polish_stage_adds_to_the_budget() {
    let settings = SearchSettings::default();
    assert_eq!(settings.total_steps(5), 300 + 3 * 5 + 20);
    assert!(settings.total_steps(10) > settings.total_steps(5));
}

#[test]
fn the_estimate_says_how_long_in_plain_words() {
    let one = |per_run| SearchBudget { per_run, runs: 1 };
    assert!(estimate_text(one(300), Some(40.0)).contains("about 12 s"));
    assert!(estimate_text(one(300), Some(0.5)).contains("under a second"));
    assert!(estimate_text(one(800), Some(500.0)).contains("min"));
    assert!(estimate_text(one(300), None).contains("measured"));
    assert!(estimate_text(one(300), Some(f64::NAN)).contains("measured"));
    assert!(estimate_text(one(300), Some(0.0)).contains("measured"));
}

#[test]
fn the_estimate_says_how_many_runs_it_bounds() {
    let single = SearchBudget {
        per_run: 335,
        runs: 1,
    };
    assert_eq!(
        estimate_text(single, Some(120.0)),
        "Up to 335 steps, about 40 s at 120 ms a step, plus a few seconds to score the results."
    );
    assert_eq!(
        estimate_text(single, None),
        "Up to 335 steps. The time per step is measured once the change has been checked."
    );
    let several = SearchBudget {
        per_run: 335,
        runs: 2,
    };
    assert_eq!(several.most_steps(), 670);
    assert_eq!(
        estimate_text(several, Some(120.0)),
        "Up to 670 steps in up to 2 runs of 335, about 80 s at 120 ms a step, plus a few seconds to try starting points and to score the results. Most searches need only the first run."
    );
    assert_eq!(
        estimate_text(several, None),
        "Up to 670 steps in up to 2 runs of 335. The time per step is measured once the change has been checked."
    );
}

#[test]
fn the_progress_line_names_the_stage_the_steps_and_a_ceiling_of_the_time() {
    use pleochroma_cut_core::optimize::SearchStage;

    let stages = [
        (
            (SearchStage::BaselineFull, 0, 670, 0.0),
            "Scoring the starting stone: step 0 of up to 670.",
        ),
        (
            (SearchStage::Coordinate, 100, 335, 20.0),
            "Trying angles: step 100 of up to 335. At most about 47 s left.",
        ),
        (
            (SearchStage::Coordinate, 100, 670, 20.0),
            "Trying angles: step 100 of up to 670. At most about 2 min left.",
        ),
        (
            (SearchStage::Polish, 670, 670, 90.0),
            "Fine-tuning: step 670 of up to 670.",
        ),
        (
            (SearchStage::FinalFull, 335, 335, 90.0),
            "Scoring the results: step 335 of up to 335.",
        ),
        (
            (SearchStage::Screening, 12, 670, 0.0),
            "Choosing starting points: step 12 of up to 670.",
        ),
        (
            (SearchStage::Rows, 20, 670, 0.0),
            "Moving the rows together: step 20 of up to 670.",
        ),
    ];
    for ((stage, evaluations, most_steps, elapsed_secs), line) in stages {
        assert_eq!(
            progress_text(stage, evaluations, most_steps, elapsed_secs),
            line
        );
    }

    // Too few steps, too little time, and then each way of naming the time.
    let limits = [
        (9, 60.0, None),
        (10, 1.9, None),
        (10, 2.0, Some("a second")),
        (10, 14.9, Some("a second")),
        (10, 15.0, Some("2 s")),
        (10, 124.0, Some("12 s")),
        (10, 890.0, Some("89 s")),
        (10, 900.0, Some("2 min")),
        (10, 1500.0, Some("2 min")),
    ];
    for (evaluations, elapsed_secs, time) in limits {
        let left = time.map_or_else(String::new, |time| format!(" At most about {time} left."));
        assert_eq!(
            progress_text(SearchStage::Coordinate, evaluations, 11, elapsed_secs),
            format!("Trying angles: step {evaluations} of up to 11.{left}"),
            "{evaluations} steps in {elapsed_secs} s"
        );
    }
}

#[test]
fn a_part_reads_as_a_whole_percent_and_never_as_none() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("the design solves and closes");
    for (fraction, percent) in [(0.004_f64, 1_u32), (0.25, 25), (1.0, 100)] {
        let start = Start::part(
            &inputs,
            &original,
            Some((fraction, Attempt::unchanged(&design, &original))),
        );
        assert_eq!(start.point, StartPoint::Partial { percent }, "{fraction}");
        assert_eq!(start.fraction.to_bits(), fraction.to_bits());
    }
}

#[test]
fn bounds_are_the_range_either_side_on_the_angles_own_side() {
    assert_eq!(angle_bounds(41.0, 6.0), (35.0, 47.0));
    assert_eq!(angle_bounds(-41.0, 6.0), (-47.0, -35.0));
}

#[test]
fn bounds_never_cross_the_horizontal_or_pass_the_steep_limit() {
    let (low, high) = angle_bounds(3.0, 6.0);
    assert!((low - 1.0).abs() < 1e-12 && (high - 9.0).abs() < 1e-12);
    let (low, high) = angle_bounds(88.0, 6.0);
    assert!((low - 82.0).abs() < 1e-12 && (high - 89.0).abs() < 1e-12);
    for angle in [0.4, 1.0, 2.0, 15.0, 45.0, 89.5, -0.4, -2.0, -41.0, -80.0] {
        let (a, b) = angle_bounds(angle, 15.0);
        assert!(a <= angle && angle <= b, "{angle}: ({a}, {b})");
        assert_eq!(a.is_sign_negative(), angle.is_sign_negative(), "{angle}");
        assert_eq!(b.is_sign_negative(), angle.is_sign_negative(), "{angle}");
        assert!(a != 0.0 && b != 0.0, "{angle}");
    }
}

#[test]
fn the_girdle_floor_is_half_of_the_live_girdle_measured_against_the_start() {
    let mut original = analyze(&brilliant_at(1.72), false).expect("the brilliant solves");
    let mut start = original.clone();
    original.girdle_percent = Some(2.0);
    start.girdle_percent = Some(2.0);
    assert!((girdle_fraction(&original, &start) - 0.5).abs() < 1e-12);
    start.girdle_percent = Some(4.0);
    assert!((girdle_fraction(&original, &start) - 0.25).abs() < 1e-12);
    start.girdle_percent = Some(1.0);
    assert!((girdle_fraction(&original, &start) - 1.0).abs() < 1e-12);
    start.girdle_percent = None;
    assert!((girdle_fraction(&original, &start) - 0.5).abs() < 1e-12);
    original.girdle_percent = None;
    start.girdle_percent = Some(2.0);
    assert!((girdle_fraction(&original, &start) - 0.5).abs() < 1e-12);
}

#[test]
fn the_guard_applies_each_floor_to_its_own_figure() {
    let design = brilliant_at(1.72);
    let mut original = analyze(&design, false).expect("the brilliant solves");
    let mut start = original.clone();
    original.girdle_percent = Some(6.0);
    original.girdle_thinnest_percent = Some(0.5);
    start.girdle_percent = Some(6.0);

    // A start whose corners are thinner than the live design's (0.3 against 0.5): the thinnest
    // floor rises to 0.25 / 0.3 of the start's figure, and the overall floor stays at a half.
    start.girdle_thinnest_percent = Some(0.3);
    let fractions = guard_fractions(&original, &start);
    assert!((fractions.overall - 0.5).abs() < 1e-12, "{fractions:?}");
    assert!(
        (fractions.thinnest - 0.25 / 0.3).abs() < 1e-12,
        "{fractions:?}"
    );

    // The options carry both: one floor is not held to the other's value.
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = SearchSettings::default();
    let inputs = inputs(&design, &plan, &settings);
    let (scope, blocks) = retarget_scope(&design);
    let options = search_options(
        &inputs,
        &original,
        &design,
        &BTreeMap::new(),
        fractions,
        &scope,
        &blocks,
    );
    // The pinned table and culet are in the request, so their depths may follow the facets.
    let requested = options.only_tiers.as_ref().expect("a restricted request");
    for name in ["Table", "Culet"] {
        let flat = design.tiers.iter().position(|tier| tier.name == name);
        assert!(requested.contains(&flat.expect(name)), "{name}");
    }
    assert_eq!(options.min_girdle_fraction, Some(fractions.overall));
    assert_eq!(
        options.min_girdle_thinnest_fraction,
        Some(fractions.thinnest)
    );

    // Corners thicker than the live design's lower their floor; the overall floor does not move.
    start.girdle_thinnest_percent = Some(1.0);
    let fractions = guard_fractions(&original, &start);
    assert!((fractions.overall - 0.5).abs() < 1e-12, "{fractions:?}");
    assert!((fractions.thinnest - 0.25).abs() < 1e-12, "{fractions:?}");

    // And the overall figure moves its own floor alone.
    start.girdle_percent = Some(12.0);
    let fractions = guard_fractions(&original, &start);
    assert!((fractions.overall - 0.25).abs() < 1e-12, "{fractions:?}");
    assert!((fractions.thinnest - 0.25).abs() < 1e-12, "{fractions:?}");

    // A start whose corners are a knife edge already, or not measured, has half to keep.
    start.girdle_thinnest_percent = Some(0.0);
    assert!((guard_fractions(&original, &start).thinnest - 0.5).abs() < 1e-12);
    start.girdle_thinnest_percent = None;
    assert!((guard_fractions(&original, &start).thinnest - 0.5).abs() < 1e-12);
}

// --- Errors ---

#[test]
fn a_design_that_does_not_solve_cannot_be_searched() {
    let mut design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    for tier in &mut design.tiers {
        tier.constraint = MeetConstraint::MeetExisting;
    }
    let error = run(&design, &plan, &quick()).expect_err("nothing to compare with");
    assert!(matches!(error, SearchError::Unusable(_)), "{error:?}");
    let probe = probe_evaluation(&design, &GemMaterial::diamond(), &plan, &quick());
    assert!(probe.column.is_none());
    assert_eq!(probe.free_tiers, None);
}

#[test]
fn search_keeps_a_plane_limit_reported_before_the_first_cancel_point() {
    use pleochroma::geometry::meet_solver::SolveError;

    let mut design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    // Six block faces, 66 non-Star facets and 329 Star instances make 401 planes.
    design.tiers[1].indices = (0..329).map(f64::from).collect();
    let inputs = inputs(&design, &plan, &settings);
    for cancelled in [false, true] {
        let error = run_search(&inputs, &AtomicBool::new(cancelled), &|_, _| {})
            .expect_err("the solver checks the plane limit before polling cancellation");
        assert_eq!(
            error,
            SearchError::Unusable(InvalidReason::Solve(SolveError::TooManyPlanes {
                planes: 401,
                max: 400,
            }))
        );
        assert_eq!(
            error.to_string(),
            "Optimize cannot start. The design exceeds the solver's plane limit. Reduce symmetry or split the design."
        );
    }
}

#[test]
fn the_errors_read_in_plain_english() {
    let does_not_solve =
        SearchError::Unusable(InvalidReason::DoesNotSolve("no anchor".to_string()));
    assert!(does_not_solve.to_string().contains("solves first"));
    assert!(does_not_solve.to_string().contains("no anchor"));
    let not_closed = SearchError::Unusable(InvalidReason::NotClosed);
    assert!(not_closed.to_string().contains("enclose a stone"));
    assert!(
        SearchError::Solve("no anchor".to_string())
            .to_string()
            .contains("no anchor")
    );
    assert!(SearchError::Cancelled.to_string().contains("cancelled"));
}

#[test]
fn a_raised_cancel_flag_stops_the_search_before_it_starts() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let cancel = AtomicBool::new(true);
    assert_eq!(
        run_search(&inputs, &cancel, &|_, _| {}),
        Err(SearchError::Cancelled)
    );
}

#[test]
fn only_angles_the_prepared_search_can_move_get_bounds() {
    use crate::test_support::{LOWER_GIRDLE, PAVILION_MAIN, brilliant_session, with_target};

    let mut session = brilliant_session();
    let original = analyze(&session.design, true).expect("brilliant closes");
    let mut hinges = tier_hinges(&session.design, &original.solved);
    assert!(hinges.remove(&LOWER_GIRDLE).is_some());
    assert!(hinges.contains_key(&PAVILION_MAIN));
    with_target(
        &mut session,
        PAVILION_MAIN,
        pleochroma_cut_core::TierTarget::DepthMm(1.0),
    );
    let design = &session.design;
    let plan = plan_for(design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = SearchSettings {
        range_deg: 3.0,
        ..quick()
    };
    let inputs = inputs(design, &plan, &settings);
    let (scope, blocks) = retarget_scope(design);
    for stale in [true, false] {
        if !stale {
            assert!(hinges.remove(&PAVILION_MAIN).is_some());
        }
        let options = search_options(
            &inputs,
            &original,
            design,
            &hinges,
            guard_fractions(&original, &original),
            &scope,
            &blocks,
        );
        let expected = [1, 2, 3, PAVILION_MAIN];
        assert!(options.vary_anchored);
        assert!(!options.anchor_hinges.contains_key(&PAVILION_MAIN));
        assert_eq!(
            pleochroma_cut_core::free_tier_indices_with(design, &options),
            expected
        );
        assert_eq!(
            options.angle_bounds.keys().copied().collect::<Vec<_>>(),
            expected
        );
        assert_eq!(options.angle_bounds[&PAVILION_MAIN], (-44.0, -38.0));
        assert_eq!(options.keep_candidates, settings.keep);
        // 24 coordinate steps plus 20 + 3 * 4 polish steps.
        assert_eq!(settings.total_steps(expected.len()), 56);
    }
}

#[test]
fn the_probe_evaluates_a_good_design() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let probe = probe_evaluation(&design, &GemMaterial::sapphire(), &plan, &quick());
    assert!(probe.column.is_some());
    assert_eq!(probe.free_tiers, Some(5));
}

#[test]
fn the_probe_times_one_projected_proposal_not_a_bare_solve() {
    let design = brilliant_at(1.72);
    let gem = GemMaterial::sapphire();
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let (probe, count) = crate::retarget::metrics::reference::count_columns(|| {
        probe_evaluation(&design, &gem, &plan, &quick())
    });
    assert_eq!(count, 1);
    assert_eq!(
        probe.column,
        Some(crate::retarget::metrics::reference::canonical_column(
            &design, &gem
        ))
    );
    assert!(probe.solved);
    assert!(probe.projected, "a bare solve must not supply a step time");
}

#[test]
fn the_probe_of_a_design_that_does_not_solve_projects_nothing() {
    let mut design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    for tier in &mut design.tiers {
        tier.constraint = MeetConstraint::MeetExisting;
    }
    let probe = probe_evaluation(&design, &GemMaterial::diamond(), &plan, &quick());
    assert!(probe.column.is_none());
    assert!(!probe.solved);
    assert!(!probe.projected);
    assert_eq!(probe.free_tiers, None);
}

#[test]
fn the_probe_counts_the_tiers_the_search_can_vary() {
    use crate::test_support::{LOWER_GIRDLE, PAVILION_MAIN};
    use pleochroma_cut_core::TierTarget;

    // Preserve the template's solved dimensions while putting both pavilion
    // slopes under targets. Three crown slopes and two pavilion slopes can turn.
    let mut design = brilliant_at(1.72);
    design.girdle_diameter_mm = Some(6.5);
    for (index, mast) in [(PAVILION_MAIN, 0.67), (LOWER_GIRDLE, 0.68)] {
        design.tiers[index].constraint = MeetConstraint::ScaleReference(0.0);
        design.tier_targets.insert(
            design.tier_ids[index],
            TierTarget::DepthMm(mast * 6.5 / 2.0),
        );
    }
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    assert_eq!(plan.moving_count(), 5);
    for (range_deg, expected) in [(6.0, 5), (0.0, 0)] {
        let settings = SearchSettings {
            range_deg,
            ..quick()
        };
        let probe = probe_evaluation(&design, &GemMaterial::sapphire(), &plan, &settings);
        assert!(probe.column.is_some());
        assert_eq!(probe.free_tiers, Some(expected));
        let report = run(&design, &plan, &settings).expect("search starts");
        assert_eq!(report.free_tiers, expected);
    }
}

// --- Cancellation while ranking, and the check handed over ---

#[test]
fn a_cancel_raised_while_the_results_are_ranked_ends_the_search_as_cancelled() {
    use super::super::{
        candidates::{Columns, Ranking, ranked_candidates},
        selection::{Scores, select},
    };

    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("the design solves and closes");
    let (start, _) = choose_start(&inputs, &original, &|| false).expect("not stopped");
    let live = RatedStone::new(&design, &original, &inputs).expect("a measurable stone");
    let start_analysis = start.attempt.analysis.as_ref().expect("the Shift solves");
    let start_stone = RatedStone::new(&start.attempt.design, start_analysis, &inputs)
        .expect("a measurable start");
    let ranking = Ranking {
        columns: Columns::measure(&inputs, &live),
        design_score: delivered_numbers(&inputs, &live, &live).score,
    };
    let cancel = AtomicBool::new(true);
    let ranked = ranked_candidates(
        &inputs,
        &live,
        &start,
        &start_stone,
        None,
        &[],
        RunContext {
            ranking: &ranking,
            cancel: &cancel,
        },
    );
    assert!(
        matches!(ranked, Err(SearchError::Cancelled)),
        "a raised cancel ends the ranking"
    );

    // Picking the options validates a candidate that carries no facts yet: a raised cancel
    // ends the search there, it does not drop the candidate as refused.
    let baseline = original
        .preservation
        .as_ref()
        .expect("the original's meet network");
    let mut candidate = listed_option(CandidateKind::Optimized, 20.0, false);
    candidate.angles = vec![(0, 0.5)];
    let picked = select(
        vec![candidate],
        baseline,
        Scores {
            design: 25.0,
            start: 30.0,
        },
        3,
        false,
        &cancel,
    );
    assert!(matches!(picked, Err(SearchError::Cancelled)), "{picked:?}");
}

#[test]
fn a_cancel_raised_from_the_progress_callback_ends_the_search_as_cancelled() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let cancel = AtomicBool::new(false);
    let result = run_search(&inputs, &cancel, &|_, _| {
        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    assert!(matches!(&result, Err(SearchError::Cancelled)), "{result:?}");
}

#[test]
fn a_search_handed_the_check_does_not_analyse_the_design_again() {
    use crate::retarget::check::{CheckInputs, MetricsRequest, run_check_handing_over};

    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let check_inputs = CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: None,
        metrics: MetricsRequest::Skip,
    };
    let (_, handover) =
        run_check_handing_over(&check_inputs, None, &|| false).expect("the check completes");
    let inputs = SearchInputs {
        checked: Some(&handover),
        ..inputs(&design, &plan, &settings)
    };
    let report = run_search(&inputs, &AtomicBool::new(false), &|_, _| {}).expect("the search runs");
    let checked = handover
        .original()
        .as_ref()
        .as_ref()
        .expect("the original analyses")
        .preservation
        .as_ref()
        .expect("the original's meet network");
    assert!(
        std::sync::Arc::ptr_eq(&report.baseline, checked),
        "the search used the check's analysis of the live design"
    );
}

#[test]
fn a_handover_for_another_plan_is_not_used() {
    use crate::retarget::check::{CheckInputs, MetricsRequest, run_check_handing_over};

    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let other_plan = plan_for(&design, &target_at(1.5791), EMERALD_CROWN, &[]);
    let settings = quick();
    let check_inputs = CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: None,
        metrics: MetricsRequest::Skip,
    };
    let (_, handover) =
        run_check_handing_over(&check_inputs, None, &|| false).expect("the check completes");
    let inputs = SearchInputs {
        checked: Some(&handover),
        ..inputs(&design, &other_plan, &settings)
    };
    let report =
        run_search(&inputs, &AtomicBool::new(false), &|_, _| {}).expect("the search still runs");
    let checked = handover
        .original()
        .as_ref()
        .as_ref()
        .expect("the original analyses")
        .preservation
        .as_ref()
        .expect("the original's meet network");
    assert!(
        !std::sync::Arc::ptr_eq(&report.baseline, checked),
        "a handover for another plan is not the check of this search"
    );
}

#[test]
fn a_handed_check_gives_the_search_its_measured_columns() {
    use crate::retarget::check::{CheckInputs, MetricsRequest, run_check_handing_over};

    let design = brilliant_at(1.72);
    let current = resolved(&design.material);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let check_inputs = CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: Some(&current),
        metrics: MetricsRequest::Measure,
    };
    let (check, handover) =
        run_check_handing_over(&check_inputs, None, &|| false).expect("the check completes");
    assert!(
        check.metrics.current_in_current.is_some() && check.metrics.current_in_target.is_some(),
        "{:?}",
        check.metrics
    );
    let inputs = SearchInputs {
        current_gem: Some(&current),
        checked: Some(&handover),
        ..inputs(&design, &plan, &settings)
    };
    let report = run_search(&inputs, &AtomicBool::new(false), &|_, _| {}).expect("the search runs");
    assert!(
        !report.candidates.is_empty(),
        "the sapphire case lists options"
    );
    for candidate in &report.candidates {
        assert_eq!(
            candidate.metrics.current_in_current, check.metrics.current_in_current,
            "{:?}",
            candidate.kind
        );
        assert_eq!(
            candidate.metrics.current_in_target, check.metrics.current_in_target,
            "{:?}",
            candidate.kind
        );
    }
}

// --- The helpers and branches the result depends on ---

#[test]
fn the_inputs_helper_hands_the_search_nothing_but_the_design_plan_and_settings() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let search_inputs = inputs(&design, &plan, &settings);
    assert!(search_inputs.current_gem.is_none());
    assert!(search_inputs.checked.is_none());
    assert!(std::ptr::eq(search_inputs.design, &raw const design));
    assert!(std::ptr::eq(search_inputs.plan, &raw const plan));
    assert!(std::ptr::eq(search_inputs.settings, &raw const settings));
}

#[test]
fn a_cancel_raised_during_the_halving_ends_the_part_search() {
    let design = brilliant_at(1.72);
    let original = analyze(&design, true).expect("the design solves and closes");
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let calls = std::cell::Cell::new(0_usize);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() >= 3
    };
    let outcome = largest_part(&inputs, &original, 1.0, &|_| true, &stop);
    assert!(matches!(outcome, Err(SearchError::Cancelled)));
    assert!(calls.get() >= 3);
}

#[test]
fn options_carry_one_anchor_per_hinge() {
    let design = brilliant_at(1.72);
    let original = analyze(&design, true).expect("the design solves and closes");
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let hinges = tier_hinges(&design, &original.solved);
    assert!(hinges.len() >= 2, "the brilliant has hinges to hold");
    let (scope, blocks) = retarget_scope(&design);
    let options = search_options(
        &inputs,
        &original,
        &design,
        &hinges,
        guard_fractions(&original, &original),
        &scope,
        &blocks,
    );
    let expected: BTreeMap<usize, glam::DVec3> = hinges
        .iter()
        .map(|(&index, hinge)| (index, hinge.point))
        .collect();
    assert_eq!(options.anchor_hinges, expected);
    let free = pleochroma_cut_core::free_tier_indices_with(&design, &options);
    assert!(!free.is_empty(), "the brilliant has free tiers");
    for index in &free {
        assert!(
            options.anchor_hinges.contains_key(index),
            "the free tier {index} carries its hinge anchor"
        );
    }
}

#[test]
fn the_step_total_uses_the_runs_own_keep_count() {
    use pleochroma_cut_core::optimize::inclusive_max_evaluations_for;

    let settings = SearchSettings {
        keep: 5,
        ..SearchSettings::default()
    };
    assert_eq!(
        settings.total_steps(5),
        inclusive_max_evaluations_for(&settings.config(), 5, 5)
    );
    let default_keep = SearchSettings::default();
    assert_eq!(
        default_keep.total_steps(5),
        inclusive_max_evaluations_for(&default_keep.config(), default_keep.keep, 5)
    );
}
