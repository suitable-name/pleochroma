//! The range table, submitted options and button describe the same search.

use super::*;
use crate::{
    optimize_view::{RangeRow, range_rows},
    test_support::{LOWER_GIRDLE, brilliant_session, with_target},
};
use pleochroma_cut_core::TierTarget;

fn check_run(design: &Design, run: &RunPlan, expected: &[usize], hint: &str) {
    assert_eq!(run.config.lighting, CANONICAL_LIGHTING_PRESET);
    let free = free_tier_indices_with(design, &run.options);
    assert_eq!(free, expected);
    let rows = range_rows(design, &run.options).expect("current tiers");
    let editable: Vec<_> = rows
        .iter()
        .filter(|row| !row.driven)
        .map(|row| row.tier)
        .collect();
    assert_eq!(editable, free);
    assert_eq!(
        run.options.angle_bounds.keys().copied().collect::<Vec<_>>(),
        free
    );
    assert_eq!(run.movable_tiers, free.len());
    assert_eq!(
        optimize_availability(design, 200, &run.options),
        (!free.is_empty(), hint.to_string())
    );
}

const ONE_FREE: &str = "Optimize can vary 1 tier angle. Every try is rated under the grading tray, whatever light the viewport shows, so its figures can differ from the live view: it scores windowing, extinction and tilt brilliance, plus tone when selected. The search shares its 200-evaluation budget across starting arrangements and can be cancelled.";
const ONE_PINNED: &str = "Optimize can vary 1 tier angle. One pinned tier turns about its hinge near the girdle. Every try is rated under the grading tray, whatever light the viewport shows, so its figures can differ from the live view: it scores windowing, extinction and tilt brilliance, plus tone when selected. The search shares its 200-evaluation budget across starting arrangements and can be cancelled.";
const MIXED: &str = "Optimize can vary 2 tier angles. One pinned tier turns about its hinge near the girdle. Every try is rated under the grading tray, whatever light the viewport shows, so its figures can differ from the live view: it scores windowing, extinction and tilt brilliance, plus tone when selected. The search shares its 200-evaluation budget across starting arrangements and can be cancelled.";
const NONE: &str = "No independent tier angle can change with these settings.";
const NO_SELECTION: &str = "Only Selected Tiers is ticked and no tier is selected. Select tiers in the tier table, or untick it.";
const INELIGIBLE: &str =
    "None of the selected tiers can change. Select another tier, or untick Only Selected Tiers.";

fn selected(design: &Design, vary: bool, selection: &[usize], ranges: &[RangeInput]) -> RunPlan {
    build_run_plan_for(
        design,
        &RunForm {
            toggles: default_toggles().with(Toggle::VaryAnchored, vary),
            ranges,
            ..form()
        },
        Some(&selection.iter().copied().collect()),
    )
    .expect("the selected run prepares")
}

#[test]
fn a_design_with_free_tiers_is_available_either_way() {
    let mut session = brilliant_session();
    let corner = crate::test_support::girdle_main_corner(&session);
    session
        .pick_meet_corner(LOWER_GIRDLE, &corner)
        .expect("a cuttable corner")
        .expect("the pinned lower girdle now meets the selected corner");
    let design = session.design;
    let both = [CROWN_MAIN, LOWER_GIRDLE];
    let off = selected(&design, false, &both, &[]);
    check_run(&design, &off, &[LOWER_GIRDLE], ONE_FREE);
    let on = selected(&design, true, &both, &[]);
    check_run(&design, &on, &both, MIXED);

    let invalid = RangeInput {
        tier: LOWER_GIRDLE,
        ..RangeInput::default()
    };
    let only_anchor = selected(&design, true, &[CROWN_MAIN], &[invalid]);
    check_run(&design, &only_anchor, &[CROWN_MAIN], ONE_PINNED);
    assert_eq!(
        only_anchor.options.only_tiers,
        Some(BTreeSet::from([CROWN_MAIN]))
    );
    // An empty selection restricts to no tier and says so. The sentence names
    // the empty selection, not the settings.
    let empty = selected(&design, false, &[], &[]);
    check_run(&design, &empty, &[], NO_SELECTION);
}

/// "Only Selected Tiers" off is every tier, on is the selection, also an empty one.
/// Fails when an empty selection is read as unrestricted.
#[test]
fn an_empty_selection_stays_a_restriction() {
    let none = BTreeSet::new();
    assert_eq!(selected_scope(false, &BTreeSet::from([1])), None);
    assert_eq!(selected_scope(true, &none), Some(none.clone()));
    assert_eq!(
        selected_scope(true, &BTreeSet::from([1])),
        Some(BTreeSet::from([1]))
    );
}

