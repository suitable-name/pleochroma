//! Tests of M7, the break facets: the seed grid, what every seed shares, and what `build` refuses.

use super::brilliant_base;
use crate::{
    explore::{
        base::BaseAnalysis,
        gate::check_stone,
        helpers::index_candidates,
        moves::{
            BuildRefusal, Move, Seed, SeedLimits,
            break_facets::{BreakFacets, BreakParams, build},
        },
        types::{ExploreOptions, GateRules, MoveFamily},
    },
    orbit::{OrbitUnit, orbit_units},
};
use pleochroma::geometry::meet_solver::Block;

/// What every seed that adds one break tier shares, whether or not the gate lets it through.
fn assert_shape(base: &BaseAnalysis, seed: &Seed, ordinal: usize) {
    let count = base.design.tiers.len();
    assert_eq!(seed.params.family, MoveFamily::BreakFacets);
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
    assert_eq!(seed.adopts, [] as [usize; 0]);
    let added = &seed.design.tiers[count];
    assert_eq!(seed.params.angle_deg, Some(added.angle_deg));
    assert!(seed.params.angle_offset_deg.is_some());
    assert_eq!(seed.params.tier_codes.first(), Some(&added.name));
    if added.angle_deg < 0.0 {
        assert!(
            added.angle_deg.abs() >= base.material.critical_angle_deg + 2.0,
            "a pavilion tier stands above the critical angle"
        );
    }
    assert!(
        seed.params
            .corner_tiers
            .iter()
            .any(|&tier| base.block_of(tier) == Some(Block::Girdle)),
        "the corner is on the girdle line"
    );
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
    let Ok(stone) = check_stone(
        base,
        &seed.design,
        MoveFamily::BreakFacets,
        GateRules::default(),
    ) else {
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

/// Two calls give equal lists, in a fixed order, and every seed has the shape of the row.
#[test]
fn break_seeds_are_ordered_and_shaped() {
    let base = brilliant_base();
    let limits = SeedLimits::new(12);
    let first = BreakFacets.seeds(&base, &limits);
    let second = BreakFacets.seeds(&base, &limits);
    assert_eq!(first, second, "the seed order is fixed");
    assert!(first.len() <= 12);
    assert_eq!(BreakFacets.family(), MoveFamily::BreakFacets);
    for (ordinal, seed) in first.iter().enumerate() {
        assert_shape(&base, seed, ordinal);
        assert_gated(&base, seed);
    }
    if !first.is_empty() {
        let applicability = BreakFacets
            .applies(&base)
            .expect("a design that gives seeds applies");
        assert!(!applicability.control);
    }
}

/// A smaller limit gives the front of the longer list.
#[test]
fn break_seed_limit_cuts_the_list_short() {
    let base = brilliant_base();
    let full = BreakFacets.seeds(&base, &SeedLimits::new(12));
    let short = BreakFacets.seeds(&base, &SeedLimits::new(2));
    assert!(short.len() <= 2);
    assert_eq!(short.as_slice(), &full[..short.len()]);
    assert_eq!(
        BreakFacets.seeds(&base, &SeedLimits::new(0)),
        [] as [Seed; 0]
    );
}

/// A restriction to one block leaves only that block's seeds; the girdle block has none.
#[test]
fn break_honours_the_block_restriction() {
    let base = brilliant_base();
    let limits_for = |block: Block| SeedLimits {
        max_seeds: 12,
        options: ExploreOptions {
            block: Some(block),
            ..ExploreOptions::default()
        },
    };
    assert_eq!(
        BreakFacets.seeds(&base, &limits_for(Block::Girdle)),
        [] as [Seed; 0]
    );
    let crown_only = BreakFacets.seeds(&base, &limits_for(Block::Crown));
    assert!(crown_only.iter().all(|seed| {
        seed.design
            .tiers
            .last()
            .is_some_and(|added| added.angle_deg > 0.0)
    }));
    let pavilion_only = BreakFacets.seeds(&base, &limits_for(Block::Pavilion));
    assert!(pavilion_only.iter().all(|seed| {
        seed.design
            .tiers
            .last()
            .is_some_and(|added| added.angle_deg < 0.0)
    }));
}

/// `build` refuses a block that is not a side of the girdle, an unfit index set and a wrong angle.
#[test]
fn break_build_refuses_what_its_row_says() {
    let base = brilliant_base();
    let girdle = base.tiers_of_block(Block::Girdle);
    let set = index_candidates(&base, Block::Crown, &girdle)
        .into_iter()
        .next()
        .expect("the brilliant's girdle gives an index set");
    let params = |block: Block, index_set: Vec<f64>, angle_deg: f64| BreakParams {
        block,
        index_set,
        angle_deg,
        corner_rank: 0,
    };
    assert_eq!(
        build(&base, &params(Block::Girdle, set.clone(), 40.0)).err(),
        Some(BuildRefusal::NotApplicable)
    );
    // A crown tier with a negative angle is on the wrong side; without a wide main tier on this
    // stone the structure is refused first.
    assert!(matches!(
        build(&base, &params(Block::Crown, set.clone(), -40.0)).err(),
        Some(BuildRefusal::NotApplicable | BuildRefusal::AngleNotAllowed)
    ));
    assert!(matches!(
        build(&base, &params(Block::Crown, Vec::new(), 40.0)).err(),
        Some(BuildRefusal::NotApplicable | BuildRefusal::NoIndexSet)
    ));
    assert!(matches!(
        build(&base, &params(Block::Pavilion, set, -10.0)).err(),
        Some(BuildRefusal::NotApplicable | BuildRefusal::AngleNotAllowed)
    ));
}
