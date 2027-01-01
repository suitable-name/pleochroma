//! Tests of the plan: the table of weaknesses and families, the family limit, the options and the
//! seed counts. All of it is pure: nothing here traces or solves.

use crate::explore::{
    plan::{
        CONTROL_FAMILIES, ExplorePlan, NOTHING_FIRED_SEEDS_PER_FAMILY, default_target, moves_for,
    },
    types::{
        ExploreBudget, ExploreOptions, MoveFamily, NotTried, Region, STANDARD_GATE_CHECKS,
        STANDARD_KEEP_PER_FAMILY, STANDARD_PROBE_PER_FAMILY, Switch, Switches,
        THOROUGH_GATE_CHECKS, THOROUGH_KEEP_PER_FAMILY, THOROUGH_PROBE_PER_FAMILY, Weakness,
        WeaknessKind,
    },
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
        switches: Switches::ALL_ON.with(Switch::KeepOutline, false),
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
        switches: Switches::ALL_ON.with(Switch::AddFacets, false),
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
        switches: Switches::ALL_ON.with(Switch::KeepOutline, false),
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
    let budget = ExploreBudget::standard();
    assert_eq!(
        standard.counts.evaluations,
        standard.counts.probes * budget.probe_evaluations
            + standard.counts.refinements * (budget.refine_evaluations - budget.probe_evaluations)
    );
}

/// At 12 families the reserve for probes and refinements leaves the seeds per family where they
/// were: the old checks less the old reserve, and the new checks less the new reserve, give the
/// same number.
#[test]
fn step_one_keeps_todays_seeds_per_family() {
    let seeds_at_twelve = |checks: usize, reserve_each: usize| (checks - 12 * reserve_each) / 12;
    // Today: Standard 240 checks and 2 kept, Thorough 480 checks and 3 kept.
    assert_eq!(seeds_at_twelve(240, 2), 18);
    assert_eq!(seeds_at_twelve(480, 3), 37);
    assert_eq!(
        seeds_at_twelve(
            STANDARD_GATE_CHECKS,
            STANDARD_PROBE_PER_FAMILY + STANDARD_KEEP_PER_FAMILY
        ),
        18
    );
    assert_eq!(
        seeds_at_twelve(
            THOROUGH_GATE_CHECKS,
            THOROUGH_PROBE_PER_FAMILY + THOROUGH_KEEP_PER_FAMILY
        ),
        37
    );
}

/// The plan reserves a gate check for every probe result as well as for every kept seed: a budget
/// with probes and the checks of a probe-free budget less the probes' share deal out the same seeds.
#[test]
fn the_probes_are_reserved_gate_checks() {
    let weaknesses = all_fired();
    let options = ExploreOptions::default();
    for (base, checks) in [
        (ExploreBudget::standard(), 200),
        (ExploreBudget::standard(), STANDARD_GATE_CHECKS),
        (ExploreBudget::thorough(), 300),
        (ExploreBudget::thorough(), THOROUGH_GATE_CHECKS),
    ] {
        let with_probes = ExploreBudget {
            gate_checks: checks,
            ..base
        };
        // 11 families are tried when every weakness fired and the outline is kept.
        let without = ExploreBudget {
            probe_per_family: 0,
            probe_evaluations: 0,
            gate_checks: checks - 11 * base.probe_per_family,
            ..base
        };
        let seeds = |budget: &ExploreBudget| -> Vec<usize> {
            ExplorePlan::build(&weaknesses, &options, budget)
                .tried()
                .map(|entry| entry.max_seeds)
                .collect()
        };
        assert_eq!(seeds(&with_probes), seeds(&without), "{checks} checks");
    }
}

/// The counts of the three presets when every weakness fired: 11 families are tried (the girdle
/// family is asked for by no row), and the new fields follow the budget.
#[test]
fn the_counts_of_the_presets_include_the_probes_and_the_steps() {
    let weaknesses = all_fired();
    let options = ExploreOptions::default();

    let quick = ExplorePlan::build(&weaknesses, &options, &ExploreBudget::quick()).counts;
    assert_eq!(
        (quick.families_tried, quick.seeds, quick.gate_checks),
        (6, 48, 48)
    );
    assert_eq!(
        (quick.probes, quick.refinements, quick.evaluations),
        (0, 0, 0)
    );
    assert_eq!(
        (quick.steps, quick.later_designs, quick.later_seeds),
        (1, 0, 0)
    );

    // Standard: 220 seeds; 44 probes of 20 evaluations; 22 kept seeds of 40 more; the 1,920
    // solves leave room for 26 of them.
    let standard = ExplorePlan::build(&weaknesses, &options, &ExploreBudget::standard()).counts;
    assert_eq!(
        (standard.families_tried, standard.seeds, standard.screenings),
        (11, 220, 220)
    );
    assert_eq!(
        (standard.finalists, standard.probes, standard.refinements),
        (22, 44, 22)
    );
    assert_eq!(standard.evaluations, 44 * 20 + 22 * 40);
    assert_eq!(standard.gate_checks, 220 + 44 + 22);
    assert_eq!(
        (standard.steps, standard.later_designs, standard.later_seeds),
        (3, 10, 10 * 12 * 8)
    );

    // Thorough: 440 seeds; 66 probes of 30 evaluations; 33 kept seeds of 120 more.
    let thorough = ExplorePlan::build(&weaknesses, &options, &ExploreBudget::thorough()).counts;
    assert_eq!(
        (thorough.families_tried, thorough.seeds, thorough.screenings),
        (11, 440, 440)
    );
    assert_eq!(
        (thorough.finalists, thorough.probes, thorough.refinements),
        (33, 66, 33)
    );
    assert_eq!(thorough.evaluations, 66 * 30 + 33 * 120);
    assert_eq!(thorough.gate_checks, 440 + 66 + 33);
    assert_eq!(
        (thorough.steps, thorough.later_designs, thorough.later_seeds),
        (5, 20, 20 * 12 * 12)
    );
}

/// The later designs are the carry entries below the step count.
#[test]
fn the_later_designs_follow_the_steps() {
    let weaknesses = all_fired();
    let options = ExploreOptions::default();
    let counts = |steps: usize| {
        ExplorePlan::build(
            &weaknesses,
            &options,
            &ExploreBudget::standard().with_steps(steps),
        )
        .counts
    };
    assert_eq!((counts(1).steps, counts(1).later_designs), (1, 0));
    assert_eq!(counts(1).later_seeds, 0);
    assert_eq!((counts(2).steps, counts(2).later_designs), (2, 6));
    assert_eq!(counts(2).later_seeds, 6 * 12 * 8);
    assert_eq!((counts(5).steps, counts(5).later_designs), (5, 14));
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
