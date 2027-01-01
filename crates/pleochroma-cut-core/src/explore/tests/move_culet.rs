//! Tests of M1, the culet facets: the seed grid, what a seed is, the refusals and the gate.

use super::{PAVILION_MAIN, brilliant_base};
use crate::{
    explore::{
        gate::check,
        moves::{
            BuildRefusal, Move, Seed, SeedLimits,
            culet::{CULET_ANGLE_STEPS_DEG, CuletFacets, CuletParams, build},
        },
        types::{ExploreOptions, GirdleState, MoveFamily, WeaknessKind},
    },
    orbit::{OrbitUnit, orbit_units},
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint};

/// The base of the brilliant with its pavilion block turned into a crown block, so it has no
/// pavilion facet tier.
fn base_without_pavilion() -> crate::explore::base::BaseAnalysis {
    let mut base = brilliant_base();
    for block in &mut base.blocks {
        if *block == Block::Pavilion {
            *block = Block::Crown;
        }
    }
    base
}

/// The brilliant has pavilion facets and a gear, so the move applies; unsensed it names no weakness.
#[test]
fn it_applies_to_the_brilliant_without_naming_a_weakness() {
    let base = brilliant_base();
    let applies = CuletFacets
        .applies(&base)
        .expect("the brilliant has pavilion facets");
    assert_eq!(applies.addresses, [] as [WeaknessKind; 0]);
    assert!(!applies.control);
    assert_eq!(CuletFacets.family(), MoveFamily::Culet);
}

/// A design without a pavilion facet tier gets no seed and no applicability.
#[test]
fn it_does_not_apply_without_a_pavilion() {
    let base = base_without_pavilion();
    assert!(CuletFacets.applies(&base).is_none());
    assert_eq!(
        CuletFacets.seeds(&base, &SeedLimits::new(12)),
        [] as [Seed; 0]
    );
}

/// The seeds are the same list in the same order on every call, numbered by position, and no more
/// than the limit.
#[test]
fn the_seed_order_is_fixed_and_capped() {
    let base = brilliant_base();
    let limits = SeedLimits::new(12);
    let first = CuletFacets.seeds(&base, &limits);
    let second = CuletFacets.seeds(&base, &limits);
    assert_eq!(first, second);
    assert!(first.len() <= 12);
    for (at, seed) in first.iter().enumerate() {
        assert_eq!(seed.params.ordinal, at);
    }
    assert_eq!(
        CuletFacets.seeds(&base, &SeedLimits::new(0)),
        [] as [Seed; 0]
    );
    assert!(CuletFacets.seeds(&base, &SeedLimits::new(1)).len() <= 1);
}

/// A crown-only run gets no culet facets.
#[test]
fn the_block_restriction_is_honoured() {
    let base = brilliant_base();
    let limits = SeedLimits {
        max_seeds: 12,
        options: ExploreOptions {
            block: Some(Block::Crown),
            ..ExploreOptions::default()
        },
    };
    assert_eq!(CuletFacets.seeds(&base, &limits), [] as [Seed; 0]);
}

/// A seed adds exactly one pavilion tier at the end, cut to a corner, shallower than the lowest
/// pavilion angle, on a complete orbit, and leaves every other tier and its id alone.
#[test]
fn every_seed_adds_one_tier_cut_to_a_corner() {
    let base = brilliant_base();
    let count = base.design.tiers.len();
    let lowest = base.design.tiers[PAVILION_MAIN].angle_deg.abs();
    for seed in CuletFacets.seeds(&base, &SeedLimits::new(12)) {
        let design = &seed.design;
        assert_eq!(seed.params.family, MoveFamily::Culet);
        assert_eq!(design.tiers.len(), count + 1);
        for position in 0..count {
            assert_eq!(
                design.tier_id_at(position),
                base.design.tier_id_at(position)
            );
            assert_eq!(design.tiers[position], base.design.tiers[position]);
        }
        let added = &design.tiers[count];
        assert!(added.angle_deg < 0.0, "a pavilion tier");
        assert!(added.angle_deg.abs() < lowest, "shallower than the mains");
        assert!(
            CULET_ANGLE_STEPS_DEG
                .iter()
                .any(|step| (lowest - step - added.angle_deg.abs()).abs() < 1.0),
            "one of the angle steps"
        );
        assert!(matches!(added.constraint, MeetConstraint::MeetNamed(_)));
        assert!(design.tier_meet_pick(count).is_some(), "cut to a corner");
        assert!(
            orbit_units(&added.indices, &design.meta)
                .iter()
                .all(OrbitUnit::is_complete)
        );
        assert_eq!(seed.params.index_set, added.indices);
        assert_ne!(seed.params.corner_tiers, [] as [usize; 0]);
        assert!(seed.refine_tiers.contains(&count));
        assert!(seed.refine_tiers.iter().all(|&tier| tier <= count));
        assert_eq!(seed.adopts, [] as [usize; 0]);
    }
}

