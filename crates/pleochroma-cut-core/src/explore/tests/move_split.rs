//! Tests of M2, the pavilion split: the index sets, the builder, the refusals and the seed grid.
//!
//! The fixture is the standard round brilliant, every tier pinned. Its mains sit on a mirror axis,
//! so a split doubles them in place; with the mirror switched off the same design gets a second tier.

use super::{GIRDLE, LOWER_GIRDLE, PAVILION_MAIN, brilliant, brilliant_base, diamond};
use crate::{
    explore::{
        base::{BaseAnalysis, tier_codes},
        gate::check_stone,
        moves::{
            BuildRefusal, Move, Seed, SeedLimits,
            split::{
                PavilionSplit, SPLIT_ANGLE_OFFSETS_DEG, SPLIT_TEETH, SplitParams, build,
                split_index_sets,
            },
        },
        types::{GateFailureKind, GateRules, GirdleState, MoveFamily, Switch, WeaknessKind},
    },
    optics_hints::SAFE_MARGIN_DEG,
    orbit::{OrbitUnit, orbit_units},
};
use pleochroma::geometry::meet_solver::{Block, SolveStrategy};
use std::collections::BTreeSet;

/// The table of the fixture.
const TABLE: usize = 0;
/// The star facets of the fixture (a crown tier).
const STAR: usize = 1;
/// The crown mains of the fixture.
const CROWN_MAIN: usize = 2;
/// The culet of the fixture.
const CULET: usize = 7;

/// The mains of the fixture after a split by one tooth on the mirror axis: the orbit of tooth 95.
const MAINS_DOUBLED: [f64; 16] = [
    1.0, 11.0, 13.0, 23.0, 25.0, 35.0, 37.0, 47.0, 49.0, 59.0, 61.0, 71.0, 73.0, 83.0, 85.0, 95.0,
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

/// The brilliant without its mirror: the mains split into two tiers.
fn mirrorless_base() -> BaseAnalysis {
    let mut design = brilliant();
    design.meta.mirror = false;
    BaseAnalysis::build(&design, &diamond(), None).expect("the brilliant without a mirror solves")
}

/// A split of `tier` by `teeth` teeth with `angle_offset_deg` more steepness.
const fn params(tier: usize, teeth: i32, angle_offset_deg: f64) -> SplitParams {
    SplitParams {
        tier,
        teeth,
        angle_offset_deg,
    }
}

/// What every seed must hold whatever the gate says.
fn assert_structure(base: &BaseAnalysis, seed: &Seed) {
    let design = &seed.design;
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
    let floor = base.material.critical_angle_deg + SAFE_MARGIN_DEG;
    let angle = seed.params.angle_deg.expect("a split states its angle");
    assert!(angle.abs() >= floor, "the pair keeps the safety margin");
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
            for tier in &stone.design.tiers {
                assert!(
                    orbit_units(&tier.indices, &stone.design.meta)
                        .iter()
                        .all(OrbitUnit::is_complete),
                    "gear and symmetry hold"
                );
            }
        }
        Err(failure) => assert!(
            !STRUCTURAL.contains(&failure.kind),
            "a seed failed the gate for a structural reason: {failure:?}"
        ),
    }
}

/// The family of the move is the split.
#[test]
fn the_move_is_the_split() {
    assert_eq!(PavilionSplit.family(), MoveFamily::Split);
}

/// A design with a splittable pavilion tier applies, with no weakness named before sensing.
#[test]
fn it_applies_where_a_pavilion_tier_can_split() {
    for base in [brilliant_base(), mirrorless_base()] {
        let applicability = PavilionSplit
            .applies(&base)
            .expect("the mains can be split");
        assert_eq!(applicability.addresses, [] as [WeaknessKind; 0]);
        assert!(!applicability.control);
    }
}

/// Without a tier that can be split the move does not apply and emits nothing.
#[test]
fn it_does_not_apply_without_one() {
    let mut design = brilliant();
    design.tiers[PAVILION_MAIN].detached = vec![0.0];
    let base = BaseAnalysis::build(&design, &diamond(), None).expect("the design solves");
    assert!(PavilionSplit.applies(&base).is_none());
    assert_eq!(
        PavilionSplit.seeds(&base, &SeedLimits::new(40)),
        [] as [Seed; 0]
    );
}

/// On a mirror axis the two new sets are one orbit; the sign of the offset does not matter.
#[test]
fn the_mains_of_a_mirrored_design_double_in_place() {
    let design = brilliant();
    for teeth in [1, -1] {
        let (own, other) =
            split_index_sets(&design, PAVILION_MAIN, teeth).expect("one tooth fits between mains");
        assert_eq!(own, MAINS_DOUBLED.to_vec());
        assert!(other.is_none());
    }
    let (own, other) = split_index_sets(&design, PAVILION_MAIN, 3).expect("three teeth fit");
    let expected = vec![
        3.0, 9.0, 15.0, 21.0, 27.0, 33.0, 39.0, 45.0, 51.0, 57.0, 63.0, 69.0, 75.0, 81.0, 87.0,
        93.0,
    ];
    assert_eq!(own, expected);
    assert!(other.is_none());
}

