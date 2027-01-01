//! Tests of the multi-step search.
//!
//! The chain utility, the carry rule, the visited set and the per-design picks are tested on
//! hand-made numbers. A small run of three steps (culet facets and crown angles, Quick's seeds, one
//! probe of 3 evaluations, 6 evaluations per kept child, `carry` [2, 1]) is traced once and shared
//! through [`deep`]. It runs on the Pentalume whose tiers float, in sapphire: its culet facets gain
//! in step 1, so a design is carried and step 2 runs. On the brilliant with the two angle families
//! step 1 carried nothing, and every test of the run passed on a search that never reached step 2.
//! No test pins a traced number.

use super::{
    assert_adds_up,
    golden::floating_pentalume,
    realized::assert_path_numbers,
    utility::{healthy_inputs, with_center_observer},
};
use crate::explore::{
    deep::{
        CARRY_PER_FAMILY, CarryEntry, DIP_ALLOWANCE, ROOT_DIP_FLOOR, admits, carried, chain_utility,
    },
    plan::default_target,
    search::{
        Picking, Ranked, explore_design_with, kept_jobs, node_kept_jobs, node_probe_pool,
        node_solves, probe_pool, seen_jobs,
    },
    types::{
        ExploreBudget, ExploreConfig, ExploreHooks, ExploreOptions, ExploreProgress, ExploreResult,
        MoveFamily, MoveParams, Path, RefineScope, SenseInputs, WeaknessKind,
    },
    utility::path_utility,
};
use pleochroma::optics::materials::GemMaterial;
use std::{
    collections::BTreeSet,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

// ---------------------------------------------------------------------------------------------
// Chain utility
// ---------------------------------------------------------------------------------------------

/// `inputs` with the center's static area set on both grids.
fn with_center_static(mut inputs: SenseInputs, percent: f32) -> SenseInputs {
    inputs.figures.pattern.center.static_pct = percent;
    inputs.figures.pattern_second_grid.center.static_pct = percent;
    inputs
}

/// A base whose center reflects the viewer and is static.
fn reflecting_static_base() -> SenseInputs {
    with_center_static(with_center_observer(healthy_inputs(), 30.0), 65.0)
}

#[test]
fn the_chain_addresses_the_fired_weakness_it_helps_most() {
    let base = reflecting_static_base();
    let fired = [WeaknessKind::ViewerReflection, WeaknessKind::Static];
    let families = BTreeSet::from([MoveFamily::Pavilion]);

    let clearer = with_center_static(with_center_observer(healthy_inputs(), 5.0), 65.0);
    let score = chain_utility(&base, &clearer, &fired, &families).expect("two targets");
    assert_eq!(score.addresses, WeaknessKind::ViewerReflection);
    assert_eq!(
        score.utility,
        path_utility(
            &base,
            &clearer,
            WeaknessKind::ViewerReflection,
            &[WeaknessKind::Static]
        )
    );
    assert!(score.utility.utility > 0.3, "{}", score.utility.utility);

    let calmer = with_center_static(with_center_observer(healthy_inputs(), 30.0), 30.0);
    let score = chain_utility(&base, &calmer, &fired, &families).expect("two targets");
    assert_eq!(score.addresses, WeaknessKind::Static);
    assert_eq!(
        score.utility,
        path_utility(
            &base,
            &calmer,
            WeaknessKind::Static,
            &[WeaknessKind::ViewerReflection]
        )
    );
    assert!(score.utility.utility > 0.0, "{}", score.utility.utility);
}

#[test]
fn a_tie_keeps_the_earlier_fired_target() {
    let base = reflecting_static_base();
    let families = BTreeSet::from([MoveFamily::Pavilion]);
    for fired in [
        [WeaknessKind::ViewerReflection, WeaknessKind::Static],
        [WeaknessKind::Static, WeaknessKind::ViewerReflection],
    ] {
        let score = chain_utility(&base, &base, &fired, &families).expect("two targets");
        assert_eq!(
            score.addresses, fired[0],
            "an unchanged design ties every target"
        );
    }
}

#[test]
fn with_nothing_fired_the_chain_tries_the_default_targets_of_its_families() {
    let base = with_center_static(healthy_inputs(), 65.0);
    let calmer = with_center_static(healthy_inputs(), 30.0);
    let culet = BTreeSet::from([MoveFamily::Culet]);
    let score = chain_utility(&base, &calmer, &[], &culet).expect("one default target");
    assert_eq!(score.addresses, default_target(MoveFamily::Culet));
    assert_eq!(
        score.utility,
        path_utility(&base, &calmer, default_target(MoveFamily::Culet), &[])
    );

    assert_eq!(default_target(MoveFamily::Star), WeaknessKind::Static);
    let both = BTreeSet::from([MoveFamily::Culet, MoveFamily::Star]);
    let score = chain_utility(&base, &calmer, &[], &both).expect("two default targets");
    assert_eq!(
        score.addresses,
        WeaknessKind::Static,
        "the calmer center serves the star's default target"
    );

    assert_eq!(chain_utility(&base, &calmer, &[], &BTreeSet::new()), None);
}

// ---------------------------------------------------------------------------------------------
// The carry rule
// ---------------------------------------------------------------------------------------------

/// A child for the carry rule.
const fn entry(
    node: usize,
    job: usize,
    family: MoveFamily,
    utility: f32,
    parent_utility: f32,
) -> CarryEntry {
    CarryEntry {
        node,
        job,
        family,
        utility,
        parent_utility,
    }
}

#[test]
fn a_child_may_dip_below_its_parent_by_the_allowance() {
    let parent = 0.5;
    let family = MoveFamily::Pavilion;
    assert!(admits(&entry(0, 0, family, parent, parent)));
    assert!(admits(&entry(0, 0, family, parent - DIP_ALLOWANCE, parent)));
    assert!(admits(&entry(
        0,
        0,
        family,
        parent - DIP_ALLOWANCE + 0.01,
        parent
    )));
    assert!(!admits(&entry(
        0,
        0,
        family,
        parent - DIP_ALLOWANCE - 0.01,
        parent
    )));
    // A child of the base: the base counts 0.
    assert!(admits(&entry(0, 0, family, -0.05, 0.0)));
    assert!(!admits(&entry(0, 0, family, -DIP_ALLOWANCE - 0.01, 0.0)));
}

#[test]
fn no_child_falls_below_the_floor_against_the_base() {
    let family = MoveFamily::Crown;
    let parent = -0.2;
    assert!(admits(&entry(0, 0, family, -ROOT_DIP_FLOOR, parent)));
    assert!(
        !admits(&entry(0, 0, family, -ROOT_DIP_FLOOR - 0.01, parent)),
        "inside the dip allowance, below the floor"
    );
}

#[test]
fn the_carry_takes_the_best_admitted_at_most_a_few_per_family() {
    let mut entries: Vec<CarryEntry> = (0..=CARRY_PER_FAMILY)
        .map(|job| {
            let rank = f32::from(u8::try_from(job).expect("a few"));
            entry(0, job, MoveFamily::Pavilion, 0.9 - rank / 10.0, 0.0)
        })
        .collect();
    entries.push(entry(0, 9, MoveFamily::Crown, 0.05, 0.0));
    entries.push(entry(0, 10, MoveFamily::Crown, -0.5, 0.0));
    let chosen = carried(&entries, 10);
    let pavilion = chosen
        .iter()
        .filter(|&&at| entries[at].family == MoveFamily::Pavilion)
        .count();
    assert_eq!(pavilion, CARRY_PER_FAMILY, "the per-family cap");
    assert_eq!(
        chosen.last().map(|&at| entries[at].job),
        Some(9),
        "the crown child comes last, by utility"
    );
    assert!(
        chosen.iter().all(|&at| entries[at].job != 10),
        "the child below the floor stays"
    );
    let first: Vec<usize> = chosen.iter().map(|&at| entries[at].job).take(2).collect();
    assert_eq!(first, [0, 1], "best first");
}

#[test]
fn ties_in_the_carry_go_to_the_lower_node_then_the_lower_job() {
    let entries = [
        entry(1, 0, MoveFamily::Pavilion, 0.3, 0.0),
        entry(0, 5, MoveFamily::Crown, 0.3, 0.0),
        entry(0, 2, MoveFamily::Split, 0.3, 0.0),
    ];
    assert_eq!(carried(&entries, 3), [2, 1, 0]);
}

#[test]
fn the_carry_stops_at_its_count() {
    let entries = [
        entry(0, 0, MoveFamily::Pavilion, 0.1, 0.0),
        entry(0, 1, MoveFamily::Crown, 0.4, 0.0),
        entry(0, 2, MoveFamily::Split, 0.2, 0.0),
    ];
    assert_eq!(carried(&entries, 1), [1]);
    assert_eq!(carried(&entries, 2), [1, 2]);
    assert_eq!(carried(&entries, 0), [] as [usize; 0]);
}

// ---------------------------------------------------------------------------------------------
// The visited set and the picks of a later design
// ---------------------------------------------------------------------------------------------

#[test]
fn a_child_whose_stone_was_seen_is_the_same_as_earlier() {
    let hashes = [Some(11), None, Some(12), Some(11), Some(13)];
    let visited = BTreeSet::from([11, 13]);
    assert_eq!(seen_jobs(&hashes, &visited), [0, 3, 4]);
    assert_eq!(seen_jobs(&hashes, &BTreeSet::new()), [] as [usize; 0]);
}

/// Screened children of a later design: two of family 5, two of family 4.
const fn ranked() -> [Ranked; 4] {
    [
        Ranked {
            job: 0,
            family: 5,
            utility: 0.8,
        },
        Ranked {
            job: 1,
            family: 5,
            utility: 0.9,
        },
        Ranked {
            job: 2,
            family: 4,
            utility: 0.9,
        },
        Ranked {
            job: 3,
            family: 4,
            utility: 0.1,
        },
    ]
}

#[test]
fn the_probe_pool_of_a_later_design_is_the_best_over_every_family() {
    let ranked = ranked();
    assert_eq!(node_probe_pool(&ranked, 3, 1_000, 10), [1, 2, 0]);
    assert_eq!(
        probe_pool(&ranked, 1, 1_000, 10),
        [2, 1],
        "step 1 deals one per family instead"
    );
    assert_eq!(
        node_probe_pool(&ranked, 3, 25, 10),
        [1, 2],
        "cut to what the solves pay for"
    );
    assert_eq!(node_probe_pool(&ranked, 3, 1_000, 0), [] as [usize; 0]);
}

#[test]
fn the_kept_children_of_a_later_design_need_not_cover_every_family() {
    let ranked = ranked();
    assert_eq!(node_kept_jobs(&ranked, 2), [1, 2]);
    assert_eq!(node_kept_jobs(&ranked, 3), [1, 2, 0]);
    assert_eq!(
        kept_jobs(&ranked, 1, 10),
        [2, 1],
        "step 1 keeps one per family"
    );
    let one_family = [ranked[0], ranked[1], ranked[3]];
    assert_eq!(node_kept_jobs(&one_family, 2), [1, 0], "both from family 5");
}

#[test]
fn a_later_design_pays_its_probes_and_the_rest_of_its_kept_children() {
    // Standard: 6 probes of 20, and 2 kept children with 60 - 20 evaluations left.
    assert_eq!(node_solves(&ExploreBudget::standard()), 200);
    // Thorough: 8 probes of 30, and 2 kept children with 150 - 30 left.
    assert_eq!(node_solves(&ExploreBudget::thorough()), 480);
    // Quick refines nothing.
    assert_eq!(node_solves(&ExploreBudget::quick().with_steps(3)), 0);
}

#[test]
fn the_picking_modes_are_the_pure_helpers() {
    let ranked = ranked();
    let node = Picking::PerNode {
        probes: 2,
        keep: 1,
        solves: 100,
    };
    assert_eq!(node.pool(&ranked, 10), node_probe_pool(&ranked, 2, 100, 10));
    assert_eq!(node.kept(&ranked), node_kept_jobs(&ranked, 1));
    assert_eq!(node.solves(), 100);
    let family = Picking::PerFamily {
        probes: 1,
        keep: 1,
        cap: 10,
        solves: 60,
    };
    assert_eq!(family.pool(&ranked, 10), probe_pool(&ranked, 1, 60, 10));
    assert_eq!(family.kept(&ranked), kept_jobs(&ranked, 1, 10));
    assert_eq!(family.solves(), 60);
}

// ---------------------------------------------------------------------------------------------
// A run of three steps
// ---------------------------------------------------------------------------------------------

/// The small request of three steps on `lanes` lanes: Quick's seeds in step 1, so the culet
/// facets that gain on this design are among them.
pub(super) const fn deep_config(lanes: usize) -> ExploreConfig {
    let mut config = ExploreConfig::quick(7);
    config.budget.keep_per_family = 1;
    config.budget.probe_per_family = 1;
    config.budget.probe_evaluations = 3;
    config.budget.refine_evaluations = 6;
    config.budget.refine_scope = RefineScope::Blocks;
    config.budget.refinement_solves = 100;
    config.budget.steps = 3;
    config.budget.carry = [2, 1, 0, 0];
    config.budget.later_seeds_per_family = 2;
    config.budget.later_probe_per_design = 1;
    config.budget.later_keep_per_design = 1;
    config.max_lanes = Some(lanes);
    config
}

/// Only the culet facets, which gain on the design, and the crown angles.
pub(super) fn deep_options() -> ExploreOptions {
    ExploreOptions {
        families: Some(BTreeSet::from([MoveFamily::Culet, MoveFamily::Crown])),
        ..ExploreOptions::default()
    }
}

/// A run of [`deep_config`] on the Pentalume whose tiers float, in sapphire, with `hooks`.
fn run_deep_with(lanes: usize, hooks: &ExploreHooks<'_>) -> ExploreResult {
    explore_design_with(
        &floating_pentalume(),
        &GemMaterial::by_name("Sapphire").expect("sapphire is built in"),
        None,
        &deep_config(lanes),
        &deep_options(),
        &[],
        hooks,
    )
}

/// The shared run of three steps on one lane.
fn deep() -> &'static ExploreResult {
    static RESULT: OnceLock<ExploreResult> = OnceLock::new();
    RESULT.get_or_init(|| run_deep_with(1, &ExploreHooks::none()))
}

