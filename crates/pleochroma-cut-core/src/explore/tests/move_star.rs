//! Tests of M4, the star tier: the seed grid, what every seed shares, and what `build` refuses.

use super::brilliant_base;
use crate::{
    explore::{
        base::BaseAnalysis,
        gate::check_stone,
        helpers::index_candidates,
        moves::{
            BuildRefusal, Move, Seed, SeedLimits,
            star::{StarParams, StarTier, build},
        },
        types::{ExploreOptions, GateRules, MoveFamily, WeaknessKind},
    },
    orbit::{OrbitUnit, orbit_units},
};
use pleochroma::geometry::meet_solver::Block;

/// The first index set the gear offers a new crown tier of the brilliant.
fn first_set(base: &BaseAnalysis) -> Vec<f64> {
    index_candidates(base, Block::Crown, &base.tiers_of_block(Block::Crown))
        .into_iter()
        .next()
        .expect("the brilliant has crown tiers on a gear")
}

/// The smallest angle among the crown tiers of the base other than the table.
fn lowest_crown_angle(base: &BaseAnalysis) -> f64 {
    base.tiers_of_block(Block::Crown)
        .into_iter()
        .filter_map(|tier| base.design.tiers.get(tier))
        .map(|held| held.angle_deg)
        .filter(|&angle| angle > 0.0)
        .min_by(f64::total_cmp)
        .expect("the brilliant has crown tiers")
}

/// What every seed that adds one star tier shares, whether or not the gate lets it through.
fn assert_shape(base: &BaseAnalysis, seed: &Seed, ordinal: usize) {
    let count = base.design.tiers.len();
    assert_eq!(seed.params.family, MoveFamily::Star);
    assert_eq!(seed.params.ordinal, ordinal);
    assert_eq!(seed.design.tiers.len(), count + 1, "one tier is added");
    for position in 0..count {
        assert_eq!(
            seed.design.tier_id_at(position),
            base.design.tier_id_at(position),
            "an old tier keeps its id"
        );
    }
    let new_id = seed
        .design
        .tier_id_at(count)
        .expect("the new tier has an id");
    assert!(
        (0..count).all(|position| seed.design.tier_id_at(position) != Some(new_id)),
        "the new tier has a fresh id"
    );
    assert!(
        seed.refine_tiers.contains(&count),
        "the new tier is refined"
    );
    assert!(seed.refine_tiers.iter().all(|&tier| tier <= count));
    let added = &seed.design.tiers[count];
    assert!(added.angle_deg > 0.0, "a crown tier");
    assert!(
        added.angle_deg < lowest_crown_angle(base),
        "between the table and the lowest crown tier"
    );
    assert_eq!(seed.params.angle_deg, Some(added.angle_deg));
    assert_eq!(seed.params.tier_codes.first(), Some(&added.name));
    assert!(
        orbit_units(&added.indices, &seed.design.meta)
            .iter()
            .all(OrbitUnit::is_complete),
        "a complete orbit"
    );
    assert!(
        added.indices.iter().all(|index| index.fract() == 0.0),
        "on the gear"
    );
    assert!(
        seed.design.tiers[..count]
            .iter()
            .all(|held| !held.name.eq_ignore_ascii_case(&added.name)),
        "a unique name"
    );
    assert!(
        seed.design.tier_meet_pick(count).is_some(),
        "cut to a corner, not to a free depth"
    );
}

/// What a seed that passes the gate keeps: the meets, the girdle, the outline and the orbits.
fn assert_gated(base: &BaseAnalysis, seed: &Seed) {
    let Ok(stone) = check_stone(base, &seed.design, MoveFamily::Star, GateRules::default()) else {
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

/// The move applies to a design that has a crown, and is not a control.
#[test]
fn star_applies_to_a_crown() {
    let base = brilliant_base();
    let applicability = StarTier
        .applies(&base)
        .expect("a crown is enough without sensing");
    assert!(!applicability.control);
    assert_eq!(applicability.addresses, [] as [WeaknessKind; 0]);
    assert_eq!(StarTier.family(), MoveFamily::Star);
}

/// Two calls give equal lists, in a fixed order, and every seed has the shape of the row.
#[test]
fn star_seeds_are_ordered_and_shaped() {
    let base = brilliant_base();
    let limits = SeedLimits::new(12);
    let first = StarTier.seeds(&base, &limits);
    let second = StarTier.seeds(&base, &limits);
    assert_eq!(first, second, "the seed order is fixed");
    assert!(first.len() <= 12);
    for (ordinal, seed) in first.iter().enumerate() {
        assert_shape(&base, seed, ordinal);
        assert_gated(&base, seed);
    }
}

/// A smaller limit gives the front of the longer list.
#[test]
fn star_seed_limit_cuts_the_list_short() {
    let base = brilliant_base();
    let full = StarTier.seeds(&base, &SeedLimits::new(12));
    let short = StarTier.seeds(&base, &SeedLimits::new(2));
    assert!(short.len() <= 2);
    assert_eq!(short.as_slice(), &full[..short.len()]);
    assert_eq!(StarTier.seeds(&base, &SeedLimits::new(0)), [] as [Seed; 0]);
}

/// The star tier is a crown move: a restriction to the pavilion leaves nothing.
#[test]
fn star_honours_the_block_restriction() {
    let base = brilliant_base();
    let limits = SeedLimits {
        max_seeds: 12,
        options: ExploreOptions {
            block: Some(Block::Pavilion),
            ..ExploreOptions::default()
        },
    };
    assert_eq!(StarTier.seeds(&base, &limits), [] as [Seed; 0]);
}

/// `build` refuses an index set that is not a complete orbit and an angle that is not a crown angle.
#[test]
fn star_build_refuses_what_its_row_says() {
    let base = brilliant_base();
    let params = |index_set: Vec<f64>, angle_deg: f64| StarParams {
        index_set,
        angle_deg,
        corner_rank: 0,
    };
    assert_eq!(
        build(&base, &params(Vec::new(), 8.0)).err(),
        Some(BuildRefusal::NoIndexSet)
    );
    assert_eq!(
        build(&base, &params(vec![1.0], 8.0)).err(),
        Some(BuildRefusal::NoIndexSet),
        "one tooth is not a whole orbit"
    );
    for angle in [0.0, -5.0, f64::NAN, 90.0] {
        assert_eq!(
            build(&base, &params(first_set(&base), angle)).err(),
            Some(BuildRefusal::AngleNotAllowed),
            "angle {angle}"
        );
    }
}