/// Without a mirror the two sets are two orbits, and the sign says which tier keeps the old place.
#[test]
fn a_design_without_mirror_splits_into_two_orbits() {
    let mut design = brilliant();
    design.meta.mirror = false;
    let low = vec![11.0, 23.0, 35.0, 47.0, 59.0, 71.0, 83.0, 95.0];
    let high = vec![1.0, 13.0, 25.0, 37.0, 49.0, 61.0, 73.0, 85.0];
    let (own, other) = split_index_sets(&design, PAVILION_MAIN, 1).expect("one tooth fits");
    assert_eq!(own, low);
    assert_eq!(other, Some(high.clone()));
    let (own, other) = split_index_sets(&design, PAVILION_MAIN, -1).expect("one tooth fits");
    assert_eq!(own, high);
    assert_eq!(other, Some(low));
}

/// No set where the gear has no tooth between the neighbours, or no facets to split.
#[test]
fn the_gear_must_have_room_for_the_pair() {
    let design = brilliant();
    assert!(split_index_sets(&design, PAVILION_MAIN, 0).is_none());
    assert!(split_index_sets(&design, PAVILION_MAIN, 6).is_none());
    assert!(split_index_sets(&design, PAVILION_MAIN, 5).is_some());
    assert!(split_index_sets(&design, LOWER_GIRDLE, 1).is_none());
    assert!(split_index_sets(&design, TABLE, 1).is_none());
    assert!(split_index_sets(&design, 99, 1).is_none());
}

/// The mains of the mirrored fixture split in place: same tiers, same ids, the doubled set.
#[test]
fn a_split_on_an_axis_keeps_the_tier_and_doubles_its_facets() {
    let base = brilliant_base();
    let seed = build(&base, &params(PAVILION_MAIN, 1, 0.0))
        .expect("the mains of the brilliant split in place");
    assert_eq!(seed.design.tiers.len(), base.design.tiers.len());
    assert_eq!(seed.design.tier_ids, base.design.tier_ids);
    assert_eq!(
        seed.design.tiers[PAVILION_MAIN].indices,
        MAINS_DOUBLED.to_vec()
    );
    assert_eq!(
        seed.design.tiers[PAVILION_MAIN].angle_deg.to_bits(),
        base.design.tiers[PAVILION_MAIN].angle_deg.to_bits()
    );
    assert_eq!(seed.family(), MoveFamily::Split);
    assert_eq!(seed.params.tiers, [PAVILION_MAIN]);
    assert_eq!(seed.params.teeth, Some(1));
    assert_eq!(seed.params.angle_offset_deg, Some(0.0));
    assert_eq!(seed.params.count_change, Some(0));
    assert_eq!(seed.params.index_set, MAINS_DOUBLED.to_vec());
    assert_eq!(seed.params.extra, vec![("facets_added", 8.0)]);
    assert!(seed.refine_tiers.contains(&PAVILION_MAIN));
    assert_structure(&base, &seed);
}

/// Without the mirror the pair is two tiers: the old one and a new one right after it.
#[test]
fn a_split_without_mirror_adds_a_tier_after_the_old_one() {
    let base = mirrorless_base();
    let seed = build(&base, &params(PAVILION_MAIN, 1, 0.8)).expect("the mains split in two tiers");
    let added = PAVILION_MAIN + 1;
    assert_eq!(seed.design.tiers.len(), base.design.tiers.len() + 1);
    assert_eq!(
        seed.design.tiers[PAVILION_MAIN].indices,
        vec![11.0, 23.0, 35.0, 47.0, 59.0, 71.0, 83.0, 95.0]
    );
    assert_eq!(
        seed.design.tiers[added].indices,
        vec![1.0, 13.0, 25.0, 37.0, 49.0, 61.0, 73.0, 85.0]
    );
    let angle = seed.design.tiers[PAVILION_MAIN].angle_deg;
    assert_eq!(
        angle.to_bits(),
        seed.design.tiers[added].angle_deg.to_bits()
    );
    assert!((angle.abs() - (base.design.tiers[PAVILION_MAIN].angle_deg.abs() + 0.8)).abs() < 1e-9);
    assert!(angle.is_sign_negative(), "the pair stays on the pavilion");
    assert_eq!(
        seed.design.tiers[PAVILION_MAIN].constraint,
        seed.design.tiers[added].constraint
    );
    for (position, id) in base.design.tier_ids.iter().enumerate() {
        let moved = position + usize::from(position > PAVILION_MAIN);
        assert_eq!(seed.design.tier_id_at(moved), Some(*id), "old ids stay");
    }
    assert!(!base.design.tier_ids.contains(&seed.design.tier_ids[added]));
    assert_eq!(seed.params.count_change, Some(1));
    assert_eq!(seed.params.tier_codes.len(), 2);
    assert_eq!(
        seed.params.tier_codes[1],
        tier_codes(&seed.design)[added],
        "the sentence names the new tier by the code it has"
    );
    assert!(seed.refine_tiers.contains(&PAVILION_MAIN));
    assert!(seed.refine_tiers.contains(&added));
    assert_structure(&base, &seed);
}

