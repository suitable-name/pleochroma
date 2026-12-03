//! Tests of M5, the crown angles: the factor grid, what every seed changes, and what `build` refuses.

use super::brilliant_base;
use crate::{
    explore::{
        base::BaseAnalysis,
        gate::check_stone,
        moves::{
            BuildRefusal, Move, Seed, SeedLimits,
            crown::{CROWN_FACTORS, CrownAngles, CrownParams, build},
        },
        types::{ExploreOptions, GateRules, MoveFamily},
    },
    orbit::{OrbitUnit, orbit_units},
};
use pleochroma::geometry::meet_solver::Block;
use std::collections::BTreeSet;

/// The crown tiers of the base other than the table.
fn crown_positions(base: &BaseAnalysis) -> Vec<usize> {
    base.tiers_of_block(Block::Crown)
        .into_iter()
        .filter(|&tier| {
            base.design
                .tiers
                .get(tier)
                .is_some_and(|held| held.angle_deg > 0.0)
        })
        .collect()
}

/// What every crown seed changes and keeps, whether or not the gate lets it through.
fn assert_shape(base: &BaseAnalysis, seed: &Seed, ordinal: usize) {
    let crown = crown_positions(base);
    let factor = seed.params.amount.expect("a seed states its factor");
    assert_eq!(seed.params.family, MoveFamily::Crown);
    assert_eq!(seed.params.ordinal, ordinal);
    assert_eq!(seed.design.tiers.len(), base.design.tiers.len());
    for position in 0..base.design.tiers.len() {
        assert_eq!(
            seed.design.tier_id_at(position),
            base.design.tier_id_at(position),
            "a crown seed adds and removes no tier"
        );
        let before = base.design.tiers[position].angle_deg;
        let after = seed.design.tiers[position].angle_deg;
        if crown.contains(&position) {
            let wanted = factor * before.to_radians().tan();
            assert!(
                (after.to_radians().tan() - wanted).abs() <= 1e-9 * wanted.abs().max(1.0),
                "tier {position}: tan(angle) is scaled by the factor"
            );
        } else {
            assert_eq!(
                after.to_bits(),
                before.to_bits(),
                "tier {position} keeps its angle"
            );
        }
    }
    let refined: BTreeSet<usize> = crown.iter().copied().collect();
    assert_eq!(seed.refine_tiers, refined, "the crown tiers are refined");
    assert!(
        seed.adopts
            .iter()
            .all(|&tier| base.design.tiers[tier].angle_deg == 0.0),
        "only the table is adopted"
    );
    for &tier in &seed.adopts {
        assert!(
            seed.design.tier_meet_pick(tier).is_some(),
            "an adopted tier is a picked meet"
        );
    }
}

/// What a seed that passes the gate keeps: the meets, the girdle, the outline and the orbits.
fn assert_gated(base: &BaseAnalysis, seed: &Seed) {
    let Ok(stone) = check_stone(base, &seed.design, MoveFamily::Crown, GateRules::default()) else {
        return;
    };
    let fresh = stone
        .design
        .cut_meets(&stone.solved)
        .expect("a gated stone closes");
    assert_eq!(
        stone.gated.meets, fresh,
        "the gate's meets are a fresh walk"
    );
    assert!(stone.gated.floating.len() <= base.floating.len());
    assert_eq!(stone.gated.girdle, base.girdle_state(), "the girdle holds");
    assert!(!stone.gated.outline_changed);
    for tier in &stone.design.tiers {
        assert!(
            orbit_units(&tier.indices, &stone.design.meta)
                .iter()
                .all(OrbitUnit::is_complete),
            "gear and symmetry hold"
        );
    }
}

/// The crown move is a control and applies to every design with a crown tier.
#[test]
fn crown_is_a_control_that_applies() {
    let base = brilliant_base();
    let applicability = CrownAngles
        .applies(&base)
        .expect("a crown is enough without sensing");
    assert!(applicability.control);
    assert_eq!(
        applicability.addresses,
        [] as [crate::explore::types::WeaknessKind; 0]
    );
    assert_eq!(CrownAngles.family(), MoveFamily::Crown);
}

/// Two calls give equal lists; the factors come in the fixed order of the grid.
#[test]
fn crown_seeds_are_ordered_and_shaped() {
    let base = brilliant_base();
    let limits = SeedLimits::new(8);
    let first = CrownAngles.seeds(&base, &limits);
    let second = CrownAngles.seeds(&base, &limits);
    assert_eq!(first, second, "the seed order is fixed");
    assert_ne!(
        first,
        [] as [Seed; 0],
        "the brilliant's crown can be turned"
    );
    let places: Vec<usize> = first
        .iter()
        .map(|seed| {
            let factor = seed.params.amount.expect("a factor");
            CROWN_FACTORS
                .iter()
                .position(|&held| held == factor)
                .expect("a factor of the grid")
        })
        .collect();
    assert!(places.windows(2).all(|pair| pair[0] < pair[1]));
    for (ordinal, seed) in first.iter().enumerate() {
        assert_shape(&base, seed, ordinal);
        assert_gated(&base, seed);
    }
}

/// A smaller limit gives the front of the longer list.
#[test]
fn crown_seed_limit_cuts_the_list_short() {
    let base = brilliant_base();
    let full = CrownAngles.seeds(&base, &SeedLimits::new(8));
    let short = CrownAngles.seeds(&base, &SeedLimits::new(2));
    assert!(short.len() <= 2);
    assert_eq!(short.as_slice(), &full[..short.len()]);
    assert_eq!(
        CrownAngles.seeds(&base, &SeedLimits::new(0)),
        [] as [Seed; 0]
    );
}

/// The crown move is a crown move: a restriction to the pavilion leaves nothing.
#[test]
fn crown_honours_the_block_restriction() {
    let base = brilliant_base();
    let limits = SeedLimits {
        max_seeds: 8,
        options: ExploreOptions {
            block: Some(Block::Pavilion),
            ..ExploreOptions::default()
        },
    };
    assert_eq!(CrownAngles.seeds(&base, &limits), [] as [Seed; 0]);
}

/// `build` refuses a factor that is not positive and finite, and one that leaves the safe range.
#[test]
fn crown_build_refuses_what_its_row_says() {
    let base = brilliant_base();
    for factor in [0.0, -1.0, f64::NAN, f64::INFINITY, 1.0e9] {
        assert_eq!(
            build(&base, &CrownParams { factor }).err(),
            Some(BuildRefusal::AngleNotAllowed),
            "factor {factor}"
        );
    }
}
