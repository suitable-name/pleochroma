//! Tests of the plain types of `explore`: the budgets, the run request and its
//! switches, the family and detector tables, and the registry of built-in moves.

use crate::explore::{
    moves::builtin_moves,
    types::{
        BudgetPreset, ExploreBudget, ExploreConfig, ExploreHooks, ExploreOptions, FamilyTried,
        GateFailureKind, MAX_STEPS, MoveFamily, MoveParams, NotTried, RefineScope, Switch,
        Switches, TableUpFigures, TriedSummary, WeaknessKind,
    },
};
use pleochroma::{
    color::metrics::{GemOpticalMetrics, PATHS_TILT_RATING_DEFAULT_DEG},
    observation::{ObservationReason, ObservationStatus},
};
use std::collections::BTreeSet;

/// The three presets carry the numbers of the budget table.
#[test]
fn the_budgets_have_their_stated_values() {
    let quick = ExploreBudget::quick();
    assert_eq!(
        (
            quick.families,
            quick.seeds_per_family,
            quick.keep_per_family,
            quick.refine_evaluations,
            quick.gate_checks
        ),
        (6, 8, 1, 0, 48)
    );
    assert_eq!(
        (
            quick.screening_units,
            quick.refinement_units,
            quick.refinement_solves,
            quick.final_scoring_units
        ),
        (670, 0, 0, 2_030)
    );
    assert_eq!((quick.total_units, quick.total_units_wide), (3_000, 6_400));

    let standard = ExploreBudget::standard();
    assert_eq!(
        (
            standard.families,
            standard.seeds_per_family,
            standard.keep_per_family,
            standard.refine_evaluations,
            standard.gate_checks
        ),
        (12, 20, 2, 60, 288)
    );
    assert_eq!(
        (
            standard.screening_units,
            standard.refinement_units,
            standard.refinement_solves,
            standard.final_scoring_units
        ),
        (3_360, 26_880, 1_920, 10_140)
    );
    assert_eq!(
        (standard.total_units, standard.total_units_wide),
        (87_000, 107_000)
    );

    let thorough = ExploreBudget::thorough();
    assert_eq!(
        (
            thorough.families,
            thorough.seeds_per_family,
            thorough.keep_per_family,
            thorough.refine_evaluations,
            thorough.gate_checks
        ),
        (12, 40, 3, 150, 552)
    );
    assert_eq!(
        (
            thorough.screening_units,
            thorough.refinement_units,
            thorough.refinement_solves,
            thorough.final_scoring_units
        ),
        (6_720, 90_720, 6_480, 16_224)
    );
    assert_eq!(
        (thorough.total_units, thorough.total_units_wide),
        (298_000, 331_000)
    );
    assert_eq!(BudgetPreset::Quick.budget(), quick);
    assert_eq!(BudgetPreset::Standard.budget(), standard);
    assert_eq!(BudgetPreset::Thorough.budget(), thorough);
}

/// The estimate of a run follows the range it rates the tilt over.
#[test]
fn the_total_units_follow_the_rating_range() {
    let standard = ExploreBudget::standard();
    assert_eq!(standard.total_units_for(30), 87_000);
    assert_eq!(standard.total_units_for(90), 107_000);
}

/// The probe, scope, step and carry numbers of the three presets; Quick stays a single move.
#[test]
fn the_presets_carry_the_depth_numbers() {
    let quick = ExploreBudget::quick();
    assert_eq!(
        (
            quick.probe_per_family,
            quick.probe_evaluations,
            quick.refine_scope,
            quick.steps
        ),
        (0, 0, RefineScope::Seed, 1)
    );
    assert_eq!(quick.carry, [0, 0, 0, 0]);
    assert_eq!(
        (
            quick.later_seeds_per_family,
            quick.later_probe_per_design,
            quick.later_keep_per_design
        ),
        (0, 0, 0)
    );

    let standard = ExploreBudget::standard();
    assert_eq!(
        (
            standard.probe_per_family,
            standard.probe_evaluations,
            standard.refine_scope,
            standard.steps
        ),
        (4, 20, RefineScope::Blocks, 3)
    );
    assert_eq!(standard.carry, [6, 4, 0, 0]);
    assert_eq!(
        (
            standard.later_seeds_per_family,
            standard.later_probe_per_design,
            standard.later_keep_per_design
        ),
        (8, 6, 2)
    );

    let thorough = ExploreBudget::thorough();
    assert_eq!(
        (
            thorough.probe_per_family,
            thorough.probe_evaluations,
            thorough.refine_scope,
            thorough.steps
        ),
        (6, 30, RefineScope::Blocks, 5)
    );
    assert_eq!(thorough.carry, [8, 6, 4, 2]);
    assert_eq!(
        (
            thorough.later_seeds_per_family,
            thorough.later_probe_per_design,
            thorough.later_keep_per_design
        ),
        (12, 8, 2)
    );
    assert_eq!(MAX_STEPS, 5);
}

