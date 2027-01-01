//! Tests of the helpers: `depth_candidates` on the corners of the brilliant, `adopt_in_place` inert, the
//! index candidates and the angle rules.

use super::{GIRDLE, LOWER_GIRDLE, PAVILION_MAIN, brilliant, brilliant_base};
use crate::{
    PickCorner,
    design::{Design, MEET_TOLERANCE_FRACTION, MeetPickState, TierRef},
    explore::{
        base::planes_hash,
        helpers::{
            MAX_INDEX_SETS, adopt_in_place, angle_is_safe, depth_candidates, index_candidates,
            new_angle_is_safe, next_free_name, settle_relations,
        },
    },
    orbit::expected_orbit,
};
use glam::DVec3;
use pleochroma::geometry::meet_solver::{Block, MeetConstraint, SolvedTier};

/// The planes of `design` solved as `solved`, hashed as the renderer holds them.
fn hash_of(design: &Design, solved: &[SolvedTier]) -> u64 {
    planes_hash(&design.planes_from_solved(solved))
}

/// Whether two plane lists are the same stone within a relative `tolerance` of the largest offset.
fn planes_close(left: &[(DVec3, f64)], right: &[(DVec3, f64)], tolerance: f64) -> bool {
    let scale = left
        .iter()
        .map(|&(_, offset)| offset.abs())
        .fold(1.0_f64, f64::max);
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(a, b)| a.0.distance(b.0) <= 1e-9 && (a.1 - b.1).abs() <= tolerance * scale)
}

/// `depth_candidates` gives the named corners, shallowest first, and the corner the lower girdle is cut to is there.
#[test]
fn depth_candidates_are_the_named_corners_shallowest_first() {
    let design = brilliant();
    let solved = design.solve().expect("every tier is pinned");
    let corners = depth_candidates(&design, &solved, LOWER_GIRDLE);
    assert_ne!(corners, [] as [PickCorner; 0]);
    assert!(corners.iter().all(|corner| corner.unnamed_tier.is_none()));
    assert!(corners.windows(2).all(|pair| pair[0].mast <= pair[1].mast));
    let raw = design
        .pick_corners(&solved, LOWER_GIRDLE)
        .expect("the stone closes");
    assert_eq!(corners.len(), raw.len());
    assert!(
        corners
            .iter()
            .any(|corner| corner.tiers == [GIRDLE, PAVILION_MAIN]),
        "the girdle and the pavilion mains form a corner"
    );
    assert_eq!(corners, depth_candidates(&design, &solved, LOWER_GIRDLE));
}

/// Nothing is cut before the first tier, a misaligned solve gives nothing, an unknown tier gives
/// nothing.
#[test]
fn depth_candidates_are_empty_where_there_is_no_stone_to_meet() {
    let design = brilliant();
    let solved = design.solve().expect("every tier is pinned");
    let first = design
        .cutting_order()
        .into_iter()
        .find_map(|tier| match tier {
            TierRef::Flat(index) => Some(index),
            TierRef::Concave(_) => None,
        })
        .expect("the design has a flat tier");
    assert_eq!(
        depth_candidates(&design, &solved, first),
        [] as [PickCorner; 0]
    );
    assert_eq!(
        depth_candidates(&design, &[], LOWER_GIRDLE),
        [] as [PickCorner; 0]
    );
    assert_eq!(
        depth_candidates(&design, &solved, 99),
        [] as [PickCorner; 0]
    );
}

/// A tier pinned exactly at a corner is adopted, and the planes hash is the same before and
/// after.
#[test]
fn adopting_a_tier_on_a_corner_changes_no_plane() {
    let mut design = brilliant();
    let solved = design.solve().expect("every tier is pinned");
    let corner = depth_candidates(&design, &solved, LOWER_GIRDLE)
        .into_iter()
        .find(|corner| corner.tiers == [GIRDLE, PAVILION_MAIN])
        .expect("the girdle and the pavilion mains form a corner");
    design.tiers[LOWER_GIRDLE].constraint = MeetConstraint::ScaleReference(corner.mast);
    let solved = design.solve().expect("the pinned design solves");
    let before = hash_of(&design, &solved);

    let edit = adopt_in_place(&design, &solved, LOWER_GIRDLE)
        .expect("the tier stands on the corner it is pinned to");
    design.apply_edit(edit).expect("the adoption applies");
    let after_solved = design.solve().expect("the adopted design solves");
    assert_eq!(hash_of(&design, &after_solved), before);
    assert!(design.tier_meet_pick(LOWER_GIRDLE).is_some());
    assert!(
        design
            .meet_pick_states(&after_solved)
            .contains(&(LOWER_GIRDLE, MeetPickState::Met))
    );

    // A tier that has its pick has nothing left to adopt.
    assert_eq!(adopt_in_place(&design, &after_solved, LOWER_GIRDLE), None);
}

