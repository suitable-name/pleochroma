//! Tests of M6, the pavilion angles: the seed grid, what a seed changes, the refusals and the gate.

use super::{PAVILION_MAIN, brilliant_base};
use crate::explore::{
    base::BaseAnalysis,
    gate::check,
    moves::{
        BuildRefusal, Move, Seed, SeedLimits,
        pavilion::{
            PAVILION_CLEAR_OF_CRITICAL_DEG, PAVILION_FACTORS, PavilionAngles, PavilionParams, build,
        },
    },
    types::{ExploreOptions, GirdleState, MoveFamily, WeaknessKind},
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint};

/// The base of the brilliant with its pavilion block turned into a crown block, so it has no
/// pavilion facet tier.
fn base_without_pavilion() -> BaseAnalysis {
    let mut base = brilliant_base();
    for block in &mut base.blocks {
        if *block == Block::Pavilion {
            *block = Block::Crown;
        }
    }
    base
}

/// The move is a control that applies to every design with pavilion facets.
#[test]
fn it_is_a_control_that_applies_to_the_brilliant() {
    let base = brilliant_base();
    let applies = PavilionAngles
        .applies(&base)
        .expect("the brilliant has pavilion facets");
    assert!(applies.control);
    assert_eq!(applies.addresses, [] as [WeaknessKind; 0]);
    assert_eq!(PavilionAngles.family(), MoveFamily::Pavilion);
    assert!(PavilionAngles.family().is_control());
    assert!(PavilionAngles.applies(&base_without_pavilion()).is_none());
}

/// The seeds are the same list in the same order on every call, numbered by position and no more
/// than the limit, and the brilliant gets at least one.
#[test]
fn the_seed_order_is_fixed_and_capped() {
    let base = brilliant_base();
    let limits = SeedLimits::new(8);
    let first = PavilionAngles.seeds(&base, &limits);
    let second = PavilionAngles.seeds(&base, &limits);
    assert_eq!(first, second);
    assert_ne!(
        first,
        [] as [Seed; 0],
        "the control always has something to show"
    );
    assert!(first.len() <= PAVILION_FACTORS.len());
    let factors: Vec<f64> = first
        .iter()
        .map(|seed| seed.params.amount.expect("the factor is recorded"))
        .collect();
    let in_grid_order: Vec<f64> = PAVILION_FACTORS
        .iter()
        .copied()
        .filter(|factor| factors.contains(factor))
        .collect();
    assert_eq!(factors, in_grid_order);
    for (at, seed) in first.iter().enumerate() {
        assert_eq!(seed.params.ordinal, at);
    }
    assert_eq!(
        PavilionAngles.seeds(&base, &SeedLimits::new(0)),
        [] as [Seed; 0]
    );
    assert!(PavilionAngles.seeds(&base, &SeedLimits::new(1)).len() <= 1);
}

/// A crown-only run gets no pavilion change.
#[test]
fn the_block_restriction_is_honoured() {
    let base = brilliant_base();
    let limits = SeedLimits {
        max_seeds: 8,
        options: ExploreOptions {
            block: Some(Block::Crown),
            ..ExploreOptions::default()
        },
    };
    assert_eq!(PavilionAngles.seeds(&base, &limits), [] as [Seed; 0]);
}

/// Every changed tier is a pavilion facet tier on its own side of the girdle, its tangent is the
/// base tangent times the factor, and nothing else changes: no tier, no id, no other angle.
#[test]
fn only_the_pavilion_tangents_change_by_the_factor() {
    let base = brilliant_base();
    for seed in PavilionAngles.seeds(&base, &SeedLimits::new(8)) {
        let design = &seed.design;
        let factor = seed.params.amount.expect("the factor is recorded");
        assert_eq!(design.tiers.len(), base.design.tiers.len());
        let mut changed = Vec::new();
        for position in 0..design.tiers.len() {
            assert_eq!(
                design.tier_id_at(position),
                base.design.tier_id_at(position)
            );
            let old = base.design.tiers[position].angle_deg;
            let new = design.tiers[position].angle_deg;
            if old.to_bits() == new.to_bits() {
                continue;
            }
            changed.push(position);
            assert_eq!(base.block_of(position), Some(Block::Pavilion));
            assert_eq!(old.is_sign_negative(), new.is_sign_negative());
            let ratio = new.abs().to_radians().tan() / old.abs().to_radians().tan();
            assert!(
                (ratio - factor).abs() < 0.005,
                "tier {position}: {ratio} for {factor}"
            );
        }
        assert_ne!(changed, [] as [usize; 0]);
        assert_eq!(seed.params.tiers, changed);
        assert!(changed.contains(&PAVILION_MAIN));
        assert!(changed.iter().all(|tier| seed.refine_tiers.contains(tier)));
        assert!(
            seed.refine_tiers
                .iter()
                .all(|&tier| tier < design.tiers.len())
        );
        assert_eq!(seed.params.family, MoveFamily::Pavilion);
    }
}

