//! The design-lifecycle callbacks: Solve, New Design, Load Selected, and the
//! Save/Discard/Cancel unsaved-changes guard they share with Open.

use crate::gui::messages::MessageKind;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma_editor::{guide::solving_events::SOLVE_REQUESTED, long_jobs::LongJob};
use slint::ComponentHandle;

use super::{new_design::do_new_design_create, planned_stone};
use crate::{
    EditorModel, LibraryModel, MainWindow,
    bridge::{library::source::LibrarySource, render_thread::RenderContext},
    gui::{
        background::{Lost, run_in_background},
        editor::{
            landing::{self, Landing},
            loading,
            material_lookup::nearest_built_in_material,
            native_io::{self, AfterSave, do_open_native},
            stall_guard::stall_guard,
            state::{EditorState, LoadRequest, PendingUnsavedAction},
            view::{SolidLastSolved, refresh_all_now},
        },
        library::detail::target::CommittedDetail,
        long_jobs, show_toast,
        solid_preview::preview_state::SolidPreviewState,
        tutorial_events::raise,
        vault_desk,
    },
};

mod document;

mod landed;

mod local_read;

mod messages;

mod notes;

mod selection;

use landed::{Landed, Ready, landed, load_remote_entry, readiness};
use local_read::{LocalDesign, read_local_design};
use notes::{LoadToastNotes, apply_library_material_notes, load_notice, refresh_after_landing};

pub(in crate::gui::editor) use selection::setup_load_selected_callback;
use selection::{
    REASON_CANNOT_OPEN, REASON_UNSAVED_CHANGES, set_view_only, stop_pending_selection,
};
pub(in crate::gui::editor) use selection::stop_solve_retry;
pub(in crate::gui) use selection::{editor_holds_row, look_at_held_row, open_selection_if_safe};

/// "Solve": the explicit re-solve action. It calls `refresh_all`, which dispatches a real
/// solve, rather than [`refresh_editor_panel_stale`].
///
/// A running job that stands in the way of a Solve (`long_jobs::refusal`) is named in a message
/// and nothing starts.
pub(in crate::gui::editor) fn setup_solve_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_solve(move || {
        stall_guard("on_solve", || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            if let Some(reason) = long_jobs::refusal(LongJob::Solve) {
                show_toast(&ui, &reason, MessageKind::Info);
                return;
            }
            refresh_all_now(&ui, &render_ctx, &state, false);
            // Tells the tutorial guide that a solve has landed.
            raise(&ui, SOLVE_REQUESTED);
        });
    });
}

/// The per-load payload of [`apply_loaded_design`], bundled to keep its argument count within
/// clippy's limit.
struct LoadedDesignOutcome<'a> {
    loaded: loading::AttachedDesign,
    printed_proportions: Option<pleochroma::geometry::stone_metrics::ExternalProportions>,
    /// The library entry's persisted material (`diagram_previews.preview_material`), tried
    /// by [`apply_loaded_design`] when the design itself names none; `None` for a remote
    /// design, which keeps what its own file carries.
    preview_material: Option<String>,
    /// What the success toast calls the design -- see [`apply_loaded_design`]'s own
    /// doc comment.
    label: &'a str,
    /// The catalogue row this design was loaded from: `Some` for a local load, `None` for a
    /// remote one. A remote entry id is a separate id space and never lands here (see
    /// `EditorState::source_entry_id`).
    source_entry_id: Option<i64>,
    /// The row of the library list, local or remote, this load was started for. Unlike
    /// `source_entry_id` it is kept for a recovered design.
    library_row: i64,
    catalogue_source: Option<native_io::CatalogueSource>,
    /// The catalogue entry's `url` for a local load, `None` for a remote one. A design whose file
    /// has no `[meta].id` takes the UUID derived from this `url`, so reopening the entry finds its
    /// saved variants. A remote design keeps the id of its design file and gets a new one only
    /// without it.
    catalogue_url: Option<&'a str>,
    /// Whether the load takes the cutter to the Design place ([`Landing::ShowEditView`], the
    /// explicit Load Selected) or leaves the place and the open tab alone
    /// ([`Landing::FromSelection`], a click on a library row).
    landing: Landing,
}

