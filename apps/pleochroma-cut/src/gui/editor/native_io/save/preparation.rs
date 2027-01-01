//! The preparation half of a Save: a worker builds the `.asc` and the design file's text from
//! the content the save holds, and the window thread hands the result to the writer.

use super::{
    super::{
        catalogue::{DesignRow, design_row},
        catalogue_edits::edits_pending,
        recovery::ContentRevision,
        save_worker::{PreparedNativeSave, SavePrepInput, prepare_native_save},
    },
    NativeSaveContext, report_refused_save,
    writing::start_native_write_thread,
};
use crate::{
    MainWindow,
    gui::{
        editor::state::EditorState, messages::MessageKind, show_toast, thread_start::start_thread,
        vault_desk,
    },
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use slint::ComponentHandle;
use std::{
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
    sync::Arc,
};

/// The design and its masts as they were when the save was asked for.
#[derive(Clone)]
pub(super) struct SaveContent {
    pub(super) design: Arc<Design>,
    pub(super) solved: Option<Arc<Vec<SolvedTier>>>,
}

/// A save whose preparation runs.
pub(super) struct PendingPreparation {
    pub(super) ctx: NativeSaveContext,
    pub(super) content: SaveContent,
}

crate::gui::window_local::window_local! {
    /// Saves awaiting the result of preparation.
    static PENDING_NATIVE_PREPARE: HashMap<u64, PendingPreparation>, holds: |list| !list.is_empty();
}

/// The worker's input, copied from what the pending save holds.
pub(super) fn prep_input(pending: &PendingPreparation) -> SavePrepInput {
    let ctx = &pending.ctx;
    SavePrepInput {
        design: Design::clone(&pending.content.design),
        solved: pending.content.solved.as_deref().cloned(),
        // A design reconstructed from a bare angle table has every mast fabricated as `0.0`.
        // `catalogue_asc` stamps `pleochroma_formats::asc::mark_reconstructed` when told so,
        // which is what stops the library's `.asc` from passing for a real cut instruction.
        placeholder_note: ctx
            .used_placeholder
            .then_some("angle-table reconstruction, no attached .asc"),
        db: Arc::clone(&ctx.db),
        row: ctx.row.clone(),
        file_extras: ctx.file_extras.clone(),
        original_asc_text: ctx.original_asc_text.clone(),
        printed_proportions: ctx.printed_proportions,
        history_entries: ctx.history_entries.clone(),
        // So a custom material writes its own refractive index (see `RenderContext::custom_catalog`).
        custom_materials: Arc::clone(&ctx.custom_materials),
    }
}

/// Parks `pending` and starts the worker that prepares it.
pub(super) fn prepare(ui: &MainWindow, pending: PendingPreparation) {
    let input = prep_input(&pending);
    let seq = pending.ctx.request.order();
    PENDING_NATIVE_PREPARE.with_mut(|all| {
        all.insert(seq, pending);
    });
    let ui_weak = ui.as_weak();
    let scheduled = schedule_native_preparation(input, move |result| {
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            land_prepared_native_save(&ui, seq, result);
        });
    });
    if let Err(error) = scheduled {
        drop(PENDING_NATIVE_PREPARE.with_mut(|all| all.remove(&seq)));
        report_refused_save(ui, &error);
    }
}

/// Prepares a save on a worker thread and hands the result to `deliver` there.
///
/// The window thread only schedules: preparation reads the vault and can take seconds.
pub(super) fn schedule_native_preparation(
    input: SavePrepInput,
    deliver: impl FnOnce(Result<PreparedNativeSave, String>) + Send + 'static,
) -> std::io::Result<()> {
    start_thread("save-preparation", move || {
        let result =
            catch_unwind(AssertUnwindSafe(|| prepare_native_save(input))).unwrap_or_else(|_| {
                Err("The save preparation worker stopped unexpectedly.".to_string())
            });
        deliver(result);
    })
    .map(drop)
}

/// Whether a prepared file is behind the library entry: the design has one and the metadata
/// moved since the preparation began.
pub(super) const fn needs_renewal(
    has_row: bool,
    prepared: ContentRevision,
    now: ContentRevision,
) -> bool {
    has_row && prepared.metadata != now.metadata
}

/// Takes the present metadata into the pending save. The content and the geometry revision
/// stay, so edits of the design made since the save was asked for remain unsaved.
pub(super) fn renew(pending: &mut PendingPreparation, st: &EditorState) {
    pending.ctx.file_extras = st.file_extras_for(&pending.content.design);
    pending.ctx.row = design_row(st);
    pending.ctx.revision.metadata = st.content_revision().metadata;
}

/// [`prepare`]'s UI-thread tail: prepares again when the library entry's metadata moved, else
/// starts the disk write for a prepared save, or toasts why none can be written.
fn land_prepared_native_save(
    ui: &MainWindow,
    seq: u64,
    result: Result<PreparedNativeSave, String>,
) {
    let Some(pending) = PENDING_NATIVE_PREPARE.with_mut(|all| all.remove(&seq)) else {
        return;
    };
    after_catalogue_edits(ui, pending, move |ui, pending| {
        finish_preparation(ui, pending, result);
    });
}

/// The write desk posts edit replies in submission order. A fence behind earlier edits waits
/// until their replies have updated the editor's metadata revision, without taking a DB lock.
pub(super) fn after_catalogue_edits(
    ui: &MainWindow,
    pending: PendingPreparation,
    then: impl FnOnce(&MainWindow, PendingPreparation) + 'static,
) {
    if !pending.ctx.is_installed() {
        return;
    }
    if let DesignRow::Bound(source) = &pending.ctx.row
        && edits_pending(source)
    {
        vault_desk::write(ui, |_| (), move |ui: &MainWindow, answer| match answer {
            Ok(()) => after_catalogue_edits(ui, pending, then),
            Err(lost) if pending.ctx.is_installed() => {
                show_toast(ui, &lost.sentence("Cannot save"), MessageKind::Error);
            }
            Err(_) => (),
        });
        return;
    }
    then(ui, pending);
}

fn finish_preparation(
    ui: &MainWindow,
    mut pending: PendingPreparation,
    result: Result<PreparedNativeSave, String>,
) {
    let state = Rc::clone(&pending.ctx.state);
    let now = state.borrow().content_revision();
    if needs_renewal(
        pending.ctx.source_entry_id.is_some(),
        pending.ctx.revision,
        now,
    ) {
        renew(&mut pending, &state.borrow());
        prepare(ui, pending);
        return;
    }
    match result {
        Ok(prepared) => start_native_write_thread(ui, pending.ctx, prepared),
        Err(e) => {
            show_toast(ui, &format!("Cannot save: {e}"), MessageKind::Error);
        }
    }
}
