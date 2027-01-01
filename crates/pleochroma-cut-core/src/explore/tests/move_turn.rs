//! Tests of M12, the index turn: the turned sets, the builder, the refusals and the seed grid.
//!
//! The fixture is the standard round brilliant, every tier pinned. Its breaks (the upper and the
//! lower girdle) stand in mirrored pairs one tooth either side of the axis, so they can be turned;
//! its mains and stars sit on the axes and cannot.

use super::{GIRDLE, LOWER_GIRDLE, PAVILION_MAIN, brilliant, brilliant_base, diamond};
use crate::{
    explore::{
        base::BaseAnalysis,
        gate::check_stone,
        moves::{
            BuildRefusal, Move, Seed, SeedLimits,
            turn::{IndexTurn, TURN_TEETH, TurnParams, build, turned_indices},
        },
        types::{GateFailureKind, GateRules, GirdleState, MoveFamily, WeaknessKind},
    },
    orbit::{OrbitUnit, orbit_units},
};
use pleochroma::geometry::meet_solver::{Block, SolveStrategy};
use std::collections::BTreeSet;

/// The table of the fixture.
const TABLE: usize = 0;
/// The star facets of the fixture.
const STAR: usize = 1;
/// The crown mains of the fixture.
const CROWN_MAIN: usize = 2;
/// The upper girdle of the fixture, a crown tier with the same breaks as the lower girdle.
const UPPER_GIRDLE: usize = 3;
/// The culet of the fixture.
const CULET: usize = 7;

/// The breaks of the fixture turned by one tooth: the orbit of tooth 2.
const BREAKS_TURNED_ONE: [f64; 16] = [
    2.0, 10.0, 14.0, 22.0, 26.0, 34.0, 38.0, 46.0, 50.0, 58.0, 62.0, 70.0, 74.0, 82.0, 86.0, 94.0,
];

/// The breaks of the fixture turned by two teeth: the orbit of tooth 3.
const BREAKS_TURNED_TWO: [f64; 16] = [
    3.0, 9.0, 15.0, 21.0, 27.0, 33.0, 39.0, 45.0, 51.0, 57.0, 63.0, 69.0, 75.0, 81.0, 87.0, 93.0,
];

/// The failures a builder is responsible for: a seed must never fail the gate for one of these.
const STRUCTURAL: [GateFailureKind; 7] = [
    GateFailureKind::Solve,
    GateFailureKind::IncompleteOrbit,
    GateFailureKind::OffGear,
    GateFailureKind::UnsafeAngle,
    GateFailureKind::BelowCriticalAngle,
    GateFailureKind::Relations,
    GateFailureKind::DuplicateName,
];

/// A turn of `tier` by `teeth` teeth.
const fn params(tier: usize, teeth: i32) -> TurnParams {
    TurnParams { tier, teeth }
}

/// What every seed must hold whatever the gate says.
fn assert_structure(base: &BaseAnalysis, seed: &Seed) {
    let design = &seed.design;
    assert_eq!(design.tiers.len(), base.design.tiers.len());
    assert_eq!(design.tier_ids, base.design.tier_ids);
    for tier in &design.tiers {
        assert!(
            orbit_units(&tier.indices, &design.meta)
                .iter()
                .all(OrbitUnit::is_complete),
            "every tier keeps whole orbits"
        );
    }
    let labelled = design.tiers.iter().filter(|tier| !tier.name.is_empty());
    let names: BTreeSet<String> = labelled
        .clone()
        .map(|tier| tier.name.to_ascii_lowercase())
        .collect();
    assert_eq!(names.len(), labelled.count(), "the names stay unique");
    let solved = design.solve().expect("a seed solves");
    assert!(
        solved
            .iter()
            .all(|held| held.strategy != SolveStrategy::Failed),
        "no tier of a seed fails its solve"
    );
    assert!(seed.refine_tiers.iter().all(|&at| at < design.tiers.len()));
    assert!(seed.adopts.iter().all(|&at| at < design.tiers.len()));
    let turned = seed.params.tiers[0];
    for (position, tier) in design.tiers.iter().enumerate() {
        let before = &base.design.tiers[position];
        assert_eq!(
            tier.angle_deg.to_bits(),
            before.angle_deg.to_bits(),
            "a turn keeps every angle"
        );
        if position != turned {
            assert_eq!(tier.indices, before.indices, "a turn changes one tier only");
        }
    }
}

