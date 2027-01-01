//! Rechecks asynchronous file opens against the latest edit history.

use super::open_commit::ReplaceGuard;
use crate::gui::editor::state::EditorState;

/// The guard is taken before the Open dialog and the load begins with the chosen file, so an
/// edit made while the dialog was open is still newer than the guard.
#[test]
fn an_edit_made_while_the_dialog_was_open_is_noticed() {
    for (dirty_before, edit_while_open, asks) in [
        (false, true, true),
        (false, false, false),
        (true, false, false),
    ] {
        let mut editor = EditorState::fresh();
        if dirty_before {
            editor.mark_metadata_edited();
        }
        let guard = ReplaceGuard::capture(&editor);
        if edit_while_open {
            editor.mark_metadata_edited();
        }
        let _request = editor.issue_load_request();
        assert_eq!(
            guard.discards_new_edits(&editor),
            asks,
            "dirty before {dirty_before}, edited while open {edit_while_open}"
        );
    }
}

#[test]
fn the_replace_guard_asks_only_when_edits_landed_after_the_decision() {
    let mut state = EditorState::fresh();
    let clean = ReplaceGuard::capture(&state);
    state
        .apply(pleochroma_cut_core::Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(5.0),
        })
        .unwrap();
    assert!(clean.discards_new_edits(&state));
    assert!(state.undo().unwrap().is_some());
    assert!(
        !clean.discards_new_edits(&state),
        "undo restored the saved revision"
    );
    state.mark_metadata_edited();
    let guard = ReplaceGuard::capture(&state);
    assert!(
        !guard.discards_new_edits(&state),
        "a Discard answers for an unchanged dirty design"
    );
    state.mark_metadata_edited();
    assert!(
        guard.discards_new_edits(&state),
        "a new metadata edit is dirty"
    );
    let epoch = std::sync::Arc::clone(state.document_epoch());
    let point = state.session.save_point();
    assert!(state.record_saved_revision(&epoch, 1, state.content_revision(), point));
    assert!(
        !guard.discards_new_edits(&state),
        "an edited design that is clean can be replaced"
    );
}
