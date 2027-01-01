//! [`super::save`]'s success tail: records the just-written location, refreshes
//! the editor's saved revision, toasts the outcome, and reports the
//! library write-back's own result.

use crate::gui::messages::MessageKind;
use super::{
    autosave::{clear_last_snapshot_error, record_recent_native_file},
    catalogue::{CatalogueResult, CatalogueWriteBack},
    recovery::{ContentRevision, DocumentEpoch},
    save_decision::{SaveDecision, saved_for_the_prompt},
};
use crate::{
    EditorModel, MainWindow,
    bridge::library::source::LibrarySource,
    gui::{
        editor::{
            Settled,
            state::{DesignFileExtras, EditorState},
            view::design_label,
        },
        show_toast,
        tutorial_events::raise,
    },
};
use pleochroma_cut_core::native::DraftReason;
use pleochroma_editor::{guide::viewing_events as events, notes::with_notes, session::SavePoint};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
};

/// Records where a Save just wrote the design, for the status strip's own persistent
/// "Saved: ..." segment and its click-to-reveal. The strip
/// gets the bare file name (all a 26px strip has room for) and the full path
/// separately, for the Details popup and for the reveal itself -- see
/// `EditorModel.last_saved_path`'s own doc comment. A path with no file-name
/// component cannot come out of a save dialog, but is handled anyway by falling
/// back to the full path rather than clearing the label.
pub(super) fn record_last_saved_path(ui: &MainWindow, path: &Path) {
    // Slint's reveal callback takes text. A lossy path could reveal an unrelated file.
    let full = path.to_str().unwrap_or_default();
    let label = path.file_name().map_or_else(
        || full.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let model = ui.global::<EditorModel>();
    model.set_last_saved_path(full.into());
    model.set_last_saved_label(label.into());
}

/// The disk receipt and any library result awaiting the UI thread. A successful file
/// publication may have a library error or a write-back superseded by a newer save.
pub(super) struct WriteNativeOutcome {
    /// The `.psdd` file that was written.
    pub(super) native_path: PathBuf,
    pub(super) asc_filename: String,
    /// The library row's cutting instructions and the draft verdict.
    pub(super) asc: pleochroma_cut_core::native::CatalogueAsc,
    pub(super) catalogue: Option<CatalogueResult>,
    pub(super) recovery_notice: Option<String>,
    /// The sentence about the `.asc` index, see `PreparedNativeSave::material_note`.
    pub(super) material_note: Option<String>,
    /// The sentence about a library row that was left out, see `PreparedNativeSave::row_note`.
    pub(super) row_note: Option<&'static str>,
    pub(super) revision: ContentRevision,
    pub(super) save_point: Option<SavePoint>,
    pub(super) epoch: Arc<DocumentEpoch>,
    pub(super) order: u64,
    pub(super) file_extras: DesignFileExtras,
}

/// Save's success tail, run on the UI thread once its background thread
/// reports in. Records the file as the recent entry and the design's location, updates the
/// saved revision, toasts the outcome (a draft warning when
/// [`pleochroma_cut_core::native::CatalogueAsc::draft_reason`] is `Some`), and reports the
/// library result.
///
/// A receipt that a newer save has overtaken changes nothing; a Save As (`picked`) still says
/// that its copy is on disk.
pub(super) fn finish_save_native_success(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    mut outcome: WriteNativeOutcome,
    decision: Option<SaveDecision>,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    picked: Option<&Path>,
) {
    if !apply_native_receipt(&mut state.borrow_mut(), &mut outcome) {
        if let Some(picked) = picked {
            let stays_at = state.borrow().native_path().map(Path::to_path_buf);
            let text =
                late_save_sentence(Some(&outcome.native_path), picked, stays_at.as_deref());
            show_toast(ui, &text, MessageKind::Info);
        }
        return;
    }
    let WriteNativeOutcome {
        native_path,
        asc_filename,
        asc,
        catalogue,
        recovery_notice,
        material_note,
        row_note,
        revision,
        epoch,
        ..
    } = outcome;
    clear_last_snapshot_error();
    record_recent_native_file(ui, &native_path);
    // The window title names the file just saved.
    let file_label = native_path.file_name().map_or_else(
        || asc_filename.clone(),
        |name| name.to_string_lossy().into_owned(),
    );
    ui.set_loaded_design_name(file_label.into());
    record_last_saved_path(ui, &native_path);
    let schedule_name = asc_filename;

    // The title names the saved file now, not only after the next edit or solve.
    ui.global::<EditorModel>()
        .set_design_label(design_label(&state.borrow()).into());
    ui.global::<EditorModel>()
        .set_is_dirty(state.borrow().is_dirty());

    let (said, kind) = saved_message(
        &native_path,
        recovery_notice.as_deref(),
        asc.draft_reason.as_ref(),
        [material_note.as_deref(), row_note],
    );
    show_toast(ui, &said, kind);
    // A tutorial step may wait for the design to be saved (a draft counts: the file is there).
    raise(ui, events::DESIGN_SAVED);

    // The library row was written on a background thread by `write_native_save`
    // (see `CatalogueSaves::write`); this reports its outcome. Export Edited .asc never
    // writes a row.
    if let Some(catalogue) = catalogue {
        report_catalogue_write_back(ui, db, source, Path::new(&schedule_name), &catalogue);
    }

    if Arc::ptr_eq(state.borrow().document_epoch(), &epoch) {
        finish_save_decision(ui, state, revision, decision);
    }
}

/// The sentence for a Save As that a newer save of the design overtook. `written` is the file
/// that is on disk, if this request wrote one; `picked` the file the cutter chose; `stays_at`
/// the design's own file.
fn late_save_sentence(written: Option<&Path>, picked: &Path, stays_at: Option<&Path>) -> String {
    let Some(written) = written else {
        return format!(
            "A newer save of this design already wrote {}.",
            picked.display()
        );
    };
    let copy = format!("Saved a copy to {}.", written.display());
    match stays_at {
        Some(own) => format!(
            "{copy} The design stays at {}, where a newer save went.",
            own.display()
        ),
        None => copy,
    }
}

/// What a request says that the write queue dropped for a newer one. `None` for a quick save,
/// which the newer one reports.
pub(super) fn overtaken_message(
    picked: Option<&Path>,
    coalescible: bool,
) -> Option<(String, MessageKind)> {
    match picked {
        Some(picked) => Some((late_save_sentence(None, picked, None), MessageKind::Info)),
        None if coalescible => None,
        None => Some((
            "A newer save replaced this request. Save again to continue.".to_owned(),
            MessageKind::Error,
        )),
    }
}

/// What the message after a Save says, and how it is shown.
///
/// `draft_reason` is `Some` when the design does not solve (or has no tiers) and the `.asc`
/// holds placeholder masts. The file is on disk but is not a real cut instruction, so the
/// message says so, as a warning that stays, and `DraftReason::advice` says what to do.
fn saved_message(
    path: &Path,
    recovery_notice: Option<&str>,
    draft_reason: Option<&DraftReason>,
    notes: [Option<&str>; 2],
) -> (String, MessageKind) {
    let path = path.display();
    let (said, kind) = match (recovery_notice, draft_reason) {
        (Some(notice), _) => (format!("Saved '{path}'. {notice}"), MessageKind::Warning),
        (None, Some(reason)) => {
            let advice = reason.advice();
            (
                format!("Saved '{path}' as a draft. {advice}"),
                MessageKind::Warning,
            )
        }
        (None, None) => (format!("Saved '{path}'."), MessageKind::Success),
    };
    let (said, has_notes) = with_notes(&said, &notes.map(Option::unwrap_or_default));
    let kind = if has_notes { MessageKind::Warning } else { kind };
    (said, kind)
}

pub(super) fn apply_native_receipt(
    state: &mut EditorState,
    outcome: &mut WriteNativeOutcome,
) -> bool {
    let Some(save_point) = outcome.save_point.take() else {
        return false;
    };
    if !state.record_saved_revision(&outcome.epoch, outcome.order, outcome.revision, save_point) {
        return false;
    }
    if state.content_revision() == outcome.revision {
        state.file_extras = std::mem::take(&mut outcome.file_extras);
    }
    state.asc_filename = Some(outcome.asc_filename.clone());
    state.original_asc_text = Some(std::mem::take(&mut outcome.asc.asc_text));
    state.set_native_location(Some(outcome.native_path.clone()), None);
    if let Some(binding) = outcome.epoch.saved_catalogue_entry(outcome.revision)
        && outcome
            .epoch
            .measurable_catalogue_entry(outcome.revision)
            .as_ref()
            == Some(&binding)
    {
        state.source_entry_id = Some(binding.row.id);
    }
    true
}

/// What to do with an answer that waited for a save.
#[derive(Debug, PartialEq, Eq)]
enum AfterDrain {
    GoOn,
    Stop,
    StopAndSay,
}

/// What the edits still waiting mean for the answer that waited for this save.
const fn after_save(decided: bool, settled: &Settled) -> AfterDrain {
    match settled {
        Settled::Done => AfterDrain::GoOn,
        Settled::Busy if decided => AfterDrain::StopAndSay,
        // A refusal is on screen already and must not be covered.
        Settled::Busy | Settled::Refused => AfterDrain::Stop,
    }
}

pub(super) fn finish_save_decision(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    revision: ContentRevision,
    decision: Option<SaveDecision>,
) {
    let decided = decision.is_some();
    // With a decision the window closes or another design opens, so typed text is applied too.
    let settled = if decided {
        crate::gui::editor::settle_edits(ui)
    } else if crate::gui::editor::drain_queued_edits(ui) {
        Settled::Done
    } else {
        Settled::Busy
    };
    let next = after_save(decided, &settled);
    if next != AfterDrain::GoOn {
        if next == AfterDrain::StopAndSay {
            show_toast(
                ui,
                "The file was saved. Finish the current edit before continuing.",
                MessageKind::Warning,
            );
        }
        return;
    }
    let action = decision.as_ref().and_then(|decision| {
        state
            .borrow()
            .allows_save_decision(decision.action(), decision.load_request(), revision)
            .then(|| decision.action().as_ref())
    });
    let allowed = action.is_some();
    let current = {
        let st = state.borrow();
        st.content_revision() == revision && !st.is_dirty()
    };
    if current {
        super::notify_save_completed(ui, state, action);
    } else if decided {
        show_toast(
            ui,
            "The design changed while saving. Review the current design before continuing.",
            MessageKind::Warning,
        );
    }
    if let Some(decision) = decision {
        decision.answer(saved_for_the_prompt(current, allowed));
    }
}

/// What a failed update of the library says after the file was saved.
fn write_back_failed_text(message: &str) -> String {
    format!(
        "The file is saved, but the library was not updated: {}.",
        message.trim_end_matches('.')
    )
}

/// What a collision with another design under the name `file` says.
fn collision_sentence(file: &str, title: &str) -> String {
    format!(
        "The file is saved. The library was not updated: it already holds another design named \
         '{file}' (\"{title}\"). Import the file to add it beside that one."
    )
}

/// The message for the outcome of a library update; `None` when there is nothing to say.
/// `file` is the design's `.asc` name in the library.
fn write_back_message(file: &str, result: &CatalogueResult) -> Option<(String, MessageKind)> {
    match result {
        Ok((_, CatalogueWriteBack::UpdatedExisting | CatalogueWriteBack::NewRow)) => None,
        Ok((_, CatalogueWriteBack::SourceRowGoneNewRowCreated)) => Some((
            "This design was no longer in the library (it may have been deleted), so it was \
             added as a new one."
                .to_owned(),
            MessageKind::Info,
        )),
        Ok((_, CatalogueWriteBack::UrlCollision { title, .. })) => {
            Some((collision_sentence(file, title), MessageKind::Warning))
        }
        Err(message) => Some((write_back_failed_text(message), MessageKind::Error)),
    }
}

/// Reports the result of the library write-back on the UI thread and refreshes the library
/// list when a row was written. `dest_path` names the design's `.asc` entry in the library,
/// for the collision wording.
fn report_catalogue_write_back(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    dest_path: &Path,
    catalogue: &CatalogueResult,
) {
    let file = dest_path.file_name().map_or_else(
        || dest_path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let message = write_back_message(&file, catalogue);
    // Another design under this file name leaves the library untouched: its id is that
    // design's, so nothing of it is refreshed.
    match catalogue {
        Ok((_, CatalogueWriteBack::UrlCollision { .. })) | Err(_) => {}
        Ok((id, _)) => {
            crate::gui::batch::preview_cache::invalidate_committed(ui, *id);
            crate::gui::library::local::refresh_after_library_change(ui, db, source);
        }
    }
    if let Some((text, kind)) = message {
        show_toast(ui, &text, kind);
    }
}

#[cfg(test)]
mod tests;