/// The solves of step 1 are the probes plus the rest of each kept seed, and the units follow.
#[test]
fn the_refinement_solves_are_the_probes_and_the_rest() {
    for budget in [
        ExploreBudget::quick(),
        ExploreBudget::standard(),
        ExploreBudget::thorough(),
    ] {
        let finish = budget.refine_evaluations - budget.probe_evaluations;
        let solves = budget.families * budget.probe_per_family * budget.probe_evaluations
            + budget.families * budget.keep_per_family * finish;
        assert_eq!(budget.refinement_solves as usize, solves);
        assert_eq!(budget.refinement_units, budget.refinement_solves * 14);
    }
}

/// The formula prices every step; the numbers are worked out by hand in the comments.
#[test]
fn the_estimate_prices_every_step() {
    // Standard: step 1 is 324 + 3,360 + 26,880 + 672 = 31,236; each of the 10 carried designs
    // expands for 4,214 and takes a full score of 338; the 30 finalists cost 10,140.
    let standard = ExploreBudget::standard();
    assert_eq!(standard.estimated_units(30), 86_896);
    assert_eq!(standard.estimated_units(90), 106_699);
    // Thorough: step 1 is 98,772; each of the 20 carried designs expands for 8,806.
    let thorough = ExploreBudget::thorough();
    assert_eq!(thorough.estimated_units(30), 297_876);
    assert_eq!(thorough.estimated_units(90), 331_203);
    // Quick: base 324, 48 screenings, 6 kept seeds tested twice, 6 finalists.
    let quick = ExploreBudget::quick();
    assert_eq!(quick.estimated_units(30), 3_192);
    assert_eq!(quick.estimated_units(90), 6_573);
    assert!(
        standard.with_steps(1).estimated_units(30) < standard.estimated_units(30),
        "one step costs less than three"
    );
}

/// The stored totals are the formula rounded: within 5 % for Standard and Thorough. Quick keeps
/// its earlier numbers, which never counted the base screening and the cutting-error test of its
/// kept seeds, so it is held to 7 %.
#[test]
fn the_stored_totals_follow_the_formula() {
    let within = |stored: u32, formula: u32, percent: u32| {
        stored.abs_diff(formula) * 100 <= formula * percent
    };
    for (budget, percent) in [
        (ExploreBudget::quick(), 7),
        (ExploreBudget::standard(), 5),
        (ExploreBudget::thorough(), 5),
    ] {
        assert!(
            within(budget.total_units, budget.estimated_units(30), percent),
            "{budget:?} at 30"
        );
        assert!(
            within(budget.total_units_wide, budget.estimated_units(90), percent),
            "{budget:?} at 90"
        );
    }
}

/// `with_steps` keeps 1 to 5 steps and continues the shrink of the carry.
#[test]
fn with_steps_shrinks_the_carry() {
    let standard = ExploreBudget::standard();
    assert_eq!(standard.with_steps(5).carry, [6, 4, 2, 2]);
    assert_eq!(standard.with_steps(5).steps, 5);
    assert_eq!(standard.with_steps(1).carry, [0, 0, 0, 0]);
    assert_eq!(standard.with_steps(2).carry, [6, 0, 0, 0]);
    assert_eq!(standard.with_steps(0).steps, 1);
    assert_eq!(standard.with_steps(9).steps, MAX_STEPS);

    let quick = ExploreBudget::quick().with_steps(3);
    assert_eq!(quick.carry, [6, 4, 0, 0]);
    assert_eq!(
        (
            quick.steps,
            quick.later_seeds_per_family,
            quick.later_probe_per_design,
            quick.later_keep_per_design
        ),
        (3, 8, 6, 2)
    );
    assert_eq!(quick.refine_evaluations, 0, "only the depth changes");

    let thorough = ExploreBudget::thorough();
    assert_eq!(thorough.with_steps(2).carry, [8, 0, 0, 0]);
    assert_eq!(thorough.with_steps(4).carry, [8, 6, 4, 0]);
}