/// What the gate says about a seed: it passes with the facts of the base kept, or it fails for a
/// reason that is the stone's and not the builder's.
fn assert_gate_outcome(base: &BaseAnalysis, seed: &Seed) {
    match check_stone(base, &seed.design, seed.family(), GateRules::default()) {
        Ok(stone) => {
            assert!(
                stone.gated.floating.len() <= base.floating.len(),
                "the meets hold"
            );
            if base.girdle_state() == GirdleState::Level {
                assert_eq!(stone.gated.girdle, GirdleState::Level, "the girdle holds");
            }
            assert!(!stone.gated.outline_changed, "the outline holds");
            let fresh = stone
                .design
                .cut_meets(&stone.solved)
                .expect("the gated stone closes");
            assert_eq!(stone.gated.meets, fresh);
        }
        Err(failure) => assert!(
            !STRUCTURAL.contains(&failure.kind),
            "a seed failed the gate for a structural reason: {failure:?}"
        ),
    }
}

/// The family of the move is the turn.
#[test]
fn the_move_is_the_turn() {
    assert_eq!(IndexTurn.family(), MoveFamily::Turn);
}

/// A mirrored design with a pair tier applies, with no weakness named before sensing.
#[test]
fn it_applies_where_a_tier_has_a_mirrored_pair() {
    let base = brilliant_base();
    let applicability = IndexTurn.applies(&base).expect("the breaks can be turned");
    assert_eq!(applicability.addresses, [] as [WeaknessKind; 0]);
    assert!(!applicability.control);
}

/// Without the mirror there is no pair to keep, so the move does not apply and emits nothing.
#[test]
fn it_does_not_apply_without_a_mirror() {
    let mut design = brilliant();
    design.meta.mirror = false;
    let base = BaseAnalysis::build(&design, &diamond(), None).expect("the design solves");
    assert!(IndexTurn.applies(&base).is_none());
    assert_eq!(
        IndexTurn.seeds(&base, &SeedLimits::new(40)),
        [] as [Seed; 0]
    );
}

/// A turn moves the pair along the ring and the mirror image with it.
#[test]
fn a_turn_gives_the_orbit_of_the_moved_tooth() {
    let design = brilliant();
    for tier in [UPPER_GIRDLE, LOWER_GIRDLE] {
        assert_eq!(
            turned_indices(&design, tier, 1),
            Some(BREAKS_TURNED_ONE.to_vec())
        );
        assert_eq!(
            turned_indices(&design, tier, 2),
            Some(BREAKS_TURNED_TWO.to_vec())
        );
    }
}

/// A pair may not reach or cross a mirror axis, and a tier without pairs has no turn.
#[test]
fn a_turn_stays_between_the_axes() {
    let design = brilliant();
    for teeth in [0, -1, -2, 5, 6, 7] {
        assert!(
            turned_indices(&design, LOWER_GIRDLE, teeth).is_none(),
            "teeth {teeth}"
        );
    }
    for tier in [TABLE, STAR, CROWN_MAIN, PAVILION_MAIN, GIRDLE, CULET, 99] {
        for teeth in TURN_TEETH {
            assert!(
                turned_indices(&design, tier, teeth).is_none(),
                "tier {tier}, teeth {teeth}"
            );
        }
    }
}

/// The lower girdle turns by one tooth: same tiers, same ids, same angles, the new set.
#[test]
fn a_turn_changes_the_index_set_and_nothing_else() {
    let base = brilliant_base();
    let seed =
        build(&base, &params(LOWER_GIRDLE, 1)).expect("the lower girdle of the brilliant turns");
    assert_eq!(
        seed.design.tiers[LOWER_GIRDLE].indices,
        BREAKS_TURNED_ONE.to_vec()
    );
    assert_eq!(seed.family(), MoveFamily::Turn);
    assert_eq!(seed.params.tiers, [LOWER_GIRDLE]);
    assert_eq!(seed.params.teeth, Some(1));
    assert_eq!(seed.params.count_change, Some(0));
    assert_eq!(seed.params.index_set, BREAKS_TURNED_ONE.to_vec());
    assert_eq!(seed.params.tier_codes.len(), 1);
    assert!(seed.refine_tiers.contains(&LOWER_GIRDLE));
    assert_structure(&base, &seed);
}

/// A crown tier turns the same way.
#[test]
fn a_crown_tier_turns_too() {
    let base = brilliant_base();
    let seed = build(&base, &params(UPPER_GIRDLE, 2)).expect("the upper girdle turns");
    assert_eq!(
        seed.design.tiers[UPPER_GIRDLE].indices,
        BREAKS_TURNED_TWO.to_vec()
    );
    assert_structure(&base, &seed);
}

