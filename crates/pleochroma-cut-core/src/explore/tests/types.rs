//! Tests of the plain types of `explore`: the budgets of blueprint 4.5, the run request and its
//! switches, the family and detector tables, and the registry of built-in moves.

use crate::explore::{
    moves::builtin_moves,
    types::{
        BudgetPreset, ExploreBudget, ExploreConfig, ExploreHooks, ExploreOptions, FamilyTried,
        GateFailureKind, MoveFamily, MoveParams, NotTried, TableUpFigures, TriedSummary,
        WeaknessKind,
    },
};
use pleochroma::color::metrics::{GemOpticalMetrics, PATHS_TILT_RATING_DEFAULT_DEG};
use std::collections::BTreeSet;

/// The three presets carry the numbers of the table of blueprint 4.5.
#[test]
fn the_budgets_are_the_table_of_the_blueprint() {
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
        (12, 20, 2, 60, 240)
    );
    assert_eq!(
        (
            standard.screening_units,
            standard.refinement_units,
            standard.refinement_solves,
            standard.final_scoring_units
        ),
        (3_360, 20_160, 1_440, 8_120)
    );
    assert_eq!(
        (standard.total_units, standard.total_units_wide),
        (32_000, 44_000)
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
        (12, 40, 3, 150, 480)
    );
    assert_eq!(
        (
            thorough.screening_units,
            thorough.refinement_units,
            thorough.refinement_solves,
            thorough.final_scoring_units
        ),
        (6_720, 75_600, 5_400, 12_170)
    );
    assert_eq!(
        (thorough.total_units, thorough.total_units_wide),
        (95_000, 113_000)
    );
    assert_eq!(BudgetPreset::Quick.budget(), quick);
    assert_eq!(BudgetPreset::Standard.budget(), standard);
    assert_eq!(BudgetPreset::Thorough.budget(), thorough);
}

/// The estimate of a run follows the range it rates the tilt over.
#[test]
fn the_total_units_follow_the_rating_range() {
    let standard = ExploreBudget::standard();
    assert_eq!(standard.total_units_for(30), 32_000);
    assert_eq!(standard.total_units_for(90), 44_000);
}

/// A request rates the tilt over 30 degrees unless 90 is asked for, and keeps its path count inside
/// its limits.
#[test]
fn a_request_has_the_defaults_of_the_blueprint() {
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

/// The families and the detectors are numbered as the blueprint numbers them.
#[test]
fn families_and_detectors_are_in_blueprint_order() {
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
        keep_outline: false,
        remove_or_merge: false,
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
    };
    let figures = TableUpFigures::from(metrics);
    assert_eq!(figures.brilliance_pct, 71.5);
    assert_eq!(figures.windowing_pct, 6.5);
    assert_eq!(figures.contrast(), None);
    assert!(figures.fire_and_scintillation_measured);
    assert_eq!(figures, TableUpFigures::from(metrics));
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