/// A preset asked for its own depth comes back unchanged, totals included; another depth moves
/// the totals to the formula's value rounded to 1,000.
#[test]
fn with_steps_keeps_the_totals_in_step() {
    assert_eq!(ExploreBudget::quick().with_steps(1), ExploreBudget::quick());
    assert_eq!(
        ExploreBudget::standard().with_steps(3),
        ExploreBudget::standard()
    );
    assert_eq!(
        ExploreBudget::thorough().with_steps(5),
        ExploreBudget::thorough()
    );
    let deeper = ExploreBudget::standard().with_steps(5);
    assert!(deeper.total_units > ExploreBudget::standard().total_units);
    assert_eq!(deeper.total_units % 1_000, 0);
    assert!(deeper.total_units.abs_diff(deeper.estimated_units(30)) <= 500);
    assert!(deeper.total_units_wide.abs_diff(deeper.estimated_units(90)) <= 500);
}

/// The step record and the new counters start empty.
#[test]
fn the_new_records_start_empty() {
    assert_eq!(FamilyTried::tried(MoveFamily::Culet).same_as_earlier, 0);
    assert_eq!(
        FamilyTried::skipped(MoveFamily::Girdle, NotTried::OptionOff).same_as_earlier,
        0
    );
    assert!(RefineScope::Seed < RefineScope::Blocks);
    assert!(RefineScope::Blocks < RefineScope::Stone);
}

/// A request rates the tilt over 30 degrees unless 90 is asked for, and keeps its path count inside
/// its limits.
#[test]
fn a_request_has_the_stated_defaults() {
    let config = ExploreConfig::default();
    assert_eq!(config, ExploreConfig::standard(0));
    assert_eq!(config.tilt_rating_range_deg, PATHS_TILT_RATING_DEFAULT_DEG);
    assert_eq!(config.tilt_rating_range_deg, 30);
    assert_eq!(config.max_paths, 8);
    assert_eq!(config.max_lanes, None);
    assert_eq!(ExploreConfig::quick(5).budget, ExploreBudget::quick());
    assert_eq!(ExploreConfig::thorough(5).seed, 5);
    assert_eq!(config.with_tilt_rating_range(90).tilt_rating_range_deg, 90);
    assert_eq!(config.with_tilt_rating_range(45).tilt_rating_range_deg, 30);
    assert_eq!(config.with_max_paths(0).max_paths, 1);
    assert_eq!(config.with_max_paths(3).max_paths, 3);
    assert_eq!(config.with_max_paths(99).max_paths, 10);
}

/// The families and the detectors are numbered in the order of their codes.
#[test]
fn families_and_detectors_stand_in_the_order_of_their_codes() {
    for (at, family) in MoveFamily::ALL.into_iter().enumerate() {
        assert_eq!(family.index(), at);
        assert_eq!(family.code(), format!("M{}", at + 1));
    }
    for (at, kind) in WeaknessKind::ALL.into_iter().enumerate() {
        assert_eq!(kind.index(), at);
        assert_eq!(kind.code(), format!("S{}", at + 1));
    }
    let controls: Vec<MoveFamily> = MoveFamily::ALL
        .into_iter()
        .filter(|family| family.is_control())
        .collect();
    assert_eq!(
        controls,
        vec![MoveFamily::Crown, MoveFamily::Pavilion, MoveFamily::Pair]
    );
    assert!(MoveFamily::Girdle.changes_outline());
    assert!(!MoveFamily::Culet.changes_outline());
}

/// The registry lists the twelve built-in moves in the order of the families.
#[test]
fn the_registry_is_in_family_order() {
    let moves = builtin_moves();
    assert_eq!(moves.len(), MoveFamily::ALL.len());
    for (held, family) in moves.iter().zip(MoveFamily::ALL) {
        assert_eq!(held.family(), family);
    }
}

