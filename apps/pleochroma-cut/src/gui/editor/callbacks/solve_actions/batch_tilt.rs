//! "Compute Tilt Curves" for the design currently open in the editor.

use super::{
    RunProvenance,
    delivery::{self, Delivery},
    run_slot::RunSlot,
};
use crate::{
    BatchModel, EditorModel, MainWindow,
    gui::{
        background::{Lost, run_in_background},
        batch::{
            LibraryBatchEnd,
            tilt::{self, HeldRow, SingleOutcome},
        },
        editor::{
            native_io::{CatalogueSource, saved_catalogue_source},
            state::EditorState,
        },
        long_jobs::{self, JobId, JobSpec},
        messages::MessageKind,
        show_toast,
        window_local::window_local,
    },
};
use pleochroma::color::metrics::{PROFILE_AZIMUTHS_DEG, SweepProgress};
use pleochroma_editor::long_jobs::LongJob;
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering as AtomicOrdering},
    },
};

/// Sweeps the tilt curves of the design open in the editor into its library row.
///
/// It is the library batch for that one design (`gui::batch::tilt::compute_saved_design`), so
/// stone, material, size, label and save are the batch's. The run is the long job
/// `LongJob::TiltCurves`: it is refused while another run of the design is going, and its ticket
/// ends it.
pub(in crate::gui::editor) fn setup_batch_tilt_for_open_design_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    db: &Arc<Mutex<Database>>,
) {
    let state = Rc::clone(state);
    let db = Arc::clone(db);
    let ui_weak = ui.as_weak();
    // The progress dialog's Cancel (`tilt_batch_dialog.slint` in its single-design
    // mode), also pressed when the window closes.
    ui.global::<BatchModel>()
        .on_tilt_single_cancel(cancel_tilt_run);
    ui.global::<EditorModel>()
        .on_compute_tilt_curves_for_open_design(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            begin_batch_tilt_for_open_design(&ui, &state, &db);
        });
}

window_local! {
    /// The state of the Tilt Batch this window waits for.
    static TILT_RUN: TiltSlot, holds: |_| false;
}

/// The ticket, the cancel flag and the dialog ownership of the running Tilt Batch.
#[derive(Default)]
struct TiltSlot {
    run: RunSlot,
    cancel: Option<Arc<AtomicBool>>,
    in_dialog: bool,
}

/// What the worker owns.
struct TiltWork {
    db: Arc<Mutex<Database>>,
    /// The library row that holds the open design, at the revision the design was loaded or
    /// saved as; the save is refused once the row is another one.
    source: CatalogueSource,
    cancel: Arc<AtomicBool>,
    progress: TiltProgress,
}

/// Where a step of the sweep goes: the window, the run it belongs to, and whether the dialog is
/// its own.
struct TiltProgress {
    ui_weak: slint::Weak<MainWindow>,
    run: JobId,
    in_dialog: bool,
}

/// What the landing needs.
struct TiltRun {
    run: JobId,
    /// The run reports into the tilt dialog's single-design mode; otherwise by message only.
    in_dialog: bool,
    provenance: RunProvenance,
}

/// The library row that holds exactly the design as it is open, or why there is none.
///
/// `source_entry_id` is the design's row, `dirty` says it has unsaved edits and `source` is the
/// row revision that holds it ([`saved_catalogue_source`]). The curves describe the open design,
/// so they may only be attached to a row that holds that same design.
fn row_of_the_design(
    source_entry_id: Option<i64>,
    dirty: bool,
    source: Option<CatalogueSource>,
) -> Result<CatalogueSource, &'static str> {
    // A design a library edit marked unsaved still has its row (`source`); one the cutter
    // edited has none.
    if let Some(source) = source {
        return Ok(source);
    }
    Err(if source_entry_id.is_none() {
        "Tilt Batch keeps the curves in the library, and this design is not in it yet. Save \
         the design first. Tilt Chart shows its curves without saving."
    } else if dirty {
        "Tilt Batch keeps the curves with the saved design, and this one has unsaved changes. \
         Save it first. Tilt Chart shows its curves without saving."
    } else {
        "The library does not hold this design as it is open. Save it first. Tilt Chart \
         shows its curves without saving."
    })
}

/// Whether a run started now reports into the tilt dialog. An own dialog that still shows the
/// end of the run before is taken over; a second press during a run never gets here. A library
/// tilt batch that runs, or whose summary waits, keeps its dialog (`library_batch`), also while
/// it is hidden.
const fn takes_dialog(visible: bool, single: bool, library_batch: bool) -> bool {
    !library_batch && (!visible || single)
}