#[test]
fn a_fully_pinned_design_is_available_once_anchored_tiers_may_vary() {
    let design = round_brilliant();
    let off = plan(&design, &form()).expect("no hinges needed");
    check_run(
        &design,
        &off,
        &[],
        "Every available angle is pinned. Turn on \"Vary Anchored Tiers\", or adopt a meet.",
    );
    let input = RangeInput {
        tier: PAVILION_MAIN,
        min_text: "15".to_string(),
        max_text: "70".to_string(),
    };
    let on = selected(&design, true, &[PAVILION_MAIN], &[input]);
    check_run(&design, &on, &[PAVILION_MAIN], ONE_PINNED);
    assert_eq!(on.options.angle_bounds[&PAVILION_MAIN], (-70.0, -15.0));
}

#[test]
fn the_hint_says_runs_are_rated_under_the_grading_tray() {
    let (available, hint) = optimize_availability(&adopted(), 200, &OptimizeOptions::default());
    assert!(available, "{hint}");
    assert!(
        hint.contains("rated under the grading tray, whatever light the viewport shows"),
        "{hint}"
    );
    assert!(!hint.contains("re-run"), "{hint}");
}

#[test]
fn a_design_without_tiers_says_there_is_no_tier_to_turn() {
    let design = EditorSession::fresh().design;
    let options = OptimizeOptions {
        vary_anchored: true,
        ..OptimizeOptions::default()
    };
    let (available, hint) = optimize_availability(&design, 800, &options);
    assert!(!available);
    assert_eq!(hint, NONE);
    assert!(!hint.contains("pinned"), "{hint}");
    assert!(!hint.contains("turn on"), "{hint}");
}

#[test]
fn a_design_with_nothing_that_can_move_is_unavailable_even_with_the_switch_on() {
    let mut design = EditorSession::fresh().design;
    design
        .tiers
        .push(tier("G", -90.0, MeetConstraint::ScaleReference(0.9)));
    let options = OptimizeOptions {
        vary_anchored: true,
        ..OptimizeOptions::default()
    };
    assert_eq!(
        optimize_availability(&design, 200, &options),
        (false, NONE.to_string())
    );
}

#[test]
fn absent_hinges_remove_existing_bounds_and_do_not_offer_an_angle() {
    let design = round_brilliant();
    let mut options = selected(&design, true, &[PAVILION_MAIN], &[]).options;
    assert_eq!(
        estimated_movable_tiers(&design, true, options.only_tiers.as_ref()),
        1
    );
    options.anchor_hinges.clear();
    assert!(
        optimize_availability(&design, 200, &options)
            .1
            .contains("usable hinge")
    );
    fill_anchor_hinges(&mut options, &design, &BTreeMap::new(), None).expect("current tiers");
    assert_eq!(free_tier_indices_with(&design, &options), [] as [usize; 0]);
    assert!(options.angle_bounds.is_empty());
    assert_eq!(
        range_rows(&design, &options).expect("current tiers"),
        [] as [RangeRow; 0]
    );
    assert_eq!(
        optimize_availability(&design, 200, &options),
        (
            false,
            "No pinned tier has a usable hinge. Choose another tier or edit a meet.".to_string()
        )
    );
}

#[test]
fn a_target_tier_with_the_switch_off_asks_to_tick_it() {
    let mut session = brilliant_session();
    let mut stale = selected(&session.design, true, &[PAVILION_MAIN], &[]).options;
    assert!(stale.anchor_hinges.contains_key(&PAVILION_MAIN));
    with_target(&mut session, PAVILION_MAIN, TierTarget::DepthMm(1.0));
    let design = &session.design;
    let input = RangeInput {
        tier: PAVILION_MAIN,
        min_text: "40".into(),
        max_text: "43".into(),
    };
    let off = selected(design, false, &[PAVILION_MAIN], &[]);
    check_run(
        design,
        &off,
        &[],
        "Tick Vary Anchored Tiers to turn a tier while keeping its depth target.",
    );
    let on = selected(design, true, &[PAVILION_MAIN], &[input]);
    assert!(on.options.anchor_hinges.is_empty());
    assert_eq!(on.movable_tiers, 1);
    assert_eq!(
        on.options.angle_bounds,
        BTreeMap::from([(PAVILION_MAIN, (-43.0, -40.0))])
    );

    for vary in [false, true] {
        let expected = if vary {
            vec![PAVILION_MAIN]
        } else {
            Vec::new()
        };
        stale.vary_anchored = vary;
        let prepared = if vary { &on.options } else { &off.options };
        for options in [prepared, &stale] {
            assert_eq!(
                estimated_movable_tiers(design, vary, options.only_tiers.as_ref()),
                expected.len()
            );
            assert_eq!(free_tier_indices_with(design, options), expected);
            let rows = range_rows(design, options).expect("current tiers");
            assert_eq!(
                rows.iter().map(|row| row.tier).collect::<Vec<_>>(),
                expected
            );
            let bounds = range_bounds(design, options, &[]).expect("defaults");
            assert_eq!(bounds.keys().copied().collect::<Vec<_>>(), expected);
            let (available, hint) = optimize_availability(design, 200, options);
            assert_eq!(available, vary);
            if vary {
                assert!(rows[0].keeps_target && rows[0].movable());
                assert_eq!(bounds[&PAVILION_MAIN], (-46.0, -36.0));
                assert!(hint.starts_with("Turns 1 tier by angle only and keeps its depth target."));
                assert!(!hint.contains("hinge"));
            } else {
                assert!(hint.contains("Tick Vary Anchored Tiers"));
            }
        }
    }
}

