//! Tests of the pick-corner lesson's goals: both read the design alone.
//!
//! No event and no UI fact completes either step.

use super::super::{UiFacts, goal_is_met};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::Edit;
use pleochroma_editor::{
    EditorSession,
    guide::{GuideCatalog, WebLibrary, lesson_start_spec, tier_position},
};

/// The Table of the standard round brilliant template is left to the solver, then cut to a
/// picked corner: each step is unmet before its edit and met after it.
#[test]
fn the_pick_corner_goals_read_the_design() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("tiers-meets-pick-corner", WebLibrary::Unavailable)
        .expect("the pick corner lesson is offered on the web");
    let facts = UiFacts::default();
    let mut session = EditorSession::from_template(lesson_start_spec(1), 1);
    let leave = &guide.steps[0];
    assert_eq!(leave.title, "Leave the table to the solver");
    assert!(
        !goal_is_met(leave, Some(&session.design), &facts, &[]),
        "the template's Table holds a pinned scale value, not an unspecified vertex"
    );
    let table = tier_position(&session.design, "Table").expect("the template has a Table tier");
    session
        .apply(Edit::SetConstraint {
            index: table,
            constraint: MeetConstraint::MeetExisting,
        })
        .expect("the Meets setting applies");
    assert!(
        goal_is_met(leave, Some(&session.design), &facts, &[]),
        "a Table that meets an unspecified vertex meets the step"
    );
    let pick = &guide.steps[2];
    assert_eq!(pick.title, "Pick the corner");
    assert!(
        !goal_is_met(pick, Some(&session.design), &facts, &[]),
        "the Table has no picked corner yet"
    );
    let solved = session.design.solve().expect("the edited design solves");
    let corners = session
        .design
        .pick_corners(&solved, table)
        .expect("the stone closes");
    let corner = corners.first().expect("the Table has corners to pick from");
    session
        .pick_meet_corner(table, corner)
        .expect("the pick applies")
        .expect("the first pick makes an edit");
    assert!(
        goal_is_met(pick, Some(&session.design), &facts, &[]),
        "a picked corner meets the step"
    );
}
