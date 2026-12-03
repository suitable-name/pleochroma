//! Tests of M11, the angle shift of one tier pair (blueprint 3.5), on the standard round brilliant.
//!
//! The brilliant pins every tier to a depth, so the meet-preserving projection may find no state
//! that holds the junctions for a shift; what the tests prove is what holds for every seed that
//! comes out, and what the builder refuses.

use super::{GIRDLE, PAVILION_MAIN, brilliant_base};
use crate::explore::{
    gate::check,
    moves::{
        BuildRefusal, Move, Seed, SeedLimits,
        pair::{PAIR_SHIFTS_DEG, PairParams, TierPairShift, build},
    },
    types::{GateFailure, GateFailureKind, GirdleState, MoveFamily, WeaknessKind},
};
use pleochroma::geometry::meet_solver::Block;

/// The crown main of the brilliant.
const CROWN_MAIN: usize = 2;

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

/// A shift of the crown main and the pavilion main.
fn shift(crown_shift_deg: f64, pavilion_shift_deg: f64) -> PairParams {
    PairParams {
        crown_tier: CROWN_MAIN,
        pavilion_tier: PAVILION_MAIN,
        crown_shift_deg,
        pavilion_shift_deg,
    }
}

#[test]
fn it_is_a_control_that_applies_to_every_design_with_both_blocks() {
    let base = brilliant_base();
    let applicability = TierPairShift
        .applies(&base)
        .expect("a crown and a pavilion tier");
    assert!(applicability.control);
    assert_eq!(applicability.addresses, [] as [WeaknessKind; 0]);
    assert_eq!(TierPairShift.family(), MoveFamily::Pair);
    assert!(MoveFamily::Pair.is_control());
}

#[test]
fn the_grid_is_sixteen_shifts_of_one_or_two_degrees() {
    assert_eq!(PAIR_SHIFTS_DEG.len(), 16);
    for &(crown, pavilion) in &PAIR_SHIFTS_DEG {
        assert!([1.0, 2.0].contains(&crown.abs()));
        assert!([1.0, 2.0].contains(&pavilion.abs()));
    }
    for (position, pair) in PAIR_SHIFTS_DEG.iter().enumerate() {
        assert!(
            !PAIR_SHIFTS_DEG[..position].contains(pair),
            "{pair:?} twice"
        );
    }
}

#[test]
fn build_refuses_what_its_row_refuses() {
    let base = brilliant_base();
    let refuse = |params: PairParams| build(&base, &params).expect_err("the builder refuses");
    assert_eq!(refuse(shift(0.0, 0.0)), BuildRefusal::NotApplicable);
    assert_eq!(
        refuse(PairParams {
            crown_tier: PAVILION_MAIN,
            ..shift(1.0, 1.0)
        }),
        BuildRefusal::NotApplicable,
        "a pavilion tier is no crown tier"
    );
    assert_eq!(
        refuse(PairParams {
            pavilion_tier: GIRDLE,
            ..shift(1.0, 1.0)
        }),
        BuildRefusal::NotApplicable,
        "a girdle tier is no pavilion tier"
    );
    assert_eq!(
        refuse(PairParams {
            crown_tier: 99,
            ..shift(1.0, 1.0)
        }),
        BuildRefusal::NotApplicable
    );
    assert_eq!(refuse(shift(f64::NAN, 0.0)), BuildRefusal::AngleNotAllowed);
    assert_eq!(
        refuse(shift(-40.0, 0.0)),
        BuildRefusal::AngleNotAllowed,
        "the crown angle would change its sign"
    );
    assert_eq!(
        refuse(shift(0.0, -30.0)),
        BuildRefusal::AngleNotAllowed,
        "the pavilion would end below the critical angle"
    );
}

#[test]
fn a_shift_either_builds_a_seed_that_moves_the_pair_or_is_refused_by_the_projection() {
    let base = brilliant_base();
    match build(&base, &shift(1.0, 1.0)) {
        Ok(seed) => {
            assert_eq!(seed.family(), MoveFamily::Pair);
            assert_eq!(seed.design.tiers.len(), base.design.tiers.len());
            assert!(seed.design.tier_ids_eq(&base.design));
            assert!(
                (seed.design.tiers[CROWN_MAIN].angle_deg - base.design.tiers[CROWN_MAIN].angle_deg)
                    .abs()
                    > 1e-6
                    || (seed.design.tiers[PAVILION_MAIN].angle_deg
                        - base.design.tiers[PAVILION_MAIN].angle_deg)
                        .abs()
                        > 1e-6
            );
            assert_eq!(seed.params.tiers, vec![CROWN_MAIN, PAVILION_MAIN]);
            assert!(seed.refine_tiers.contains(&CROWN_MAIN));
            assert!(seed.refine_tiers.contains(&PAVILION_MAIN));
        }
        Err(refusal) => assert_eq!(refusal, BuildRefusal::EditRefused),
    }
}

#[test]
fn seeds_come_in_a_fixed_numbered_order_and_hold_what_the_gate_holds() {
    let base = brilliant_base();
    let limits = SeedLimits::new(16);
    let seeds = TierPairShift.seeds(&base, &limits);
    assert!(seeds.len() <= 16);
    assert_eq!(seeds, TierPairShift.seeds(&base, &limits));
    for (position, seed) in seeds.iter().enumerate() {
        assert_eq!(seed.family(), MoveFamily::Pair);
        assert_eq!(seed.params.ordinal, position);
        assert_eq!(seed.design.tiers.len(), base.design.tiers.len());
        assert!(seed.design.tier_ids_eq(&base.design));
        assert!(seed.design.solve().is_ok());
        match check(&base, &seed.design, MoveFamily::Pair) {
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
}

#[test]
fn the_block_restriction_shifts_one_tier_alone() {
    let base = brilliant_base();
    let mut limits = SeedLimits::new(16);
    limits.options.block = Some(Block::Pavilion);
    let seeds = TierPairShift.seeds(&base, &limits);
    assert!(seeds.len() <= 4);
    for seed in &seeds {
        assert_eq!(
            seed.design.tiers[CROWN_MAIN].angle_deg,
            base.design.tiers[CROWN_MAIN].angle_deg
        );
    }
    limits.options.block = Some(Block::Girdle);
    assert_eq!(TierPairShift.seeds(&base, &limits), [] as [Seed; 0]);
}

#[test]
fn the_number_of_seeds_is_capped() {
    let base = brilliant_base();
    assert!(TierPairShift.seeds(&base, &SeedLimits::new(2)).len() <= 2);
    assert_eq!(
        TierPairShift.seeds(&base, &SeedLimits::new(0)),
        [] as [Seed; 0]
    );
}
