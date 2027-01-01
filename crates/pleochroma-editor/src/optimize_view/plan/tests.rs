//! Tests of Optimize's run plan: the fixtures, the objective and what may change; the range
//! table and button hint are in `eligibility`, the duration estimates in `estimates` and the
//! search knobs in `knobs`.

mod draft;
mod eligibility;
mod estimates;
mod knobs;

use super::*;
use crate::{
    EditorSession,
    optimize_view::{Toggle, parse_optimize_weights, range_bounds, test_support::tier},
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::optimize::{lively_pattern_term, lively_tile_term};
use pleochroma_cut_core::{
    CANONICAL_LIGHTING_PRESET, ConstraintTier, LookGuard, PreformSpec, ScheduleMeta, ToneGoal,
    meet_preservation::PreservationPolicy,
};

/// Every tier pinned, like a design fresh off the catalogue.
fn imported() -> Design {
    let mut design = EditorSession::fresh().design;
    design
        .tiers
        .push(tier("C1", 40.0, MeetConstraint::ScaleReference(0.6)));
    design
        .tiers
        .push(tier("P1", -41.0, MeetConstraint::ScaleReference(0.7)));
    design
        .tiers
        .push(tier("G", -90.0, MeetConstraint::ScaleReference(0.9)));
    design
}

/// One free pavilion tier next to a pinned crown tier.
fn adopted() -> Design {
    let mut design = EditorSession::fresh().design;
    design
        .tiers
        .push(tier("C1", 40.0, MeetConstraint::ScaleReference(0.6)));
    design
        .tiers
        .push(tier("P1", -41.0, MeetConstraint::MeetExisting));
    design
}

/// The boxes of the tab's default: the girdle kept and the polish on, the rest off.
fn default_toggles() -> Toggles {
    Toggles::NONE
        .with(Toggle::KeepGirdle, true)
        .with(Toggle::Polish, true)
}

fn form<'a>() -> RunForm<'a> {
    RunForm {
        preset_index: 0,
        weight_windowing: "1.0",
        weight_extinction: "1.0",
        weight_tilt_brilliance: "1.0",
        yield_weight: 0.0,
        tone: 0.0,
        weight_lively: 0.0,
        toggles: default_toggles(),
        budget_text: "200",
        starts: 1,
        seed_text: "0",
        candidates: DEFAULT_CANDIDATES,
        ranges: &[],
    }
}

fn plan(design: &Design, form: &RunForm<'_>) -> Result<RunPlan, String> {
    build_run_plan(design, form)
}

// --- the objective ---

#[test]
fn the_combo_lists_the_seven_presets_then_lively_then_custom() {
    assert_eq!(
        preset_labels(),
        vec![
            "Balanced",
            "Brilliance",
            "Low Windowing",
            "Low Extinction",
            "Keep Weight",
            "Lighten Dark Rough",
            "Intensify Pale Rough",
            "Lively",
            "Custom"
        ]
    );
    assert_eq!(preset_labels().len(), 9);
    assert_eq!(LIVELY_PRESET_INDEX, 7);
    assert_eq!(CUSTOM_PRESET_INDEX, 8);
    assert_eq!(preset_labels()[LIVELY_PRESET_INDEX], "Lively");
    assert_eq!(preset_labels()[CUSTOM_PRESET_INDEX], "Custom");
    assert!(preset_description(1).starts_with("Brilliance"));
    assert!(preset_description(LIVELY_PRESET_INDEX).starts_with("Lively"));
    assert!(preset_description(CUSTOM_PRESET_INDEX).starts_with("Custom"));
    assert!(preset_description(99).starts_with("Custom"));
}

#[test]
fn each_objective_has_a_hint_in_the_order_of_the_labels() {
    let labels = preset_labels();
    let hints = preset_hints();
    assert_eq!(hints.len(), labels.len());
    for (index, (label, hint)) in labels.into_iter().zip(hints).enumerate() {
        if index == LIVELY_PRESET_INDEX {
            assert_eq!(hint, pleochroma_cut_core::optimize::LIVELY_HINT);
        } else if index == CUSTOM_PRESET_INDEX {
            assert_eq!(hint, preset_description(CUSTOM_PRESET_INDEX));
        } else {
            assert!(hint.starts_with(&format!("{label}:")), "{label}: {hint}");
        }
    }
}

#[test]
fn an_app_without_lively_lists_the_presets_then_custom() {
    let old = preset_labels_without_lively();
    assert_eq!(old.len(), 8);
    assert_eq!(old[7], "Custom");
    assert!(!old.contains(&"Lively"));
    for (position, label) in old.iter().enumerate() {
        let index = preset_index_without_lively(position);
        assert_eq!(preset_labels()[index], *label);
    }
    assert_eq!(preset_index_without_lively(7), CUSTOM_PRESET_INDEX);
}

#[test]
fn a_preset_gives_its_weights_lively_the_balanced_ones_and_custom_gives_none() {
    for (index, preset) in ObjectivePreset::ALL.into_iter().enumerate() {
        assert_eq!(weights_for_preset(index), Some(preset.weights()));
    }
    assert_eq!(
        weights_for_preset(LIVELY_PRESET_INDEX),
        Some(ObjectivePreset::Balanced.weights())
    );
    assert_eq!(weights_for_preset(CUSTOM_PRESET_INDEX), None);
}

#[test]
fn lively_carries_the_pattern_term_and_nothing_else_does_unless_custom_has_a_weight() {
    let design = adopted();
    let lively = plan(
        &design,
        &RunForm {
            preset_index: LIVELY_PRESET_INDEX,
            weight_lively: 25.0,
            ..form()
        },
    )
    .expect("builds");
    assert_eq!(
        lively.options.pattern_term,
        lively_tile_term(),
        "the tile's weight is its own, whatever the slider holds"
    );
    assert_eq!(lively.config.weights, ObjectivePreset::Balanced.weights());

    let custom_off = plan(
        &design,
        &RunForm {
            preset_index: CUSTOM_PRESET_INDEX,
            weight_lively: 0.0,
            ..form()
        },
    )
    .expect("builds");
    assert_eq!(custom_off.options.pattern_term, None);

    let custom_on = plan(
        &design,
        &RunForm {
            preset_index: CUSTOM_PRESET_INDEX,
            weight_lively: 12.5,
            ..form()
        },
    )
    .expect("builds");
    assert_eq!(custom_on.options.pattern_term, lively_pattern_term(12.5));
    assert!(custom_on.options.pattern_term.is_some());

    for index in 0..LIVELY_PRESET_INDEX {
        let preset = plan(
            &design,
            &RunForm {
                preset_index: index,
                weight_lively: 25.0,
                ..form()
            },
        )
        .expect("builds");
        assert_eq!(preset.options.pattern_term, None, "preset {index}");
    }
}

#[test]
fn every_preset_can_be_the_start_of_a_custom_run() {
    for index in 0..CUSTOM_PRESET_INDEX {
        let weights = weights_for_preset(index).expect("a preset");
        let windowing = weights.windowing.to_string();
        let extinction = weights.extinction.to_string();
        let tilt = weights.tilt_brilliance.to_string();
        let run = plan(
            &adopted(),
            &RunForm {
                preset_index: CUSTOM_PRESET_INDEX,
                weight_windowing: &windowing,
                weight_extinction: &extinction,
                weight_tilt_brilliance: &tilt,
                yield_weight: weights.yield_weight,
                tone: crate::optimize_view::signed_tone(&weights),
                weight_lively: 0.0,
                ..form()
            },
        )
        .unwrap_or_else(|error| panic!("preset {index}: {error}"));
        let got = run.config.weights;
        assert_eq!(
            [
                got.windowing,
                got.extinction,
                got.tilt_brilliance,
                got.yield_weight,
                got.tone_weight
            ],
            [
                weights.windowing,
                weights.extinction,
                weights.tilt_brilliance,
                weights.yield_weight,
                weights.tone_weight
            ],
            "preset {index}"
        );
    }
}

#[test]
fn a_custom_run_on_lively_alone_is_a_plan_and_all_zero_is_not() {
    let alone = |weight_lively| {
        plan(
            &adopted(),
            &RunForm {
                preset_index: CUSTOM_PRESET_INDEX,
                weight_windowing: "0",
                weight_extinction: "0",
                weight_tilt_brilliance: "0",
                yield_weight: 0.0,
                tone: 0.0,
                weight_lively,
                ..form()
            },
        )
    };
    let run = alone(5.0).expect("the pattern alone is a run");
    assert_eq!(run.options.pattern_term, lively_pattern_term(5.0));
    assert!(run.options.pattern_term.is_some());
    let weights = run.config.weights;
    assert_eq!(
        [
            weights.windowing,
            weights.extinction,
            weights.tilt_brilliance,
            weights.yield_weight,
            weights.tone_weight
        ],
        [0.0; 5]
    );
    for none in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(
            alone(none),
            Err("At least one weight must be above zero.".to_string()),
            "lively {none}"
        );
    }
}

