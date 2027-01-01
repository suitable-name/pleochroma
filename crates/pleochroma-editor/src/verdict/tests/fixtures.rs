//! Fixtures shared by more than one test module of the verdict.

use super::{design_with, tier};
use crate::session::{ANGLE_NUDGE_COALESCE_WINDOW, EditorSession};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design, History, PreformSpec, ScheduleMeta, TierId};

/// A crown facet "Deep" that a later, shallower table cuts away completely.
pub(super) fn deep_and_table() -> Design {
    design_with(vec![
        tier(
            "Deep",
            30.0,
            MeetConstraint::ScaleReference(0.95),
            &[0.0, 24.0, 48.0, 72.0],
        ),
        tier("T", 0.0, MeetConstraint::ScaleReference(0.2), &[]),
    ])
}

/// The round brilliant's lower-girdle tier position.
pub(super) const LOWER_GIRDLE: usize = 6;

/// The brilliant whose lower girdle picks a corner of the girdle and the pavilion mains.
pub(super) fn design_with_a_standing_pick() -> Design {
    let mut session = EditorSession::with_history(
        Design::new(
            PreformSpec::block(2.0, 1.0, 4.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        ),
        History::with_coalesce_window(ANGLE_NUDGE_COALESCE_WINDOW),
    );
    let solved = session.design.solve().expect("every tier is pinned");
    let corner = session
        .design
        .pick_corners(&solved, LOWER_GIRDLE)
        .expect("the stone closes")
        .into_iter()
        .find(|corner| corner.tiers == [4, 5])
        .expect("the girdle and the mains form a corner");
    session
        .pick_meet_corner(LOWER_GIRDLE, &corner)
        .expect("the corner can be picked")
        .expect("the first pick makes an edit");
    session.design.clone()
}

/// The brilliant above with the picked facet's tier then replaced by one the design does not
/// have: the pick is lost.
pub(super) fn design_with_a_lost_pick() -> Design {
    let mut design = design_with_a_standing_pick();
    let mut stored = *design
        .tier_meet_pick(LOWER_GIRDLE)
        .expect("the tier is picked");
    stored.facets[0].tier = TierId(9_999);
    let id = design.tier_id_at(LOWER_GIRDLE).expect("the tier has an id");
    design.tier_meet_picks.insert(id, stored);
    design
}