#[test]
fn preparing_hinges_again_does_not_unlock_a_fixed_target_angle() {
    let mut session = brilliant_session();
    with_target(&mut session, PAVILION_MAIN, TierTarget::DepthMm(1.0));
    let design = &session.design;
    let input = RangeInput {
        tier: PAVILION_MAIN,
        min_text: "41".into(),
        max_text: "41".into(),
    };
    let mut run = selected(design, true, &[PAVILION_MAIN], &[input]);
    assert_eq!(run.movable_tiers, 0);
    prepare_anchor_hinges(design, &mut run.options, None).expect("target resolves");
    assert_eq!(run.options.angle_bounds[&PAVILION_MAIN], (-41.0, -41.0));
    assert_eq!(
        free_tier_indices_with(design, &run.options),
        [] as [usize; 0]
    );
    assert!(!optimize_availability(design, 200, &run.options).0);
}

#[test]
fn the_table_lists_exactly_the_tiers_the_search_varies() {
    let mut session = brilliant_session();
    // Reproduce the original 0.67 mast at the fixture's 6.5 mm width.
    with_target(
        &mut session,
        PAVILION_MAIN,
        TierTarget::DepthMm(0.67 * 6.5 / 2.0),
    );
    let design = &session.design;
    let mut run = build_run_plan(
        design,
        &RunForm {
            toggles: default_toggles().with(Toggle::VaryAnchored, true),
            ..form()
        },
    )
    .expect("the run prepares");
    prepare_anchor_hinges(design, &mut run.options, None).expect("the design solves");
    let search: BTreeSet<usize> = free_tier_indices_with(design, &run.options)
        .into_iter()
        .collect();
    let table: BTreeSet<usize> = range_rows(design, &run.options)
        .expect("current tiers")
        .into_iter()
        .filter(|row| !row.driven)
        .map(|row| row.tier)
        .collect();
    let expected = BTreeSet::from([1, CROWN_MAIN, 3, PAVILION_MAIN, LOWER_GIRDLE]);
    assert_eq!(table, expected);
    assert_eq!(search, expected);
    assert_eq!(run.movable_tiers, 5);
    assert_eq!(
        run.options
            .angle_bounds
            .keys()
            .copied()
            .collect::<BTreeSet<_>>(),
        expected
    );
    assert!(!run.options.anchor_hinges.contains_key(&PAVILION_MAIN));
}

#[test]
fn a_driven_angle_stays_read_only_even_when_selected() {
    let mut design = round_brilliant();
    design.ensure_tier_ids();
    let relation = design
        .parse_relation("[Pavilion Main] + 1.5")
        .expect("reads");
    design
        .tier_relations
        .insert(design.tier_ids[LOWER_GIRDLE], relation);
    let invalid = RangeInput {
        tier: LOWER_GIRDLE,
        ..RangeInput::default()
    };
    for vary in [false, true] {
        let run = selected(
            &design,
            vary,
            &[LOWER_GIRDLE],
            std::slice::from_ref(&invalid),
        );
        check_run(&design, &run, &[], INELIGIBLE);
        let rows = range_rows(&design, &run.options).expect("current tiers");
        assert_eq!(rows.len(), 1);
        assert!(rows[0].driven);
        assert_eq!(rows[0].tier, LOWER_GIRDLE);
    }
}

/// The design, whether anchored tiers may vary, the selected tiers, the typed ranges and
/// whether the run form reads.
type ReadRow<'a> = (
    &'a Design,
    bool,
    Option<&'a BTreeSet<usize>>,
    &'a [RangeInput],
    bool,
);