#[test]
fn a_preset_beats_the_weight_boxes_which_are_not_even_read() {
    let design = adopted();
    for (index, preset) in ObjectivePreset::ALL.into_iter().enumerate() {
        let run = plan(
            &design,
            &RunForm {
                preset_index: index,
                weight_windowing: "not a number",
                weight_extinction: "-3",
                weight_tilt_brilliance: "",
                yield_weight: 0.7,
                ..form()
            },
        )
        .expect("the preset needs no valid boxes");
        assert_eq!(run.config.weights, preset.weights());
    }
}

#[test]
fn custom_reads_the_boxes_and_the_slider_and_allows_arithmetic() {
    let design = adopted();
    let run = plan(
        &design,
        &RunForm {
            preset_index: CUSTOM_PRESET_INDEX,
            weight_windowing: "1 + 1",
            weight_extinction: "0.5",
            weight_tilt_brilliance: "4 / 2",
            yield_weight: 0.25,
            ..form()
        },
    )
    .expect("custom weights read");
    assert_eq!(
        run.config.weights,
        ObjectiveWeights {
            windowing: 2.0,
            extinction: 0.5,
            tilt_brilliance: 2.0,
            yield_weight: 0.25,
            ..ObjectiveWeights::default()
        }
    );
}

#[test]
fn custom_reads_the_signed_tone_slider() {
    let design = adopted();
    for (slider, weight, goal) in [
        (-2.0, 2.0, ToneGoal::Lighter),
        (3.0, 3.0, ToneGoal::Deeper),
        (0.0, 0.0, ToneGoal::Lighter),
    ] {
        let run = plan(
            &design,
            &RunForm {
                preset_index: CUSTOM_PRESET_INDEX,
                tone: slider,
                ..form()
            },
        )
        .expect("custom weights read");
        assert_eq!(run.config.weights.tone_weight, weight);
        assert_eq!(run.config.weights.tone_goal, goal);
    }
    let preset = plan(
        &design,
        &RunForm {
            preset_index: ObjectivePreset::IntensifyPale.index(),
            tone: -3.0,
            ..form()
        },
    )
    .expect("a preset needs no slider");
    assert_eq!(
        preset.config.weights,
        ObjectivePreset::IntensifyPale.weights()
    );
}

