//! The design-lifecycle callbacks: Solve, New Design, Load Selected, and the
//! Save/Discard/Cancel unsaved-changes guard they share with Open.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, atomic::AtomicU64},
    time::Duration,
};

use pleochroma_cut_core::History;
use pleochroma_editor::{EditorSession, guide::solving_events::SOLVE_REQUESTED};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, SharedString, Timer, TimerMode};

use super::{misc::bump_form_reset_pulse, new_design::do_new_design_create, planned_stone};
use crate::{
    EditorModel, GuideModel, LibraryModel, MainWindow, PathsModel, ViewportModel,
    bridge::{library::source::LibrarySource, render_thread::RenderContext},
    gui::{
        editor::{
            callbacks::solve_actions::clear_analysis_results,
            landing::{self, Landing},
            loading,
            material_lookup::{EditorMaterialLookup, nearest_built_in_material},
            native_io::{self, AfterSave, do_open_native},
            stall_guard::stall_guard,
            state::{
                ANGLE_NUDGE_COALESCE_WINDOW, DesignFileExtras, EditorState, MaterialComboCache,
                PendingUnsavedAction, PushedScratch,
            },
            view::{SolidLastSolved, push_has_design, refresh_all_now},
        },
        library::remote::fetch_remote_design_source,
        render::render_hold,
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
        tutorial_events::raise,
    },
};

/// "Solve": the explicit re-solve action. It calls `refresh_all`, a real `Design::solve` that can
/// take seconds, rather than [`refresh_editor_panel_stale`].
///
/// Refuses to run while Deep Solve or Optimize is running, not only during another Solve. Solve,
/// Deep Solve and Optimize each guard only their own `*_running` flag, so any two could run at
/// once. The three flags are read directly; `EditorModel.busy_action` is derived from them.
pub(in crate::gui::editor) fn setup_solve_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_solve(move || {
        stall_guard("on_solve", || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let model = ui.global::<EditorModel>();
            if model.get_solve_running()
                || model.get_deep_solve_running()
                || model.get_optimize_running()
                || ui.global::<PathsModel>().get_running()
            {
                return;
            }
            refresh_all_now(
                &ui,
                &render_ctx,
                &preview_state,
                &solid_last_solved,
                &state,
                false,
            );
            // Tells the tutorial guide that a solve has landed.
            raise(&ui, SOLVE_REQUESTED);
        });
    });
}

thread_local! {
    /// The live `EditorState`, for the remote branch of [`setup_load_selected_callback`]. The
    /// download's completion callback must be `Send`, and an `Rc` is not, so the callback reads
    /// the state from here on the UI thread instead of capturing it. Set once, when that
    /// callback is first registered; there is only ever one `EditorState`.
    static REMOTE_LOAD_TARGET: RefCell<Option<Rc<RefCell<EditorState>>>> = const { RefCell::new(None) };
}

/// The per-load payload of [`apply_loaded_design`], bundled to keep its argument count within
/// clippy's limit.
struct LoadedDesignOutcome<'a> {
    loaded: loading::LoadedDesign,
    printed_proportions: Option<pleochroma::geometry::stone_metrics::ExternalProportions>,
    /// The library entry's persisted material (`diagram_previews.preview_material`), tried
    /// by [`apply_loaded_design`] when the design itself names none; `None` for a remote
    /// load, which has none to read.
    preview_material: Option<String>,
    /// What the success toast calls the design -- see [`apply_loaded_design`]'s own
    /// doc comment.
    label: &'a str,
    /// The catalogue row this design was loaded from: `Some` for a local load, `None` for a
    /// remote one. A remote entry id is a separate id space and never lands here (see
    /// `EditorState::source_entry_id`).
    source_entry_id: Option<i64>,
    /// The catalogue entry's `url` for a local load, `None` for a remote one. A design whose file
    /// has no `[meta].id` takes the UUID derived from this `url`, so reopening the entry finds its
    /// saved variants. A remote design gets a fresh UUID: its `.asc` file name is not stable.
    catalogue_url: Option<&'a str>,
    /// Whether the load takes the cutter to the Design place ([`Landing::ShowEditView`], the
    /// explicit Load Selected) or leaves the place and the open tab alone
    /// ([`Landing::FromSelection`], a click on a library row).
    landing: Landing,
}

