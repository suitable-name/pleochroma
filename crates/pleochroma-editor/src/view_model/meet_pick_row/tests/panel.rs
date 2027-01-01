//! The panel of the picked corner, beside the row it is made from.

use super::*;
use pleochroma_cut_core::{PreformSpec, ScheduleMeta, design::TierRef};

const TABLE: usize = 0;

#[test]
fn the_panel_says_what_the_desktop_row_said() {
    let mut design = brilliant_session().design;
    design
        .apply_edit(Edit::SetConstraint {
            index: TABLE,
            constraint: MeetConstraint::MeetExisting,
        })
        .expect("the table can meet the solver's choice");
    assert_eq!(
        meet_pick_panel(&design, &[], None, false, None),
        MeetPickPanel::default()
    );
    assert_eq!(
        meet_pick_panel(&design, &[], Some(design.tiers.len()), false, None),
        MeetPickPanel::default()
    );
    let empty = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        Vec::new(),
    );
    assert_eq!(
        meet_pick_panel(&empty, &[], Some(0), false, None),
        MeetPickPanel::default()
    );

    // The table: a tier that can take a pick, with no pick yet.
    let label = shown_tier_name(&design, TABLE);
    let row = meet_pick_row(&design, &[], TABLE);
    let panel = meet_pick_panel(&design, &[], Some(TABLE), false, None);
    assert!(panel.pick_available);
    assert_eq!(panel.state, row.state.code());
    assert_eq!(panel.chip, row.chip);
    assert_eq!(panel.note, row.note);
    assert_eq!(panel.blocked_reason, "");
    assert_eq!(panel.button_hint, pick_button_tooltip(&label));
    assert_eq!(panel.clear_hint, clear_button_tooltip(&label));
    // The armed sentence replaces the row's note and leaves the rest.
    let armed = meet_pick_panel(&design, &[], Some(TABLE), false, Some("n".into()));
    assert_eq!(armed.note, "n");
    assert_eq!(armed.chip, panel.chip);
    assert_eq!(armed.button_hint, panel.button_hint);

    // While the solve runs, a picked tier's chip says so.
    let mut session = EditorSession::with_history(design.clone(), History::new());
    let solved = session.design.solve().expect("the stone solves");
    let corner = session
        .design
        .pick_corners(&solved, TABLE)
        .expect("the stone closes")
        .into_iter()
        .find(|corner| corner.unnamed_tier.is_none())
        .expect("the table has a named corner");
    session
        .pick_meet_corner(TABLE, &corner)
        .expect("the corner can be picked")
        .expect("the first pick makes an edit");
    let picked = session.design;
    let solved = picked.solve().expect("the picked design solves");
    let waiting = meet_pick_panel(&picked, &[], Some(TABLE), true, None);
    assert_eq!(waiting.state, MeetPickRowState::Solving.code());
    assert_eq!(waiting.chip, MEET_PICK_SOLVING_CHIP);
    let settled = meet_pick_panel(&picked, &solved, Some(TABLE), false, None);
    let settled_row = meet_pick_row(&picked, &solved, TABLE);
    assert_eq!(settled.state, settled_row.state.code());
    assert_eq!(settled.chip, settled_row.chip);

    // The first tier cut has nothing before it: no pick, and the reason why.
    let first = design
        .cutting_order()
        .into_iter()
        .find_map(|tier| match tier {
            TierRef::Flat(index) => Some(index),
            TierRef::Concave(_) => None,
        })
        .expect("the brilliant has flat tiers");
    let blocked = meet_pick_panel(&design, &[], Some(first), false, None);
    assert!(!blocked.pick_available);
    assert_eq!(
        blocked.blocked_reason,
        meet_pick_blocked_text(&design, first, MeetPickBlock::NothingCutBefore)
    );
    assert_eq!(blocked.chip, "");
    assert_eq!(blocked.note, "");
    assert_eq!(
        blocked.button_hint,
        pick_button_tooltip(&shown_tier_name(&design, first))
    );
}
