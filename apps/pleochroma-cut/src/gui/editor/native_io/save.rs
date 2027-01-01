//! "Save" and "Save As": writes the design's self-contained `.psdd` file, and nothing beside it.
//!
//! The design's library row also gets its cutting instructions (`.asc`) and the design file
//! attached (`CatalogueSaves::write`, called by `NativeWriteJob::run` after the file is on disk).

use crate::gui::messages::MessageKind;
#[cfg(test)]
use super::save_worker::{SavePrepInput, prepare_native_save};
use super::{
    autosave::setup_autosave_timer,
    catalogue::{DesignRow, design_row},
    confirm::{
        PickedDestination, StatusDecision, approve_final_path, ask_write_confirm, confirm_keys,
        decide_write_status, setup_write_confirm_dialog_callbacks,
    },
    design_paths::{ensure_design_extension, schedule_name_for_design_path},
    picker::{PickKind, pick_file, suggested_design_file_name},
    recovery::{ContentRevision, DocumentEpoch},
    save_decision::SaveDecision,
    save_finish::finish_save_decision,
    save_helpers::apply_closure_marker,
    save_pipeline::{FollowUp, SavePipeline, SaveTicket, follow_up_of},
    save_worker::SaveDestination,
    solve::{SolveFailure, resolve_solve_at},
};
use crate::{
    EditorModel, MainWindow,
    bridge::{library::source::LibrarySource, render_thread::RenderContext},
    gui::{
        editor::state::{DesignFileExtras, EditorState},
        pickers::save_dialog_asks,
        show_toast,
    },
    publish::{FinalTarget, write_queue::WriteRequest},
};
use pleochroma::{
    geometry::{meet_solver::SolvedTier, stone_metrics::ExternalProportions},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::Design;
use pleochroma_editor::session::SavePoint;
use pleochroma_vault::db::sqlite::Database;
use preparation::{PendingPreparation, SaveContent};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

mod preparation;
mod writing;

#[cfg(test)]
pub(super) use row_tests::replaced_row;

/// What every save of this window needs.
#[derive(Clone)]
pub(super) struct SaveHandles {
    state: Rc<RefCell<EditorState>>,
    db: Arc<Mutex<Database>>,
    source: Arc<Mutex<LibrarySource>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    pipeline: Rc<SavePipeline>,
}

fn known_save_target(st: &EditorState) -> Option<PathBuf> {
    st.native_path().map(Path::to_path_buf)
}

/// What one Save needs: the state snapshot, the destination and the shared handles. It is one
/// context owned by each stage until publication finishes.
struct NativeSaveContext {
    state: Rc<RefCell<EditorState>>,
    /// The `.psdd` file being written.
    destination: SaveDestination,
    db: Arc<Mutex<Database>>,
    source: Arc<Mutex<LibrarySource>>,
    custom_materials: Arc<Vec<GemMaterial>>,
    /// The design's recorded schedule name (`<stem>.asc`): the library row's file
    /// name and the editor's default export name; no such file is written here.
    asc_filename: String,
    original_asc_text: Option<String>,
    printed_proportions: Option<ExternalProportions>,
    used_placeholder: bool,
    history_entries: Vec<String>,
    /// The `[meta]` table and attachments the design came with -- the base a Save
    /// overlays the library row onto, see `design_meta`.
    file_extras: DesignFileExtras,
    /// `EditorState::generation` when `design` was cloned out of `state`, before the solve
    /// and the write. `finish_save_native_success` marks the design clean at this value.
    /// The live generation would mark edits made during the save as clean.
    revision: ContentRevision,
    save_point: SavePoint,
    epoch: Arc<DocumentEpoch>,
    request: WriteRequest,
    decision: Option<SaveDecision>,
    source_entry_id: Option<i64>,
    /// The library row the title, marks and files come from.
    row: DesignRow,
    /// The save counts as running while the context lives.
    ticket: SaveTicket,
}

impl NativeSaveContext {
    fn is_installed(&self) -> bool {
        is_open_document(&self.state, &self.epoch)
    }
}

/// Whether `state` is the open editor and still holds the document of `epoch`.
fn is_open_document(state: &Rc<RefCell<EditorState>>, epoch: &Arc<DocumentEpoch>) -> bool {
    super::is_live_editor_state(state) && Arc::ptr_eq(state.borrow().document_epoch(), epoch)
}

/// The shared tail of [`quick_save_native`] and [`save_native_via_dialog`], once the target
/// path is known and any overwrite is confirmed. It resolves the design's write status off the
/// UI thread ([`resolve_solve_at`] and `decide_write_status`), asks [`ask_write_confirm`] only
/// when there is a problem, then calls [`write_native_save`].
///
/// A solve displaced by a newer request ([`SolveFailure::Superseded`]) or ended by the window
/// closing ([`SolveFailure::WindowClosed`]) says nothing about the geometry, so the save is
/// abandoned with a toast, nothing is written and no question is asked.
fn finish_native_save(ui: &MainWindow, design: Design, ctx: NativeSaveContext) {
    if !ctx.is_installed() {
        return;
    }
    // Tagged with the snapshot generation, so an older cached solve is never used.
    let snapshot_generation = ctx.revision.geometry;
    resolve_solve_at(
        ui,
        Arc::new(design),
        snapshot_generation,
        move |ui, design, solved_result| {
            crate::gui::editor::stall_guard::stall_guard("native_save_status_resolved", || {
                if !ctx.is_installed() {
                    return;
                }
                let solved_result = match solved_result {
                    Ok(solved) => Ok(solved),
                    Err(SolveFailure::Failed(message)) => Err(message),
                    Err(SolveFailure::WindowClosed) => {
                        show_toast(
                            ui,
                            "Save was not finished because the window was closed. Nothing was \
                             written.",
                            MessageKind::Error,
                        );
                        return;
                    }
                    Err(SolveFailure::NotStarted(sentence)) => {
                        let text = format!("{sentence} Nothing was written; save again.");
                        show_toast(ui, &text, MessageKind::Error);
                        return;
                    }
                    Err(SolveFailure::Superseded) => {
                        show_toast(
                            ui,
                            "Save was interrupted by a newer save or export. Nothing was \
                             written; save again.",
                            MessageKind::Error,
                        );
                        return;
                    }
                };

                match decide_write_status(&design, solved_result.as_deref().map_err(String::as_str))
                {
                    StatusDecision::Fine => {
                        write_native_save(ui, design, solved_result.ok(), None, ctx);
                    }
                    StatusDecision::NeedsConfirm(message) => {
                        let heading_message = format!(
                            "{message}\n\nSave anyway? The written file will note this in its own \
                         header."
                        );
                        ask_write_confirm(
                            ui,
                            "This Design Is Not a Closed Solid",
                            heading_message,
                            "Save Anyway",
                            Some(confirm_keys::NOT_CLOSED_SOLID),
                            move |ui| {
                                write_native_save(
                                    ui,
                                    design,
                                    solved_result.ok(),
                                    Some(&message),
                                    ctx,
                                );
                            },
                        );
                    }
                }
            });
        },
    );
}

/// The write half of a Save. The UI thread snapshots the state, a worker builds the `.asc` and
/// the design file's text ([`preparation::prepare`]), and then a second worker publishes the
/// file and then writes the library row.
///
/// `header_message` is set only when the cutter confirmed a "not a closed solid" write. It is
/// stamped into `design.meta.headers` before serialising, so the file matches the bytes
/// written. The file's `draft` flag is set when the design did not solve.
///
/// Saves of one document run one after the other ([`SavePipeline`]), and the queue of the
/// destination orders the writes of a Save and a Save As: it drops a request that is older than
/// a published one (`write_queue`).
fn write_native_save(
    ui: &MainWindow,
    design: Arc<Design>,
    solved: Option<Vec<SolvedTier>>,
    header_message: Option<&str>,
    ctx: NativeSaveContext,
) {
    if !ctx.is_installed() {
        return;
    }
    let mut design = Arc::unwrap_or_clone(design);
    apply_closure_marker(&mut design, header_message);
    let content = SaveContent {
        design: Arc::new(design),
        solved: solved.map(Arc::new),
    };
    preparation::prepare(ui, PendingPreparation { ctx, content });
}

/// A save whose thread the system refused: nothing was written, so the design stays as it is.
fn report_refused_save(ui: &MainWindow, error: &std::io::Error) {
    show_toast(
        ui,
        &format!("Could not start saving ({error}). Nothing was saved."),
        MessageKind::Error,
    );
}

/// Quick save: writes straight to the known `native_path` ([`known_save_target`]) with no
/// dialog. Quick and dialog saves both go through [`finish_native_save`].
fn quick_save_native(
    ui: &MainWindow,
    handles: &SaveHandles,
    native_path: &Path,
    decision: Option<SaveDecision>,
) {
    let (design, saved) = {
        let mut st = handles.state.borrow_mut();
        (st.design.clone(), SavedState::capture(&mut st, decision))
    };
    finish_native_save(
        ui,
        design,
        saved.into_context(
            handles,
            SaveDestination::Own(native_path.to_path_buf()),
            RenderContext::custom_catalog(&handles.render_ctx),
            None,
        ),
    );
}

/// The `state` data a save snapshots before its (asynchronous) solve and write start.
struct SavedState {
    asc_filename: Option<String>,
    original_asc_text: Option<String>,
    printed_proportions: Option<ExternalProportions>,
    source_entry_id: Option<i64>,
    row: DesignRow,
    used_placeholder: bool,
    history_entries: Vec<String>,
    file_extras: DesignFileExtras,
    /// The geometry and metadata revisions when the design was cloned.
    revision: ContentRevision,
    save_point: SavePoint,
    epoch: Arc<DocumentEpoch>,
    request: WriteRequest,
    decision: Option<SaveDecision>,
}

impl SavedState {
    /// Snapshots everything a save reads from `st`.
    fn capture(st: &mut EditorState, decision: Option<SaveDecision>) -> Self {
        Self {
            asc_filename: st.asc_filename.clone(),
            original_asc_text: st.original_asc_text.clone(),
            printed_proportions: st.session.printed_proportions(),
            source_entry_id: st.source_entry_id,
            row: design_row(st),
            used_placeholder: st.used_placeholder,
            // Written into every native save (see `DesignExtras::history_entries`).
            history_entries: st.history().description_log().to_vec(),
            // The `[meta]` states the design's RI range choice, so a Save after an Undo writes
            // the reverted one.
            file_extras: st.file_extras_for_write(),
            revision: st.content_revision(),
            save_point: st.session.save_point(),
            epoch: Arc::clone(st.document_epoch()),
            request: WriteRequest::new(st.document_epoch().id(), decision.is_none()),
            decision,
        }
    }

    /// The write context for saving to `destination`; the save counts as running from here on.
    /// `schedule_name` overrides the recorded schedule name (a Save As names the design after the
    /// new file); `None` keeps the design's own name.
    fn into_context(
        self,
        handles: &SaveHandles,
        destination: SaveDestination,
        custom_materials: Arc<Vec<GemMaterial>>,
        schedule_name: Option<String>,
    ) -> NativeSaveContext {
        NativeSaveContext {
            ticket: handles.pipeline.begin(&self.epoch),
            state: Rc::clone(&handles.state),
            destination,
            db: Arc::clone(&handles.db),
            source: Arc::clone(&handles.source),
            custom_materials,
            asc_filename: schedule_name.or(self.asc_filename).unwrap_or_default(),
            original_asc_text: self.original_asc_text,
            printed_proportions: self.printed_proportions,
            used_placeholder: self.used_placeholder,
            history_entries: self.history_entries,
            file_extras: self.file_extras,
            revision: self.revision,
            save_point: self.save_point,
            epoch: self.epoch,
            request: self.request,
            decision: self.decision,
            source_entry_id: self.source_entry_id,
            row: self.row,
        }
    }
}

/// Save As: always shows the save dialog. It is the fallback of [`setup_save_native_callback`]
/// when [`known_save_target`] has no answer, and the body of `EditorModel.save_native_as`,
/// which saves to a different file.
///
/// The dialog asks before it replaces a file; the window asks only about a backup, or about a
/// name the dialog did not show. The disk is looked at on a worker ([`approve_final_path`]).
/// The replaced copy is kept as a `.bak`, and the design is recorded under the chosen file's
/// name from then on.
///
/// The design is copied when the destination is settled ([`save_to_approved`]), so the file
/// holds what is on screen then.
fn save_native_via_dialog(ui: &MainWindow, handles: &SaveHandles, decision: Option<SaveDecision>) {
    let (default_name, asked_for) = {
        let st = handles.state.borrow();
        (
            suggested_design_file_name(&st),
            Arc::clone(st.document_epoch()),
        )
    };

    // The picker runs on a background thread; the editor state is not borrowed across it.
    let handles_for_pick = handles.clone();
    pick_file(
        ui,
        PickKind::SaveDesign { default_name },
        move |ui, picked| {
            // A dismissed dialog needs no toast.
            let Some(picked) = picked else {
                return;
            };
            approve_final_path(ui, picked_design(picked), move |ui, target| {
                save_to_approved(ui, &handles_for_pick, &asked_for, target, decision);
            });
        },
    );
}

/// The destination a Save As asks about: the name as the dialog gave it, and the design file
/// that is written for it.
pub(super) fn picked_design(picked: PathBuf) -> PickedDestination {
    PickedDestination {
        path: ensure_design_extension(picked.clone()),
        picked,
        native_backup: true,
        library: None,
        dialog_asked: save_dialog_asks(),
    }
}

/// What a Save As does once its destination is settled.
#[derive(Debug, PartialEq, Eq)]
enum AfterDialog {
    WindowGone,
    OtherDesign,
    GoOn,
}

/// Whether the window is still there and holds the design the dialog was opened for.
const fn after_dialog(live: bool, same_document: bool) -> AfterDialog {
    match (live, same_document) {
        (false, _) => AfterDialog::WindowGone,
        (true, false) => AfterDialog::OtherDesign,
        (true, true) => AfterDialog::GoOn,
    }
}

/// The rest of a Save As: takes the design as it is now and saves it to `target`.
fn save_to_approved(
    ui: &MainWindow,
    handles: &SaveHandles,
    asked_for: &Arc<DocumentEpoch>,
    target: FinalTarget,
    decision: Option<SaveDecision>,
) {
    match after_dialog(
        super::is_live_editor_state(&handles.state),
        super::is_live_document_epoch(asked_for),
    ) {
        AfterDialog::WindowGone => return,
        AfterDialog::OtherDesign => {
            show_toast(
                ui,
                "Another design was opened while the Save dialog was open. Nothing was saved.",
                MessageKind::Warning,
            );
            return;
        }
        AfterDialog::GoOn => {}
    }
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let (design, saved) = {
        let mut st = handles.state.borrow_mut();
        (st.design.clone(), SavedState::capture(&mut st, decision))
    };
    let custom_materials = RenderContext::custom_catalog(&handles.render_ctx);
    let schedule_name = schedule_name_for_design_path(target.path());
    let ctx = saved.into_context(
        handles,
        SaveDestination::Approved(target),
        custom_materials,
        Some(schedule_name),
    );
    finish_native_save(ui, design, ctx);
}

/// `db` and `source` are for the library row that a Save writes. They are threaded in from
/// `gui::editor::setup_editor_callbacks`'s call site.
pub(in crate::gui::editor) fn setup_save_native_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    // Stashes `state` for `request_save_then_close` (the window-close guard). There is one
    // `EditorState` for the app's lifetime, so this runs once.
    super::remember_editor_state(state);
    setup_dirty_tracking(ui, state);
    setup_autosave_timer(ui, state, db);
    setup_write_confirm_dialog_callbacks(ui);
    let handles = SaveHandles {
        state: Rc::clone(state),
        db: Arc::clone(db),
        source: Arc::clone(source),
        render_ctx: Arc::clone(render_ctx),
        pipeline: Rc::new(SavePipeline::default()),
    };
    wake_follow_ups(ui, &handles);
    let handles_save = handles.clone();
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_save_native(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        crate::gui::editor::stall_guard::stall_guard("save_native", || {
            if super::design_is_open(&ui, &handles_save.state)
                && crate::gui::editor::drain_pending_edits(&ui)
            {
                press_save(&ui, &handles_save);
            }
        });
    });

    // Save As always shows the dialog, even with a known location.
    let ui_weak_as = ui.as_weak();
    ui.global::<EditorModel>().on_save_native_as(move || {
        let Some(ui) = ui_weak_as.upgrade() else {
            return;
        };
        crate::gui::editor::stall_guard::stall_guard("save_native_as", || {
            if !super::design_is_open(&ui, &handles.state)
                || !crate::gui::editor::drain_pending_edits(&ui)
            {
                return;
            }
            handles.state.borrow_mut().invalidate_close_save_decision();
            save_native_via_dialog(&ui, &handles, None);
        });
    });
}

