//! Tests of M10, the removal of a weak tier, on the standard round brilliant.

use super::{GIRDLE, LOWER_GIRDLE, brilliant_base};
use crate::{
    design::Design,
    explore::{
        gate::check,
        moves::{
            BuildRefusal, Move, Seed, SeedLimits,
            remove::{RemovalParams, WeakTierRemoval, build},
        },
        types::{
            ExploreOptions, GateFailure, GateFailureKind, GirdleState, MoveFamily, Switch,
            Switches, WeaknessKind,
        },
    },
    orbit::{OrbitUnit, orbit_units},
};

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

#[test]
fn it_applies_where_a_tier_can_go() {
    let base = brilliant_base();
    let applicability = WeakTierRemoval
        .applies(&base)
        .expect("the brilliant has tiers that can go");
    assert_eq!(applicability.addresses, [] as [WeaknessKind; 0]);
    assert!(!applicability.control);
    assert_eq!(WeakTierRemoval.family(), MoveFamily::Remove);
}

#[test]
fn build_refuses_the_table_the_girdle_and_unknown_tiers() {
    let base = brilliant_base();
    for tier in [0, GIRDLE, 99] {
        let refusal = build(&base, &RemovalParams { tier }).expect_err("the builder refuses");
        assert_eq!(refusal, BuildRefusal::NotApplicable, "tier {tier}");
    }
}

#[test]
fn the_lower_girdle_goes_and_every_other_tier_keeps_its_id() {
    let base = brilliant_base();
    let seed = build(&base, &RemovalParams { tier: LOWER_GIRDLE })
        .expect("the lower girdle can be removed");
    assert_eq!(seed.family(), MoveFamily::Remove);
    assert_eq!(seed.design.tiers.len(), base.design.tiers.len() - 1);
    let gone = base.design.tier_id_at(LOWER_GIRDLE).expect("an id");
    assert!(seed.design.index_of_tier_id(gone).is_none());
    for (position, id) in base.design.tier_ids.iter().enumerate() {
        if position != LOWER_GIRDLE {
            assert!(seed.design.index_of_tier_id(*id).is_some());
        }
    }
    assert_eq!(seed.params.tiers, vec![LOWER_GIRDLE]);
    assert_eq!(seed.params.count_change, Some(-1));
    assert_eq!(
        seed.params.tier_codes,
        vec![base.codes[LOWER_GIRDLE].clone()]
    );
    assert!(seed.design.solve().is_ok());
    assert!(complete_orbits(&seed.design));
    assert!(
        seed.refine_tiers
            .iter()
            .all(|&tier| tier < seed.design.tiers.len())
    );
    assert!(
        seed.adopts
            .iter()
            .all(|&tier| tier < seed.design.tiers.len())
    );
}

#[test]
fn a_removal_holds_the_outline_and_the_gate_finds_no_fault_of_the_builder() {
    let base = brilliant_base();
    let seed = build(&base, &RemovalParams { tier: LOWER_GIRDLE })
        .expect("the lower girdle can be removed");
    match check(&base, &seed.design, MoveFamily::Remove) {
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
fn the_options_switch_the_move_off() {
    let base = brilliant_base();
    let mut limits = SeedLimits::new(8);
    limits.options = ExploreOptions {
        switches: Switches::ALL_ON.with(Switch::RemoveOrMerge, false),
        ..ExploreOptions::default()
    };
    assert_eq!(WeakTierRemoval.seeds(&base, &limits), [] as [Seed; 0]);
}

#[test]
fn seeds_come_in_a_fixed_numbered_order_and_every_one_solves() {
    let base = brilliant_base();
    let limits = SeedLimits::new(8);
    let seeds = WeakTierRemoval.seeds(&base, &limits);
    assert!(seeds.len() <= 4);
    assert_eq!(seeds, WeakTierRemoval.seeds(&base, &limits));
    for (position, seed) in seeds.iter().enumerate() {
        assert_eq!(seed.family(), MoveFamily::Remove);
        assert_eq!(seed.params.ordinal, position);
        assert_eq!(seed.design.tiers.len(), base.design.tiers.len() - 1);
        assert!(seed.design.solve().is_ok());
        assert!(complete_orbits(&seed.design));
        if let Err(failure) = check(&base, &seed.design, MoveFamily::Remove) {
            assert!(!builder_fault(&failure), "{failure:?}");
        }
    }
}

#[test]
fn the_number_of_seeds_is_capped() {
    let base = brilliant_base();
    assert!(WeakTierRemoval.seeds(&base, &SeedLimits::new(1)).len() <= 1);
    assert_eq!(
        WeakTierRemoval.seeds(&base, &SeedLimits::new(0)),
        [] as [Seed; 0]
    );
}