/// The shared tail of [`setup_load_selected_callback`]'s local and remote branches:
/// replaces `state` wholesale with `loaded`'s design (fresh `History`, every other
/// per-design transient field cleared -- the same wholesale replacement
/// `setup_new_design_create_callback` does for "New"), pushes a real solve into the
/// panel/viewport via `refresh_all`, shows the "loaded"/"placeholder" toast, and
/// offers the catalogue material-suggestion banner built from `loaded.design`'s own
/// schedule RI.
///
/// `loaded_label` names what the success toast calls the design: the local branch's
/// own catalogue title, or the remote branch's bare `.asc` file name -- a remote
/// fetch (`gui::library::remote::RemoteDesignSource`) never carries the catalogue
/// title alongside its `.asc` text, only the attachment's own name.
#[expect(
    clippy::too_many_lines,
    reason = "a single ordered state transition; steps share many locals"
)]
fn apply_loaded_design(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    outcome: LoadedDesignOutcome<'_>,
) {
    let LoadedDesignOutcome {
        mut loaded,
        printed_proportions,
        preview_material,
        label: loaded_label,
        source_entry_id,
        catalogue_url,
        landing: how_it_lands,
    } = outcome;
    let schedule_ri = loaded.design.meta.refractive_index;
    // The design carries the material the library shows for its entry, so the Stone tab
    // is only needed to CHANGE it. Set on the design BEFORE the session is built: no undo
    // step, and the fresh session is clean (not an unsaved change). A design file that
    // names a material keeps its own (`apply_library_material` leaves it alone).
    let applied_library_material = {
        let ctx = render_ctx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        pleochroma_editor::loading::apply_library_material(
            &mut loaded.design,
            preview_material.as_deref(),
            &EditorMaterialLookup::new(&ctx.custom_materials),
        )
    };
    let design_names_material = loaded.design.material.name.is_some();
    // A color pattern this build cannot apply renders as the plain material; the load toast says so.
    let (pattern_note, pattern_problem) =
        pleochroma_editor::material_lookup::with_pattern_notice("", &loaded.design);
    let mut st = state.borrow_mut();
    // `replace_wholesale` keeps the state's `generation` counter (and bumps it), so a
    // background solve started against the replaced design still sees the change.
    st.replace_wholesale(EditorState {
        used_placeholder: loaded.used_placeholder,
        // The design file's `[meta]` and attachments (empty for a bare `.asc`), kept so
        // the next Save writes them back unchanged.
        file_extras: DesignFileExtras::new(loaded.metadata, loaded.attachments)
            .with_design_uuid_assigned(catalogue_url),
        source_entry_id,
        // Same coalescing window as `EditorState::fresh`.
        session: EditorSession::with_history(
            loaded.design,
            History::with_coalesce_window(ANGLE_NUDGE_COALESCE_WINDOW),
        ),
        printed_proportions,
        design_epoch: Arc::new(AtomicU64::new(0)),
        pending_unsaved_action: None,
        after_save: None,
        deep_solve: None,
        optimize: None,
        pending_optimize: Arc::new(Mutex::new(None)),
        deep_solve_result_generation: None,
        asc_filename: loaded.asc_filename,
        original_asc_text: loaded.original_asc_text,
        pending_gear_remap: None,
        pending_retarget: None,
        // A replaced state has pushed nothing to the panel yet.
        last_pushed_scratch: RefCell::new(PushedScratch::default()),
        // Likewise, no material combo options are cached yet.
        material_combo_cache: RefCell::new(MaterialComboCache::default()),
        applied_library_material,
        has_design: true,
    });
    // Analysis results of the replaced design no longer describe the screen; see
    // `clear_analysis_results`.
    clear_analysis_results(ui);
    // Captured before dropping the borrow below -- `refresh_all_now` needs to
    // borrow `state` itself, so `st` cannot still be held across that call.
    let loaded_asc_filename = st.asc_filename.clone();
    drop(st);
    refresh_all_now(
        ui,
        render_ctx,
        preview_state,
        solid_last_solved,
        state,
        true,
    );
    // The `EditorState` above was replaced, so a selected tier index names at best an
    // unrelated row. Both halves of the selection reset: the property (for the overlay tint)
    // and the pulse (so `EditorView`'s form blanks even when the index was already `-1`).
    ui.global::<EditorModel>().set_selected_tier_index(-1);
    bump_form_reset_pulse(ui);
    // A freshly replaced state is clean by construction.
    ui.global::<EditorModel>().set_is_dirty(false);
    // A loaded design is a real design: the empty-state card grid gives way to it.
    push_has_design(ui, &state.borrow());
    // The window title names whichever design is open -- `native_io` sets this on
    // every Save/Open, and this is the matching Load Selected path.
    ui.set_loaded_design_name(loaded_asc_filename.unwrap_or_default().into());
    if loaded.used_placeholder {
        show_toast(
            ui,
            &format!(
                "Loaded a reconstructed schedule -- mast distances are \
                 placeholders (no attached .asc file was found); adjust \
                 masts before exporting.{pattern_note}"
            ),
            // Every mast on this design is a fabricated 0.0. A cutter who
            // misses that can export a file that looks like a real cut
            // instruction and is not, so this must not auto-dismiss the way an
            // "info" toast does.
            "warning",
        );
    } else if pattern_problem || how_it_lands != Landing::FromSelection {
        // A click on a library row opens the design without a toast of its own: the design
        // on the screen is the answer, and stepping through rows would stack one per row.
        show_toast(
            ui,
            &format!("Loaded '{loaded_label}' into the editor.{pattern_note}"),
            if pattern_problem {
                "warning"
            } else {
                "success"
            },
        );
    }
    // Suggests the built-in material whose n_D is nearest the schedule RI (within
    // 0.01) for a design that still names none after the load (the library gave it
    // nothing to apply): only offered as a banner the user can dismiss or accept. A design
    // that carries a material has nothing left to suggest.
    if let Some((name, ri)) =
        nearest_built_in_material(schedule_ri, 0.01).filter(|_| !design_names_material)
    {
        // Built before `name` moves into `set_material_suggestion_name` below.
        let suggestion_text = format!("Set material to {name} (RI {ri:.4})?");
        ui.global::<EditorModel>()
            .set_material_suggestion_name(name.into());
        ui.global::<EditorModel>()
            .set_material_suggestion_text(suggestion_text.into());
    } else {
        ui.global::<EditorModel>()
            .set_material_suggestion_name("".into());
        ui.global::<EditorModel>()
            .set_material_suggestion_text("".into());
    }
    // The design that landed through Load Selected is worked on in the Design place, so the
    // cutter is taken there from whichever page the load was started on, also when the load took
    // a while and the page changed meanwhile. A design opened by a click on a library row changes
    // neither the place nor the open tab, and a design a guide launched leaves the page to the
    // guide. The place changes after the refresh above, which may wait one turn of the event loop
    // (see `landing`). Noted before a planned stone is applied below, which is an edit of its
    // own.
    let generation = state.borrow().current_generation();
    landing::design_landed(
        ui,
        generation,
        how_it_lands,
        landing::Refresh::MayBeDeferred,
    );
    // A stone the Rough Planner asked to open (`planned_stone`) is applied as one undoable edit
    // when the design it was computed for is the one that landed. Any other load drops it.
    if let Some(request) = planned_stone::take_for(source_entry_id) {
        planned_stone::apply_pending(
            ui,
            state,
            render_ctx,
            preview_state,
            solid_last_solved,
            &request,
        );
    }
}

