//! Tests of the plan: the table of weaknesses and families, the family limit, the options and the
//! seed counts. All of it is pure: nothing here traces or solves.

use crate::explore::{
    plan::{
        CONTROL_FAMILIES, ExplorePlan, NOTHING_FIRED_SEEDS_PER_FAMILY, default_target, moves_for,
    },
    types::{ExploreBudget, ExploreOptions, MoveFamily, NotTried, Region, Weakness, WeaknessKind},
};
use std::collections::BTreeSet;

/// A fired weakness of `kind` and `severity`.
fn fired(kind: WeaknessKind, severity: f32) -> Weakness {
    Weakness {
        kind,
        region: Region::Face,
        severity,
        values: Vec::new(),
    }
}

/// Every detector fired, S1 the most severe and S12 the least.
fn all_fired() -> Vec<Weakness> {
    WeaknessKind::ALL
        .iter()
        .enumerate()
        .map(|(at, &kind)| fired(kind, 0.05_f32.mul_add(-(at as f32), 1.0)))
        .collect()
}

/// The families the plan tries, in the order of [`MoveFamily::ALL`].
fn tried_families(plan: &ExplorePlan) -> Vec<MoveFamily> {
    plan.tried().map(|entry| entry.family).collect()
}

#[test]
fn the_table_has_a_row_for_every_weakness() {
    for kind in WeaknessKind::ALL {
        assert!(!moves_for(kind).is_empty(), "{kind:?} has no row");
    }
    assert_eq!(
        moves_for(WeaknessKind::ViewerReflection),
        &[
            MoveFamily::Culet,
            MoveFamily::Table,
            MoveFamily::Split,
            MoveFamily::Pavilion
        ]
    );
    assert_eq!(
        moves_for(WeaknessKind::Cuttability),
        &[MoveFamily::Merge, MoveFamily::Remove, MoveFamily::Turn]
    );
    assert_eq!(
        moves_for(WeaknessKind::OneNoteCenter),
        moves_for(WeaknessKind::CoarseCenter)
    );
    assert_eq!(
        moves_for(WeaknessKind::OneNoteCenter),
        moves_for(WeaknessKind::DarkCenter)
    );
    assert_eq!(
        moves_for(WeaknessKind::Static),
        moves_for(WeaknessKind::WeakSparkle)
    );
}

#[test]
fn a_family_is_named_for_the_first_row_that_lists_it() {
    assert_eq!(
        default_target(MoveFamily::Culet),
        WeaknessKind::ViewerReflection
    );
    assert_eq!(default_target(MoveFamily::Merge), WeaknessKind::Cuttability);
    assert_eq!(
        default_target(MoveFamily::Girdle),
        WeaknessKind::Cuttability,
        "no row lists the girdle family"
    );
}

#[test]
fn a_fired_weakness_asks_for_its_row_and_the_controls_run() {
    let plan = ExplorePlan::build(
        &[fired(WeaknessKind::ViewerReflection, 0.8)],
        &ExploreOptions::default(),
        &ExploreBudget::standard(),
    );
    assert!(!plan.nothing_fired);
    assert_eq!(
        tried_families(&plan),
        vec![
            MoveFamily::Culet,
            MoveFamily::Split,
            MoveFamily::Table,
            MoveFamily::Crown,
            MoveFamily::Pavilion,
            MoveFamily::Pair,
        ]
    );
    assert_eq!(
        plan.priority(),
        vec![
            MoveFamily::Culet,
            MoveFamily::Table,
            MoveFamily::Split,
            MoveFamily::Pavilion,
            MoveFamily::Crown,
            MoveFamily::Pair,
        ]
    );
    let culet = plan.family(MoveFamily::Culet);
    assert_eq!(culet.target, WeaknessKind::ViewerReflection);
    assert_eq!(culet.asked_by, vec![WeaknessKind::ViewerReflection]);
    let crown = plan.family(MoveFamily::Crown);
    assert!(crown.control);
    assert_eq!(crown.asked_by, [] as [WeaknessKind; 0]);
    assert_eq!(
        crown.target,
        WeaknessKind::ViewerReflection,
        "a control addresses the most severe weakness"
    );
    assert_eq!(
        plan.family(MoveFamily::Star).skipped,
        Some(NotTried::NotRequested)
    );
    assert_eq!(
        plan.family(MoveFamily::Girdle).skipped,
        Some(NotTried::OptionOff),
        "Keep the Outline is on by default"
    );
}

#[test]
fn nothing_fired_tries_every_family_with_two_seeds() {
    let options = ExploreOptions {
        keep_outline: false,
        ..ExploreOptions::default()
    };
    let plan = ExplorePlan::build(&[], &options, &ExploreBudget::standard());
    assert!(plan.nothing_fired);
    assert_eq!(tried_families(&plan), MoveFamily::ALL.to_vec());
    for entry in plan.tried() {
        assert_eq!(entry.max_seeds, NOTHING_FIRED_SEEDS_PER_FAMILY);
    }
    assert_eq!(plan.counts.families_tried, 12);
    assert_eq!(plan.counts.seeds, 12 * NOTHING_FIRED_SEEDS_PER_FAMILY);
}