#[test]
fn a_run_of_three_steps_gives_the_same_result_twice() {
    let events: Mutex<Vec<ExploreProgress>> = Mutex::new(Vec::new());
    let on_progress = |progress: ExploreProgress| {
        events
            .lock()
            .expect("the lock is not poisoned")
            .push(progress);
    };
    let hooks = ExploreHooks {
        on_progress: &on_progress,
        ..ExploreHooks::none()
    };
    let result = run_deep_with(1, &hooks);
    assert_eq!(&result, deep());
    let events = events.into_inner().expect("the lock is not poisoned");
    assert!(
        events
            .iter()
            .all(|event| event.steps == 3 && (1..=3).contains(&event.step)),
        "every report says its step of 3"
    );
    assert!(events.iter().any(|event| event.step == 1));
    assert!(
        events.iter().any(|event| event.step >= 2),
        "the run reaches step 2: step 1 carries a design, or every test of this run would pass on \
         a search that never carries"
    );
}

#[test]
fn the_lane_count_does_not_change_a_run_of_three_steps() {
    assert_eq!(&run_deep_with(4, &ExploreHooks::none()), deep());
}

#[test]
fn the_tried_summary_of_a_run_of_three_steps_adds_up() {
    let result = deep();
    assert!(!result.stopped_early);
    assert_adds_up(result);
}