/// The builder refuses what the row says it refuses.
#[test]
fn build_refuses_what_its_row_refuses() {
    let base = brilliant_base();
    for tier in [TABLE, STAR, CROWN_MAIN, PAVILION_MAIN, GIRDLE, CULET, 99] {
        let refusal = build(&base, &params(tier, 1)).expect_err("no mirrored pair to turn");
        assert_eq!(refusal, BuildRefusal::NotApplicable, "tier {tier}");
    }
    for teeth in [0, -1, -2, 6] {
        let refusal =
            build(&base, &params(LOWER_GIRDLE, teeth)).expect_err("the pair hits an axis");
        assert_eq!(refusal, BuildRefusal::NoIndexSet, "teeth {teeth}");
    }
    let mut design = brilliant();
    design.tiers[LOWER_GIRDLE].detached = vec![1.0];
    let detached = BaseAnalysis::build(&design, &diamond(), None).expect("the design solves");
    let refusal = build(&detached, &params(LOWER_GIRDLE, 1)).expect_err("detached facets");
    assert_eq!(refusal, BuildRefusal::NotApplicable);
}

/// The seeds come in the fixed grid order, numbered by position, and two calls agree.
#[test]
fn the_seeds_follow_the_fixed_grid() {
    let base = brilliant_base();
    let seeds = IndexTurn.seeds(&base, &SeedLimits::new(40));
    assert_ne!(seeds, [] as [Seed; 0]);
    assert_eq!(seeds, IndexTurn.seeds(&base, &SeedLimits::new(40)));
    let mut grid = TURN_TEETH.iter().flat_map(|&teeth| {
        [UPPER_GIRDLE, LOWER_GIRDLE]
            .into_iter()
            .map(move |tier| (teeth, tier))
    });
    for (position, seed) in seeds.iter().enumerate() {
        assert_eq!(seed.params.ordinal, position);
        assert_eq!(seed.family(), MoveFamily::Turn);
        let pair = (
            seed.params.teeth.expect("a turn states its teeth"),
            seed.params.tiers[0],
        );
        assert!(grid.any(|point| point == pair), "the seeds follow the grid");
    }
}

/// The seed limit cuts the list short without changing the seeds that stay.
#[test]
fn the_seed_limit_keeps_the_first_seeds() {
    let base = brilliant_base();
    let all = IndexTurn.seeds(&base, &SeedLimits::new(40));
    let few = IndexTurn.seeds(&base, &SeedLimits::new(2));
    let first: Vec<Seed> = all.iter().take(2).cloned().collect();
    assert_eq!(few, first);
    assert_eq!(IndexTurn.seeds(&base, &SeedLimits::new(0)), [] as [Seed; 0]);
}

/// The block restriction and the switches of the run are honoured.
#[test]
fn the_options_of_the_run_are_honoured() {
    let base = brilliant_base();
    let mut limits = SeedLimits::new(40);
    limits.options.block = Some(Block::Crown);
    let crown = IndexTurn.seeds(&base, &limits);
    assert!(crown.iter().all(|seed| seed.params.tiers == [UPPER_GIRDLE]));
    limits.options.block = Some(Block::Pavilion);
    let pavilion = IndexTurn.seeds(&base, &limits);
    assert!(
        pavilion
            .iter()
            .all(|seed| seed.params.tiers == [LOWER_GIRDLE])
    );
    limits.options.block = Some(Block::Girdle);
    assert_eq!(IndexTurn.seeds(&base, &limits), [] as [Seed; 0]);
    limits.options.block = None;
    limits.options.families = Some(BTreeSet::from([MoveFamily::Table]));
    assert_eq!(IndexTurn.seeds(&base, &limits), [] as [Seed; 0]);
}

/// Every seed solves, keeps whole orbits and every angle, and either passes the gate with the
/// meets, the girdle and the outline of the base or fails it for the stone's reasons.
#[test]
fn every_seed_is_built_to_pass_the_gate() {
    let base = brilliant_base();
    let seeds = IndexTurn.seeds(&base, &SeedLimits::new(40));
    assert_ne!(seeds, [] as [Seed; 0]);
    for seed in &seeds {
        assert_structure(&base, seed);
        assert_gate_outcome(&base, seed);
    }
}