/// The sign of the offset swaps the two sets between the old and the new tier.
#[test]
fn a_negative_offset_gives_the_new_tier_the_lower_side() {
    let base = mirrorless_base();
    let seed = build(&base, &params(PAVILION_MAIN, -1, 0.0)).expect("the mains split");
    assert_eq!(
        seed.design.tiers[PAVILION_MAIN].indices,
        vec![1.0, 13.0, 25.0, 37.0, 49.0, 61.0, 73.0, 85.0]
    );
    assert_eq!(
        seed.design.tiers[PAVILION_MAIN + 1].indices,
        vec![11.0, 23.0, 35.0, 47.0, 59.0, 71.0, 83.0, 95.0]
    );
}

/// The builder refuses what the row says it refuses.
#[test]
fn build_refuses_what_its_row_refuses() {
    let base = brilliant_base();
    for tier in [TABLE, STAR, CROWN_MAIN, GIRDLE, CULET, 99] {
        let refusal = build(&base, &params(tier, 1, 0.0)).expect_err("not a pavilion tier");
        assert_eq!(refusal, BuildRefusal::NotApplicable, "tier {tier}");
    }
    for teeth in [0, 6, -6] {
        let refusal =
            build(&base, &params(PAVILION_MAIN, teeth, 0.0)).expect_err("no room on the gear");
        assert_eq!(refusal, BuildRefusal::NoIndexSet, "teeth {teeth}");
    }
    let refusal = build(&base, &params(LOWER_GIRDLE, 1, 0.0)).expect_err("no tooth between");
    assert_eq!(refusal, BuildRefusal::NoIndexSet);

    let mut design = brilliant();
    design.cheater_offsets_deg.insert(PAVILION_MAIN, 0.5);
    let offset_base = BaseAnalysis::build(&design, &diamond(), None).expect("the design solves");
    let refusal = build(&offset_base, &params(PAVILION_MAIN, 1, 0.0))
        .expect_err("a cheater offset would stay with one tier only");
    assert_eq!(refusal, BuildRefusal::NotApplicable);
}

/// An angle that is unsafe, under the safety margin or not a number is refused.
#[test]
fn build_refuses_an_angle_that_is_not_allowed() {
    let base = brilliant_base();
    for offset in [-30.0, 200.0, f64::NAN] {
        let refusal =
            build(&base, &params(PAVILION_MAIN, 1, offset)).expect_err("the angle is not allowed");
        assert_eq!(refusal, BuildRefusal::AngleNotAllowed, "offset {offset}");
    }
    assert!(build(&base, &params(PAVILION_MAIN, 1, 1.6)).is_ok());
}

/// The seeds come in the fixed grid order, numbered by position, and two calls agree.
#[test]
fn the_seeds_follow_the_fixed_grid() {
    let base = brilliant_base();
    let seeds = PavilionSplit.seeds(&base, &SeedLimits::new(40));
    assert_ne!(seeds, [] as [Seed; 0]);
    assert!(seeds.len() <= SPLIT_ANGLE_OFFSETS_DEG.len() * SPLIT_TEETH.len());
    assert_eq!(seeds, PavilionSplit.seeds(&base, &SeedLimits::new(40)));
    let mut grid = SPLIT_ANGLE_OFFSETS_DEG
        .iter()
        .flat_map(|&offset| SPLIT_TEETH.iter().map(move |&teeth| (offset, teeth)));
    for (position, seed) in seeds.iter().enumerate() {
        assert_eq!(seed.params.ordinal, position);
        assert_eq!(seed.family(), MoveFamily::Split);
        assert_eq!(seed.params.tiers, [PAVILION_MAIN]);
        let pair = (
            seed.params.angle_offset_deg.expect("an offset"),
            seed.params.teeth.expect("a tooth offset"),
        );
        assert!(grid.any(|point| point == pair), "the seeds follow the grid");
    }
    assert_eq!(seeds[0].params.teeth, Some(1));
    assert_eq!(seeds[0].params.angle_offset_deg, Some(0.0));
}

