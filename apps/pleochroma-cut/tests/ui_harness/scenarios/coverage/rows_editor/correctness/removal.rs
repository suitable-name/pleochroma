//! Removing a tier that another tier meets by name: the question and the note.

use pleochroma_cut::*;
use pleochroma_editor::session::{REMOVE_ANYWAY_TITLE, removal_toast_text};
use slint::{ComponentHandle, Model};

use super::require;

pub(super) fn cascade_confirms_the_original_selection(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    editor.invoke_save_tier(
        -1,
        "41".into(),
        2,
        "1".into(),
        "ReviewAnchor".into(),
        "12".into(),
    );
    editor.invoke_save_tier(
        -1,
        "40".into(),
        1,
        "ReviewAnchor".into(),
        "ReviewFollower".into(),
        "12".into(),
    );
    let tiers = editor.get_tiers();
    let anchor = tiers
        .iter()
        .find(|row| row.name.as_str() == "ReviewAnchor")
        .ok_or("could not create the tier with dependants")?;
    let follower = tiers
        .iter()
        .find(|row| row.name.as_str() == "ReviewFollower")
        .ok_or("could not create the dependent tier")?;
    let count = tiers.row_count();
    editor.set_selected_tier_index(anchor.index);
    editor.invoke_remove_tier(anchor.index);
    require(
        editor.get_write_confirm_open(),
        "a cascade confirmation was not offered",
    )?;
    require(
        editor.get_write_confirm_heading().as_str() == REMOVE_ANYWAY_TITLE,
        "the question has another title",
    )?;
    editor.set_selected_tier_index(follower.index);
    editor.invoke_write_confirm_accept();
    require(
        editor.get_tiers().row_count() == count,
        "the old prompt removed a tier after selection changed",
    )?;
    editor.set_selected_tier_index(anchor.index);
    editor.invoke_remove_tier(anchor.index);
    require(
        editor.get_write_confirm_open(),
        "a fresh cascade confirmation was not offered",
    )?;
    // A table or a culet without indices counts as one facet.
    let facets = anchor
        .indices_full
        .split(|ch: char| ch == ',' || ch.is_whitespace())
        .filter(|entry| !entry.is_empty())
        .count()
        .max(1);
    let note = removal_toast_text("ReviewAnchor", facets);
    let mark = harness_support::message_mark();
    editor.invoke_write_confirm_accept();
    require(
        editor.get_tiers().row_count() + 1 == count,
        "the confirmed original tier was not removed",
    )?;
    require(
        harness_support::messages_since(mark)
            .iter()
            .any(|message| message.text.starts_with(&note)),
        "the removal note is not the session's sentence",
    )
}