/// `adopt_in_place` on every tier of the template: wherever it adopts, the stone stays the same within the meet
/// tolerance, and a tier that cannot be adopted gives `None`.
#[test]
fn adopting_any_tier_moves_nothing_beyond_the_meet_tolerance() {
    let design = brilliant();
    let solved = design.solve().expect("every tier is pinned");
    let planes = design.planes_from_solved(&solved);
    for tier in 0..design.tiers.len() {
        let Some(edit) = adopt_in_place(&design, &solved, tier) else {
            continue;
        };
        let mut adopted = design.clone();
        adopted.apply_edit(edit).expect("the adoption applies");
        let after = adopted.solve().expect("the adopted design solves");
        assert!(
            planes_close(
                &planes,
                &adopted.planes_from_solved(&after),
                2.0 * MEET_TOLERANCE_FRACTION
            ),
            "tier {tier} moved"
        );
    }
    assert_eq!(adopt_in_place(&design, &solved, 99), None);
    assert_eq!(adopt_in_place(&design, &[], LOWER_GIRDLE), None);
}

/// The index sets are complete orbits, ascending, without duplicates, at most six, and they hold the
/// set of the tier of the same block and the bisector set between the facets cut into.
#[test]
fn index_candidates_are_complete_orbits_from_the_gear() {
    let base = brilliant_base();
    let meta = &base.design.meta;
    let sets = index_candidates(&base, Block::Pavilion, &[PAVILION_MAIN]);
    assert_ne!(sets, [] as [Vec<f64>; 0]);
    assert!(sets.len() <= MAX_INDEX_SETS);
    for set in &sets {
        assert!(set.windows(2).all(|pair| pair[0] < pair[1]), "{set:?}");
        let orbit = expected_orbit(
            set[0],
            meta.symmetry_order,
            meta.mirror,
            meta.gear_teeth_abs(),
        );
        assert_eq!(&orbit, set);
    }
    for (at, set) in sets.iter().enumerate() {
        assert!(sets.iter().skip(at + 1).all(|other| other != set));
    }

    let mut mains = base.design.tiers[PAVILION_MAIN].indices.clone();
    mains.sort_by(f64::total_cmp);
    assert!(sets.contains(&mains), "the set of the pavilion mains");

    let bisectors = expected_orbit(6.0, meta.symmetry_order, meta.mirror, meta.gear_teeth_abs());
    assert!(
        sets.contains(&bisectors),
        "the teeth between two neighbouring mains"
    );
    assert_eq!(
        sets,
        index_candidates(&base, Block::Pavilion, &[PAVILION_MAIN])
    );
}

/// The angle rules the gate and the builders share.
#[test]
fn the_angle_rules_follow_the_optimizers() {
    assert!(angle_is_safe(-41.0, -45.0));
    assert!(!angle_is_safe(-41.0, 41.0));
    assert!(!angle_is_safe(-41.0, 0.0));
    assert!(!angle_is_safe(-41.0, -89.5));
    assert!(!angle_is_safe(-41.0, f64::NAN));
    assert!(new_angle_is_safe(-30.0));
    assert!(new_angle_is_safe(90.0));
    assert!(new_angle_is_safe(0.0));
    assert!(!new_angle_is_safe(89.7));
    assert!(!new_angle_is_safe(f64::NAN));
}

/// A design without relations is left alone by the settling.
#[test]
fn settling_a_design_without_relations_changes_nothing() {
    let mut design = brilliant();
    let before = design.clone();
    assert!(settle_relations(&mut design));
    assert_eq!(design, before);
}

/// The next free name of a block follows the codes the tiers have.
#[test]
fn the_next_free_name_follows_the_block_codes() {
    let design = brilliant();
    assert_eq!(next_free_name(&design, Block::Pavilion), "P3");
    assert_eq!(next_free_name(&design, Block::Crown), "C4");
    assert_eq!(next_free_name(&design, Block::Girdle), "G2");
}