/// One press of Save: waits behind a running save of the open design, else starts one.
fn press_save(ui: &MainWindow, handles: &SaveHandles) {
    let claimed = handles.state.borrow_mut().take_native_save_decision();
    let decision = claimed.map(|claimed| SaveDecision::claim(ui, claimed));
    let epoch = Arc::clone(handles.state.borrow().document_epoch());
    if handles.pipeline.is_running(&epoch) {
        // A decision this press replaces is dropped, which answers it.
        drop(handles.pipeline.wait(&epoch, decision));
    } else {
        start_save(ui, handles, decision);
    }
}

/// Quick save to the known location when there is one, else the dialog.
fn start_save(ui: &MainWindow, handles: &SaveHandles, decision: Option<SaveDecision>) {
    let known = {
        let st = handles.state.borrow();
        known_save_target(&st)
    };
    if let Some(native_path) = known {
        quick_save_native(ui, handles, &native_path, decision);
    } else {
        save_native_via_dialog(ui, handles, decision);
    }
}

/// Lets the end of a save start the one that waits for it, in a later turn of the event loop: a
/// ticket can drop while the editor state is borrowed.
fn wake_follow_ups(ui: &MainWindow, handles: &SaveHandles) {
    let ui_weak = ui.as_weak();
    // Weak: the pipeline owns this closure.
    let pipeline = Rc::downgrade(&handles.pipeline);
    let state = Rc::clone(&handles.state);
    let db = Arc::clone(&handles.db);
    let source = Arc::clone(&handles.source);
    let render_ctx = Arc::clone(&handles.render_ctx);
    handles.pipeline.set_wake(move || {
        let ui_weak = ui_weak.clone();
        let pipeline = pipeline.clone();
        let state = Rc::clone(&state);
        let db = Arc::clone(&db);
        let source = Arc::clone(&source);
        let render_ctx = Arc::clone(&render_ctx);
        slint::Timer::single_shot(Duration::ZERO, move || {
            let (Some(ui), Some(pipeline)) = (ui_weak.upgrade(), pipeline.upgrade()) else {
                return;
            };
            follow_up(
                &ui,
                &SaveHandles {
                    state,
                    db,
                    source,
                    render_ctx,
                    pipeline,
                },
            );
        });
    });
}