/// Installs a catalogue document with its own source, history and material.
fn apply_loaded_design(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    outcome: LoadedDesignOutcome<'_>,
) {
    let LoadedDesignOutcome {
        loaded:
            loading::AttachedDesign {
                mut loaded,
                custom_material,
                native_attachment,
            },
        printed_proportions,
        preview_material,
        label: loaded_label,
        source_entry_id: outcome_entry_id,
        library_row,
        catalogue_source,
        catalogue_url,
        landing: how_it_lands,
    } = outcome;
    let schedule_ri = loaded.design.meta.refractive_index;
    let recovery =
        loading::recovery_notice(&loaded.design).map(loading::RecoveryNotice::sentence);
    let source_entry_id = outcome_entry_id.filter(|_| recovery.is_none());
    let previous = state.borrow().embedded_material_selection_names();
    for name in &previous {
        native_io::remove_embedded_material(render_ctx, Some(name));
    }
    let custom_material = native_io::data_to_restore(
        outcome_entry_id, &RenderContext::custom_catalog(render_ctx),
        loaded.design.material.name.as_deref(), custom_material,
    );
    let (embedded, material_note, material_problem) = native_io::restore_custom_material(
        ui,
        render_ctx,
        &mut loaded.design,
        custom_material,
        pleochroma_cut_core::native::MaterialResolution::NoneSelected,
    );
    let LoadToastNotes {
        applied_library_material,
        material_note,
        material_problem,
        pattern_note,
        pattern_problem,
        design_has_material,
    } = apply_library_material_notes(
        render_ctx,
        &mut loaded.design,
        &loaded.warnings,
        preview_material.as_deref(),
        (material_note, material_problem),
    );
    let next = document::state_for_loaded_document(document::LoadedDocument {
        loaded,
        embedded,
        applied_library_material,
        catalogue_url,
        recovered: recovery.is_some(),
        source_entry_id,
        printed_proportions,
        native_attachment,
    });
    let loaded_asc_filename = next.asc_filename.clone().unwrap_or_default();
    // The action a load asked for is taken before the landing replaces the state.
    let claimed_action = state.borrow_mut().after_landing.take_claimed();
    state.borrow_mut().replace_wholesale(next);
    if let Some(binding) = catalogue_source.filter(|_| source_entry_id.is_some()) {
        let installed = state.borrow();
        let geometry = (!installed.used_placeholder && recovery.is_none())
            .then(|| installed.content_revision());
        installed
            .document_epoch()
            .seed_catalogue_source(binding, geometry);
    }
    refresh_after_landing(ui, state, render_ctx, loaded_asc_filename);
    show_load_notices(
        ui,
        loaded_label,
        recovery.as_deref(),
        material_note,
        &pattern_note,
        pattern_problem || material_problem,
        how_it_lands,
    );
    show_material_suggestion(ui, schedule_ri, design_has_material);
    // The design that landed through Load Selected is worked on in the Design place, so the
    // cutter is taken there from whichever page the load was started on, also when the load took
    // a while and the page changed meanwhile. A design opened by a click on a library row changes
    // neither the place nor the open tab, and a design a guide launched leaves the page to the
    // guide. Noted before a planned stone is applied below, which is an edit of its own.
    landing::design_landed(ui, state, how_it_lands);
    // A stone the Rough Planner asked to open (`planned_stone`) is applied as one undoable edit
    // when the design it was computed for is the one that landed. Any other load drops it.
    if let Some(request) = planned_stone::take_for(source_entry_id) {
        let bench = planned_stone::Bench {
            state: Rc::clone(state),
            render_ctx: Arc::clone(render_ctx),
            preview_state: Arc::clone(preview_state),
            solid_last_solved: Arc::clone(solid_last_solved),
        };
        planned_stone::apply_pending(ui, bench, request);
    }
    // Last, so the action reads the design as it stands now.
    landing::start_claimed_action(ui, claimed_action, library_row);
}

fn show_load_notices(
    ui: &MainWindow,
    label: &str,
    recovery: Option<&str>,
    material_note: Option<String>,
    pattern_note: &str,
    problem: bool,
    landing: Landing,
) {
    let material_note = material_note.unwrap_or_default();
    if let Some((text, kind)) = load_notice(
        label,
        recovery,
        &material_note,
        pattern_note,
        problem,
        landing,
    ) {
        show_toast(ui, &text, kind);
    }
}

fn show_material_suggestion(ui: &MainWindow, schedule_ri: f64, design_has_material: bool) {
    let model = ui.global::<EditorModel>();
    if let Some((name, ri)) =
        nearest_built_in_material(schedule_ri, 0.01).filter(|_| !design_has_material)
    {
        model.set_material_suggestion_text(format!("Set material to {name} (RI {ri:.4})?").into());
        model.set_material_suggestion_name(name.into());
    } else {
        model.set_material_suggestion_text("".into());
        model.set_material_suggestion_name("".into());
    }
}