#[test]
fn custom_weights_that_cannot_be_read_are_refused_by_name() {
    let design = adopted();
    let error = plan(
        &design,
        &RunForm {
            preset_index: CUSTOM_PRESET_INDEX,
            weight_extinction: "-1",
            ..form()
        },
    )
    .unwrap_err();
    assert!(error.contains("Extinction"), "{error}");
    let error = plan(
        &design,
        &RunForm {
            preset_index: CUSTOM_PRESET_INDEX,
            weight_windowing: "1 +",
            ..form()
        },
    )
    .unwrap_err();
    assert!(error.contains("Windowing"), "{error}");
}

// --- what may change ---

#[test]
fn anchored_tiers_are_varied_by_default_only_when_nothing_else_is_free() {
    assert!(default_vary_anchored(&imported()));
    assert!(!default_vary_anchored(&adopted()));
    assert!(default_vary_anchored(&EditorSession::fresh().design));
}

#[test]
fn the_plan_carries_the_what_may_change_switches() {
    let design = round_brilliant();
    let run = plan(
        &design,
        &RunForm {
            toggles: default_toggles().with(Toggle::VaryAnchored, true),
            candidates: 4,
            ..form()
        },
    )
    .expect("builds");
    assert!(run.options.vary_anchored);
    assert_eq!(run.options.min_girdle_fraction, Some(0.5));
    assert_eq!(run.options.keep_candidates, 4);
    assert_eq!(run.options.candidate_separation_deg, Some(0.5));
    assert!(run.options.anchor_hinges.contains_key(&CROWN_MAIN));

    let run = plan(
        &design,
        &RunForm {
            toggles: default_toggles().with(Toggle::KeepGirdle, false),
            ..form()
        },
    )
    .expect("builds");
    assert!(!run.options.vary_anchored);
    assert_eq!(run.options.min_girdle_fraction, None);
}