/// Does what the press that waited for a save asked for.
fn follow_up(ui: &MainWindow, handles: &SaveHandles) {
    let Some((epoch, decision)) = handles.pipeline.take_waiting() else {
        return;
    };
    let (installed, dirty) = {
        let st = handles.state.borrow();
        (Arc::ptr_eq(st.document_epoch(), &epoch), st.is_dirty())
    };
    let installed = installed && super::is_live_editor_state(&handles.state);
    match follow_up_of(installed, dirty, decision.is_some()) {
        FollowUp::Nothing => {}
        FollowUp::SaveAgain => start_save(ui, handles, decision),
        FollowUp::AnswerDecision => {
            let revision = handles.state.borrow().content_revision();
            finish_save_decision(ui, &handles.state, revision, decision);
        }
    }
}

/// Wires `EditorModel.recompute_dirty`, which `push_tiers` invokes after any edit that rebuilds
/// the tier list (including Deep Solve, Optimize, Adopt and Retarget). This keeps
/// [`EditorState::is_dirty`] current. Called by [`setup_save_native_callback`].
fn setup_dirty_tracking(ui: &MainWindow, state: &Rc<RefCell<EditorState>>) {
    let state = Rc::clone(state);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_recompute_dirty(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        // A caller can still hold a mutable borrow of the state during the push.
        // `view::push_tier_list_and_undo_redo` also pushes `is_dirty` from the state it holds.
        if let Ok(st) = state.try_borrow() {
            ui.global::<EditorModel>().set_is_dirty(st.is_dirty());
        }
    });
}

#[cfg(test)]
mod binding_tests;
#[cfg(test)]
mod drive_tests;
#[cfg(test)]
mod library_tests;
#[cfg(test)]
mod overlap_tests;
#[cfg(test)]
mod queue_tests;
#[cfg(test)]
mod row_tests;
#[cfg(test)]
mod schedule_tests;