/// "Load Selected": replaces the editor state with the currently selected catalogue
/// design. Local library: reads the full record straight from `db` and prefers a
/// real attached `.asc` (see `loading::design_from_full_record`). Remote library:
/// fetches that entry's own `.asc` text off the UI thread
/// (`gui::library::remote::fetch_remote_design_source`) and builds the identical
/// `Design` from it via `loading::design_from_asc_text` -- there is no printed-
/// proportions/placeholder-reconstruction data available over that wire, so a
/// remote load never offers Deep Solve's external verification and never falls back
/// to the angle-table placeholder (a remote entry with no attached `.asc` reports
/// `DesignSourceNotAvailable`, surfaced as a toast instead).
///
/// Checks `entry_id` first, then [`EditorState::is_dirty`]. A dirty design stashes
/// [`PendingUnsavedAction::LoadSelected`] and opens the Save/Discard/Cancel guard instead of
/// replacing anything. [`setup_unsaved_guard_dispatch`], registered here, resumes the load once
/// "Save" or "Discard" is chosen. Everything past that point is [`do_load_selected`], run either
/// directly or as that resume.
pub(in crate::gui::editor) fn setup_load_selected_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let state = Rc::clone(state);
    REMOTE_LOAD_TARGET.with(|cell| *cell.borrow_mut() = Some(Rc::clone(&state)));
    setup_unsaved_guard_dispatch(
        ui,
        &state,
        render_ctx,
        preview_state,
        solid_last_solved,
        db,
        source,
    );
    install_open_selection(
        &state,
        render_ctx,
        preview_state,
        solid_last_solved,
        db,
        source,
    );
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let db = Arc::clone(db);
    let source = Arc::clone(source);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_load_selected(move || {
        stall_guard("on_load_selected", || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            // A load the person starts outlives no stone the planner left behind.
            planned_stone::load_selected_invoked();
            // The selection made just before this load is not judged afterwards.
            stop_pending_selection();
            let entry_id = ui.global::<LibraryModel>().get_selected_entry_id();
            if entry_id < 0 {
                show_toast(&ui, "No diagram selected to load.", "error");
                return;
            }

            if state.borrow().is_dirty() {
                state.borrow_mut().pending_unsaved_action =
                    Some(PendingUnsavedAction::LoadSelected);
                ui.global::<EditorModel>().set_unsaved_dialog_message(
                    "Loading another design will discard the current one's unsaved changes.".into(),
                );
                ui.global::<EditorModel>().set_unsaved_dialog_open(true);
                return;
            }
            do_load_selected(
                &ui,
                &state,
                &RenderPreviewHandles {
                    render_ctx: &render_ctx,
                    preview_state: &preview_state,
                    solid_last_solved: &solid_last_solved,
                },
                &db,
                &source,
                Landing::ShowEditView,
            );
        });
    });
}

/// `ViewportModel.view_only_reason` while the open design has unsaved changes.
const REASON_UNSAVED_CHANGES: i32 = 1;
/// `ViewportModel.view_only_reason` while a Deep Solve, Optimize or Angle Sweep runs.
const REASON_ACTION_RUNNING: i32 = 2;
/// `ViewportModel.view_only_reason` for a design the loader could not open.
const REASON_CANNOT_OPEN: i32 = 3;

/// How often [`try_open_selection`] looks again while a plain Solve runs.
///
/// A Solve ends by itself within moments, so a click made right after another design opened waits
/// for it instead of being held back.
const SOLVE_RETRY_INTERVAL: Duration = Duration::from_millis(250);
/// How many times [`try_open_selection`] looks again while a plain Solve runs.
const SOLVE_RETRY_LIMIT: u32 = 20;

/// What a click on a library row does, from the state of the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClickOutcome {
    /// Open the design for editing.
    Open,
    /// The selected row is the one the open design came from: nothing to load, and the picture
    /// goes back to the design when the row had taken it.
    AlreadyOpen,
    /// A Solve is running: look again shortly.
    WaitForSolve,
    /// Show the row view-only, for this `ViewportModel.view_only_reason`.
    HoldBack(i32),
    /// A guide step locks file actions: the guide decides.
    LeaveToGuide,
}

/// What the editor is busy with, as far as a click on a library row cares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Running {
    /// Nothing runs.
    #[default]
    Nothing,
    /// A plain Solve runs.
    Solve,
    /// A Deep Solve, Optimize or Angle Sweep runs (also while a Solve runs).
    Action,
}

/// What the editor looks like to a click: the inputs of [`click_outcome`].
#[derive(Clone, Copy, Debug, Default)]
struct EditorSituation {
    /// The open design has unsaved changes.
    dirty: bool,
    /// What runs in the editor.
    running: Running,
    /// A guide step locks file actions.
    file_ops_locked: bool,
    /// The selected row is the local library row the editor's design was loaded from, whether or
    /// not that design has unsaved changes and whichever design is on the picture.
    selection_is_open_design: bool,
}

