//! Tests of M8, the girdle facets: the doubling of the girdle and the removal of a
//! clipping tier, on the standard round brilliant.

use super::{GIRDLE, brilliant_base, diamond};
use crate::{
    design::{Design, is_girdle_angle},
    explore::{
        base::BaseAnalysis,
        gate::check,
        moves::{
            BuildRefusal, Move, Seed, SeedLimits,
            girdle::{GirdleChange, GirdleFacets, GirdleParams, build},
        },
        types::{
            ExploreOptions, GateFailure, GateFailureKind, GirdleState, MoveFamily, Switch,
            Switches, WeaknessKind,
        },
    },
    orbit::{OrbitUnit, expected_orbit, orbit_units},
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint};

/// Limits of a run that may change the outline.
fn outline_may_change(max_seeds: usize) -> SeedLimits {
    SeedLimits {
        max_seeds,
        options: ExploreOptions {
            switches: Switches::ALL_ON.with(Switch::KeepOutline, false),
            ..ExploreOptions::default()
        },
    }
}

/// The girdle positions between the facets of the brilliant's girdle: every sixth tooth, shifted by
/// three, under the 8-fold mirrored symmetry of the 96-tooth gear.
fn bisector_set() -> Vec<f64> {
    expected_orbit(3.0, 8, true, 96)
}

/// The doubling of the brilliant's girdle.
fn doubling() -> GirdleParams {
    GirdleParams {
        change: GirdleChange::Add,
        tier: GIRDLE,
        index_set: bisector_set(),
    }
}

