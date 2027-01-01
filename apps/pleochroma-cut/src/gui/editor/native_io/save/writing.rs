//! The write half of a Save: the thread that publishes the file, and what the window does with its answer.

use super::{
    super::{
        confirm::{ask_write_confirm_or, changed_on_disk_question},
        recovery::DocumentEpoch,
        save_decision::SaveDecision,
        save_finish::{WriteNativeOutcome, finish_save_native_success, overtaken_message},
        save_pipeline::SaveTicket,
        save_worker::{NativeWriteJob, PreparedNativeSave, SaveDestination, SaveFailure},
    },
    NativeSaveContext, report_refused_save,
};
use crate::{
    MainWindow,
    bridge::library::source::LibrarySource,
    gui::{editor::state::EditorState, messages::MessageKind, show_toast, thread_start::start_thread},
    publish::{FileVersion, FinalTarget},
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
};

crate::gui::window_local::window_local! {
    /// Editor state parked for a running write. Publication ownership stays with the writer.
    static PENDING_NATIVE_SAVE_STATE: HashMap<u64, PendingWrite>, holds: |list| !list.is_empty();
}

thread_local! {
    static NEXT_NATIVE_SAVE_KEY: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

struct PendingWrite {
    state: Rc<RefCell<EditorState>>,
    epoch: Arc<DocumentEpoch>,
    coalescible: bool,
    /// The file of a Save As; `None` for a save to the document's own file.
    picked: Option<PathBuf>,
    decision: Option<SaveDecision>,
    /// The save counts as running while this is parked.
    _ticket: SaveTicket,
}

/// Parks `pending` in [`PENDING_NATIVE_SAVE_STATE`] under a fresh key and returns that key.
/// `Rc<RefCell<EditorState>>` is not `Send`, so only the `u64` key crosses into the write thread.
fn stash_native_save_state(pending: PendingWrite) -> u64 {
    let state_key = NEXT_NATIVE_SAVE_KEY.with(|c| {
        let key = c.get();
        c.set(key + 1);
        key
    });
    PENDING_NATIVE_SAVE_STATE.with_mut(|all| {
        all.insert(state_key, pending);
    });
    state_key
}

fn take_pending_write(state_key: u64) -> Option<PendingWrite> {
    PENDING_NATIVE_SAVE_STATE.with_mut(|all| all.remove(&state_key))
}

/// Parks the save and starts the thread that publishes the prepared file.
pub(super) fn start_native_write_thread(
    ui: &MainWindow,
    ctx: NativeSaveContext,
    prepared: PreparedNativeSave,
) {
    let NativeSaveContext {
        state,
        destination,
        db,
        source,
        asc_filename,
        revision,
        save_point,
        epoch,
        request,
        decision,
        source_entry_id,
        ticket,
        ..
    } = ctx;
    let picked = match &destination {
        SaveDestination::Approved(target) => Some(target.path().to_path_buf()),
        SaveDestination::Own(_) => None,
    };
    let state_key = stash_native_save_state(PendingWrite {
        state,
        epoch: Arc::clone(&epoch),
        coalescible: request.coalescible,
        picked,
        decision,
        _ticket: ticket,
    });
    let job = NativeWriteJob {
        request,
        revision,
        save_point,
        epoch,
        destination,
        asc_filename,
        db: Arc::clone(&db),
        source_entry_id,
        prepared,
    };
    write_on_a_thread(ui, state_key, job, db, source);
}

/// Runs `job` on the "save-write" thread; the answer comes back under `state_key`.
fn write_on_a_thread(
    ui: &MainWindow,
    state_key: u64,
    job: NativeWriteJob,
    db: Arc<Mutex<Database>>,
    source: Arc<Mutex<LibrarySource>>,
) {
    let ui_weak = ui.as_weak();
    let started = start_thread("save-write", move || {
        // Harness seam: the real writer waits here while the gate is blocked.
        #[cfg(feature = "ui-harness")]
        crate::harness_support::wait_native_writer_gate();
        let outcome = catch_unwind(AssertUnwindSafe(|| job.run())).unwrap_or_else(|_| {
            Err(SaveFailure::Message(
                "The save worker stopped unexpectedly.".to_owned(),
            ))
        });
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            report_native_save_outcome(&ui, state_key, outcome, &db, &source);
        });
    });
    if let Err(error) = started {
        drop(take_pending_write(state_key));
        report_refused_save(ui, &error);
    }
}

