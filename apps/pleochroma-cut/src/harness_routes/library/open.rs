//! Picking a design in the library list, opening it in the editor, File > Open and Import.

use super::{
    super::{
        control::Control,
        files::{EXPORTED_ASC, SAVED_DESIGN, press_file_item},
        operator::{Operator, Pause},
        receipt::wait_reported,
        scroll::{Area, reveal_match},
        table::Step,
    },
};
use crate::{
    EditorModel, LibraryModel, ViewportModel, harness_effects::route_rules::Access,
    harness_kit::said, harness_support,
};
use pleochroma_editor::guide::viewing_events::{DESIGN_REPLACED, LIBRARY_IMPORTED};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// How many designs, from the top of the list, are tried for one with meets to adopt.
const ADOPTABLE_TRIES: usize = 4;

/// Brings the library list on screen when its panel is folded.
fn show_list(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let library = ui.global::<LibraryModel>();
    if !library.get_panel_collapsed() {
        return Ok(());
    }
    op.press(Control::named("Show the Library List").role(AccessibleRole::Button))?;
    if library.get_panel_collapsed() {
        return Err("Show the Library List did not expand the library list".into());
    }
    Ok(())
}

/// Scrolls the library list from its top to row `index`, clicks its card and waits for the
/// selection and the card's detail.
///
/// # Errors
///
/// The row is not there, does not come into view, or the click did not select it.
pub fn select_row(op: &mut dyn Operator, index: usize) -> Result<(), String> {
    show_list(op)?;
    let ui = op.ui();
    let library = ui.global::<LibraryModel>();
    let row = library
        .get_diagram_list()
        .row_data(index)
        .ok_or_else(|| format!("the library list has no row {index}"))?;
    let card = Control::starting(&row.title)
        .role(AccessibleRole::ListItem)
        .inside_component("DiagramListView");
    let found = reveal_match(op, card, Area::Component("DiagramListView"), &|found| {
        found.item_index == Some(index)
    })?;
    let id = row.id;
    let chosen_before = library.get_selected_entry_id() == id;
    op.click_at(None, found.rect.center())?;
    let limit = op.timeout();
    if !op.wait(limit, &mut || library.get_selected_entry_id() == id) {
        return Err(format!(
            "the click on library row {index} did not select entry {id}"
        ));
    }
    // The detail header fills a moment later and moves the controls beside it.
    if !op.wait(limit, &mut || library.get_current_detail().id == id) {
        return Err(format!("the detail of library entry {id} did not arrive"));
    }
    if !chosen_before {
        op.credit("LibraryModel.select_diagram");
    }
    Ok(())
}

/// The first row of the list that is not the selected one.
fn unselected_row(op: &dyn Operator) -> Result<usize, String> {
    let ui = op.ui();
    let library = ui.global::<LibraryModel>();
    let selected = library.get_selected_entry_id();
    library
        .get_diagram_list()
        .iter()
        .position(|row| row.id != selected)
        .ok_or_else(|| "the library list has no design that is not selected".to_owned())
}

/// Opens row `index` in the editor: a click on its card, and where the open design has unsaved
/// changes (the row is then shown view-only) Edit This Design.
///
/// # Errors
///
/// The row cannot be selected or its design did not replace the open one.
pub fn open_row(op: &mut dyn Operator, index: usize) -> Result<(), String> {
    let before = harness_support::tutorial_event_count(DESIGN_REPLACED);
    select_row(op, index)?;
    let ui = op.ui();
    let viewport = ui.global::<ViewportModel>();
    let limit = op.timeout();
    if !op.wait(limit, &mut || {
        harness_support::tutorial_event_count(DESIGN_REPLACED) > before || viewport.get_view_only_reason() == 1
    }) {
        return Err(format!(
            "library row {index} neither opened nor was shown view-only (view-only reason {})",
            viewport.get_view_only_reason()
        ));
    }
    let edits = harness_support::tutorial_event_count(DESIGN_REPLACED) == before;
    if edits {
        edit_this_design(op, before)?;
    }
    if !op.wait(limit, &mut || harness_support::tutorial_event_count(DESIGN_REPLACED) > before) {
        return Err(format!("the design of library row {index} did not load"));
    }
    if edits {
        op.credit("EditorModel.load_selected");
    }
    Ok(())
}

/// Presses Edit This Design on the view-only line above the tier list and answers the question
/// about unsaved changes with Discard.
fn edit_this_design(op: &mut dyn Operator, before: usize) -> Result<(), String> {
    let ui = op.ui();
    let viewport = ui.global::<ViewportModel>();
    let limit = op.timeout();
    // The line stands above the library design's own steps (picture owner 2), whose file is
    // read off the UI thread first.
    if !op.wait(limit, &mut || {
        viewport.get_view_owner() == 2 && viewport.get_view_only_reason() == 1
    }) {
        return Err(format!(
            "the library design was not shown view-only with its own steps (picture owner {}, view-only reason {})",
            viewport.get_view_owner(),
            viewport.get_view_only_reason()
        ));
    }
    let edit = Control::named("Edit This Design").inside_component("LibraryTiersView");
    if !op.shows(edit) {
        op.design_place()?;
        let tiers = Control::named("Tiers").role(AccessibleRole::RadioButton);
        if op.shows(tiers) {
            op.press(tiers)?;
        }
    }
    op.press(edit)?;
    discard_if_asked(op, before)
}