/// The decision of a click, in the order of its conditions: the row the editor's design came from
/// (always [`ClickOutcome::AlreadyOpen`], whatever else holds), unsaved changes, a running action,
/// a guide lock, a running Solve. Any other row opens.
///
/// The row the open design was loaded from never covers that design, so it is decided first: the
/// design is open already, and a load, a hold-back or a wait would only put the row over it.
const fn click_outcome(situation: EditorSituation) -> ClickOutcome {
    if situation.selection_is_open_design {
        ClickOutcome::AlreadyOpen
    } else if situation.dirty {
        ClickOutcome::HoldBack(REASON_UNSAVED_CHANGES)
    } else if matches!(situation.running, Running::Action) {
        ClickOutcome::HoldBack(REASON_ACTION_RUNNING)
    } else if situation.file_ops_locked {
        ClickOutcome::LeaveToGuide
    } else if matches!(situation.running, Running::Solve) {
        ClickOutcome::WaitForSolve
    } else {
        ClickOutcome::Open
    }
}

/// Opens the selected library row for editing, when nothing can be lost by it.
type OpenSelection = Rc<dyn Fn(&MainWindow)>;
/// Whether the editor's design was loaded from the local library row with this id.
type HoldsRow = Rc<dyn Fn(i64) -> bool>;