struct CatalogueLoad {
    request: LoadRequest,
    entry_id: i32,
    landing: Landing,
    /// The request token of the action that asked for this load.
    action_token: Option<u64>,
    source: Arc<Mutex<LibrarySource>>,
    requested_source: LibrarySource,
    target: CommittedDetail,
    /// The editor state the load was started for; weak, so that a load that is still under way
    /// keeps no closed window alive.
    state: std::rc::Weak<RefCell<EditorState>>,
}

impl CatalogueLoad {
    fn live_state(&self, ui: &MainWindow) -> Option<Rc<RefCell<EditorState>>> {
        let state = self.state.upgrade()?;
        if !self.target.is_current(ui)
            || !state.borrow().owns_load_request(self.request)
            || *self
                .source
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                != self.requested_source
        {
            return None;
        }
        Some(state)
    }

    fn ready_to_apply(&self, ui: &MainWindow, state: &Rc<RefCell<EditorState>>) -> bool {
        let drained = crate::gui::editor::drain_pending_edits(ui);
        let edited = drained && self.request.has_new_dirty_edits(&state.borrow());
        let still_selected =
            ui.global::<LibraryModel>().get_selected_entry_id() == self.entry_id;
        match readiness(drained, self.landing, still_selected, edited) {
            Ready::Apply => {
                let token = if self.landing == Landing::FromSelection {
                    None
                } else {
                    self.action_token
                };
                // The design lands next: only the load that was asked for an action runs it.
                state.borrow_mut().after_landing.claim_for_load(token);
                true
            }
            Ready::ViewOnly => {
                set_view_only(ui, REASON_UNSAVED_CHANGES, "");
                false
            }
            Ready::AskUnsaved => {
                state.borrow_mut().pending_unsaved_action =
                    Some(PendingUnsavedAction::LoadSelected {
                        target: self.target.clone(),
                        source: self.requested_source.clone(),
                    });
                crate::gui::editor::ask_unsaved(ui, messages::EDITED_WHILE_LOADING, true);
                false
            }
            Ready::Dropped => false,
        }
    }
}

/// Reports that the design of row `entry_id` could not be opened.
///
/// `sentence` is the loader's. Load Selected says it in a toast. A click shows it on the picture's line (reason 3), only
/// while that row is still the selected one, so a late failure never labels another design.
fn report_load_failure(ui: &MainWindow, sentence: &str, entry_id: i32, landing: Landing) {
    let sentence = messages::with_full_stop(sentence);
    if landing != Landing::FromSelection {
        show_toast(ui, &sentence, MessageKind::Error);
        return;
    }
    if ui.global::<LibraryModel>().get_selected_entry_id() == entry_id {
        set_view_only(ui, REASON_CANNOT_OPEN, &sentence);
    }
}

/// Loads the design whose details are shown (`CommittedDetail`): the row, its url and its
/// revision are compared again before the design is installed.
///
/// The questions about unsaved changes and a running action are asked before this is called (see
/// [`setup_load_selected_callback`]). `landing` says whether the design takes the cutter to the
/// Design place ([`Landing::ShowEditView`]) or is opened by a click and changes nothing on screen
/// ([`Landing::FromSelection`]).
fn do_load_selected(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    handles: &RenderPreviewHandles<'_>,
    source: &Arc<Mutex<LibrarySource>>,
    landing: Landing,
) {
    let Some(target) = CommittedDetail::capture(ui) else {
        let requested = ui.global::<LibraryModel>().get_requested_entry_id();
        show_toast(ui, messages::no_target_text(requested), MessageKind::Error);
        return;
    };
    let entry_id =
        i32::try_from(target.request.entry_id).expect("committed detail id came from Slint");
    if landing != Landing::FromSelection {
        // Also the load a Save or Discard answer resumes: the selection is settled now.
        stop_pending_selection(ui);
    }

    let request = state.borrow_mut().begin_load_request(ui);
    let action_token = state.borrow().after_landing.token_for_load(landing);
    let load = CatalogueLoad {
        request,
        entry_id,
        landing,
        action_token,
        target,
        source: Arc::clone(source),
        requested_source: source
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone(),
        state: Rc::downgrade(state),
    };
    if let Some(worker) = load.requested_source.worker().cloned() {
        load_remote_entry(ui, handles, load, worker);
    } else {
        load_local_entry(ui, handles, load);
    }
}