#[test]
fn keep_look_maps_to_the_keep_look_options() {
    let design = imported();
    let on = plan(
        &design,
        &RunForm {
            toggles: default_toggles().with(Toggle::KeepLook, true),
            ..form()
        },
    )
    .expect("builds");
    assert_eq!(
        on.options.preservation_policy,
        PreservationPolicy::KEEP_LOOK
    );
    assert_eq!(on.options.look_guard, Some(LookGuard::DEFAULT));
    assert_eq!(
        on.options.row_search, None,
        "the tab never asks for the row search"
    );
    assert!(!on.options.look_badges);

    let off = plan(&design, &form()).expect("builds");
    assert_eq!(
        off.options.preservation_policy,
        PreservationPolicy::OPTIMIZE
    );
    assert_eq!(off.options.look_guard, None);
    assert_eq!(off.options.row_search, None);
    assert!(off.options.look_badges);
}

#[test]
fn a_free_plan_reports_the_look_of_each_candidate() {
    let design = adopted();
    let run = plan(&design, &form()).expect("builds");
    let expected = OptimizeOptions {
        vary_anchored: false,
        anchor_hinges: BTreeMap::new(),
        angle_bounds: range_bounds(&design, &OptimizeOptions::default(), &[])
            .expect("default ranges"),
        min_girdle_fraction: Some(DEFAULT_GIRDLE_FRACTION),
        min_girdle_thinnest_fraction: None,
        keep_candidates: DEFAULT_CANDIDATES,
        candidate_separation_deg: Some(0.5),
        shape_target: None,
        look_badges: true,
        ..OptimizeOptions::default()
    };
    assert_eq!(run.options, expected);
}

#[test]
fn the_number_of_candidates_stays_between_one_and_five() {
    let design = adopted();
    for (asked, kept) in [(0, 1), (1, 1), (3, 3), (5, 5), (9, 5)] {
        let run = plan(
            &design,
            &RunForm {
                candidates: asked,
                ..form()
            },
        )
        .expect("builds");
        assert_eq!(run.options.keep_candidates, kept);
    }
}

