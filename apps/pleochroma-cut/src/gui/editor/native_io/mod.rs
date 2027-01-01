//! File-based import and export for the editor: the edited `.asc` export and the
//! `.psdd` design file save and open.
//!
//! # Modules
//!
//! Every write goes through `crate::publish`, the home of the file writer and its queue:
//! destination approval, staging and publication.
//!
//! Save:
//!
//! - [`save`]: the Save and Save As commands.
//! - [`save_pipeline`]: one save at a time per document.
//! - [`save_worker`]: preparation and publication away from the editor.
//! - [`save_finish`]: what follows a successful save.
//! - [`save_helpers`]: helpers shared by save and export.
//! - [`save_decision`]: what a Save does once it has landed.
//! - [`design_meta`]: the `[meta]` table and attachments of the design file.
//! - [`catalogue`]: the write-back into the design's library row.
//! - [`catalogue_atomic`]: a staged import applied to one checked row.
//! - [`catalogue_edits`]: pending local catalogue edits that a prepared save waits for before publication.
//!
//! Recovery:
//!
//! - [`autosave`]: the timer that takes recovery snapshots.
//! - [`recovery`]: the snapshots of one document, fenced by revision.
//! - [`recovery_cleanup`]: removes the snapshots that have to go.
//!
//! Open:
//!
//! - [`open_native`]: the Open command.
//! - [`open_picker`]: reads and parses the named file.
//! - [`open_commit`]: commits a loaded design into `EditorState`.
//!
//! Export:
//!
//! - [`export`]: the schedule, the cutting sheet and the diagram.
//! - [`attachment_destination`]: checked overwrite for attachment exports.
//!
//! Shared:
//!
//! - [`solve`]: a matching cached solve, else a background solve, never inline.
//! - [`confirm`]: the in-window write-confirm dialog.
//! - [`picker`]: file pickers off the UI thread.
//! - [`design_paths`]: the design file's name rules.

mod attachment_destination;
pub(in crate::gui) use attachment_destination::{
    AttachmentDestination, approve_attachment_destination,
};
#[cfg(test)]
pub(in crate::gui) use crate::publish::SHORT_WRITE_PREFIX;
mod autosave;
mod catalogue;
mod catalogue_atomic;
mod catalogue_edits;
pub(in crate::gui::editor) use catalogue::{CatalogueSource, saved_catalogue_source};
pub(in crate::gui) use catalogue_edits::pending_catalogue_edit;
mod confirm;
mod design_meta;
#[cfg(test)]
mod design_meta_tests;
mod design_paths;
pub(in crate::gui::editor) use design_paths::ensure_extension;
#[cfg(test)]
mod design_tests;
#[cfg(test)]
mod dispersion_model_tests;
mod export;
mod open_commit;
mod open_native;
mod open_picker;
#[cfg(test)]
mod physics_color_tests;
mod picker;
#[cfg(test)]
mod publish_tests;
pub(super) mod recovery;
pub(super) mod recovery_cleanup;
#[cfg(test)]
mod replace_guard_tests;
mod save;
mod save_decision;
mod save_finish;
mod save_helpers;
mod save_pipeline;
mod save_worker;
mod solve;
#[cfg(test)]
mod tests;

use crate::{
    MainWindow,
    gui::{editor::state::EditorState, messages::MessageKind, show_toast},
};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

// Re-exported at the same `pub(in crate::gui)` visibility `AfterSave` has at its definition
// (`state::core`): `gui::window_close` is a sibling of `gui::editor` and cannot name the
// private `state` module itself.
pub(in crate::gui) use crate::gui::editor::state::AfterSave;

crate::gui::window_local::window_local! {
    /// The live `EditorState`, stashed once by [`save::setup_save_native_callback`] so
    /// [`request_save_then_close`] can reach it from `gui::window_close`. That module is
    /// a sibling of `gui::editor`, and a plain `Rc` cannot reach it without a new
    /// parameter on the call site outside this module.
    static LIVE_EDITOR_STATE: Option<Rc<RefCell<EditorState>>>, holds: Option::is_some;

    /// Listeners called by [`notify_save_completed`] after each successful save, in
    /// registration order.
    static SAVE_COMPLETED_LISTENERS: Vec<SaveCompletedListener>, holds: |list| !list.is_empty();
}

type SaveCompletedListener =
    Box<dyn Fn(&MainWindow, &Rc<RefCell<EditorState>>, Option<&AfterSave>)>;
type CloseSaveListener = Rc<dyn Fn(&MainWindow, u64, bool)>;