#[test]
fn a_deep_path_reports_each_move_against_its_own_parent() {
    let culets = assert_path_numbers(&floating_pentalume(), deep());
    assert!(culets > 0, "the search shows a culet step");
}

#[test]
fn every_path_holds_one_step_per_move_of_the_run() {
    let result = deep();
    for path in &result.paths {
        assert!(
            (1..=3).contains(&path.steps.len()),
            "{} steps",
            path.steps.len()
        );
        assert_eq!(path.parent, None);
        assert_eq!(
            path.chain.len(),
            path.steps.len(),
            "a run from a design has no prefix"
        );
        let moves: Vec<MoveParams> = path.steps.iter().map(|step| step.params.clone()).collect();
        assert!(path.chain.ends_with(&moves));
        let last = path.steps.last().expect("one step at least");
        assert_eq!(last.family, path.family);
        assert_eq!(last.params, path.params);
        assert_eq!(last.design, path.design);
        assert_eq!(last.utility, path.utility);
        assert_eq!(last.figures.as_ref(), Some(&path.figures));
        assert!(
            path.steps
                .iter()
                .all(|step| step.full_figures && step.figures.is_some()),
            "every step was scored in full"
        );
        assert_eq!(path.base_figures, result.base.figures);
    }
}

#[test]
fn a_cancel_during_step_2_keeps_what_step_1_carried() {
    let flag = AtomicBool::new(false);
    let cancel = || flag.load(Ordering::Relaxed);
    let on_progress = |progress: ExploreProgress| {
        if progress.step >= 2 {
            flag.store(true, Ordering::Relaxed);
        }
    };
    let hooks = ExploreHooks {
        cancel: &cancel,
        on_progress: &on_progress,
        ..ExploreHooks::none()
    };
    let result = run_deep_with(1, &hooks);
    let whole = deep();
    assert!(
        flag.load(Ordering::Relaxed),
        "the run reaches step 2, so the cancel is asked for there"
    );
    assert!(result.stopped_early);
    assert_adds_up(&result);
    assert!(
        result.paths.iter().all(|path| path.steps.len() == 1),
        "only the designs step 1 carried have full figures"
    );
    let carried_a_gain = whole
        .paths
        .iter()
        .any(|path| path.steps.len() > 1 && path.steps[0].utility > 0.0);
    if carried_a_gain {
        assert_ne!(
            result.paths,
            [] as [Path; 0],
            "a carried design with a gain is shown"
        );
    }
}