#[test]
fn every_movable_tier_gets_the_default_range_and_the_pinned_ones_wait_for_the_switch() {
    let design = round_brilliant();
    let off = plan(&design, &form()).expect("builds");
    assert!(off.options.angle_bounds.is_empty());
    assert_eq!(off.movable_tiers, 0);

    let on = plan(
        &design,
        &RunForm {
            toggles: default_toggles().with(Toggle::VaryAnchored, true),
            ..form()
        },
    )
    .expect("builds");
    let free = free_tier_indices_with(&design, &on.options);
    assert_eq!(on.movable_tiers, free.len());
    assert!(free.contains(&CROWN_MAIN) && free.contains(&PAVILION_MAIN));
    assert_eq!(on.options.angle_bounds.len(), free.len());
    for index in free {
        let angle = design.tiers[index].angle_deg;
        assert_eq!(on.options.angle_bounds[&index], (angle - 5.0, angle + 5.0));
    }
}

#[test]
fn the_movable_count_is_the_number_of_bounded_tiers() {
    let mut follower = adopted();
    follower
        .tiers
        .push(tier("P2", -36.0, MeetConstraint::MeetExisting));
    follower.ensure_tier_ids();
    let relation = follower.parse_relation("P1 - 5").expect("reads");
    let id = follower.tier_ids[2];
    follower.tier_relations.insert(id, relation);
    for (design, vary) in [(imported(), true), (adopted(), false), (follower, false)] {
        let run = plan(
            &design,
            &RunForm {
                toggles: default_toggles().with(Toggle::VaryAnchored, vary),
                ..form()
            },
        )
        .expect("builds");
        assert_eq!(run.movable_tiers, run.options.angle_bounds.len());
    }
}

#[test]
fn an_edited_range_replaces_the_default_and_a_bad_one_is_refused() {
    let design = adopted();
    let edited = [RangeInput {
        tier: 1,
        min_text: "40".to_string(),
        max_text: "41 + 2".to_string(),
    }];
    let run = plan(
        &design,
        &RunForm {
            ranges: &edited,
            ..form()
        },
    )
    .expect("builds");
    assert_eq!(run.options.angle_bounds.get(&1), Some(&(-43.0, -40.0)));

    let broken = [RangeInput {
        tier: 1,
        min_text: "x".to_string(),
        max_text: "41".to_string(),
    }];
    let error = plan(
        &design,
        &RunForm {
            ranges: &broken,
            ..form()
        },
    )
    .unwrap_err();
    assert!(error.contains("Angle range of tier #2 (P1)"), "{error}");
}

#[test]
fn a_driven_tier_gets_no_range_and_is_not_counted_as_movable() {
    let mut design = adopted();
    design
        .tiers
        .push(tier("P2", -36.0, MeetConstraint::MeetExisting));
    design.ensure_tier_ids();
    let relation = design.parse_relation("P1 - 5").expect("reads");
    let id = design.tier_ids[2];
    design.tier_relations.insert(id, relation);

    let run = plan(&design, &form()).expect("builds");
    assert_eq!(run.movable_tiers, 1);
    assert!(run.options.angle_bounds.contains_key(&1));
    assert!(!run.options.angle_bounds.contains_key(&2));
}

