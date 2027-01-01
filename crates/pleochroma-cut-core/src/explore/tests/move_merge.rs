//! Tests of M9, the merge of two neighbouring tiers, on the standard round
//! brilliant, whose pavilion mains and lower girdle are the one pair that merges.

use super::{LOWER_GIRDLE, PAVILION_MAIN, brilliant_base};
use crate::{
    design::Design,
    explore::{
        gate::check,
        moves::{
            BuildRefusal, Move, Seed, SeedLimits,
            merge::{MERGE_MAX_ANGLE_GAP_DEG, MergeParams, TierMerge, build},
        },
        types::{
            ExploreOptions, GateFailure, GateFailureKind, GirdleState, MoveFamily, Switch,
            Switches, WeaknessKind,
        },
    },
    orbit::{OrbitUnit, orbit_units},
};
use pleochroma::geometry::meet_solver::Block;

/// Whether the gate failed for a reason that only a faulty builder can cause.
fn builder_fault(failure: &GateFailure) -> bool {
    matches!(
        failure.kind,
        GateFailureKind::Solve
            | GateFailureKind::OffGear
            | GateFailureKind::IncompleteOrbit
            | GateFailureKind::UnsafeAngle
            | GateFailureKind::Relations
            | GateFailureKind::DuplicateName
            | GateFailureKind::OutlineChanged
    )
}

/// Whether every tier of the design has complete orbits.
fn complete_orbits(design: &Design) -> bool {
    design.tiers.iter().all(|tier| {
        orbit_units(&tier.indices, &design.meta)
            .iter()
            .all(OrbitUnit::is_complete)
    })
}

/// The merge of the lower girdle into the pavilion mains.
fn mains_take_the_lower_girdle() -> MergeParams {
    MergeParams {
        tier: PAVILION_MAIN,
        partner: LOWER_GIRDLE,
    }
}

#[test]
fn it_applies_where_a_pair_can_merge() {
    let base = brilliant_base();
    let applicability = TierMerge.applies(&base).expect("the pavilion pair merges");
    assert_eq!(applicability.addresses, [] as [WeaknessKind; 0]);
    assert!(!applicability.control);
    assert_eq!(TierMerge.family(), MoveFamily::Merge);
}

#[test]
fn the_pair_is_within_the_angle_gap_of_the_row() {
    let base = brilliant_base();
    let gap = (base.design.tiers[PAVILION_MAIN].angle_deg
        - base.design.tiers[LOWER_GIRDLE].angle_deg)
        .abs();
    assert!(gap <= MERGE_MAX_ANGLE_GAP_DEG);
}

#[test]
fn the_merged_tier_holds_both_index_sets_and_the_mean_angle() {
    let base = brilliant_base();
    let seed = build(&base, &mains_take_the_lower_girdle()).expect("the pair merges");
    assert_eq!(seed.family(), MoveFamily::Merge);
    assert_eq!(seed.design.tiers.len(), base.design.tiers.len() - 1);
    let kept_id = base.design.tier_id_at(PAVILION_MAIN).expect("an id");
    let gone_id = base.design.tier_id_at(LOWER_GIRDLE).expect("an id");
    assert!(seed.design.index_of_tier_id(gone_id).is_none());
    let kept = seed
        .design
        .index_of_tier_id(kept_id)
        .expect("the kept tier keeps its id");
    let merged = &seed.design.tiers[kept];
    let mut union: Vec<f64> = base.design.tiers[PAVILION_MAIN]
        .indices
        .iter()
        .chain(&base.design.tiers[LOWER_GIRDLE].indices)
        .copied()
        .collect();
    union.sort_by(f64::total_cmp);
    assert_eq!(merged.indices, union);
    let outer = base.design.tiers[LOWER_GIRDLE].angle_deg;
    let inner = base.design.tiers[PAVILION_MAIN].angle_deg;
    assert!(merged.angle_deg <= inner.max(outer) && merged.angle_deg >= inner.min(outer));
    assert_eq!(seed.params.angle_deg, Some(merged.angle_deg));
    assert_eq!(seed.params.count_change, Some(-1));
    assert_eq!(seed.params.tiers, vec![PAVILION_MAIN, LOWER_GIRDLE]);
    assert!(seed.design.solve().is_ok());
    assert!(complete_orbits(&seed.design));
    assert!(seed.refine_tiers.contains(&kept));
}

#[test]
fn the_gate_finds_no_fault_of_the_builder_in_the_merge() {
    let base = brilliant_base();
    let seed = build(&base, &mains_take_the_lower_girdle()).expect("the pair merges");
    match check(&base, &seed.design, MoveFamily::Merge) {
        Ok(gated) => {
            assert!(!gated.outline_changed);
            assert!(gated.floating.len() <= base.floating.len());
            if base.girdle_state() == GirdleState::Level {
                assert_eq!(gated.girdle, GirdleState::Level);
            }
        }
        Err(failure) => assert!(!builder_fault(&failure), "{failure:?}"),
    }
}

#[test]
fn build_refuses_what_its_row_refuses() {
    let base = brilliant_base();
    let refuse = |tier: usize, partner: usize| {
        build(&base, &MergeParams { tier, partner }).expect_err("the builder refuses")
    };
    assert_eq!(
        refuse(PAVILION_MAIN, PAVILION_MAIN),
        BuildRefusal::NoMergePartner
    );
    assert_eq!(refuse(2, PAVILION_MAIN), BuildRefusal::NoMergePartner);
    assert_eq!(refuse(0, 1), BuildRefusal::NoMergePartner);
    assert_eq!(refuse(1, 2), BuildRefusal::NoMergePartner);
    assert_eq!(refuse(2, 3), BuildRefusal::NoMergePartner);
    assert_eq!(refuse(PAVILION_MAIN, 99), BuildRefusal::NoMergePartner);
}

#[test]
fn seeds_come_in_a_fixed_numbered_order_and_name_the_pair_the_row_allows() {
    let base = brilliant_base();
    let limits = SeedLimits::new(8);
    let seeds = TierMerge.seeds(&base, &limits);
    assert_ne!(seeds, [] as [Seed; 0]);
    assert_eq!(seeds, TierMerge.seeds(&base, &limits));
    for (position, seed) in seeds.iter().enumerate() {
        assert_eq!(seed.family(), MoveFamily::Merge);
        assert_eq!(seed.params.ordinal, position);
        assert_eq!(seed.design.tiers.len(), base.design.tiers.len() - 1);
        assert!(complete_orbits(&seed.design));
        assert!(seed.design.solve().is_ok());
    }
}

#[test]
fn the_options_and_the_block_restriction_narrow_the_seeds() {
    let base = brilliant_base();
    let mut off = SeedLimits::new(8);
    off.options = ExploreOptions {
        switches: Switches::ALL_ON.with(Switch::RemoveOrMerge, false),
        ..ExploreOptions::default()
    };
    assert_eq!(TierMerge.seeds(&base, &off), [] as [Seed; 0]);
    let mut crown_only = SeedLimits::new(8);
    crown_only.options.block = Some(Block::Crown);
    assert_eq!(TierMerge.seeds(&base, &crown_only), [] as [Seed; 0]);
    assert_eq!(TierMerge.seeds(&base, &SeedLimits::new(0)), [] as [Seed; 0]);
}
