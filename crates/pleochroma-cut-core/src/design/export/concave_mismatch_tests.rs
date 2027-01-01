//! A mast list that is not one entry per tier is a [`ConcaveResolveError::Mismatch`] for every
//! concave-aware geometry reader, never a panic.

use super::ConcaveResolveError;
use crate::{
    design::{ConstraintTier, Design, ScheduleMeta, SolveMismatch},
    preform::PreformSpec,
};

fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

#[test]
fn a_short_mast_list_is_a_mismatch_for_every_geometry_reader() {
    let design = brilliant();
    let solved = design.solve().expect("the standard round brilliant solves");
    let short = &solved[..solved.len() - 1];
    let want = ConcaveResolveError::Mismatch(SolveMismatch {
        expected_tiers: solved.len(),
        got_tiers: short.len(),
    });
    assert_eq!(design.geometry_from_solved(short).err(), Some(want.clone()));
    assert_eq!(
        design.facet_geometry_from_solved(short).err(),
        Some(want.clone())
    );
    assert_eq!(
        design.status_from_solved_geom(short).err(),
        Some(want.clone())
    );
    assert_eq!(design.measure_from_solved_geom(short).err(), Some(want));
}

#[test]
fn a_full_mast_list_still_resolves() {
    let design = brilliant();
    let solved = design.solve().expect("the standard round brilliant solves");
    assert!(design.geometry_from_solved(&solved).is_ok());
    assert!(design.measure_from_solved_geom(&solved).is_ok());
}
