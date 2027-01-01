//! A choice and a result follow their tier through a changed design.

use super::*;
use crate::sweep::SavedForm;
use pleochroma_cut_core::Edit;
use std::time::Duration;

#[test]
fn a_choice_follows_its_tier_through_a_changed_list() {
    let mut moved = session();
    let mut dialog = SweepDialog::new();
    dialog.list(tier_choices(&moved.design));
    assert_eq!(dialog.tiers(), [1, CROWN_MAIN, 3, PAVILION_MAIN, 6]);
    assert_eq!(dialog.tier_at(0), Some(1));
    assert_eq!(dialog.tier_at(-1), None);
    assert_eq!(dialog.entry_of(PAVILION_MAIN), Some(3));
    assert_eq!(dialog.entry_of(0), None);
    assert_eq!(dialog.follow(&tier_choices(&moved.design), -1), None);
    assert_eq!(dialog.follow(&tier_choices(&moved.design), 99), None);

    let saved = SavedForm {
        a_index: 1,
        b_index: 3,
        a: fields("33", "36", "1"),
        b: fields("39", "43", "1"),
    };
    moved
        .try_apply(Edit::MoveTier {
            from: CROWN_MAIN,
            to: 1,
        })
        .expect("moved");
    let after_move = tier_choices(&moved.design);
    assert_eq!(dialog.follow(&after_move, 1), Some(0));
    assert!(after_move[0].label.contains("Crown Main"));
    let followed_form = saved.follow(&dialog, &after_move).expect("both there");
    assert_eq!((followed_form.a_index, followed_form.b_index), (0, 3));
    assert_eq!(
        (followed_form.a, followed_form.b),
        (saved.a.clone(), saved.b.clone())
    );

    let mut removed = session();
    let mut dialog = SweepDialog::new();
    dialog.list(tier_choices(&removed.design));
    removed
        .try_apply(Edit::RemoveTier {
            index: PAVILION_MAIN,
        })
        .expect("removed");
    let after_removal = tier_choices(&removed.design);
    assert_eq!(dialog.follow(&after_removal, 3), None);
    assert_eq!(saved.follow(&dialog, &after_removal), None);

    let plain = |name: &str, angle: &str| TierChoice {
        tier: 3,
        id: None,
        label: format!("4. {name} ({angle}\u{b0})"),
    };
    dialog.list(vec![plain("Star", "30.00")]);
    assert_eq!(dialog.follow(&[plain("Star", "31.00")], 0), Some(0));
    assert_eq!(dialog.follow(&[plain("Break", "30.00")], 0), None);
}

#[test]
fn results_are_usable_again_after_undo_and_redo() {
    let mut session = session();
    let mut dialog = dialog_with(three_rows(), false);
    dialog.basis = Some(ResultBasis::of(&session));
    assert!(!dialog.is_old(&session.current_design_id()));
    session
        .nudge_displayed_angles(&[CROWN_MAIN], 0.5, Duration::ZERO)
        .expect("nudged");
    assert!(dialog.is_old(&session.current_design_id()));
    session.undo().expect("undo");
    assert!(!dialog.is_old(&session.current_design_id()));
    apply_sweep_angle(&mut session, PAVILION_MAIN, -42.0).expect("applied");
    dialog.mark_applied(2, ResultBasis::of(&session));
    assert!(!dialog.is_old(&session.current_design_id()));
    assert!(dialog.rows()[2].is_current);
    assert_eq!(dialog.outcome.as_ref().map(|o| o.current_deg), Some(-42.0));
    session.undo().expect("undo");
    assert!(dialog.is_old(&session.current_design_id()));
    session.redo().expect("redo");
    assert!(!dialog.is_old(&session.current_design_id()));

    assert!(!SweepDialog::new().is_old(&session.current_design_id()));
    let without_basis = dialog_with(three_rows(), false);
    assert!(!without_basis.is_old(&session.current_design_id()));
}

#[test]
fn a_gone_tier_falls_back_and_is_named() {
    assert_eq!(followed(Some(3), 0), (3, false));
    assert_eq!(followed(None, 2), (2, true));
    let left = "Not listed, because their angles follow a relation: Upper Girdle.";
    assert_eq!(form_notice(false, ""), "");
    assert_eq!(form_notice(true, ""), TIER_GONE);
    assert_eq!(form_notice(false, left), left);
    assert_eq!(form_notice(true, left), format!("{TIER_GONE} {left}"));
}