/// The body of `on_compute_tilt_curves_for_open_design`. It reads handles and numbers of the
/// open design; the library is read and written on the worker.
fn begin_batch_tilt_for_open_design(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    db: &Arc<Mutex<Database>>,
) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let st = state.borrow();
    let row = row_of_the_design(
        st.source_entry_id,
        st.is_dirty(),
        saved_catalogue_source(&st),
    );
    let provenance = RunProvenance::capture(&st);
    drop(st);
    let source = match row {
        Ok(source) => source,
        Err(reason) => {
            show_toast(ui, reason, MessageKind::Info);
            return;
        }
    };
    let spec = JobSpec::with_chip(
        LongJob::TiltCurves,
        "Tilt Batch",
        Box::new(cancel_tilt_run),
    );
    // The ticket holds the busy state, the render hold and the status-strip chip.
    let Some(ticket) = long_jobs::begin_or_tell(ui, spec) else {
        return;
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let batch = ui.global::<BatchModel>();
    let library_batch = !batch.get_tilt_single()
        && (long_jobs::running().contains(&LongJob::TiltBatch) || batch.get_tilt_done());
    let in_dialog = takes_dialog(
        batch.get_tilt_visible(),
        batch.get_tilt_single(),
        library_batch,
    );
    let run = TILT_RUN.with_mut(|slot| {
        slot.cancel = Some(Arc::clone(&cancel));
        slot.in_dialog = in_dialog;
        slot.run.hold(ticket)
    });
    if in_dialog {
        open_single_design_dialog(ui);
    } else {
        show_toast(
            ui,
            "Working out the tilt curves of this design...",
            MessageKind::Info,
        );
    }
    let work = TiltWork {
        db: Arc::clone(db),
        source,
        cancel,
        progress: TiltProgress {
            ui_weak: ui.as_weak(),
            run,
            in_dialog,
        },
    };
    let landing = TiltRun {
        run,
        in_dialog,
        provenance,
    };
    #[cfg(feature = "ui-harness")]
    crate::harness_support::TILT_LANDINGS.opened(run.number());
    run_in_background(
        "editor-tilt-curves",
        ui,
        move || run_tilt(&work),
        move |ui, outcome| deliver(ui, landing, outcome),
    );
}

/// Opens the tilt batch dialog in its single-design mode (`BatchModel.tilt_single`):
/// no lane rows, one bar that [`push_sweep_progress`] advances. Close
/// (`BatchModel.tilt_close`) leaves single mode again.
fn open_single_design_dialog(ui: &MainWindow) {
    let batch = ui.global::<BatchModel>();
    batch.set_tilt_single(true);
    batch.set_tilt_confirming(false);
    batch.set_tilt_done(false);
    batch.set_tilt_local_lane_total(0);
    batch.set_tilt_remote_active(false);
    batch.set_tilt_single_fraction(0.0);
    batch.set_tilt_single_stage("Reading the design...".into());
    batch.set_tilt_summary(String::new().into());
    batch.set_tilt_heading(String::new().into());
    batch.set_tilt_visible(true);
}

/// Evaluations between two progress pushes, so the dialog gets one update per this many steps.
const PROGRESS_STRIDE: usize = 8;

/// The fraction done and the stage text of one step of a sweep; `None` for a step that
/// [`PROGRESS_STRIDE`] leaves out.
fn progress_of(progress: SweepProgress) -> Option<(f32, String)> {
    if !progress.done.is_multiple_of(PROGRESS_STRIDE) {
        return None;
    }
    let azimuth = PROFILE_AZIMUTHS_DEG
        .get(progress.axis)
        .copied()
        .unwrap_or(0.0);
    let stage = format!(
        "Axis {} of {} ({azimuth:.0}\u{b0}) \u{b7} {} / {} steps",
        progress.axis + 1,
        PROFILE_AZIMUTHS_DEG.len(),
        progress.done,
        progress.total
    );
    // At most 721 steps: both fit a u16, which converts to f32 exactly.
    let fraction = match (u16::try_from(progress.done), u16::try_from(progress.total)) {
        (Ok(done), Ok(total)) if total > 0 => f32::from(done) / f32::from(total),
        _ => 0.0,
    };
    Some((fraction, stage))
}

/// Sends one progress step of the sweep to the window.
fn push_sweep_progress(target: &TiltProgress, progress: SweepProgress) {
    let Some((fraction, stage)) = progress_of(progress) else {
        return;
    };
    let (run, in_dialog) = (target.run, target.in_dialog);
    let _ = target
        .ui_weak
        .upgrade_in_event_loop(move |ui| show_progress(&ui, run, in_dialog, fraction, &stage));
}

/// Shows one step of `run`, on the strip chip and (while the dialog is still in single-design
/// mode) in the dialog. A step of a run nobody waits for is dropped.
fn show_progress(ui: &MainWindow, run: JobId, in_dialog: bool, fraction: f32, stage: &str) {
    if !TILT_RUN.with(|slot| slot.run.awaits(run)) {
        return;
    }
    long_jobs::progress(run, fraction);
    let batch = ui.global::<BatchModel>();
    if in_dialog && batch.get_tilt_single() {
        batch.set_tilt_single_fraction(fraction);
        batch.set_tilt_single_stage(stage.into());
    }
}

/// Reports a finished run: into the dialog's summary when the run owns it
/// (`in_dialog`, and no catalogue batch has taken the dialog over since), as a toast
/// otherwise.
fn report(
    ui: &MainWindow,
    in_dialog: bool,
    end: LibraryBatchEnd,
    message: &str,
    kind: MessageKind,
) {
    let batch = ui.global::<BatchModel>();
    if in_dialog && batch.get_tilt_single() && batch.get_tilt_visible() {
        tilt::end_single(ui, end, message);
    } else {
        show_toast(ui, message, kind);
    }
}