#[test]
fn the_hinges_keep_driven_tiers_and_follow_the_selection() {
    // A tier that follows a relation keeps its hinge: its depth stays free while its angle is
    // driven.
    let mut design = adopted();
    design
        .tiers
        .push(tier("P2", -36.0, MeetConstraint::ScaleReference(0.5)));
    design.ensure_tier_ids();
    let relation = design.parse_relation("P1 - 5").expect("reads");
    let id = design.tier_ids[2];
    design.tier_relations.insert(id, relation);
    let hinges: BTreeMap<usize, DVec3> = (0..3)
        .map(|index| (index, DVec3::new(index as f64, 0.0, 1.0)))
        .collect();

    let mut options = OptimizeOptions::default();
    fill_anchor_hinges(&mut options, &design, &hinges, None).expect("current tiers");
    assert_eq!(
        options.anchor_hinges.keys().copied().collect::<Vec<_>>(),
        vec![0, 1, 2]
    );

    let only = BTreeSet::from([1, 2]);
    fill_anchor_hinges(&mut options, &design, &hinges, Some(&only)).expect("current tiers");
    assert_eq!(
        options.anchor_hinges.keys().copied().collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_eq!(options.anchor_hinges[&1], DVec3::new(1.0, 0.0, 1.0));
}

/// The standard round brilliant: every tier pinned, a real closed stone.
fn round_brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// A design that cannot solve: it has no scale-reference anchor at all.
fn unsolvable() -> Design {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    design
        .tiers
        .push(tier("A", 30.0, MeetConstraint::MeetExisting));
    design
}

/// The tier positions of the round brilliant's Crown Main and Pavilion Main.
const CROWN_MAIN: usize = 2;
const PAVILION_MAIN: usize = 5;

#[test]
fn options_that_do_not_vary_anchored_tiers_are_left_alone_without_a_solve() {
    let mut options = OptimizeOptions::default();
    prepare_anchor_hinges(&round_brilliant(), &mut options, None).expect("nothing to do");
    assert_eq!(options, OptimizeOptions::default());

    // A design that cannot solve is no problem either: nothing is solved.
    let design = unsolvable();
    assert!(design.solve().is_err(), "premise: the design cannot solve");
    prepare_anchor_hinges(&design, &mut options, None).expect("nothing to do");
    assert_eq!(options, OptimizeOptions::default());
}

#[test]
fn varying_anchored_tiers_measures_a_hinge_for_the_tiers_or_only_the_selected_ones() {
    let design = round_brilliant();
    let mut options = OptimizeOptions {
        vary_anchored: true,
        ..OptimizeOptions::default()
    };
    prepare_anchor_hinges(&design, &mut options, None).expect("the design solves");
    assert!(options.anchor_hinges.contains_key(&CROWN_MAIN));
    assert!(options.anchor_hinges.contains_key(&PAVILION_MAIN));
    assert!(
        options
            .anchor_hinges
            .keys()
            .all(|&index| index < design.tiers.len())
    );

    let only = BTreeSet::from([PAVILION_MAIN]);
    let mut limited = OptimizeOptions {
        vary_anchored: true,
        ..OptimizeOptions::default()
    };
    prepare_anchor_hinges(&design, &mut limited, Some(&only)).expect("the design solves");
    assert_eq!(
        limited.anchor_hinges.keys().copied().collect::<Vec<_>>(),
        vec![PAVILION_MAIN]
    );
}

#[test]
fn a_solve_the_caller_already_has_gives_the_same_hinges() {
    let design = round_brilliant();
    let solved = design.solve().expect("the design solves");
    let mut measured = OptimizeOptions::default();
    measure_anchor_hinges(&mut measured, &design, &solved, None).expect("valid hinges");
    let mut prepared = OptimizeOptions {
        vary_anchored: true,
        ..OptimizeOptions::default()
    };
    prepare_anchor_hinges(&design, &mut prepared, None).expect("the design solves");
    assert_eq!(measured.anchor_hinges, prepared.anchor_hinges);
    assert!(!measured.anchor_hinges.is_empty());
}

#[test]
fn measured_hinges_need_a_usable_solve() {
    let design = round_brilliant();
    let mut solved = design.solve().expect("the design solves");
    assert_eq!(
        measured_hinges(&design, &solved),
        Ok(tier_hinge_points(&design, &solved))
    );
    solved[5].strategy = pleochroma::geometry::meet_solver::SolveStrategy::Failed;
    assert_eq!(
        measured_hinges(&design, &solved),
        Err("Solve every tier before measuring the hinges.".to_owned())
    );
}

#[test]
fn a_design_that_does_not_solve_is_refused_when_hinges_are_needed() {
    let mut options = OptimizeOptions {
        vary_anchored: true,
        ..OptimizeOptions::default()
    };
    assert!(prepare_anchor_hinges(&unsolvable(), &mut options, None).is_err());
    assert!(options.anchor_hinges.is_empty());
}