/// [`do_load_selected`]'s local branch. The read and the parse run on a worker (`local_read`);
/// only the installation runs here, and only when the load is still wanted and the design was
/// not edited meanwhile.
fn load_local_entry(ui: &MainWindow, handles: &RenderPreviewHandles<'_>, load: CatalogueLoad) {
    let Some(vault) = vault_desk::vault() else {
        planned_stone::clear();
        report_load_failure(ui, messages::NO_LIBRARY, load.entry_id, load.landing);
        return;
    };
    let window = vault_desk::expected_identity().ok();
    let handles = handles.owned();
    let entry_id = i64::from(load.entry_id);
    let target = load.target.clone();
    run_in_background(
        "load-selected-read",
        ui,
        move || read_local_design(&vault, entry_id, &target, window.as_deref()),
        move |ui, answer| land_local(ui, &handles, &load, answer),
    );
}

/// Ends a local load with what its read gave: nothing, a sentence or the design.
fn land_local(
    ui: &MainWindow,
    handles: &OwnedHandles,
    load: &CatalogueLoad,
    answer: Result<Result<LocalDesign, String>, Lost>,
) {
    match landed(load.live_state(ui), answer) {
        Landed::Dropped => {}
        Landed::Failed(sentence) => {
            planned_stone::clear();
            report_load_failure(ui, &sentence, load.entry_id, load.landing);
        }
        Landed::Loaded(state, design) => {
            if !load.ready_to_apply(ui, &state) {
                return;
            }
            let LocalDesign {
                full,
                loaded,
                printed,
                preview_material,
                source,
            } = design;
            apply_loaded_design(
                ui,
                &state,
                &handles.render_ctx,
                &handles.preview_state,
                &handles.solid_last_solved,
                LoadedDesignOutcome {
                    loaded,
                    printed_proportions: printed,
                    preview_material,
                    label: &full.title,
                    source_entry_id: Some(full.entry_id),
                    library_row: i64::from(load.entry_id),
                    catalogue_source: source,
                    catalogue_url: Some(&full.url),
                    landing: load.landing,
                },
            );
        }
    }
}

/// The render and preview handles that [`run_pending_unsaved_action`]'s three resumable actions
/// need. Bundled to keep that function within clippy's `too_many_arguments` limit.
#[derive(Clone, Copy)]
struct RenderPreviewHandles<'a> {
    render_ctx: &'a Arc<Mutex<RenderContext>>,
    preview_state: &'a Arc<SolidPreviewState>,
    solid_last_solved: &'a SolidLastSolved,
}

impl RenderPreviewHandles<'_> {
    /// The same handles, owned, for the answer of a load to keep.
    fn owned(self) -> OwnedHandles {
        OwnedHandles {
            render_ctx: Arc::clone(self.render_ctx),
            preview_state: Arc::clone(self.preview_state),
            solid_last_solved: Arc::clone(self.solid_last_solved),
        }
    }
}

/// [`RenderPreviewHandles`] as the answer of a load holds them.
struct OwnedHandles {
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
}

/// Runs whichever [`PendingUnsavedAction`] `pending` holds, or nothing for `None`. It is called
/// from the "Discard" handler and from the [`AfterSave::Resume`] listener, the only two ways past
/// the Save/Discard/Cancel guard. `pending` is taken by value: each arm calls a `do_*` function
/// that borrows `state` itself, so the caller must not hold that borrow.
fn run_pending_unsaved_action(
    pending: Option<PendingUnsavedAction>,
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    handles: &RenderPreviewHandles<'_>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let RenderPreviewHandles { render_ctx, .. } = *handles;
    match pending {
        Some(PendingUnsavedAction::New {
            spec,
            template_index,
        }) => {
            do_new_design_create(ui, state, render_ctx, *spec, template_index);
        }
        Some(PendingUnsavedAction::LoadSelected {
            target,
            source: requested_source,
        }) => {
            if target.is_current(ui)
                && *source
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    == requested_source
            {
                do_load_selected(ui, state, handles, source, Landing::ShowEditView);
            } else {
                planned_stone::clear();
                show_toast(ui, messages::SELECTION_CHANGED, MessageKind::Warning);
            }
        }
        Some(PendingUnsavedAction::OpenFile { path, show_edit }) => {
            let landing = if show_edit {
                Landing::ShowEditView
            } else {
                Landing::StayOnPage
            };
            native_io::open_recent_authorized(ui, state, render_ctx, path, landing);
        }
        Some(PendingUnsavedAction::OpenNative) => {
            do_open_native(ui, state, render_ctx);
        }
        None => {}
    }
}