/// Waits for the design to be replaced or for the question about unsaved changes, and answers
/// that with Discard.
fn discard_if_asked(op: &mut dyn Operator, before: usize) -> Result<(), String> {
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let limit = op.timeout();
    if !op.wait(limit, &mut || {
        harness_support::tutorial_event_count(DESIGN_REPLACED) > before || editor.get_unsaved_dialog_open()
    }) {
        return Err("the design was not replaced and nothing asked about unsaved changes".into());
    }
    if editor.get_unsaved_dialog_open() {
        op.pause(Pause::Result)?;
        op.press(Control::named("Discard").inside_component("ConfirmActionDialog"))?;
    }
    Ok(())
}

/// The library lessons' card click: the first design that is not selected.
pub(super) fn select_design(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let index = unselected_row(op)?;
    select_row(op, index)
}

/// File > Open for the Open lesson, a library card for the Load lesson.
pub(super) fn replace_design(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    if step.lesson == "output-open" {
        return open_saved_design(op);
    }
    let index = unselected_row(op)?;
    open_row(op, index)
}

/// Opens designs from the top of the list until one offers Adopt on two tiers.
pub(in crate::harness_routes) fn open_adoptable_design(
    op: &mut dyn Operator,
    _: Step<'_>,
) -> Result<(), String> {
    let ui = op.ui();
    let library = ui.global::<LibraryModel>();
    let editor = ui.global::<EditorModel>();
    let tries = library.get_diagram_list().row_count().min(ADOPTABLE_TRIES);
    let limit = op.timeout();
    for index in 0..tries {
        let selected = library.get_selected_entry_id();
        if library
            .get_diagram_list()
            .row_data(index)
            .is_none_or(|row| row.id == selected)
        {
            continue;
        }
        open_row(op, index)?;
        if !op.wait(limit, &mut || !editor.get_solve_running()) {
            return Err("the solve of the opened design did not finish".into());
        }
        let adoptable = editor
            .get_tiers()
            .iter()
            .filter(|row| !row.imported_meet_text.is_empty() && row.constraint_kind == 2)
            .count();
        if adoptable >= 2 {
            return Ok(());
        }
    }
    Err(format!(
        "none of the first {tries} designs of the library has two tiers with a meet to adopt"
    ))
}

/// File > Open on the file a lesson's Save step wrote ([`SAVED_DESIGN`]).
///
/// # Errors
///
/// The file is missing, the file dialog did not open or the design did not load.
pub fn open_saved_design(op: &mut dyn Operator) -> Result<(), String> {
    let path = op.output_file(SAVED_DESIGN)?;
    if !path.is_file() {
        return Err(format!(
            "File > Open: the saved design {} is missing",
            op.redact(&path.display().to_string(), "the saved design path")
        ));
    }
    op.design_place()?;
    let before = harness_support::tutorial_event_count(DESIGN_REPLACED);
    op.answer_picker(&path);
    press_file_item(op, "Open", &path, Access::Reads)?;
    discard_if_asked(op, before)?;
    let limit = op.timeout();
    if !op.wait(limit, &mut || harness_support::tutorial_event_count(DESIGN_REPLACED) > before) {
        return Err("File > Open: the design did not finish loading".into());
    }
    op.credit("EditorModel.open_native");
    Ok(())
}

/// Imports the `.asc` an earlier step exported, through the library's Import dialog.
pub(super) fn import(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let path = op.output_file(EXPORTED_ASC)?;
    if !path.is_file() {
        return Err(format!("exported {EXPORTED_ASC} is missing before Import"));
    }
    op.answer_picker(&path);
    let choose = Control::named("Choose File...").inside_component("ImportDialog");
    // After an import that failed the panel is still open and lies over the button.
    if !op.shows(choose) {
        op.press(Control::named("Import").role(AccessibleRole::Button))?;
        op.pause(Pause::Menu)?;
    }
    let mark = harness_support::message_mark();
    let before = harness_support::tutorial_event_count(LIBRARY_IMPORTED);
    op.press(choose)?;
    wait_reported(op, LIBRARY_IMPORTED, before, "Import", &mut || {
        said::refusal(mark)
    })?;
    if harness_support::pending_picker_answers() != 0 {
        return Err(format!("Import did not consume {EXPORTED_ASC}"));
    }
    op.credit("LibraryModel.pick_asc_file");
    op.pause(Pause::Result)
}
