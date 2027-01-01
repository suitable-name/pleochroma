//! What the pick journeys read from the rings and do to the window around them.

use super::{STATE_MET, super::design_helpers::click_tier_row};
use crate::support::{Ctx, HarnessApp, app::pump};
use pleochroma_cut::{
    EditorModel, GuideModel, MainWindow, ManipulateModel, SolidPreviewModel, TierDraft,
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The kinds of the rings on screen (0 pickable, 1 unnamed, 2 the tier's own pick).
pub(super) fn ring_kinds(ui: &MainWindow) -> Vec<i32> {
    ui.global::<ManipulateModel>()
        .get_pick_rings()
        .iter()
        .map(|ring| ring.kind)
        .collect()
}

/// How many elements of the main window read `title` to a screen reader.
pub(super) fn plates(app: &HarnessApp, title: &str) -> usize {
    app.main_view()
        .elements()
        .into_iter()
        .filter(|element| {
            element
                .accessible_label()
                .is_some_and(|label| label.as_str() == title)
        })
        .count()
}

/// Moves the Cut slider as its control does.
pub(super) fn move_cut_slider(ui: &MainWindow, cutoff: i32) {
    let solid = ui.global::<SolidPreviewModel>();
    solid.set_tier_cutoff(cutoff);
    solid.invoke_tier_cutoff_changed();
    pump(200);
}

/// Whether the authored Table still has its pick. A missing or different tier is a failure.
pub(super) fn table_has_pick(row: i32) -> Option<bool> {
    let index = usize::try_from(row).ok()?;
    let design = harness_support::editor_design()?;
    (design.tiers.get(index)?.name == "Table").then(|| design.tier_meet_pick(index).is_some())
}

/// Escape may clear the selection when the viewport did not have the keyboard.
/// Bring back the Table through the tier list, then wait for its saved form.
pub(super) fn ready_to_clear(ctx: &mut Ctx<'_>, ui: &MainWindow, row: i32) -> bool {
    let editor = ui.global::<EditorModel>();
    let draft = ui.global::<TierDraft>();
    let guide = ui.global::<GuideModel>();
    let Ok(index) = usize::try_from(row) else {
        return ctx.expect(false, "clear-pick-row", "the Table has no valid row");
    };
    if editor.get_selected_tier_index() != row
        && !ctx.expect(
            click_tier_row(ctx.app, index + 1),
            "clear-pick-row",
            "the Table row in the tier list could not be pressed",
        )
    {
        return false;
    }
    ctx.wait_for(
        "the selected Table's saved Tier form can clear its Meet Point",
        Duration::from_secs(10),
        || {
            let identity = draft.get_loaded_tier_identity();
            editor.get_selected_tier_index() == row
                && draft.get_loaded_tier_index() == row
                && !identity.is_empty()
                && editor.get_tier_form_identities().row_data(index) == Some(identity)
                && draft.get_tier_constraint_kind() <= 1
                && guide.invoke_allows_tier_form()
                && !ui.global::<ManipulateModel>().get_pick_mode()
                && editor.get_meet_pick_state() == STATE_MET
                && table_has_pick(row) == Some(true)
        },
    )
}

/// Selects tier row `row` (`-1`: none) as a click in the table does.
pub(super) fn select_row(ui: &MainWindow, row: i32) {
    let editor = ui.global::<EditorModel>();
    editor.set_selected_tier_index(row);
    editor.invoke_selected_tier_changed(row);
    pump(300);
}