#[test]
fn an_unreadable_range_is_named_before_anything_is_solved() {
    let design = round_brilliant();
    let bad = [RangeInput {
        tier: PAVILION_MAIN,
        min_text: "abc".into(),
        max_text: "43".into(),
    }];
    let good = [RangeInput {
        tier: PAVILION_MAIN,
        min_text: "40".into(),
        max_text: "43".into(),
    }];
    let mut driven = design.clone();
    driven.ensure_tier_ids();
    let relation = driven
        .parse_relation("[Crown Main] + 6.5")
        .expect("reads");
    driven
        .tier_relations
        .insert(driven.tier_ids[PAVILION_MAIN], relation);

    let solved = design.solve().expect("the design solves");
    let mut options = OptimizeOptions {
        vary_anchored: true,
        ..OptimizeOptions::default()
    };
    measure_anchor_hinges(&mut options, &design, &solved, None).expect("hinges");
    let after_the_solve = range_bounds(&design, &options, &bad).expect_err("unreadable");

    let pavilion = BTreeSet::from([PAVILION_MAIN]);
    let crown = BTreeSet::from([CROWN_MAIN]);
    let rows: [ReadRow<'_>; 7] = [
        (&design, true, None, &bad, false),
        (&design, true, Some(&pavilion), &bad, false),
        (&design, true, Some(&crown), &bad, true),
        (&design, false, None, &bad, true),
        (&driven, true, None, &bad, true),
        (&design, true, None, &good, true),
        (&design, true, None, &[], true),
    ];
    for (row, (design, vary, only, ranges, accepted)) in rows.into_iter().enumerate() {
        let read = read_run_form(
            design,
            &RunForm {
                toggles: default_toggles().with(Toggle::VaryAnchored, vary),
                ranges,
                ..form()
            },
            only,
        );
        if accepted {
            assert!(read.is_ok(), "row {row}: {read:?}");
            continue;
        }
        let error = read.expect_err("refused");
        assert!(
            error.starts_with("Angle range of tier #6 (Pavilion Main): "),
            "row {row}: {error}"
        );
        assert!(error.contains("Minimum angle"), "row {row}: {error}");
        assert_eq!(error, after_the_solve, "row {row}");
    }
}

#[test]
fn a_stale_selection_is_refused_before_preparation() {
    let design = adopted();
    let missing = BTreeSet::from([1, usize::MAX]);
    let error = build_run_plan_for(&design, &form(), Some(&missing)).expect_err("missing tier");
    assert_eq!(
        error,
        "A selected tier is missing. Select tiers from the current design."
    );
    assert_eq!(estimated_movable_tiers(&design, true, Some(&missing)), 0);
    let mut existing = plan(&design, &form()).expect("valid run").options;
    let before = existing.clone();
    let result = fill_anchor_hinges(&mut existing, &design, &BTreeMap::new(), Some(&missing));
    assert_eq!(result, Err(error.clone()));
    assert_eq!(existing, before);
    let options = OptimizeOptions {
        only_tiers: Some(missing),
        ..OptimizeOptions::default()
    };
    assert_eq!(range_rows(&design, &options), Err(error.clone()));
    assert_eq!(range_bounds(&design, &options, &[]), Err(error.clone()));
    assert_eq!(
        optimize_availability(&design, 200, &options),
        (false, error)
    );
}

#[test]
fn disabling_anchored_variation_clears_the_previous_hinges_and_bounds() {
    let design = round_brilliant();
    let mut options = selected(&design, true, &[PAVILION_MAIN], &[]).options;
    assert!(!options.anchor_hinges.is_empty() && !options.angle_bounds.is_empty());
    options.vary_anchored = false;
    prepare_anchor_hinges(&design, &mut options, None).expect("no solve needed");
    assert!(options.anchor_hinges.is_empty());
    assert!(options.angle_bounds.is_empty());
    assert_eq!(free_tier_indices_with(&design, &options), [] as [usize; 0]);
}

#[test]
fn invalid_masts_never_supply_hinges() {
    let design = round_brilliant();
    let mut solved = design.solve().expect("real masts");
    solved[PAVILION_MAIN].strategy = pleochroma::geometry::meet_solver::SolveStrategy::Failed;
    let mut options = OptimizeOptions::default();
    let error =
        measure_anchor_hinges(&mut options, &design, &solved, None).expect_err("failed tier");
    assert_eq!(error, "Solve every tier before measuring the hinges.");
    assert_eq!(options, OptimizeOptions::default());
}
