//! What [`optimize_design_with`] decides before and around the descent: whether it searches at
//! all, which stages run and report, which look it holds, and the stage codes.
//!
//! Every stone is the round brilliant. All its tiers are pinned, so what a run may move is
//! chosen by the request alone.

use super::{
    test_support::{Rig, anchored_options},
    *,
};
use crate::optimize::{
    RowSearch,
    candidate::free_tier_indices_with,
    constrained::movable_masts,
    tests::fixtures::{brilliant, yield_only_weights},
};
use std::cell::RefCell;

fn config(max_evaluations: usize) -> OptimizeConfig {
    OptimizeConfig {
        weights: yield_only_weights(),
        max_evaluations,
        initial_step_deg: 0.25,
        polish_start_step_deg: None,
        ..OptimizeConfig::default()
    }
}

/// Runs the brilliant and returns the result with every progress report in order.
fn logged(
    options: &OptimizeOptions,
    config: &OptimizeConfig,
) -> (OptimizeResult, Vec<(usize, SearchStage)>) {
    let log = RefCell::new(Vec::new());
    let on_progress = |evaluations: usize, stage: SearchStage| {
        log.borrow_mut().push((evaluations, stage));
    };
    let hooks = SearchHooks {
        cancel: None,
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let result = optimize_design_with(
        &brilliant(),
        &GemMaterial::diamond(),
        config,
        options,
        &hooks,
    )
    .expect("the brilliant optimizes");
    (result, log.into_inner())
}

/// The counts of the reports of `stage`, in order.
fn of_stage(log: &[(usize, SearchStage)], stage: SearchStage) -> Vec<usize> {
    log.iter()
        .filter(|&&(_, reported)| reported == stage)
        .map(|&(evaluations, _)| evaluations)
        .collect()
}

/// The order the stages of a run come in.
const fn rank(stage: SearchStage) -> u8 {
    match stage {
        SearchStage::BaselineFull => 0,
        SearchStage::Screening => 1,
        SearchStage::Rows => 2,
        SearchStage::Coordinate => 3,
        SearchStage::Polish => 4,
        SearchStage::FinalFull => 5,
    }
}

/// What two runs must agree on when only their callbacks differ.
fn assert_same_search(a: &OptimizeResult, b: &OptimizeResult) {
    assert_eq!(a.outcome.evaluations, b.outcome.evaluations);
    assert_eq!(a.outcome.polish_evaluations, b.outcome.polish_evaluations);
    assert_eq!(a.outcome.changes, b.outcome.changes);
    assert_eq!(a.mast_changes, b.mast_changes);
    assert_eq!(
        a.outcome.after_score.to_bits(),
        b.outcome.after_score.to_bits()
    );
}

/// The stage codes are the stored values, round trip, and any other value reads as the
/// coordinate stage. Fails when a code moves or the fallback changes.
#[test]
fn stage_codes_round_trip_and_unknown_codes_read_as_coordinate() {
    let codes = [
        (SearchStage::BaselineFull, 0_u8),
        (SearchStage::Coordinate, 1),
        (SearchStage::Polish, 2),
        (SearchStage::FinalFull, 3),
        (SearchStage::Screening, 4),
        (SearchStage::Rows, 5),
    ];
    for (stage, code) in codes {
        assert_eq!(stage.to_code(), code, "{stage:?}");
        assert_eq!(SearchStage::from_code(code), stage, "{code}");
    }
    for code in [6, 7, u8::MAX] {
        assert_eq!(
            SearchStage::from_code(code),
            SearchStage::Coordinate,
            "{code}"
        );
    }
}

/// A design with nothing to move reports the baseline alone and proposes nothing, with
/// and without callbacks. Fails when such a run searches or reports another stage.
#[test]
fn a_run_with_no_variable_reports_the_baseline_alone() {
    let options = OptimizeOptions::default();
    assert_eq!(
        free_tier_indices_with(&brilliant(), &options),
        [] as [usize; 0]
    );
    assert_eq!(movable_masts(&brilliant(), &options), [] as [usize; 0]);

    let (result, log) = logged(&options, &config(8));
    let silent = optimize_design_with(
        &brilliant(),
        &GemMaterial::diamond(),
        &config(8),
        &options,
        &SearchHooks::default(),
    )
    .expect("the brilliant optimizes");

    assert_eq!(log, vec![(0, SearchStage::BaselineFull)]);
    assert_eq!(result.outcome.evaluations, 0);
    assert_eq!(result.outcome.changes, []);
    assert_eq!(result.mast_changes, []);
    assert_eq!(result.outcome.before, result.outcome.after);
    assert_same_search(&result, &silent);
}

/// A run whose only variables are depths is searched, not returned early. Fails when an
/// empty angle set ends the run, or when rows without a look guard report.
#[test]
fn a_run_with_only_depths_to_move_still_searches() {
    let options = OptimizeOptions {
        only_tiers: Some([0, 7].into()),
        row_search: Some(RowSearch::DEFAULT),
        ..anchored_options(&brilliant())
    };
    assert_eq!(
        free_tier_indices_with(&brilliant(), &options),
        [] as [usize; 0]
    );
    assert_eq!(movable_masts(&brilliant(), &options), [0, 7]);
    let config = OptimizeConfig {
        polish_start_step_deg: Some(0.5),
        ..config(2)
    };

    let (result, log) = logged(&options, &config);

    assert_eq!(of_stage(&log, SearchStage::Coordinate), [2], "{log:?}");
    assert_eq!(of_stage(&log, SearchStage::Rows), [] as [usize; 0]);
    assert_eq!(of_stage(&log, SearchStage::Polish), [] as [usize; 0]);
    assert_eq!(
        result.outcome.evaluations, 2,
        "the stretches the budget pays for"
    );
}

/// A run with free tiers reports its stages in order, counts exactly the polish budget,
/// and searches the same with no callback. Fails when a callback changes the search or a stage
/// is skipped.
#[test]
fn a_run_with_free_tiers_reports_its_stages_in_order_and_needs_no_callback() {
    let options = anchored_options(&brilliant());
    assert_eq!(
        free_tier_indices_with(&brilliant(), &options),
        [1, 2, 3, 5, 6]
    );
    let config = OptimizeConfig {
        polish_start_step_deg: Some(0.5),
        polish_max_evaluations: Some(3),
        ..config(8)
    };

    let (result, log) = logged(&options, &config);
    let silent = optimize_design_with(
        &brilliant(),
        &GemMaterial::diamond(),
        &config,
        &options,
        &SearchHooks::default(),
    )
    .expect("the brilliant optimizes");

    assert_eq!(log.first(), Some(&(0, SearchStage::BaselineFull)));
    assert!(
        log.windows(2)
            .all(|pair| rank(pair[0].1) <= rank(pair[1].1)),
        "{log:?}"
    );
    assert_eq!(of_stage(&log, SearchStage::Coordinate).last(), Some(&8));
    assert_eq!(of_stage(&log, SearchStage::Polish), [9, 10, 11]);
    assert_ne!(of_stage(&log, SearchStage::FinalFull), [] as [usize; 0]);
    assert_eq!(result.outcome.evaluations, 11);
    assert_eq!(result.outcome.polish_evaluations, 3);
    assert_same_search(&result, &silent);
}

/// Unusable steps take their defaults and an unusable polish threshold switches the
/// polish off. Fails when a NaN or zero step skips the descent.
#[test]
fn unusable_steps_search_like_the_defaults() {
    let options = anchored_options(&brilliant());
    let valid = OptimizeConfig {
        initial_step_deg: OptimizeConfig::default().initial_step_deg,
        min_step_deg: OptimizeConfig::default().min_step_deg,
        ..config(8)
    };
    let broken = OptimizeConfig {
        initial_step_deg: f64::NAN,
        min_step_deg: 0.0,
        polish_start_step_deg: Some(f64::NAN),
        ..valid
    };

    let (expected, _) = logged(&options, &valid);
    let (result, log) = logged(&options, &broken);

    assert_eq!(
        expected.outcome.evaluations, 8,
        "premise: the control searches"
    );
    assert_same_search(&result, &expected);
    assert_eq!(of_stage(&log, SearchStage::Polish), [] as [usize; 0]);
}

/// A look guard gates the run and lets the row search report; badges alone measure a
/// report per candidate and neither gate nor run rows. Fails when badges enable the rows or a
/// guarded run carries badges.
#[test]
fn the_look_guard_runs_the_rows_and_badges_alone_do_not() {
    let anchored = anchored_options(&brilliant());
    // `with_look_mode(false)` removes a row search, so it is set after.
    let badged = OptimizeOptions {
        row_search: Some(RowSearch::DEFAULT),
        ..anchored.clone().with_look_mode(false)
    };
    let guarded = OptimizeOptions {
        row_search: Some(RowSearch { budget_share: 0.5 }),
        ..anchored.with_look_mode(true)
    };

    let (free, free_log) = logged(&badged, &config(20));
    let (kept, kept_log) = logged(&guarded, &config(20));

    assert_eq!(of_stage(&free_log, SearchStage::Rows), [] as [usize; 0]);
    assert!(!free.keep_look);
    assert!(
        !free.candidates.is_empty(),
        "premise: a deeper stone yields more"
    );
    assert!(free.candidates.iter().all(|c| c.look.is_some()));
    assert!(
        !of_stage(&kept_log, SearchStage::Rows).is_empty(),
        "{kept_log:?}"
    );
    assert!(kept.keep_look);
    assert!(
        !kept.candidates.is_empty(),
        "premise: the guarded run improves"
    );
    assert!(kept.candidates.iter().all(|c| c.look.is_none()));
}

/// The context gates on the look exactly when a guard is set, and reads badges exactly
/// when they are asked for without a guard. Fails on any other combination.
#[test]
fn the_context_gates_or_badges_the_look_never_both() {
    let rig = Rig::new(
        brilliant(),
        config(0),
        anchored_options(&brilliant()).with_look_mode(true),
    );
    assert!(rig.baseline.look.is_some(), "premise: a look was measured");
    let guard = rig.options.look_guard;
    for (with_guard, badges, gated, badged) in [
        (false, false, false, false),
        (false, true, false, true),
        (true, false, true, false),
        (true, true, true, false),
    ] {
        let options = OptimizeOptions {
            look_guard: guard.filter(|_| with_guard),
            look_badges: badges,
            ..rig.options.clone()
        };
        let ctx = search_context(
            &rig.design,
            &rig.material,
            &rig.config,
            &options,
            &rig.baseline,
            &rig.space,
            None,
        );
        assert_eq!(ctx.look_gate.is_some(), gated, "{with_guard} {badges}");
        assert_eq!(ctx.look_badges.is_some(), badged, "{with_guard} {badges}");
    }
}