crate::gui::window_local::window_local! {
    static CLOSE_SAVE_LISTENER: Option<CloseSaveListener>, holds: Option::is_some;
}

/// Identity of the installed document and its current revision at a close decision.
pub(in crate::gui) struct CloseDocument {
    epoch: std::sync::Arc<recovery::DocumentEpoch>,
    revision: recovery::ContentRevision,
    pub dirty: bool,
}

impl CloseDocument {
    pub(in crate::gui) fn same_revision(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.epoch, &other.epoch) && self.revision == other.revision
    }
}

/// What a close request finds in the editor.
pub(in crate::gui) enum CloseState {
    /// No editor is installed.
    NoEditor,
    /// The editor state is in use by a callback that is still running.
    Busy,
    /// The installed document.
    Document(CloseDocument),
}

pub(in crate::gui) fn close_state() -> CloseState {
    LIVE_EDITOR_STATE.with(|live| {
        let Some(live) = live.as_ref() else {
            return CloseState::NoEditor;
        };
        live.try_borrow().map_or(CloseState::Busy, |state| {
            CloseState::Document(CloseDocument {
                epoch: state.document_epoch().clone(),
                revision: state.content_revision(),
                dirty: state.is_dirty(),
            })
        })
    })
}

/// Installs a new, clean editor state.
#[cfg(test)]
pub(in crate::gui) fn remember_clean_document() {
    remember_editor_state(&Rc::new(RefCell::new(EditorState::fresh())));
}

/// Runs `body` while the live editor state is in use, as a callback that is still running
/// holds it.
#[cfg(any(test, feature = "ui-harness"))]
pub fn with_editor_held<R>(body: impl FnOnce() -> R) -> R {
    let live = LIVE_EDITOR_STATE.with(Clone::clone);
    let _held = live.as_ref().map(|state| state.borrow_mut());
    body()
}

pub(in crate::gui) fn on_close_save_receipt(listener: impl Fn(&MainWindow, u64, bool) + 'static) {
    CLOSE_SAVE_LISTENER.set(Some(Rc::new(listener)));
}

pub(super) fn notify_close_save_receipt(ui: &MainWindow, request: u64, accepted: bool) {
    let listener = CLOSE_SAVE_LISTENER.with(Clone::clone);
    if let Some(listener) = listener {
        listener(ui, request, accepted);
    }
}

/// Removes the recovery snapshot of the open design, at the end of the program: the design is
/// saved or discarded by then.
///
/// This runs on the window thread, on purpose and only here: the program ends, so a worker
/// would be cut off, and the settings are written into the same folder in the same way right
/// before. Do not call it anywhere else.
pub(in crate::gui) fn end_recovery_for_close() {
    let epoch = LIVE_EDITOR_STATE.with(|live| {
        let state = live.as_ref()?.try_borrow().ok()?;
        Some(std::sync::Arc::clone(state.document_epoch()))
    });
    recovery_cleanup::run_waiting(epoch.map(recovery_cleanup::Duty::Ended));
}

/// Whether a design is open; says so when none is. The first question of every Save and export.
pub(super) fn design_is_open(ui: &MainWindow, state: &Rc<RefCell<EditorState>>) -> bool {
    if state.borrow().has_design {
        return true;
    }
    show_toast(ui, "Open or create a design first.", MessageKind::Info);
    false
}

/// Stashes `state` for [`request_save_then_close`] to reach later.
pub(super) fn remember_editor_state(state: &Rc<RefCell<EditorState>>) {
    LIVE_EDITOR_STATE.set(Some(Rc::clone(state)));
}

pub(super) fn is_live_editor_state(state: &Rc<RefCell<EditorState>>) -> bool {
    LIVE_EDITOR_STATE.with(|live| {
        live.as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, state))
    })
}

fn is_live_document_epoch(epoch: &std::sync::Arc<recovery::DocumentEpoch>) -> bool {
    LIVE_EDITOR_STATE.with(|live| {
        live.as_ref()
            .is_some_and(|state| std::sync::Arc::ptr_eq(state.borrow().document_epoch(), epoch))
    })
}

/// Marks [`EditorState::after_save`] as [`AfterSave::CloseWindow`] before `gui::window_close`'s
/// Save handler invokes `EditorModel.save_native`. The save is asynchronous, so the close
/// resumes from the save-completed listener. A no-op until [`remember_editor_state`] has run.
pub(in crate::gui) fn request_save_then_close(request: u64) {
    LIVE_EDITOR_STATE.with(|live| {
        if let Some(state) = live.as_ref() {
            state.borrow_mut().after_save = Some(AfterSave::CloseWindow(request));
        }
    });
}