/// A seed that passes the gate keeps the girdle, the outline, the meets and the symmetry.
#[test]
fn seeds_that_pass_the_gate_stay_cuttable() {
    let base = brilliant_base();
    for seed in CuletFacets.seeds(&base, &SeedLimits::new(12)) {
        let Ok(gated) = check(&base, &seed.design, MoveFamily::Culet) else {
            continue;
        };
        assert!(gated.floating.len() <= base.floating.len());
        if base.girdle_state() == GirdleState::Level {
            assert_eq!(gated.girdle, GirdleState::Level);
        }
        assert!(!gated.outline_changed);
        let added = seed.design.tiers.last().expect("the new tier");
        assert!(
            orbit_units(&added.indices, &seed.design.meta)
                .iter()
                .all(OrbitUnit::is_complete)
        );
        if gated.snapped.is_empty() {
            let solved = seed.design.solve().expect("a gated seed solves");
            let fresh = seed.design.cut_meets(&solved).expect("a gated seed closes");
            assert_eq!(gated.meets, fresh);
        }
    }
}

/// A culet corner that collapses a tier is not seeded ahead of one that keeps it.
///
/// On the floating tier design the deepest corners (rank 0) cut the whole new tier
/// to slivers of about 1e-15 of the stone's width squared (or to nothing), so the gate refused
/// every such seed while they filled the seed budget. They are not seeds now: no seed of a limit of
/// eight fails the gate on an undersized or vanished facet, and the corners that keep the tier
/// (rank 1) are among the eight.
#[test]
fn a_culet_corner_that_collapses_a_tier_is_not_seeded_ahead_of_one_that_keeps_it() {
    use crate::explore::types::GateFailureKind;
    let design = super::golden::floating_pentalume();
    let material = pleochroma::optics::materials::GemMaterial::by_name("Sapphire")
        .expect("sapphire is built in");
    let base = crate::explore::base::BaseAnalysis::build(&design, &material, None)
        .expect("the floating tier base builds");
    let seeds = CuletFacets.seeds(&base, &SeedLimits::new(8));
    assert!(!seeds.is_empty(), "the move still seeds");
    for seed in &seeds {
        if let Err(failure) = check(&base, &seed.design, MoveFamily::Culet) {
            assert!(
                !matches!(
                    failure.kind,
                    GateFailureKind::UndersizedFacet | GateFailureKind::VanishedFacet
                ),
                "seed {} collapses its tier: {failure:?}",
                seed.params.ordinal
            );
        }
    }
    assert!(
        seeds
            .iter()
            .any(|seed| seed.params.extra.contains(&("corner_rank", 1.0))),
        "a corner that keeps the tier is among the first eight seeds"
    );
}

/// `build` refuses what its row refuses.
#[test]
fn build_refuses_what_its_row_refuses() {
    let base = brilliant_base();
    let mains = base.design.tiers[PAVILION_MAIN].indices.clone();
    let good = |shallower_by_deg: f64| CuletParams {
        index_set: mains.clone(),
        shallower_by_deg,
        corner_rank: 0,
    };
    let empty = CuletParams {
        index_set: Vec::new(),
        ..good(2.0)
    };
    assert_eq!(build(&base, &empty).unwrap_err(), BuildRefusal::NoIndexSet);
    let incomplete = CuletParams {
        index_set: vec![0.0],
        ..good(2.0)
    };
    assert_eq!(
        build(&base, &incomplete).unwrap_err(),
        BuildRefusal::NoIndexSet
    );
    for step in [0.0, -1.0, f64::NAN, 30.0] {
        assert_eq!(
            build(&base, &good(step)).unwrap_err(),
            BuildRefusal::AngleNotAllowed,
            "step {step}"
        );
    }
    let far = CuletParams {
        corner_rank: 99,
        ..good(2.0)
    };
    assert!(matches!(
        build(&base, &far),
        Err(BuildRefusal::NoCorner | BuildRefusal::Gate(_))
    ));
    assert_eq!(
        build(&base_without_pavilion(), &good(2.0)).unwrap_err(),
        BuildRefusal::NotApplicable
    );
}