thread_local! {
    /// Opens the selected row for editing, over weak handles to the editor (set by
    /// [`install_open_selection`]); `None` before that.
    static OPEN_SELECTION: RefCell<Option<OpenSelection>> = const { RefCell::new(None) };
    /// Whether the editor's design was loaded from a local library row, over weak handles to the
    /// editor (set by [`install_open_selection`]); `None` before that.
    static HOLDS_ROW: RefCell<Option<HoldsRow>> = const { RefCell::new(None) };
    /// The look-again timer of a click that met a running Solve.
    static SOLVE_RETRY: Timer = Timer::default();
    /// How many looks a click has made while a Solve ran.
    static SOLVE_RETRIES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Registers what [`open_selection_if_safe`] needs.
///
/// The handles of [`setup_load_selected_callback`] are held weakly, so the thread-local does not
/// keep a closed window's database open. A listener ends the "unsaved changes" hold once a Save
/// lands.
fn install_open_selection(
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let state_weak = Rc::downgrade(state);
    let render_ctx_weak = Arc::downgrade(render_ctx);
    let preview_state_weak = Arc::downgrade(preview_state);
    let solid_last_solved_weak = Arc::downgrade(solid_last_solved);
    let db_weak = Arc::downgrade(db);
    let source_weak = Arc::downgrade(source);
    let holds_state = Rc::downgrade(state);
    let holds_source = Arc::downgrade(source);
    let holds: HoldsRow = Rc::new(move |entry_id: i64| {
        let (Some(state), Some(source)) = (holds_state.upgrade(), holds_source.upgrade()) else {
            return false;
        };
        let local = source
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .worker()
            .is_none();
        // A borrow that fails means the editor is in the middle of replacing its design: the
        // row's planes then claim the picture as they always did.
        let Ok(st) = state.try_borrow() else {
            return false;
        };
        local && own_row(st.source_entry_id, entry_id)
    });
    HOLDS_ROW.with(|cell| *cell.borrow_mut() = Some(holds));
    let open: OpenSelection = Rc::new(move |ui: &MainWindow| {
        let (
            Some(state),
            Some(render_ctx),
            Some(preview_state),
            Some(solid_last_solved),
            Some(db),
            Some(source),
        ) = (
            state_weak.upgrade(),
            render_ctx_weak.upgrade(),
            preview_state_weak.upgrade(),
            solid_last_solved_weak.upgrade(),
            db_weak.upgrade(),
            source_weak.upgrade(),
        )
        else {
            return;
        };
        let situation = situation_of(ui, &state, &source);
        match click_outcome(situation) {
            ClickOutcome::Open => {
                clear_view_only(ui);
                do_load_selected(
                    ui,
                    &state,
                    &RenderPreviewHandles {
                        render_ctx: &render_ctx,
                        preview_state: &preview_state,
                        solid_last_solved: &solid_last_solved,
                    },
                    &db,
                    &source,
                    Landing::FromSelection,
                );
            }
            ClickOutcome::AlreadyOpen => {
                clear_view_only(ui);
                // The row may have taken the picture (another row was on it, or this row's planes
                // landed first): "Back to <name>" hands it back, and loads nothing.
                if !ui.global::<ViewportModel>().get_shows_editor_design() {
                    ui.invoke_edit_view_entered();
                }
            }
            ClickOutcome::HoldBack(reason) => set_view_only(ui, reason, ""),
            ClickOutcome::WaitForSolve => wait_for_solve(ui),
            ClickOutcome::LeaveToGuide => {}
        }
    });
    OPEN_SELECTION.with(|cell| *cell.borrow_mut() = Some(open));
    // A saved design has nothing left that a click could lose: the line about unsaved changes
    // goes, and the next click opens the row.
    native_io::on_save_completed(|ui, _state| {
        let viewport = ui.global::<ViewportModel>();
        if viewport.get_view_only_reason() == REASON_UNSAVED_CHANGES {
            clear_view_only(ui);
        }
    });
}

/// The editor as a click on the selected library row finds it.
fn situation_of(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    source: &Arc<Mutex<LibrarySource>>,
) -> EditorSituation {
    let editor = ui.global::<EditorModel>();
    let selected = i64::from(ui.global::<LibraryModel>().get_selected_entry_id());
    let local = source
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .worker()
        .is_none();
    let st = state.borrow();
    let running = if editor.get_deep_solve_running()
        || editor.get_optimize_running()
        || render_hold::is_held()
    {
        Running::Action
    } else if editor.get_solve_running() {
        Running::Solve
    } else {
        Running::Nothing
    };
    EditorSituation {
        dirty: st.is_dirty(),
        running,
        file_ops_locked: !ui.global::<GuideModel>().invoke_allows_file_ops(),
        selection_is_open_design: local && own_row(st.source_entry_id, selected),
    }
}

/// Whether the design loaded from catalogue row `source_entry_id` (`None` for a design that came
/// from no local row) is the design of row `selected`. The row a design came from is its own row,
/// with or without unsaved changes.
const fn own_row(source_entry_id: Option<i64>, selected: i64) -> bool {
    matches!(source_entry_id, Some(source) if source == selected)
}

/// Shows the library row view-only for `reason`, with the loader's `text` for reason 3.
fn set_view_only(ui: &MainWindow, reason: i32, text: &str) {
    let viewport = ui.global::<ViewportModel>();
    viewport.set_view_only_reason(reason);
    viewport.set_view_only_text(SharedString::from(text));
}

/// Ends the reasons a click set (1 to 3). A render job's view (4) keeps its own.
fn clear_view_only(ui: &MainWindow) {
    let viewport = ui.global::<ViewportModel>();
    if (REASON_UNSAVED_CHANGES..=REASON_CANNOT_OPEN).contains(&viewport.get_view_only_reason()) {
        set_view_only(ui, 0, "");
    }
}

/// Looks again shortly for a click that met a running Solve.
///
/// The row is held back as "an action is running" only when the Solve outlasts the retries.
fn wait_for_solve(ui: &MainWindow) {
    let tries = SOLVE_RETRIES.with(|cell| {
        let tries = cell.get() + 1;
        cell.set(tries);
        tries
    });
    if tries > SOLVE_RETRY_LIMIT {
        set_view_only(ui, REASON_ACTION_RUNNING, "");
        return;
    }
    let ui_weak = ui.as_weak();
    SOLVE_RETRY.with(|timer| {
        timer.start(TimerMode::SingleShot, SOLVE_RETRY_INTERVAL, move || {
            if let Some(ui) = ui_weak.upgrade() {
                try_open_selection(&ui);
            }
        });
    });
}

/// Asks the registered opener whether to open the selected row, and opens it when so.
fn try_open_selection(ui: &MainWindow) {
    if ui.global::<LibraryModel>().get_selected_entry_id() < 0 {
        return;
    }
    let open = OPEN_SELECTION.with(|cell| cell.borrow().clone());
    if let Some(open) = open {
        open(ui);
    }
}

/// Opens the selected library design for editing, when nothing can be lost by it.
///
/// The library calls it once a selection has rested (see `gui::library::diagram_list`). The
/// checks run in this order. First, the row the open design was loaded from (a local row): the
/// design is open already, so nothing loads and nothing is held back, with or without unsaved
/// changes, a running action, a guide lock or a Solve. The line that held a row back goes, and the
/// picture goes back to the design when a library row had taken it ("Back to <name>"). For any
/// other row, each check that holds it back sets `ViewportModel.view_only_reason` so the side panel
/// can say why: the open design has unsaved changes (1), a Deep Solve, Optimize or Angle Sweep
/// runs (2), a guide step locks file actions (no reason: the guide decides), a plain Solve runs
/// (the click waits for it). Otherwise the load starts as Load Selected does, with
/// [`Landing::FromSelection`], so neither the place nor the open tab changes. It never asks the
/// Save / Discard / Cancel question: a design with unsaved changes is held back instead.
pub(in crate::gui) fn open_selection_if_safe(ui: &MainWindow) {
    stop_solve_retry();
    try_open_selection(ui);
}

/// Ends the look-again wait of a click that met a running Solve.
fn stop_solve_retry() {
    SOLVE_RETRY.with(Timer::stop);
    SOLVE_RETRIES.with(|cell| cell.set(0));
}

/// An explicit load (Load Selected, or any load that lands with [`Landing::ShowEditView`]) is the
/// person's own answer about which design to open: a selection that has not rested yet and a click
/// that waits for a Solve are not judged afterwards. Judged late, the selection made just before
/// the load (the Rough Planner's "Open in Editor" selects the row and loads it) would be held back
/// against the unsaved changes the load itself brings.
fn stop_pending_selection() {
    crate::gui::library::diagram_list::cancel_open_for_editing();
    stop_solve_retry();
}

/// Whether the editor's design was loaded from local library row `entry_id`, with or without
/// unsaved changes.
///
/// The library asks before a row's planes claim the picture. A click opens the row for editing,
/// and the row's own planes can land after the opened design has: they must not put the
/// view-only row back over the design that came from it. The row a design came from never covers
/// that design, also after the design gained edits.
pub(in crate::gui) fn editor_holds_row(entry_id: i64) -> bool {
    let holds = HOLDS_ROW.with(|cell| cell.borrow().clone());
    holds.is_some_and(|holds| holds(entry_id))
}

/// Whether replacing the design now would throw away edits made since `captured`, the
/// generation the cutter last decided about: the generation moved AND the design is
/// unsaved. A generation that did not move means the cutter already answered for
/// exactly this design (a "Discard" that resumed the load leaves it dirty by choice).
const fn discards_edits_since(captured: u64, current: u64, is_dirty: bool) -> bool {
    current != captured && is_dirty
}

/// [`discards_edits_since`] against the live state.
fn edited_since(state: &Rc<RefCell<EditorState>>, captured: u64) -> bool {
    let st = state.borrow();
    discards_edits_since(captured, st.current_generation(), st.is_dirty())
}

/// Puts the Save/Discard/Cancel guard back up for a Load Selected whose remote
/// download finished after the design gained unsaved edits: nothing has been
/// replaced, and "Save"/"Discard" resume the load (a fresh download) exactly like
/// the first dirty check does.
fn ask_again_before_load(ui: &MainWindow, state: &Rc<RefCell<EditorState>>) {
    state.borrow_mut().pending_unsaved_action = Some(PendingUnsavedAction::LoadSelected);
    let model = ui.global::<EditorModel>();
    model.set_unsaved_dialog_message(
        "The design was edited while the remote design was downloading. Loading it will \
         discard those unsaved changes."
            .into(),
    );
    model.set_unsaved_dialog_open(true);
}

/// Whether a finished download or read may replace the editor's design now.
///
/// `entry_id` is the row the load was started for, `requested_generation` the editor's
/// generation at that moment. A load by click ([`Landing::FromSelection`]) applies only while that row is still selected,
/// and never replaces edits: a design that became dirty while the load ran keeps the editor, and
/// the row is shown view-only for unsaved changes. Load Selected asks the Save / Discard / Cancel
/// question again instead ([`ask_again_before_load`]).
fn ready_to_apply(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    requested_generation: u64,
    entry_id: i32,
    landing: Landing,
) -> bool {
    let edited = edited_since(state, requested_generation);
    if landing == Landing::FromSelection {
        if ui.global::<LibraryModel>().get_selected_entry_id() != entry_id {
            return false;
        }
        if edited {
            set_view_only(ui, REASON_UNSAVED_CHANGES, "");
            return false;
        }
        return true;
    }
    if edited {
        ask_again_before_load(ui, state);
        return false;
    }
    true
}

/// Reports that the design of row `entry_id` could not be opened.
///
/// `sentence` is the loader's. Load Selected says it in a toast. A click shows it on the picture's line (reason 3), only
/// while that row is still the selected one, so a late failure never labels another design.
fn report_load_failure(ui: &MainWindow, sentence: &str, entry_id: i32, landing: Landing) {
    if landing != Landing::FromSelection {
        show_toast(ui, sentence, "error");
        return;
    }
    if ui.global::<LibraryModel>().get_selected_entry_id() == entry_id {
        set_view_only(ui, REASON_CANNOT_OPEN, sentence);
    }
}

/// The actual "Load Selected" work. The dirty check runs before this is called (see
/// [`setup_load_selected_callback`]). `entry_id` is read from
/// [`LibraryModel::get_selected_entry_id`] rather than passed in: the guard dialog blocks other
/// interaction while it is open, so the selection cannot have changed. `landing` says whether
/// the design takes the cutter to the Design place ([`Landing::ShowEditView`]) or is opened by a
/// click and changes nothing on screen ([`Landing::FromSelection`]).
fn do_load_selected(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    handles: &RenderPreviewHandles<'_>,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    landing: Landing,
) {
    let entry_id = ui.global::<LibraryModel>().get_selected_entry_id();
    if entry_id < 0 {
        show_toast(ui, "No diagram selected to load.", "error");
        return;
    }
    if landing != Landing::FromSelection {
        // Also the load a Save or Discard answer resumes: the selection is settled now.
        stop_pending_selection();
    }

    let current_source = source
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if let Some(worker) = current_source.worker().cloned() {
        // Remote: fetch this entry's `.asc` text off the UI thread. The completion closure must
        // be `Send + 'static`, so it captures only `Arc` handles and reads the state through
        // `REMOTE_LOAD_TARGET`.
        let render_ctx = Arc::clone(handles.render_ctx);
        let preview_state = Arc::clone(handles.preview_state);
        let solid_last_solved = Arc::clone(handles.solid_last_solved);
        // The download is asynchronous and the editor stays interactive meanwhile:
        // the generation as of the dirty check (or the Save/Discard answer) is
        // compared again when the design arrives, before anything is replaced.
        let requested_generation = state.borrow().current_generation();
        fetch_remote_design_source(
            ui.as_weak(),
            worker,
            i64::from(entry_id),
            move |ui, result| match result {
                Ok(remote) => {
                    // `.asc` has no notation for frosting: the reply carries it beside the
                    // text, and it is applied to the design built from that text.
                    let design =
                        loading::design_from_asc_text(&remote.file_name, &remote.asc_text, None)
                            .map(|mut loaded| {
                                loaded.design.apply_imported_frosting(&remote.frosting);
                                loaded
                            });
                    match design {
                        Ok(loaded) => REMOTE_LOAD_TARGET.with(|cell| {
                            let target = cell.borrow().clone();
                            if let Some(state) = target {
                                if !ready_to_apply(
                                    ui,
                                    &state,
                                    requested_generation,
                                    entry_id,
                                    landing,
                                ) {
                                    return;
                                }
                                apply_loaded_design(
                                    ui,
                                    &state,
                                    &render_ctx,
                                    &preview_state,
                                    &solid_last_solved,
                                    LoadedDesignOutcome {
                                        loaded,
                                        printed_proportions: None,
                                        // The remote reply carries no persisted material:
                                        // the refractive index names it.
                                        preview_material: None,
                                        label: &remote.file_name,
                                        // A remote entry id and a local row id occupy
                                        // independent id spaces (`EditorState::
                                        // source_entry_id`'s own doc comment) -- never
                                        // stored here.
                                        source_entry_id: None,
                                        catalogue_url: None,
                                        landing,
                                    },
                                );
                            }
                        }),
                        Err(e) => report_load_failure(
                            ui,
                            &format!(
                                "'{}' failed to parse as a .asc cutting instructions: {e}",
                                remote.file_name
                            ),
                            entry_id,
                            landing,
                        ),
                    }
                }
                Err(e) => report_load_failure(ui, &e, entry_id, landing),
            },
        );
        return;
    }

    load_local_entry(ui, state, handles, db, entry_id, landing);
}

/// [`do_load_selected`]'s local branch. The full record (every angle row and file BLOB) and
/// its parse run on a worker over a read-only connection, like the remote branch. Only the
/// apply runs on the UI thread, gated by the solve policy in `apply_loaded_design`. The
/// edit-since check is the remote branch's, since the load is asynchronous.
fn load_local_entry(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    handles: &RenderPreviewHandles<'_>,
    db: &Arc<Mutex<Database>>,
    entry_id: i32,
    landing: Landing,
) {
    let render_ctx = Arc::clone(handles.render_ctx);
    let preview_state = Arc::clone(handles.preview_state);
    let solid_last_solved = Arc::clone(handles.solid_last_solved);
    let requested_generation = state.borrow().current_generation();
    let db = Arc::clone(db);
    let ui_weak = ui.as_weak();
    let spawned = std::thread::Builder::new()
        .name("load-selected-read".to_owned())
        .spawn(move || {
            // The entry's persisted material rides along with the record: the library shows
            // it, so the design opens carrying it (`apply_library_material`).
            let (read, preview_material) = Database::with_read_connection_for(
                crate::gui::db_path().as_deref(),
                &db,
                |database| {
                    let id = i64::from(entry_id);
                    (
                        database.get_diagram_full(id),
                        database.get_preview_material(id).ok().flatten(),
                    )
                },
            );
            let parsed = match read {
                Ok(Some(full)) => loading::design_from_full_record(&full).map(|loaded| {
                    let printed = loading::external_proportions_from_full_record(&full);
                    (full, loaded, printed)
                }),
                _ => Err("Diagram detail not found.".to_owned()),
            };
            let _ = ui_weak.upgrade_in_event_loop(move |ui| {
                let (full, loaded, printed_proportions) = match parsed {
                    Ok(parts) => parts,
                    Err(e) => {
                        // No design lands, so a stone the planner asked for has nowhere to go.
                        planned_stone::clear();
                        return report_load_failure(&ui, &e, entry_id, landing);
                    }
                };
                REMOTE_LOAD_TARGET.with(|cell| {
                    let target = cell.borrow().clone();
                    let Some(state) = target else {
                        return;
                    };
                    if !ready_to_apply(&ui, &state, requested_generation, entry_id, landing) {
                        return;
                    }
                    apply_loaded_design(
                        &ui,
                        &state,
                        &render_ctx,
                        &preview_state,
                        &solid_last_solved,
                        LoadedDesignOutcome {
                            loaded,
                            printed_proportions,
                            preview_material,
                            label: &full.title,
                            source_entry_id: Some(full.entry_id),
                            catalogue_url: Some(&full.url),
                            landing,
                        },
                    );
                });
            });
        });
    if spawned.is_err() {
        planned_stone::clear();
        show_toast(ui, "Could not start loading the design.", "error");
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

/// Runs whichever [`PendingUnsavedAction`] `pending` holds, or nothing for `None`. It is called
/// from the "Discard" handler and from the [`AfterSave::Resume`] listener, the only two ways past
/// the Save/Discard/Cancel guard. `pending` is taken by value: each arm calls a `do_*` function
/// that borrows `state` itself, so the caller must not hold that borrow.
fn run_pending_unsaved_action(
    pending: Option<PendingUnsavedAction>,
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    handles: &RenderPreviewHandles<'_>,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let RenderPreviewHandles {
        render_ctx,
        preview_state,
        solid_last_solved,
    } = *handles;
    match pending {
        Some(PendingUnsavedAction::New {
            spec,
            template_index,
        }) => {
            do_new_design_create(
                ui,
                state,
                render_ctx,
                preview_state,
                solid_last_solved,
                *spec,
                template_index,
            );
        }
        Some(PendingUnsavedAction::LoadSelected) => {
            do_load_selected(ui, state, handles, db, source, Landing::ShowEditView);
        }
        Some(PendingUnsavedAction::OpenNative) => {
            do_open_native(ui, state, render_ctx, preview_state, solid_last_solved);
        }
        None => {}
    }
}

/// The Save/Discard/Cancel unsaved-changes guard's resolution callbacks, shared by New, Load
/// Selected and Open (see [`PendingUnsavedAction`]). Only one of them can be pending at a time,
/// and Slint keeps only the last handler registered for a callback, so these are registered once,
/// from [`setup_load_selected_callback`], which also owns `db` and `source`.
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
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    // Runs when the save started by this guard's "Save" completes (see [`AfterSave::Resume`]).
    // A listener that finds another value in `after_save` leaves it alone, since only one
    // listener may consume a value (see `native_io::on_save_completed`).
    let render_ctx_listener = Arc::clone(render_ctx);
    let preview_state_listener = Arc::clone(preview_state);
    let solid_last_solved_listener = Arc::clone(solid_last_solved);
    let db_listener = Arc::clone(db);
    let source_listener = Arc::clone(source);
    native_io::on_save_completed(move |ui, state| {
        let pending = {
            let mut st = state.borrow_mut();
            match st.after_save.take() {
                Some(AfterSave::Resume(action)) => Some(action),
                other => {
                    st.after_save = other;
                    return;
                }
            }
        };
        run_pending_unsaved_action(
            pending,
            ui,
            state,
            &RenderPreviewHandles {
                render_ctx: &render_ctx_listener,
                preview_state: &preview_state_listener,
                solid_last_solved: &solid_last_solved_listener,
            },
            &db_listener,
            &source_listener,
        );
    });

    let state_save = Rc::clone(state);
    let ui_weak_save = ui.as_weak();
    ui.global::<EditorModel>().on_unsaved_dialog_save(move || {
        let Some(ui) = ui_weak_save.upgrade() else {
            return;
        };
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
    let db_discard = Arc::clone(db);
    let source_discard = Arc::clone(source);
    let ui_weak_discard = ui.as_weak();
    ui.global::<EditorModel>()
        .on_unsaved_dialog_discard(move || {
            let Some(ui) = ui_weak_discard.upgrade() else {
                return;
            };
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
                &db_discard,
                &source_discard,
            );
        });

    let state_cancel = Rc::clone(state);
    ui.global::<EditorModel>()
        .on_unsaved_dialog_cancel(move || {
            state_cancel.borrow_mut().pending_unsaved_action = None;
            // A stone the Rough Planner asked to open waited on this answer: it is no.
            planned_stone::clear();
        });
}

#[cfg(test)]
mod tests {
    use super::{
        ClickOutcome, EditorSituation, Running, click_outcome, discards_edits_since, own_row,
    };

    #[test]
    fn a_click_on_a_clean_editor_opens_the_design() {
        assert_eq!(
            click_outcome(EditorSituation::default()),
            ClickOutcome::Open
        );
    }

    #[test]
    fn unsaved_changes_hold_a_click_on_another_row_back_before_anything_else() {
        let situation = EditorSituation {
            dirty: true,
            running: Running::Action,
            file_ops_locked: true,
            selection_is_open_design: false,
        };
        assert_eq!(click_outcome(situation), ClickOutcome::HoldBack(1));
    }

    #[test]
    fn the_row_the_design_came_from_is_open_already_with_unsaved_changes() {
        let situation = EditorSituation {
            dirty: true,
            selection_is_open_design: true,
            ..EditorSituation::default()
        };
        assert_eq!(click_outcome(situation), ClickOutcome::AlreadyOpen);
    }

    #[test]
    fn the_row_the_design_came_from_is_open_already_whatever_else_holds() {
        let situation = EditorSituation {
            dirty: true,
            running: Running::Action,
            file_ops_locked: true,
            selection_is_open_design: true,
        };
        assert_eq!(click_outcome(situation), ClickOutcome::AlreadyOpen);
    }

    #[test]
    fn a_guide_lock_leaves_the_own_row_open_already() {
        let situation = EditorSituation {
            file_ops_locked: true,
            selection_is_open_design: true,
            ..EditorSituation::default()
        };
        assert_eq!(click_outcome(situation), ClickOutcome::AlreadyOpen);
    }

    #[test]
    fn a_running_solve_does_not_make_the_own_row_wait() {
        let situation = EditorSituation {
            running: Running::Solve,
            selection_is_open_design: true,
            ..EditorSituation::default()
        };
        assert_eq!(click_outcome(situation), ClickOutcome::AlreadyOpen);
    }

    #[test]
    fn a_design_is_its_own_row_only_by_its_source_entry() {
        assert!(own_row(Some(7), 7));
        assert!(!own_row(Some(7), 8), "another row of the library");
        assert!(
            !own_row(None, 7),
            "a design from a file, a remote row or New"
        );
        assert!(!own_row(None, -1), "no row selected");
    }

    #[test]
    fn a_running_action_holds_a_click_back_as_reason_two() {
        let situation = EditorSituation {
            running: Running::Action,
            file_ops_locked: true,
            ..EditorSituation::default()
        };
        assert_eq!(click_outcome(situation), ClickOutcome::HoldBack(2));
    }

    #[test]
    fn a_guide_lock_leaves_the_click_to_the_guide() {
        let situation = EditorSituation {
            file_ops_locked: true,
            running: Running::Solve,
            ..EditorSituation::default()
        };
        assert_eq!(click_outcome(situation), ClickOutcome::LeaveToGuide);
    }

    #[test]
    fn a_plain_solve_makes_a_click_wait_instead_of_holding_it_back() {
        let situation = EditorSituation {
            running: Running::Solve,
            ..EditorSituation::default()
        };
        assert_eq!(click_outcome(situation), ClickOutcome::WaitForSolve);
    }

    #[test]
    fn the_design_that_is_open_and_unchanged_is_not_loaded_again() {
        let situation = EditorSituation {
            selection_is_open_design: true,
            ..EditorSituation::default()
        };
        assert_eq!(click_outcome(situation), ClickOutcome::AlreadyOpen);
    }

    #[test]
    fn edits_since_the_decision_are_not_discarded_silently() {
        assert!(
            discards_edits_since(4, 5, true),
            "the generation moved and the design is unsaved"
        );
    }

    #[test]
    fn an_unchanged_generation_is_the_design_the_cutter_already_answered_for() {
        assert!(
            !discards_edits_since(4, 4, true),
            "a Discard that resumed the load leaves the design dirty by choice"
        );
    }

    #[test]
    fn edits_undone_back_to_the_saved_state_need_no_question() {
        assert!(!discards_edits_since(4, 6, false));
    }
}