/// Removes a close continuation the synchronous Save callback did not take.
pub(in crate::gui) fn revoke_unclaimed_close_save(request: u64) -> bool {
    LIVE_EDITOR_STATE.with(|live| {
        let Some(mut state) = live.as_ref().and_then(|state| state.try_borrow_mut().ok()) else {
            return false;
        };
        if matches!(state.after_save.as_ref(), Some(AfterSave::CloseWindow(id)) if *id == request) {
            state.after_save = None;
            true
        } else {
            false
        }
    })
}

/// The file a restart opens again: the open design's design file, else the `.asc`, `.gem` or
/// `.gcs` file it was opened from. `None` without either, for a recovery snapshot, and while the
/// editor state is borrowed.
pub(in crate::gui) fn open_design_file() -> Option<PathBuf> {
    LIVE_EDITOR_STATE.with(|live| {
        let state = live.as_ref()?.try_borrow().ok()?;
        state
            .native_path()
            .or_else(|| state.opened_from())
            .filter(|path| !design_paths::is_autosave_design_path(path))
            .map(Path::to_path_buf)
    })
}

/// The open document's private material selected as `name`.
pub(in crate::gui) fn embedded_material_named(
    name: &str,
) -> Option<pleochroma_editor::embedded_material::EmbeddedMaterial> {
    LIVE_EDITOR_STATE.with(|live| {
        let state = live.as_ref()?.try_borrow().ok()?;
        state
            .file_extras
            .embedded_materials()
            .iter()
            .find(|embedded| embedded.selection_name == name)
            .cloned()
    })
}

/// The selection names of the open document's private materials.
pub(in crate::gui) fn embedded_material_aliases() -> Vec<String> {
    LIVE_EDITOR_STATE.with(|live| {
        live.as_ref()
            .and_then(|state| state.try_borrow().ok())
            .map_or_else(Vec::new, |state| state.embedded_material_selection_names())
    })
}

pub(in crate::gui) fn resolve_embedded_color(name: &str, keep_recipe: bool) -> bool {
    LIVE_EDITOR_STATE.with(|live| {
        let Some(mut state) = live.as_ref().and_then(|state| state.try_borrow_mut().ok()) else {
            return false;
        };
        let Some(embedded) = state.file_extras.embedded_material_mut(name) else {
            return false;
        };
        if !embedded.resolve_color_conflict(keep_recipe) {
            return false;
        }
        state.mark_metadata_edited();
        true
    })
}

pub(in crate::gui::editor) fn clear_save_status(ui: &MainWindow) {
    use slint::ComponentHandle;

    let model = ui.global::<crate::EditorModel>();
    model.set_last_saved_path("".into());
    model.set_last_saved_label("".into());
}

/// Reads the open editor's state; `None` without an editor, or while a callback holds the state.
pub(in crate::gui::editor) fn with_live_editor<R>(
    read: impl FnOnce(&EditorState) -> R,
) -> Option<R> {
    LIVE_EDITOR_STATE.with(|live| {
        let state = live.as_ref()?;
        let st = state.try_borrow().ok()?;
        Some(read(&st))
    })
}

/// A copy of the open design, `None` without a real design (or without an editor, or while the
/// editor state is borrowed).
pub(in crate::gui) fn live_design() -> Option<pleochroma_cut_core::Design> {
    with_live_editor(|state| state.has_design.then(|| state.design.clone())).flatten()
}

/// A library metadata edit rewrote the row `entry_id`. When that row is the open
/// design's own, the design file's `[meta]` table is now behind the row, so the design
/// is marked as having unsaved changes: its next Save writes the edit into the file
/// (see `design_meta`). Returns `true` when it marked the open design, so the caller
/// can refresh the dirty indicator. A silent no-op for any other row.
///
/// Advances the content revision without invalidating geometry or solve caches. The row holds
/// the design as much as before, so results of the open design are still stored into it.
///
/// The caller has recorded the edit with `gui::library::own_writes`; `journal` is asked whether
/// the bound revision leads to `before` by this window's writes.
pub(in crate::gui) fn rebind_catalogue_edit(
    journal: &pleochroma_vault::db::sqlite::OwnWrites,
    before: &crate::gui::library::row_write::RowRevision,
    after: &crate::gui::library::row_write::RowRevision,
    vault: &crate::gui::vault_write::VaultIdentity,
) -> bool {
    LIVE_EDITOR_STATE.with(|live| {
        let Some(state) = live.as_ref() else {
            return false;
        };
        let Ok(mut st) = state.try_borrow_mut() else {
            return false;
        };
        if !st.has_design
            || st.source_entry_id != Some(before.id)
            || !st.document_epoch().rebind_catalogue_edit(
                journal, before, after, vault,
            )
        {
            return false;
        }
        let unedited = st.content_revision();
        st.mark_metadata_edited();
        st.document_epoch()
            .carry_catalogue_entry(unedited, st.content_revision());
        true
    })
}