/// The UI-thread tail of [`write_on_a_thread`]: hands a landed write to
/// [`finish_save_native_success`], asks about a changed file, or toasts the failure.
fn report_native_save_outcome(
    ui: &MainWindow,
    state_key: u64,
    outcome: Result<Option<WriteNativeOutcome>, SaveFailure>,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let Some(pending) = take_pending_write(state_key) else {
        return;
    };
    if !super::super::is_live_editor_state(&pending.state)
        || !Arc::ptr_eq(pending.state.borrow().document_epoch(), &pending.epoch)
    {
        let written = outcome
            .as_ref()
            .map(|done| done.as_ref().map(|done| done.native_path.as_path()));
        if let Some((text, kind)) = replaced_design_notice(written) {
            show_toast(ui, &text, kind);
        }
        return;
    }
    match outcome {
        Ok(None) => {
            if let Some((text, kind)) =
                overtaken_message(pending.picked.as_deref(), pending.coalescible)
            {
                show_toast(ui, &text, kind);
            }
        }
        Ok(Some(outcome)) => {
            crate::gui::editor::stall_guard::stall_guard("native_save_write_complete", || {
                finish_save_native_success(
                    ui,
                    &pending.state,
                    outcome,
                    pending.decision,
                    db,
                    source,
                    pending.picked.as_deref(),
                );
            });
        }
        Err(SaveFailure::Message(message)) => {
            show_toast(ui, &message, MessageKind::Error);
        }
        Err(SaveFailure::ChangedOnDisk { job, found }) => {
            ask_about_changed_file(ui, state_key, pending, *job, found, db, source);
        }
    }
}

/// Asks before the file another program changed is replaced. The save stays parked, so it counts
/// as running while the question stands.
fn ask_about_changed_file(
    ui: &MainWindow,
    state_key: u64,
    pending: PendingWrite,
    mut job: NativeWriteJob,
    found: FileVersion,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let path = job.destination.path().to_path_buf();
    let (heading, message, button) = changed_on_disk_question(&path);
    PENDING_NATIVE_SAVE_STATE.with_mut(|all| {
        all.insert(state_key, pending);
    });
    let db = Arc::clone(db);
    let source = Arc::clone(source);
    ask_write_confirm_or(
        ui,
        heading,
        message,
        button,
        move |ui| {
            job.destination = SaveDestination::Approved(FinalTarget::seen(path, Some(found)));
            write_on_a_thread(ui, state_key, job, db, source);
        },
        move |_| drop(take_pending_write(state_key)),
    );
}

/// What a write says that lands after another design replaced its own. No design is left to
/// mark as saved, so this is all the cutter hears of it: the file that is there, or why none
/// is. `None` for a write a newer save took over, which that save reports.
pub(super) fn replaced_design_notice(
    written: Result<Option<&Path>, &SaveFailure>,
) -> Option<(String, MessageKind)> {
    match written {
        Ok(Some(path)) => Some((
            format!(
                "Saved '{}'. Another design had replaced this one before the save finished.",
                path.display()
            ),
            MessageKind::Info,
        )),
        Ok(None) => None,
        Err(SaveFailure::Message(message)) => Some((message.clone(), MessageKind::Error)),
        Err(SaveFailure::ChangedOnDisk { job, .. }) => Some((
            format!(
                "'{}' was changed by another program, so the save did not replace it. Nothing \
                 was saved.",
                job.destination.path().display()
            ),
            MessageKind::Error,
        )),
    }
}
