//! The frosting, surface and meet pick checks of `PartialEq` share one position-wise
//! comparison (`Design::positions_eq`); each still gives the answer it gave as its own copy.

use crate::{
    design::{
        ConstraintTier, Design, PickedFacet, ScheduleMeta, SurfaceFinish, SurfaceGrade,
        TierFrosting, TierMeetPick, TierSurface,
    },
    preform::PreformSpec,
};

fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// What one of the three checks does: sets its map on the tier at an index, and compares.
struct Check {
    name: &'static str,
    set: fn(&mut Design, usize),
    eq: fn(&Design, &Design) -> bool,
}

fn set_frosting(design: &mut Design, index: usize) {
    let id = design.tier_ids[index];
    design.tier_frosting.insert(id, TierFrosting::Tier);
}

fn set_surface(design: &mut Design, index: usize) {
    let id = design.tier_ids[index];
    design.tier_surfaces.insert(
        id,
        TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::GroundFine)),
    );
}

fn set_pick(design: &mut Design, index: usize) {
    let id = design.tier_ids[index];
    let facet = |tier: usize| PickedFacet {
        tier: design.tier_ids[tier],
        index: 0.0,
    };
    let pick = TierMeetPick {
        facets: [facet(0), facet(1), facet(2)],
    };
    design.tier_meet_picks.insert(id, pick);
}

const CHECKS: [Check; 3] = [
    Check {
        name: "frosting",
        set: set_frosting,
        eq: Design::tier_frosting_eq,
    },
    Check {
        name: "surface",
        set: set_surface,
        eq: Design::tier_surface_eq,
    },
    Check {
        name: "meet picks",
        set: set_pick,
        eq: Design::tier_meet_picks_eq,
    },
];

/// Nothing set on either side, the same tier set, another tier set, one side set, and a
/// different tier count each give the answer the three former copies gave.
#[test]
fn the_position_wise_map_checks_give_the_answers_of_the_former_copies() {
    // (set on a, set on b, drop b's last tier, expected)
    let table: [(Option<usize>, Option<usize>, bool, bool); 6] = [
        (None, None, false, true),
        (None, None, true, true),
        (Some(1), None, false, false),
        (Some(1), Some(1), false, true),
        (Some(1), Some(2), false, false),
        (Some(1), Some(1), true, false),
    ];
    for check in CHECKS {
        for (on_a, on_b, drop_last, expected) in table {
            let mut a = brilliant();
            let mut b = brilliant();
            if let Some(index) = on_a {
                (check.set)(&mut a, index);
            }
            if let Some(index) = on_b {
                (check.set)(&mut b, index);
            }
            if drop_last {
                b.tiers.pop();
            }
            assert_eq!(
                (check.eq)(&a, &b),
                expected,
                "{}: a {on_a:?}, b {on_b:?}, drop {drop_last}",
                check.name
            );
        }
    }
}