/// The live editor state with the design of one library row open. For the tests of the
/// library's own edits.
#[cfg(test)]
pub(in crate::gui) struct OpenRow(Rc<RefCell<EditorState>>);

#[cfg(test)]
impl OpenRow {
    pub(in crate::gui) fn open(db: &pleochroma_vault::db::sqlite::Database, id: i64) -> Self {
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        {
            let mut st = state.borrow_mut();
            st.has_design = true;
            st.source_entry_id = Some(id);
            let source = CatalogueSource::capture(db, id)
                .expect("the row reads")
                .expect("the row is there");
            let revision = st.content_revision();
            st.document_epoch()
                .seed_catalogue_source(source, Some(revision));
        }
        remember_editor_state(&state);
        Self(state)
    }

    /// The row the open design is bound to, while it is in step with the document.
    pub(in crate::gui) fn row(&self) -> Option<crate::gui::library::row_write::RowRevision> {
        let st = self.0.borrow();
        st.document_epoch()
            .catalogue_entry_in_step(st.content_revision(), true)
            .map(|source| source.row)
    }
}

/// Registers a listener for a save of the installed document's current revision.
pub(in crate::gui) fn on_save_completed(
    listener: impl Fn(&MainWindow, &Rc<RefCell<EditorState>>, Option<&AfterSave>) + 'static,
) {
    SAVE_COMPLETED_LISTENERS.with_mut(|listeners| listeners.push(Box::new(listener)));
}

pub(super) fn notify_save_completed(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    action: Option<&AfterSave>,
) {
    SAVE_COMPLETED_LISTENERS.with(|listeners| {
        for listener in listeners {
            listener(ui, state, action);
        }
    });
}

/// How many save listeners are registered. Tests only.
#[cfg(test)]
pub(in crate::gui::editor) fn save_listener_count() -> usize {
    SAVE_COMPLETED_LISTENERS.with(Vec::len)
}

/// Drops the prior window's save listeners before registering the new window's handlers.
pub(in crate::gui::editor) fn reset_for_new_window() {
    drop(SAVE_COMPLETED_LISTENERS.take());
    drop(CLOSE_SAVE_LISTENER.take());
    confirm::release_window_state();
}

/// Tells waiting saves and exports that their window is closing.
pub(in crate::gui::editor) fn release_window_state() {
    solve::release_window_state();
}

fn suggested_save_dir() -> Option<PathBuf> {
    LIVE_EDITOR_STATE.with(|live| {
        let state = live.as_ref()?.try_borrow().ok()?;
        state.suggested_save_dir().map(Path::to_path_buf)
    })
}

// Each re-exported item is declared at this visibility at its definition site:
// `pub(in crate::gui::editor)`, or `pub(in crate::gui)` for `ask_write_confirm`.
pub(in crate::gui::editor) use autosave::{find_leftover_autosave, forget_recent_native_file};
pub(in crate::gui) use confirm::{ask_write_confirm, ask_write_confirm_or};
pub(in crate::gui) use export::{confirm_loss_then, loss_notice};
// Tests of the editor and of the importer answer the questions they raise.
#[cfg(test)]
pub(in crate::gui) use confirm::setup_write_confirm_dialog_callbacks;
pub(in crate::gui::editor) use export::{
    setup_export_asc_callback, setup_export_cutting_sheet_callback, setup_export_diagram_callback,
};
pub(in crate::gui::editor) use open_commit::{
    RestoredMaterial, data_the_library_lacks, data_to_restore, install_restored,
    remove_embedded_material, restore_custom_material,
};
pub(in crate::gui::editor) use open_native::{
    do_open_native, open_recent_authorized, open_recent_native_path, setup_open_native_callback,
};
pub(in crate::gui::editor) use save::setup_save_native_callback;
pub(in crate::gui::editor) use save_helpers::library_snapshot;
#[cfg(feature = "ui-harness")]
pub(in crate::gui::editor) use solve::harness_submit_panicking_solve;
pub(in crate::gui::editor) use solve::{
    SolveFailure, resolve_solve_at, resolve_solved_then, solve_proposal_then,
};