/// The Save/Discard/Cancel unsaved-changes guard's resolution callbacks, shared by New, Load
/// Selected and Open (see [`PendingUnsavedAction`]). Only one of them can be pending at a time,
/// and Slint keeps only the last handler registered for a callback, so these are registered once,
/// from [`setup_load_selected_callback`], which also owns `source`.
///
/// "Save" invokes `EditorModel.save_native` and marks [`AfterSave::Resume`]. The pending action
/// then runs only once that save lands (see the listener below). Save is asynchronous, so an
/// `is_dirty` check right after the invoke would read the state from before the save. A failed
/// or cancelled save never fires the listener, and the pending action is dropped, since "Save"
/// always ends the guard.
fn setup_unsaved_guard_dispatch(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    source: &Arc<Mutex<LibrarySource>>,
) {
    // Runs when the save started by this guard's "Save" completes (see [`AfterSave::Resume`]).
    // A listener that finds another value in `after_save` leaves it alone, since only one
    // listener may consume a value (see `native_io::on_save_completed`).
    let render_ctx_listener = Arc::clone(render_ctx);
    let preview_state_listener = Arc::clone(preview_state);
    let solid_last_solved_listener = Arc::clone(solid_last_solved);
    let source_listener = Arc::clone(source);
    native_io::on_save_completed(move |ui, state, action| {
        let Some(AfterSave::Resume(action)) = action else {
            return;
        };
        let pending = Some(action.clone());
        run_pending_unsaved_action(
            pending,
            ui,
            state,
            &RenderPreviewHandles {
                render_ctx: &render_ctx_listener,
                preview_state: &preview_state_listener,
                solid_last_solved: &solid_last_solved_listener,
            },
            &source_listener,
        );
    });

    let state_save = Rc::clone(state);
    let ui_weak_save = ui.as_weak();
    ui.global::<EditorModel>().on_unsaved_dialog_save(move || {
        let Some(ui) = ui_weak_save.upgrade() else {
            return;
        };
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        ui.global::<EditorModel>().set_unsaved_dialog_open(false);
        let Some(action) = state_save.borrow_mut().pending_unsaved_action.take() else {
            return;
        };
        // Marks `after_save` so the listener above resumes `action` once this
        // save really lands -- see this function's own doc comment.
        state_save.borrow_mut().after_save = Some(AfterSave::Resume(action));
        ui.global::<EditorModel>().invoke_save_native();
    });

    let state_discard = Rc::clone(state);
    let render_ctx_discard = Arc::clone(render_ctx);
    let preview_state_discard = Arc::clone(preview_state);
    let solid_last_solved_discard = Arc::clone(solid_last_solved);
    let source_discard = Arc::clone(source);
    let ui_weak_discard = ui.as_weak();
    ui.global::<EditorModel>()
        .on_unsaved_dialog_discard(move || {
            let Some(ui) = ui_weak_discard.upgrade() else {
                return;
            };
            // Discard applies nothing typed, and a text that cannot be applied does not stop it.
            if !crate::gui::editor::discard_then_drain(&ui) {
                return;
            }
            ui.global::<EditorModel>().set_unsaved_dialog_open(false);
            let pending = state_discard.borrow_mut().pending_unsaved_action.take();
            run_pending_unsaved_action(
                pending,
                &ui,
                &state_discard,
                &RenderPreviewHandles {
                    render_ctx: &render_ctx_discard,
                    preview_state: &preview_state_discard,
                    solid_last_solved: &solid_last_solved_discard,
                },
                &source_discard,
            );
        });

    let state_cancel = Rc::clone(state);
    let ui_weak_cancel = ui.as_weak();
    ui.global::<EditorModel>()
        .on_unsaved_dialog_cancel(move || {
            let mut editor = state_cancel.borrow_mut();
            editor.pending_unsaved_action = None;
            // The action that waited on the load goes now, not at the next landing.
            editor.after_landing.drop_pending();
            drop(editor);
            // A stone the Rough Planner asked to open waited on this answer: it is no.
            planned_stone::clear();
            // The callback closes the question itself, like the save and discard answers, so
            // every caller ends with the question off instead of leaving the dialog up.
            if let Some(ui) = ui_weak_cancel.upgrade() {
                ui.global::<EditorModel>().set_unsaved_dialog_open(false);
            }
        });
}

#[cfg(test)]
mod document_tests;