#[test]
fn the_family_limit_leaves_the_controls_their_own_slots() {
    let weaknesses = [
        fired(WeaknessKind::ViewerReflection, 0.9),
        fired(WeaknessKind::LowContrast, 0.5),
    ];
    let plan = ExplorePlan::build(
        &weaknesses,
        &ExploreOptions::default(),
        &ExploreBudget::quick(),
    );
    // Quick tries at most six families: three for the weaknesses, three controls.
    assert_eq!(plan.counts.families_tried, 6);
    for control in CONTROL_FAMILIES {
        assert!(plan.family(control).is_tried(), "{control:?} always runs");
    }
    assert!(plan.family(MoveFamily::Culet).is_tried());
    assert!(plan.family(MoveFamily::Table).is_tried());
    assert!(plan.family(MoveFamily::Split).is_tried());
    assert_eq!(
        plan.family(MoveFamily::Star).skipped,
        Some(NotTried::OverBudget),
        "the fourth family of the priority list does not fit"
    );
}

#[test]
fn an_option_or_a_family_list_says_why_a_family_is_not_tried() {
    let weaknesses = [fired(WeaknessKind::ViewerReflection, 0.9)];
    let off = ExploreOptions {
        add_facets: false,
        ..ExploreOptions::default()
    };
    let plan = ExplorePlan::build(&weaknesses, &off, &ExploreBudget::standard());
    assert_eq!(
        plan.family(MoveFamily::Culet).skipped,
        Some(NotTried::OptionOff)
    );
    assert!(plan.family(MoveFamily::Table).is_tried());

    let only = ExploreOptions {
        families: Some(BTreeSet::from([MoveFamily::Pavilion])),
        ..ExploreOptions::default()
    };
    let plan = ExplorePlan::build(&weaknesses, &only, &ExploreBudget::standard());
    assert_eq!(tried_families(&plan), vec![MoveFamily::Pavilion]);
    assert_eq!(
        plan.family(MoveFamily::Culet).skipped,
        Some(NotTried::NotRequested)
    );
}

#[test]
fn a_family_that_does_not_apply_takes_no_slot_and_no_seeds() {
    let weaknesses = [fired(WeaknessKind::ViewerReflection, 0.9)];
    let plan = ExplorePlan::build_for(
        &weaknesses,
        &ExploreOptions::default(),
        &ExploreBudget::quick(),
        &|family| family != MoveFamily::Culet,
    );
    let culet = plan.family(MoveFamily::Culet);
    assert_eq!(culet.skipped, Some(NotTried::NotApplicable));
    assert_eq!(culet.max_seeds, 0);
    assert_eq!(culet.rank, None);
    // The slot went to the next family of the priority list.
    assert!(plan.family(MoveFamily::Pavilion).is_tried());
    assert!(plan.family(MoveFamily::Table).is_tried());
}

#[test]
fn the_seeds_and_the_refinements_fit_the_gate_checks() {
    let options = ExploreOptions {
        keep_outline: false,
        ..ExploreOptions::default()
    };
    for budget in [
        ExploreBudget::quick(),
        ExploreBudget::standard(),
        ExploreBudget::thorough(),
    ] {
        let plan = ExplorePlan::build(&all_fired(), &options, &budget);
        let counts = plan.counts;
        assert!(counts.gate_checks <= budget.gate_checks);
        assert!(
            counts.seeds >= counts.families_tried,
            "every family gets a seed"
        );
        for entry in plan.tried() {
            assert!(entry.max_seeds >= 1);
            assert!(entry.max_seeds <= budget.seeds_per_family);
        }
        assert!(counts.screenings <= counts.seeds);
        assert!(counts.finalists <= counts.screenings);
    }
}

#[test]
fn quick_does_not_refine_and_standard_does() {
    let weaknesses = all_fired();
    let options = ExploreOptions::default();
    let quick = ExplorePlan::build(&weaknesses, &options, &ExploreBudget::quick());
    assert_eq!(quick.counts.refinements, 0);
    assert_eq!(quick.counts.evaluations, 0);
    let standard = ExplorePlan::build(&weaknesses, &options, &ExploreBudget::standard());
    assert!(standard.counts.refinements > 0);
    assert_eq!(
        standard.counts.evaluations,
        standard.counts.refinements * ExploreBudget::standard().refine_evaluations
    );
}

#[test]
fn the_estimate_grows_with_the_rating_range() {
    let plan = ExplorePlan::build(
        &all_fired(),
        &ExploreOptions::default(),
        &ExploreBudget::standard(),
    );
    let narrow = plan.estimated_units(30);
    let wide = plan.estimated_units(90);
    assert!(narrow > 0);
    assert!(
        wide > narrow,
        "the wide range costs more units per finalist"
    );
}