/// Whether the gate failed for a reason that only a faulty builder can cause.
fn builder_fault(failure: &GateFailure) -> bool {
    matches!(
        failure.kind,
        GateFailureKind::Solve
            | GateFailureKind::NotClosed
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

/// The brilliant's girdle, doubled.
fn doubled() -> Seed {
    build(&brilliant_base(), &doubling()).expect("the bisector set doubles the girdle")
}

#[test]
fn the_outline_is_kept_by_default() {
    let base = brilliant_base();
    assert_eq!(
        GirdleFacets.seeds(&base, &SeedLimits::new(8)),
        [] as [Seed; 0]
    );
}

#[test]
fn a_block_restriction_leaves_the_girdle_alone() {
    let base = brilliant_base();
    let mut limits = outline_may_change(8);
    limits.options.block = Some(Block::Pavilion);
    assert_eq!(GirdleFacets.seeds(&base, &limits), [] as [Seed; 0]);
}

#[test]
fn it_applies_to_a_design_with_a_girdle() {
    let base = brilliant_base();
    let applicability = GirdleFacets
        .applies(&base)
        .expect("the brilliant has a girdle");
    assert_eq!(applicability.addresses, [] as [WeaknessKind; 0]);
    assert!(!applicability.control);
    assert_eq!(GirdleFacets.family(), MoveFamily::Girdle);
}

#[test]
fn the_doubling_adds_one_girdle_tier_at_the_old_half_width() {
    let base = brilliant_base();
    let seed = doubled();
    assert_eq!(seed.family(), MoveFamily::Girdle);
    assert_eq!(seed.design.tiers.len(), base.design.tiers.len() + 1);
    let added = &seed.design.tiers[GIRDLE + 1];
    assert!(is_girdle_angle(added.angle_deg));
    assert_eq!(added.name, "G2");
    assert_eq!(added.indices, bisector_set());
    let MeetConstraint::ScaleReference(width) = &added.constraint else {
        panic!("the new girdle tier is pinned to the half-width of the old one");
    };
    assert!((width - base.solved[GIRDLE].mast.abs()).abs() < 1e-12);
    assert_eq!(seed.params.count_change, Some(1));
    assert_eq!(seed.params.tiers, vec![GIRDLE]);
    assert!(seed.refine_tiers.contains(&(GIRDLE + 1)));
}

#[test]
fn old_tiers_keep_their_ids_and_the_new_tier_gets_a_fresh_one() {
    let base = brilliant_base();
    let seed = doubled();
    for id in &base.design.tier_ids {
        assert!(seed.design.index_of_tier_id(*id).is_some());
    }
    let fresh = seed
        .design
        .tier_id_at(GIRDLE + 1)
        .expect("the new tier has an id");
    assert!(!base.design.tier_ids.contains(&fresh));
}

#[test]
fn the_gate_may_judge_the_changed_outline_but_finds_no_fault_of_the_builder() {
    let base = brilliant_base();
    let seed = doubled();
    assert!(complete_orbits(&seed.design));
    match check(&base, &seed.design, MoveFamily::Girdle) {
        Ok(gated) => {
            assert!(gated.outline_changed);
            assert!(gated.floating.len() <= base.floating.len());
            if base.girdle_state() == GirdleState::Level {
                assert_eq!(gated.girdle, GirdleState::Level);
            }
        }
        Err(failure) => assert!(!builder_fault(&failure), "{failure:?}"),
    }
}

#[test]
fn a_removal_takes_the_added_tier_away_again() {
    let base = brilliant_base();
    let grown: BaseAnalysis = BaseAnalysis::build(&doubled().design, &diamond(), None)
        .expect("the doubled brilliant solves and closes");
    let removal = GirdleParams {
        change: GirdleChange::Remove,
        tier: GIRDLE + 1,
        index_set: Vec::new(),
    };
    let seed = build(&grown, &removal).expect("the added girdle tier can go again");
    assert_eq!(seed.design.tiers.len(), base.design.tiers.len());
    assert_eq!(seed.params.count_change, Some(-1));
    for (now, before) in seed.design.tiers.iter().zip(&base.design.tiers) {
        assert_eq!(now.name, before.name);
        assert_eq!(now.indices, before.indices);
        assert_eq!(now.angle_deg, before.angle_deg);
    }
}

#[test]
fn build_refuses_what_its_row_refuses() {
    let base = brilliant_base();
    let refuse = |params: GirdleParams| build(&base, &params).expect_err("the builder refuses");
    let add = |tier: usize, index_set: Vec<f64>| GirdleParams {
        change: GirdleChange::Add,
        tier,
        index_set,
    };
    assert_eq!(refuse(add(0, bisector_set())), BuildRefusal::NotApplicable);
    assert_eq!(refuse(add(99, bisector_set())), BuildRefusal::NotApplicable);
    assert_eq!(
        refuse(add(GIRDLE, expected_orbit(0.0, 8, true, 96))),
        BuildRefusal::NoIndexSet,
        "a set that shares teeth with the girdle"
    );
    assert_eq!(
        refuse(add(GIRDLE, vec![3.0])),
        BuildRefusal::NoIndexSet,
        "a set that is no complete orbit"
    );
    assert_eq!(refuse(add(GIRDLE, Vec::new())), BuildRefusal::NoIndexSet);
    let remove = |tier: usize| GirdleParams {
        change: GirdleChange::Remove,
        tier,
        index_set: Vec::new(),
    };
    assert_eq!(
        refuse(remove(GIRDLE)),
        BuildRefusal::NotApplicable,
        "the only girdle tier stays"
    );
    assert_eq!(refuse(remove(0)), BuildRefusal::NotApplicable);
}

#[test]
fn seeds_come_in_a_fixed_numbered_order() {
    let base = brilliant_base();
    let limits = outline_may_change(8);
    let seeds = GirdleFacets.seeds(&base, &limits);
    assert_ne!(seeds, [] as [Seed; 0]);
    assert!(seeds.len() <= 8);
    assert_eq!(seeds, GirdleFacets.seeds(&base, &limits));
    for (position, seed) in seeds.iter().enumerate() {
        assert_eq!(seed.family(), MoveFamily::Girdle);
        assert_eq!(seed.params.ordinal, position);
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
}

#[test]
fn every_seed_solves_and_holds_gear_and_symmetry() {
    let base = brilliant_base();
    for seed in GirdleFacets.seeds(&base, &outline_may_change(8)) {
        assert!(complete_orbits(&seed.design));
        assert!(seed.design.solve().is_ok());
        if let Err(failure) = check(&base, &seed.design, MoveFamily::Girdle) {
            assert!(!builder_fault(&failure), "{failure:?}");
        }
    }
}

#[test]
fn the_number_of_seeds_is_capped() {
    let base = brilliant_base();
    assert!(GirdleFacets.seeds(&base, &outline_may_change(1)).len() <= 1);
    assert_eq!(
        GirdleFacets.seeds(&base, &outline_may_change(0)),
        [] as [Seed; 0]
    );
}