/// An adopted tier was pinned and is now a picked meet; the others keep their constraint kind.
#[test]
fn adopted_tiers_were_pinned_and_are_picked_now() {
    let base = brilliant_base();
    for seed in PavilionAngles.seeds(&base, &SeedLimits::new(8)) {
        assert!(seed.adopts.windows(2).all(|pair| pair[0] < pair[1]));
        for &adopted in &seed.adopts {
            assert!(matches!(
                base.design.tiers[adopted].constraint,
                MeetConstraint::ScaleReference(_)
            ));
            assert!(seed.design.tier_meet_pick(adopted).is_some());
            assert!(seed.refine_tiers.contains(&adopted));
        }
        for (position, tier) in seed.design.tiers.iter().enumerate() {
            if !seed.adopts.contains(&position)
                && matches!(
                    base.design.tiers[position].constraint,
                    MeetConstraint::ScaleReference(_)
                )
            {
                assert!(
                    matches!(tier.constraint, MeetConstraint::ScaleReference(_)),
                    "tier {position} stays pinned"
                );
            }
        }
    }
}

/// A seed that passes the gate keeps the girdle, the outline and the meets.
#[test]
fn seeds_that_pass_the_gate_stay_cuttable() {
    let base = brilliant_base();
    for seed in PavilionAngles.seeds(&base, &SeedLimits::new(8)) {
        let Ok(gated) = check(&base, &seed.design, MoveFamily::Pavilion) else {
            continue;
        };
        assert!(gated.floating.len() <= base.floating.len());
        if base.girdle_state() == GirdleState::Level {
            assert_eq!(gated.girdle, GirdleState::Level);
        }
        assert!(!gated.outline_changed);
        if gated.snapped.is_empty() {
            let solved = seed.design.solve().expect("a gated seed solves");
            let fresh = seed.design.cut_meets(&solved).expect("a gated seed closes");
            assert_eq!(gated.meets, fresh);
        }
    }
}

/// With the critical angle above the pavilion, a factor below one cannot make it shallower and
/// refuses, and a factor above one still steepens it.
#[test]
fn the_floor_holds_a_shallower_pavilion_back() {
    let mut base = brilliant_base();
    base.material.critical_angle_deg = 45.0;
    let shallower = PavilionParams { factor: 0.94 };
    assert_eq!(
        build(&base, &shallower).unwrap_err(),
        BuildRefusal::AngleNotAllowed
    );
    let steeper = build(&base, &PavilionParams { factor: 1.03 }).expect("steeper is allowed");
    assert!(steeper.design.tiers[PAVILION_MAIN].angle_deg.abs() > 41.0);
}

/// A pavilion just under the critical angle is steepened clear of it, not left within a cutting
/// error of it, and the recorded factor is the one the angles moved by.
#[test]
fn a_pavilion_just_under_the_critical_angle_is_taken_clear_of_it() {
    let mut base = brilliant_base();
    let held = base.design.tiers[PAVILION_MAIN].angle_deg.abs();
    base.material.critical_angle_deg = held + 0.5;
    let seed = build(&base, &PavilionParams { factor: 1.01 }).expect("steeper is allowed");
    let new = seed.design.tiers[PAVILION_MAIN].angle_deg.abs();
    assert!(
        new >= held + 0.5 + PAVILION_CLEAR_OF_CRITICAL_DEG - 0.006,
        "{held} went to {new}"
    );
    let factor = seed.params.amount.expect("the factor is recorded");
    let ratio = new.to_radians().tan() / held.to_radians().tan();
    assert!((ratio - factor).abs() < 0.005, "{ratio} for {factor}");
}

/// `build` refuses what its row refuses.
#[test]
fn build_refuses_what_its_row_refuses() {
    let base = brilliant_base();
    for factor in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(
            build(&base, &PavilionParams { factor }).unwrap_err(),
            BuildRefusal::AngleNotAllowed,
            "factor {factor}"
        );
    }
    assert_eq!(
        build(&base, &PavilionParams { factor: 1.0 }).unwrap_err(),
        BuildRefusal::AngleNotAllowed,
        "a factor of one changes nothing"
    );
    assert_eq!(
        build(&base_without_pavilion(), &PavilionParams { factor: 0.97 }).unwrap_err(),
        BuildRefusal::NotApplicable
    );
}
