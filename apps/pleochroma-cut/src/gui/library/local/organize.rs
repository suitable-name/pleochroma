//! Checked edits to the local library's titles, shapes, flags and tags.
//!
//! Deleting a design is in `delete`.

mod delete;
mod edit;

use super::helpers::refresh_after_library_change;
use crate::{
    DiagramItem, LibraryModel, MainWindow,
    bridge::library::source::LibrarySource,
    gui::{library::row_write::OutOfDate, messages::MessageKind, show_toast},
};
use edit::{RowEdit, RowEditor, RowTarget, listed, wanted_exclusion, wanted_ignored};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model, ModelRc, SharedString};
use std::sync::{Arc, Mutex};

pub use delete::setup_delete_callback;

#[cfg(test)]
use crate::{gui::library::own_writes, gui::library::row_write};
#[cfg(test)]
use edit::{Asking, apply_guarded_edit, edit_job};

#[cfg(test)]
mod landing_tests;
#[cfg(test)]
mod own_write_tests;
#[cfg(test)]
mod refusal_tests;

/// Shown when a typed title cannot be stored for the design it was typed for.
const RENAME_LATE: &str = "The title was not changed, because the design is being read again. \
                           Rename it once it is shown.";
/// Why a design of a remote library cannot be edited; `LibraryModel.edit_reason` says the same.
const EDIT_REFUSED: &str = "Switch to the local library to edit a design.";

/// Whether `list` shows a card of row `id` under exactly `title`.
fn is_listed_card(list: &ModelRc<DiagramItem>, id: i32, title: &str) -> bool {
    id >= 0 && list.iter().any(|row| row.id == id && row.title == title)
}

/// What a refused or failed action says, and what the view has to repair: the kind and text of
/// the message, and the way the shown card is out of date.
fn refusal(what: &str, error: &anyhow::Error) -> (MessageKind, String, Option<OutOfDate>) {
    let out_of_date = error.downcast_ref::<OutOfDate>().copied();
    let (kind, message) = match out_of_date {
        Some(OutOfDate::Changed) => (
            MessageKind::Warning,
            "This design was changed elsewhere. The list shows it as it is now; try again."
                .to_owned(),
        ),
        Some(OutOfDate::Gone) => (
            MessageKind::Warning,
            "This design is no longer in the library.".to_owned(),
        ),
        None => (MessageKind::Error, format!("{what}: {error}")),
    };
    (kind, message, out_of_date)
}

/// Says why an action on row `entry_id` did not happen, and reads the list (and the detail that
/// shows the row) again when the card was out of date. The action is not repeated: the cutter
/// decided on what the old card showed.
pub(in crate::gui::library) fn refused(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    asked_epoch: i32,
    entry_id: i64,
    what: &str,
    error: &anyhow::Error,
) {
    let (kind, message, repair) = refusal(what, error);
    let model = ui.global::<LibraryModel>();
    // Another library is on screen: sentences about its list would be about the wrong one.
    if model.get_source_epoch() != asked_epoch {
        show_toast(ui, &format!("{what}: {error}"), MessageKind::Error);
        return;
    }
    let row = i32::try_from(entry_id).unwrap_or(-1);
    let selected = row >= 0 && model.get_selected_entry_id() == row;
    match repair {
        Some(OutOfDate::Changed) => {
            refresh_after_library_change(ui, db, source);
            if selected && model.get_requested_entry_id() == row {
                model.invoke_select_diagram(row);
            }
        }
        Some(OutOfDate::Gone) => {
            refresh_after_library_change(ui, db, source);
            if selected {
                crate::gui::library::detail::clear_current_detail_display(ui);
            }
        }
        None => {}
    }
    show_toast(ui, &message, kind);
}

pub fn setup_ignore_toggle_callback(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let editor = RowEditor::new(db, source);
    let weak = ui.as_weak();
    ui.global::<LibraryModel>().on_toggle_ignored(move |id| {
        if let Some(ui) = weak.upgrade()
            && let Some(row) = listed(&ui, id)
            && let Some(target) = RowTarget::card(&ui, id)
        {
            editor.update(&ui, target, wanted_ignored(&row));
        }
    });
}

pub fn setup_planner_exclusion_toggle_callback(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let editor = RowEditor::new(db, source);
    let weak = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_toggle_planner_excluded(move |id| {
            if let Some(ui) = weak.upgrade()
                && let Some(row) = listed(&ui, id)
                && let Some(target) = RowTarget::card(&ui, id)
            {
                editor.update(&ui, target, wanted_exclusion(&row));
            }
        });
}

pub fn setup_rename_callback(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let editor = RowEditor::new(db, source);
    let weak = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_rename_diagram(move |id, title| {
            let Some(ui) = weak.upgrade() else { return };
            let target = RowTarget::detail(&ui).filter(|target| target.id == i64::from(id));
            match target {
                Some(target) => editor.update(&ui, target, RowEdit::Title(title.to_string())),
                None => show_toast(&ui, RENAME_LATE, MessageKind::Warning),
            }
        });
}

pub fn setup_set_shape_callback(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let editor = RowEditor::new(db, source);
    let weak = ui.as_weak();
    ui.global::<LibraryModel>().on_set_shape(move |shape| {
        if let Some(ui) = weak.upgrade()
            && let Some(target) = RowTarget::detail(&ui)
        {
            editor.update(&ui, target, RowEdit::Shape(shape.to_string()));
        }
    });
}

pub fn setup_add_tag_callback(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let editor = RowEditor::new(db, source);
    let weak = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_add_tag_to_entry(move |id, name| {
            if let Some(ui) = weak.upgrade()
                && let Some(target) = RowTarget::card(&ui, id)
            {
                let name = name.to_string();
                editor.update(&ui, target, RowEdit::Tag { name, add: true });
            }
        });
}

pub fn setup_remove_tag_callback(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let editor = RowEditor::new(db, source);
    let weak = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_remove_tag_from_entry(move |id, name| {
            if let Some(ui) = weak.upgrade()
                && let Some(target) = RowTarget::card(&ui, id)
            {
                let name = name.to_string();
                editor.update(&ui, target, RowEdit::Tag { name, add: false });
            }
        });
}

/// Builds the shape picker's options and the index of `current` within them.
///
/// `current` is `None` or empty for an unclassified design, which gives index -1. Called from
/// `gui::library::detail::load_diagram_detail` whenever a local design opens.
///
/// `Database::get_unique_shapes` already returns the seeded `DEFAULT_SHAPES` plus every
/// shape present in the library, sorted. A `current` value missing from that list is added
/// too, so opening the picker never drops the design's own shape.
pub fn build_shape_picker_options(
    db: &Database,
    current: Option<&str>,
) -> (Vec<SharedString>, i32) {
    let mut shapes = db.get_unique_shapes().unwrap_or_default();
    let current = current.unwrap_or("").trim();
    if !current.is_empty() && !shapes.iter().any(|s| s == current) {
        shapes.push(current.to_string());
        shapes.sort();
    }
    let index = if current.is_empty() {
        -1
    } else {
        shapes
            .iter()
            .position(|s| s == current)
            .map_or(-1, |i| i32::try_from(i).unwrap_or(i32::MAX))
    };
    (shapes.into_iter().map(SharedString::from).collect(), index)
}

#[cfg(test)]
mod tests;
