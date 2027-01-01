//! Tier removal and its Undo and Redo history.

use super::*;

#[test]
fn removing_one_facet_offers_the_shared_sentence_and_undoes_the_removal() {
    let mut state = template_state();
    let tier = &mut state.session.design.tiers[2];
    tier.name = "Single Facet".to_owned();
    tier.indices.truncate(1);
    let before = state.session.design.clone();

    let removed = remove(&mut state, 2, false).expect("remove the one-facet tier");
    let shared = pleochroma_editor::session::removal_toast_text("Single Facet", 1);
    assert_eq!(shared, "Removed Single Facet (1 facet), Undo");
    assert_eq!(removed.notice.as_deref(), Some(shared.as_str()));
    assert_eq!(state.session.design.tiers.len() + 1, before.tiers.len());
    let action = removed.removal_undo.expect("a removal offers Undo");
    assert!(action.is_current(&state));
    let undone = action
        .apply_to(&mut state)
        .expect("still current")
        .expect("Undo succeeds");
    assert!(undone.changed);
    assert_eq!(state.session.design, before);
    assert!(can_redo(&state));
}

#[test]
fn removal_undo_refuses_the_next_edit_or_another_document() {
    let mut state = template_state();
    let removed = remove(&mut state, 2, false).expect("remove");
    let action = removed.removal_undo.expect("a removal offers Undo");
    let mut other = template_state();
    remove(&mut other, 2, false).expect("remove from another document");
    assert_eq!(
        state.session.current_generation(),
        other.session.current_generation()
    );
    let other_before = other.session.design.clone();
    assert!(action.clone().apply_to(&mut other).is_none());
    assert_eq!(other.session.design, other_before);

    set_name(&mut state, 0, "Different").expect("change a tier after the removal");
    let edited = state.session.design.clone();
    assert!(action.apply_to(&mut state).is_none());
    assert_eq!(state.session.design, edited);
}

#[test]
fn the_selection_follows_its_tier_through_remove_undo_and_redo() {
    let mut state = template_state();
    let count = state.session.design.tiers.len();
    select_tier(&mut state, Some(5), false);
    remove(&mut state, 2, false).expect("remove");
    assert_eq!(state.session.design.tiers.len(), count - 1);
    assert_eq!(state.selected_tier, Some(4), "a later tier follows down");
    undo(&mut state).expect("undo");
    assert_eq!(state.session.design.tiers.len(), count);
    assert_eq!(state.selected_tier, Some(5), "and back up");
    redo(&mut state).expect("redo");
    assert_eq!(state.selected_tier, Some(4));
    select_tier(&mut state, Some(2), false);
    remove(&mut state, 2, false).expect("remove the selected tier");
    assert_eq!(state.selected_tier, None);
}

#[test]
fn undo_and_redo_report_their_hints_and_availability() {
    let mut state = template_state();
    assert!(!can_undo(&state) && !can_redo(&state));
    assert_eq!(undo_hint(&state), "");
    set_angle_from_text(&mut state, CROWN, "39").expect("edit");
    assert!(can_undo(&state) && !can_redo(&state));
    assert_ne!(undo_hint(&state), "");
    let undone = undo(&mut state).expect("undo");
    assert!(undone.changed);
    assert!(undone.notice.expect("notice").starts_with("Undid"));
    assert!(can_redo(&state));
    assert_ne!(redo_hint(&state), "");
    redo(&mut state).expect("redo");
    let nothing = redo(&mut state).expect("nothing left");
    assert!(!nothing.changed);
}