/// The switches of the run form decide which families are tried.
#[test]
fn the_options_decide_which_families_are_allowed() {
    let options = ExploreOptions::default();
    assert!(options.allows(MoveFamily::Culet));
    assert!(options.allows(MoveFamily::Crown));
    assert!(
        !options.allows(MoveFamily::Girdle),
        "Keep the Outline is on"
    );

    let free = ExploreOptions {
        switches: Switches::ALL_ON
            .with(Switch::KeepOutline, false)
            .with(Switch::RemoveOrMerge, false),
        ..ExploreOptions::default()
    };
    assert!(free.allows(MoveFamily::Girdle));
    assert!(!free.allows(MoveFamily::Merge));
    assert!(!free.allows(MoveFamily::Remove));

    let only = ExploreOptions {
        families: Some(BTreeSet::from([MoveFamily::Table])),
        ..ExploreOptions::default()
    };
    assert!(only.allows(MoveFamily::Table));
    assert!(!only.allows(MoveFamily::Crown));
    assert!(only.gate_rules().keep_meet_points);
}

/// The tried summary counts the families that applied and emitted a seed, not the constant twelve.
#[test]
fn the_tried_summary_counts_what_was_tried() {
    let mut culet = FamilyTried::tried(MoveFamily::Culet);
    culet.seeds = 9;
    culet.gate_failures.insert(GateFailureKind::OffGear, 2);
    culet
        .gate_failures
        .insert(GateFailureKind::MoreFloatingTiers, 3);
    let tried_without_seeds = FamilyTried::tried(MoveFamily::Split);
    let skipped = FamilyTried::skipped(MoveFamily::Girdle, NotTried::OptionOff);
    let summary = TriedSummary {
        families: vec![culet.clone(), tried_without_seeds, skipped],
    };
    assert_eq!(summary.families_tried(), 1);
    assert_eq!(summary.designs_tried(), 9);
    assert_eq!(culet.gate_failure_count(), 5);
}

/// The figures a path keeps are a plain copy of the table-up metrics.
#[test]
fn table_up_figures_copy_the_metrics() {
    let metrics = GemOpticalMetrics {
        brilliance_pct: 71.5,
        fire_index: 3.25,
        scintillation_pct: 40.0,
        windowing_pct: 6.5,
        extinction_pct: 22.0,
        doubling_arcmin: 0.0,
        aset: None,
        measured: true,
        fire_and_scintillation_measured: true,
        fire_measured: true,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
        status: Some(ObservationStatus::Measured),
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
    };
    let figures = TableUpFigures::from(metrics);
    assert_eq!(figures.brilliance_pct, 71.5);
    assert_eq!(figures.windowing_pct, 6.5);
    assert_eq!(figures.contrast(), None);
    assert!(figures.fire_and_scintillation_measured);
    assert_eq!(figures, TableUpFigures::from(metrics));
}

/// The placeholder metrics of a stone with no geometry stay unmeasured in the figures a path
/// keeps, so no filter reads them as a measurement.
#[test]
fn placeholder_figures_stay_unmeasured_through_explore() {
    let placeholder = GemOpticalMetrics {
        brilliance_pct: 85.0,
        fire_index: 25.0,
        scintillation_pct: 75.0,
        windowing_pct: 5.0,
        extinction_pct: 5.0,
        doubling_arcmin: 0.0,
        aset: None,
        measured: false,
        fire_and_scintillation_measured: false,
        fire_measured: false,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
        status: Some(ObservationStatus::Unavailable(
            ObservationReason::NoGeometry,
        )),
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
    };
    let figures = TableUpFigures::from(placeholder);
    assert!(!figures.measured && !figures.fire_and_scintillation_measured);
    let traced = GemOpticalMetrics {
        measured: true,
        fire_and_scintillation_measured: true,
        fire_measured: true,
        ..placeholder
    };
    assert!(TableUpFigures::from(traced).measured);
}

/// Move parameters start empty for a builder to fill in.
#[test]
fn move_params_start_empty() {
    let params = MoveParams::new(MoveFamily::Split);
    assert_eq!(params.family, MoveFamily::Split);
    assert!(params.tiers.is_empty() && params.index_set.is_empty());
    assert_eq!(params.angle_deg, None);
    assert_eq!(params, MoveParams::new(MoveFamily::Split));
}

/// Hooks that do nothing never cancel.
#[test]
fn the_empty_hooks_never_cancel() {
    let hooks = ExploreHooks::none();
    assert!(!(hooks.cancel)());
}