/// What the end of the run is called over its summary.
const fn single_end(outcome: &Result<SingleOutcome, Lost>) -> LibraryBatchEnd {
    match outcome {
        Ok(SingleOutcome::Stored { .. }) => LibraryBatchEnd::Finished,
        Ok(SingleOutcome::Cancelled) => LibraryBatchEnd::Cancelled,
        Ok(SingleOutcome::RowChanged | SingleOutcome::Refused(_)) | Err(_) => {
            LibraryBatchEnd::Failed
        }
    }
}

/// Sets the cancel flag of the running Tilt Batch, when there is one. The dialog's Cancel, the
/// chip of the status strip and the closing window press it; the worker stops at its next step
/// and the landing says so.
fn cancel_tilt_run() {
    TILT_RUN.with(|slot| {
        if let Some(cancel) = &slot.cancel {
            cancel.store(true, AtomicOrdering::Relaxed);
        }
    });
}

/// Ends the Tilt Batch of a design that was replaced, without a message: it sets the cancel
/// flag, ends the job and closes the dialog the run owns.
pub(super) fn abandon_tilt_run(ui: &MainWindow) {
    let mut old = TILT_RUN.take();
    if let Some(cancel) = &old.cancel {
        cancel.store(true, AtomicOrdering::Relaxed);
    }
    let Some(ticket) = old.run.take() else {
        return;
    };
    ticket.finish(ui);
    let batch = ui.global::<BatchModel>();
    if old.in_dialog && batch.get_tilt_single() {
        batch.invoke_tilt_close();
    }
}

/// The work of the worker: the library batch for the open design's row.
fn run_tilt(work: &TiltWork) -> SingleOutcome {
    tilt::compute_saved_design(
        &work.db,
        work.source.row.id,
        &|db| {
            Ok(work.source.current_row(db)?.map(|row| HeldRow {
                updated_at: row.updated_at,
            }))
        },
        &work.cancel,
        &mut |step| push_sweep_progress(&work.progress, step),
    )
}

/// Hands the worker's answer to [`land`], through the harness gate in a harness build.
fn deliver(ui: &MainWindow, run: TiltRun, outcome: Result<SingleOutcome, Lost>) {
    #[cfg(feature = "ui-harness")]
    crate::harness_support::TILT_LANDINGS.deliver(run.run.number(), ui, move |ui| {
        land(ui, run, outcome)
    });
    #[cfg(not(feature = "ui-harness"))]
    land(ui, run, outcome);
}

/// The landing on the window thread. `false`: nobody waits for the run any more, or its design
/// was replaced, and nothing is said.
fn land(ui: &MainWindow, run: TiltRun, outcome: Result<SingleOutcome, Lost>) -> bool {
    let TiltRun {
        run,
        in_dialog,
        provenance,
    } = run;
    let delivery = delivery::land(
        ui,
        TILT_RUN.with_mut(|slot| slot.run.take_run(run)),
        &provenance,
    );
    if delivery == Delivery::NotAwaited {
        return false;
    }
    TILT_RUN.with_mut(|slot| {
        slot.cancel = None;
        slot.in_dialog = false;
    });
    if delivery == Delivery::DesignReplaced {
        return false;
    }
    let end = single_end(&outcome);
    match outcome {
        Ok(outcome) => {
            let (text, kind) = result_text(&outcome, delivery == Delivery::EditedSince);
            report(ui, in_dialog, end, &text, kind);
            if matches!(outcome, SingleOutcome::Stored { .. }) {
                tilt::refresh_filtered_list(ui);
            }
        }
        Err(lost) => {
            let text = lost.sentence("The tilt curves of this design were not computed");
            report(ui, in_dialog, end, &text, MessageKind::Error);
        }
    }
    true
}

/// The sentence and kind of a finished run. `edited`: the design was changed during the run.
fn result_text(outcome: &SingleOutcome, edited: bool) -> (String, MessageKind) {
    let tail = if edited {
        " The design was changed meanwhile: these are the curves of the saved design."
    } else {
        ""
    };
    match outcome {
        SingleOutcome::Stored { chosen: None } => (
            format!("Saved the tilt curves of this design.{tail}"),
            MessageKind::Success,
        ),
        SingleOutcome::Stored { chosen: Some(name) } => (
            format!(
                "Saved the tilt curves of this design, rated in {name}. The design names no \
                 material, so the library chose this one.{tail}"
            ),
            MessageKind::Success,
        ),
        SingleOutcome::Cancelled => (
            "Cancelled. Nothing was saved.".to_owned(),
            MessageKind::Info,
        ),
        SingleOutcome::RowChanged => (
            "The tilt curves were not saved: the design was changed or removed in the library \
             after you opened or saved it. Open it from the library again, or save it anew."
                .to_owned(),
            MessageKind::Warning,
        ),
        SingleOutcome::Refused(why) => (
            format!("The tilt curves were not saved: {why}."),
            MessageKind::Error,
        ),
    }
}

#[cfg(test)]
mod tests;