/// The seed limit cuts the list short without changing the seeds that stay.
#[test]
fn the_seed_limit_keeps_the_first_seeds() {
    let base = brilliant_base();
    let all = PavilionSplit.seeds(&base, &SeedLimits::new(40));
    let few = PavilionSplit.seeds(&base, &SeedLimits::new(3));
    let first: Vec<Seed> = all.iter().take(3).cloned().collect();
    assert_eq!(few, first);
    assert_eq!(
        PavilionSplit.seeds(&base, &SeedLimits::new(0)),
        [] as [Seed; 0]
    );
}

/// The block restriction and the switches of the run are honoured.
#[test]
fn the_options_of_the_run_are_honoured() {
    let base = brilliant_base();
    let mut limits = SeedLimits::new(40);
    assert_ne!(PavilionSplit.seeds(&base, &limits), [] as [Seed; 0]);
    limits.options.block = Some(Block::Pavilion);
    assert_ne!(PavilionSplit.seeds(&base, &limits), [] as [Seed; 0]);
    limits.options.block = Some(Block::Crown);
    assert_eq!(PavilionSplit.seeds(&base, &limits), [] as [Seed; 0]);
    limits.options.block = Some(Block::Girdle);
    assert_eq!(PavilionSplit.seeds(&base, &limits), [] as [Seed; 0]);
    limits.options.block = None;
    limits.options.switches = limits.options.switches.with(Switch::AddFacets, false);
    assert_eq!(PavilionSplit.seeds(&base, &limits), [] as [Seed; 0]);
    limits.options.switches = limits.options.switches.with(Switch::AddFacets, true);
    limits.options.families = Some(BTreeSet::from([MoveFamily::Table]));
    assert_eq!(PavilionSplit.seeds(&base, &limits), [] as [Seed; 0]);
}

/// Every seed on both fixtures solves, keeps whole orbits and safe angles, and either passes the
/// gate with the meets, the girdle and the outline of the base or fails it for the stone's reasons.
#[test]
fn every_seed_is_built_to_pass_the_gate() {
    for base in [brilliant_base(), mirrorless_base()] {
        let seeds = PavilionSplit.seeds(&base, &SeedLimits::new(40));
        assert_ne!(seeds, [] as [Seed; 0]);
        for seed in &seeds {
            assert_structure(&base, seed);
            assert_gate_outcome(&base, seed);
        }
    }
}

/// A split of the Standard Round Brilliant template, whose pins sit exactly on its meet points:
/// the tiers cut after the split tier are adopted at corners that name its old facets, and those
/// facets leave the tier when its index set is split. The builder clears the stale picks,
/// measures the new corners and solves, and the gate passes the seed.
#[test]
fn a_split_of_an_exact_template_repicks_its_adopted_dependants() {
    use crate::{
        design::{Design, MeetPickLoss, MeetPickState},
        templates::TEMPLATES,
    };
    let spec = &TEMPLATES[0];
    let design = Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers());
    let base =
        BaseAnalysis::build(&design, &diamond(), None).expect("the template solves and closes");
    let main = design
        .tiers
        .iter()
        .position(|tier| tier.name == "Pavilion Main")
        .expect("the template has a pavilion main");
    let seed = build(&base, &params(main, 1, 0.0)).expect("the mains of the template split");
    let solved = seed.design.solve().expect("the split seed solves");
    let states = seed.design.meet_pick_states(&solved);
    assert!(
        states
            .iter()
            .all(|(_, state)| *state != MeetPickState::Lost(MeetPickLoss::FacetRemoved)),
        "no pick names a facet the split removed: {states:?}"
    );
    let index_of = |name: &str| {
        seed.design
            .tiers
            .iter()
            .position(|tier| tier.name == name)
            .unwrap_or_else(|| panic!("the template has a {name} tier"))
    };
    let main_id = seed.design.tier_id_at(main).expect("the main keeps its id");
    let pick = seed
        .design
        .tier_meet_pick(index_of("Lower Girdle"))
        .expect("the lower girdle takes a new corner");
    assert!(
        pick.facets.iter().any(|facet| facet.tier == main_id),
        "the lower girdle's corner names the split mains: {pick:?}"
    );
    let culet = index_of("Culet");
    assert_eq!(
        seed.design.tiers[culet].constraint, base.design.tiers[culet].constraint,
        "the culet keeps its authored depth: the apex corner would vanish its facet"
    );
    assert!(
        seed.design.tier_meet_pick(culet).is_none(),
        "the culet takes no corner at the apex"
    );
    check_stone(&base, &seed.design, seed.family(), GateRules::default())
        .expect("the split of a meet-point template passes the gate");
}
