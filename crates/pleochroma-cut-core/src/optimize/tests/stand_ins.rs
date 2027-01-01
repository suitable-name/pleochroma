//! Self-contained stand-ins for the library design (RBC-445), so that a test reaches its
//! assertions on every machine. A test runs on the stand-in always and on the library design
//! when the library holds it (`SKIP` lines name what was not run). A stand-in that does not
//! solve, close or leave the intended tiers free fails the test that asked for it.

use super::{super::free_tier_indices, fixtures::brilliant};
use crate::design::{Design, tier_plane_ranges};
use pleochroma::geometry::{
    meet_solver::MeetConstraint,
    stone_metrics::{SolidStatus, build_solid_mesh},
};

/// The star, the upper girdle and the lower girdle of the brilliant.
pub(super) const MEET_TIERS: [usize; 3] = [1, 3, 6];

/// The brilliant as a catalogue file imports it: every tier pinned, so no angle is free
/// unless anchored tiers are varied.
pub(super) fn imported() -> Design {
    sound(brilliant())
}

/// The brilliant with [`MEET_TIERS`] left to the meet solver: a design with free angles
/// beside pinned tiers.
pub(in crate::optimize) fn meet_derived() -> Design {
    let mut design = brilliant();
    for tier in MEET_TIERS {
        design.tiers[tier].constraint = MeetConstraint::MeetExisting;
    }
    derived(design)
}

/// `design`, sound and with exactly [`MEET_TIERS`] free.
fn derived(design: Design) -> Design {
    let design = sound(design);
    assert_eq!(
        free_tier_indices(&design),
        MEET_TIERS,
        "the stand-in's meet tiers are its free ones"
    );
    design
}

/// `design`, solved, its facets alone (without the preform) closing a solid.
fn sound(mut design: Design) -> Design {
    design.ensure_tier_ids();
    let solved = design.solve().expect("the stand-in solves");
    let planes = design.planes_from_solved(&solved);
    let first_facet = tier_plane_ranges(&design, &solved)[0].start;
    assert!(
        matches!(
            build_solid_mesh(&planes[first_facet..]),
            SolidStatus::Closed(_)
        ),
        "the stand-in's facets close a solid"
    );
    design
}

/// A fixture that is broken fails the test that asks for it: a table alone bounds no
/// stone. Fails when the setup accepts it.
#[test]
#[should_panic(expected = "the stand-in's facets close a solid")]
fn a_stand_in_that_bounds_no_stone_fails_its_setup() {
    let mut design = brilliant();
    design.tiers.truncate(1);
    let _ = sound(design);
}

/// A meet fixture without its free tiers fails the test that asks for it. Fails when the
/// setup accepts a design with nothing to search.
#[test]
#[should_panic(expected = "the stand-in's meet tiers are its free ones")]
fn a_stand_in_without_free_tiers_fails_its_setup() {
    let _ = derived(brilliant());
}

/// Runs `check` on `stand_in`, then on the library case when there is one. A case is a design,
/// or a design with the tiers and figures the check reads.
pub(in crate::optimize) fn on_each<Case>(
    stand_in: Case,
    library: Option<Case>,
    check: impl Fn(&Case),
) {
    let stand_in = [("the stand-in", stand_in)];
    for (which, case) in stand_in
        .into_iter()
        .chain(library.map(|case| ("the library design", case)))
    {
        eprintln!("checking {which}");
        check(&case);
    }
}
