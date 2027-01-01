//! Opens explicitly selected catalogue entries and decides when a library click may load a design.

use crate::gui::messages::MessageKind;
use super::super::replace_question::loses_its_result;
use super::{RenderPreviewHandles, do_load_selected, messages, setup_unsaved_guard_dispatch};
use crate::{
    EditorModel, GuideModel, LibraryModel, LongJobModel, MainWindow, ViewportModel,
    bridge::{library::source::LibrarySource, render_thread::RenderContext},
    gui::{
        editor::{
            callbacks::{ask, planned_stone, replace_question},
            landing::Landing,
            native_io,
            stall_guard::stall_guard,
            state::{EditorState, PendingUnsavedAction},
            view::SolidLastSolved,
        },
        long_jobs,
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
};
use pleochroma_editor::long_jobs::LongJob;
use slint::{ComponentHandle, SharedString, Timer, TimerMode};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

/// "Load Selected": replaces the editor state with the currently selected catalogue design.
///
/// Local library: `local_read::read_local_design` reads the full record on a worker. Remote
/// library: `read_remote_entry` reads the entry's whole record off the UI thread.
///
/// The order: waiting edits are settled, the committed detail is taken, what would be lost is
/// asked about (see [`replace_question`]) and the design is loaded. Unsaved changes, a filled
/// form or a run on the design stash [`PendingUnsavedAction::LoadSelected`] and ask instead of
/// replacing anything. [`setup_unsaved_guard_dispatch`], registered here, resumes the load once
/// the answer is to go on. Everything past that point is [`do_load_selected`], run either
/// directly or as that resume.
pub(in crate::gui::editor) fn setup_load_selected_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let state = Rc::clone(state);
    setup_unsaved_guard_dispatch(
        ui,
        &state,
        render_ctx,
        preview_state,
        solid_last_solved,
        source,
    );
    install_open_selection(
        ui,
        &state,
        render_ctx,
        preview_state,
        solid_last_solved,
        source,
    );
    install_act_on_selected_design(ui, &state, source);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let source = Arc::clone(source);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_load_selected(move || {
        stall_guard("on_load_selected", || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            // Stamps the action this load was asked for with, or drops an older one.
            state.borrow_mut().after_landing.load_requested();
            // A load the person starts outlives no stone the planner left behind.
            planned_stone::load_selected_invoked();
            // The selection made just before this load is not judged afterwards.
            stop_pending_selection(&ui);
            let Some(target) = crate::gui::library::detail::target::CommittedDetail::capture(&ui)
            else {
                let requested = ui.global::<LibraryModel>().get_requested_entry_id();
                show_toast(&ui, messages::no_target_text(requested), MessageKind::Error);
                return;
            };

            let dirty = state.borrow().is_dirty();
            if let Some(question) = replace_question(
                &ui,
                dirty,
                "Loading another design will discard the current one's unsaved changes.",
            ) {
                let requested_source = source
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                let mut editor = state.borrow_mut();
                editor.begin_load_request(&ui);
                editor.pending_unsaved_action = Some(PendingUnsavedAction::LoadSelected {
                    target,
                    source: requested_source,
                });
                drop(editor);
                ask(&ui, question);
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
                &source,
                Landing::ShowEditView,
            );
        });
    });
}

/// "Print / PDF", "Start Cut Mode" and "Open in Design" of the Cutting Instructions tab while it
/// lists the selected library design and the editor holds another one.
///
/// The actions work on the editor's design, so the listed design is made the editor's first: Load
/// Selected, with its question about unsaved changes, and the action runs once that design has
/// landed ([`crate::gui::editor::landing::AfterLandingState`], kept in the window's editor state). When the editor holds the selected
/// row already, the action runs at once.
fn install_act_on_selected_design(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    use crate::gui::editor::landing::AfterLanding;
    let state = Rc::clone(state);
    let source = Arc::clone(source);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_act_on_selected_design(move |code| {
            let (Some(ui), Some(action)) = (ui_weak.upgrade(), AfterLanding::from_code(code))
            else {
                return;
            };
            let selected = i64::from(ui.global::<LibraryModel>().get_selected_entry_id());
            if selected < 0 {
                return;
            }
            let local = source
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .worker()
                .is_none();
            if local && editor_holds_row(selected) {
                crate::gui::editor::landing::run_action(&ui, action);
                return;
            }
            state
                .borrow_mut()
                .after_landing
                .ask(action, selected);
            // The load's handler stamps the action with its request token (no borrow is held here).
            ui.global::<EditorModel>().invoke_load_selected();
            state.borrow_mut().after_landing.end_ask();
        });
}

/// `ViewportModel.view_only_reason` while the open design has unsaved changes.
pub(super) const REASON_UNSAVED_CHANGES: i32 = 1;
/// `ViewportModel.view_only_reason` while a long run on the design is going.
const REASON_ACTION_RUNNING: i32 = 2;
/// `ViewportModel.view_only_reason` for a design the loader could not open.
pub(super) const REASON_CANNOT_OPEN: i32 = 3;

/// `ViewportModel.view_only_reason` when nothing holds the row back and the open design is still
/// another one.
const REASON_NOT_OPENED: i32 = 5;

/// How long a click waits for a plain Solve before the line says that an action runs. The click
/// stays waiting after that.
const SOLVE_LINE_DELAY: Duration = Duration::from_secs(5);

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
    /// A long run on the design is going (also while a Solve runs).
    Action,
}

/// What the running jobs mean for a click: a long run on the design holds it back, a Solve
/// makes it wait, and the helpers, the library batches, an import and the rough plan do not
/// hold it up.
fn running_of(jobs: &[LongJob]) -> Running {
    if jobs.iter().any(|&job| loses_its_result(job)) {
        Running::Action
    } else if jobs.contains(&LongJob::Solve) {
        Running::Solve
    } else {
        Running::Nothing
    }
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

/// What a second look at a held row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    /// Leave the line as it is.
    Keep,
    /// Open the design for editing: the click that waited for a Solve gets its row.
    Open,
    /// Say this reason in the line.
    Show(i32),
    /// Take the line away.
    Clear,
}

/// The second look at a held row: `reason` is what the line says now, `waits_for_solve` whether
/// a click waits for a Solve, `outcome` what a click would do now.
///
/// A row that waits is opened when nothing stands in its way. A row that was held is never
/// opened by itself: the open design may hold a result or undone steps that it would throw away.
const fn look_again(reason: i32, waits_for_solve: bool, outcome: ClickOutcome) -> Look {
    if waits_for_solve {
        return match outcome {
            ClickOutcome::Open => Look::Open,
            ClickOutcome::WaitForSolve => Look::Keep,
            ClickOutcome::HoldBack(held) => Look::Show(held),
            ClickOutcome::LeaveToGuide | ClickOutcome::AlreadyOpen => Look::Clear,
        };
    }
    if !is_judged_again(reason) {
        return Look::Keep;
    }
    let shown = match outcome {
        ClickOutcome::HoldBack(held) => held,
        ClickOutcome::AlreadyOpen => return Look::Clear,
        ClickOutcome::Open | ClickOutcome::WaitForSolve | ClickOutcome::LeaveToGuide => {
            REASON_NOT_OPENED
        }
    };
    if shown == reason {
        Look::Keep
    } else {
        Look::Show(shown)
    }
}

/// Whether a line with this reason can stop being true while it stands.
const fn is_judged_again(reason: i32) -> bool {
    matches!(
        reason,
        REASON_UNSAVED_CHANGES | REASON_ACTION_RUNNING | REASON_NOT_OPENED
    )
}

/// Opens the selected library row for editing, when nothing can be lost by it.
type OpenSelection = Rc<dyn Fn(&MainWindow)>;
/// The editor as a click finds it now; `None` while it cannot be read.
type SituationNow = Rc<dyn Fn(&MainWindow) -> Option<EditorSituation>>;
/// Whether the editor's design was loaded from the local library row with this id.
type HoldsRow = Rc<dyn Fn(i64) -> bool>;

crate::gui::window_local::window_local! {
    /// Opens the selected row for editing, over weak handles to the editor (set by
    /// [`install_open_selection`]); `None` before that.
    static OPEN_SELECTION: Option<OpenSelection>, holds: |_| false;

    /// Whether the editor's design was loaded from a local library row, over weak handles to the
    /// editor (set by [`install_open_selection`]); `None` before that.
    static HOLDS_ROW: Option<HoldsRow>, holds: |_| false;

    /// What a click would find now, over weak handles to the editor (set by
    /// [`install_open_selection`]); `None` before that.
    static SITUATION: Option<SituationNow>, holds: |_| false;

    /// The timer that writes the line when a click waits long for a Solve.
    static SOLVE_RETRY: Timer, holds: |_| false;

    /// Whether a click waits for a Solve to end.
    static SOLVE_WAITS: bool, holds: |_| false;
}

/// Registers what [`open_selection_if_safe`] needs.
///
/// The handles of [`setup_load_selected_callback`] are held weakly, so the thread-local does not
/// keep a closed window's editor alive. A held row is looked at again when a long job starts or
/// ends and when a Save lands.
fn install_open_selection(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let state_weak = Rc::downgrade(state);
    let render_ctx_weak = Arc::downgrade(render_ctx);
    let preview_state_weak = Arc::downgrade(preview_state);
    let solid_last_solved_weak = Arc::downgrade(solid_last_solved);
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
        // row's planes then claim the picture.
        let Ok(st) = state.try_borrow() else {
            return false;
        };
        local && own_row(st.source_entry_id, entry_id)
    });
    HOLDS_ROW.set(Some(holds));
    let now_state = Rc::downgrade(state);
    let now_source = Arc::downgrade(source);
    let situation: SituationNow = Rc::new(move |ui: &MainWindow| -> Option<EditorSituation> {
        let (state, source) = (now_state.upgrade()?, now_source.upgrade()?);
        if state.try_borrow().is_err() {
            return None;
        }
        Some(situation_of(ui, &state, &source))
    });
    SITUATION.set(Some(situation));
    let open: OpenSelection = Rc::new(move |ui: &MainWindow| {
        let (
            Some(state),
            Some(render_ctx),
            Some(preview_state),
            Some(solid_last_solved),
            Some(source),
        ) = (
            state_weak.upgrade(),
            render_ctx_weak.upgrade(),
            preview_state_weak.upgrade(),
            solid_last_solved_weak.upgrade(),
            source_weak.upgrade(),
        )
        else {
            return;
        };
        // The full step: this is about to replace the design, and typed text left behind would
        // go with it.
        if !crate::gui::editor::drain_pending_edits(ui) {
            return;
        }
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
    OPEN_SELECTION.set(Some(open));
    let moved_ui = ui.as_weak();
    ui.global::<LongJobModel>().on_moved(move || {
        if let Some(ui) = moved_ui.upgrade() {
            look_at_held_row(&ui);
        }
    });
    // A saved design has nothing left that a click could lose.
    native_io::on_save_completed(|ui, _state, _action| look_at_held_row(ui));
}

/// Judges a held row again, after a long job started or ended, the design moved or a Save
/// landed.
///
/// Does nothing while no line that can stop being true is up and no click waits, and while the
/// editor cannot be read.
pub(in crate::gui) fn look_at_held_row(ui: &MainWindow) {
    let reason = ui.global::<ViewportModel>().get_view_only_reason();
    let waits = SOLVE_WAITS.with(|waits| *waits);
    if !waits && !is_judged_again(reason) {
        return;
    }
    let Some(situation) = SITUATION.with(Clone::clone).and_then(|now| now(ui)) else {
        return;
    };
    match look_again(reason, waits, click_outcome(situation)) {
        Look::Keep => {}
        Look::Open => try_open_selection(ui),
        Look::Show(reason) => set_view_only(ui, reason, ""),
        Look::Clear => clear_view_only(ui),
    }
}

/// The editor as a click on the selected library row finds it.
fn situation_of(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    source: &Arc<Mutex<LibrarySource>>,
) -> EditorSituation {
    let selected = i64::from(ui.global::<LibraryModel>().get_selected_entry_id());
    let local = source
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .worker()
        .is_none();
    let st = state.borrow();
    let running = running_of(&long_jobs::running());
    EditorSituation {
        dirty: st.is_dirty() || crate::gui::editor::unapplied_form(ui).is_some(),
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

/// Shows the library row view-only for `reason`, with the loader's `text` for reason 3. A click
/// that waits for a Solve is given up.
pub(super) fn set_view_only(ui: &MainWindow, reason: i32, text: &str) {
    stop_solve_retry();
    write_line(ui, reason, text);
}

/// Writes the line, and leaves a waiting click waiting.
fn write_line(ui: &MainWindow, reason: i32, text: &str) {
    let viewport = ui.global::<ViewportModel>();
    viewport.set_view_only_reason(reason);
    viewport.set_view_only_text(SharedString::from(text));
}

/// Ends the reasons a click set (1 to 3 and 5) and gives a waiting click up. A render job's view
/// (4) keeps its own.
fn clear_view_only(ui: &MainWindow) {
    stop_solve_retry();
    let reason = ui.global::<ViewportModel>().get_view_only_reason();
    if (REASON_UNSAVED_CHANGES..=REASON_CANNOT_OPEN).contains(&reason)
        || reason == REASON_NOT_OPENED
    {
        write_line(ui, 0, "");
    }
}

/// Lets a click that met a running Solve wait for its end, which [`look_at_held_row`] sees.
///
/// The line says that an action runs only when the Solve takes long; the click waits on.
fn wait_for_solve(ui: &MainWindow) {
    if SOLVE_WAITS.with(|waits| *waits) {
        return;
    }
    SOLVE_WAITS.set(true);
    let ui_weak = ui.as_weak();
    SOLVE_RETRY.with(|timer| {
        timer.start(TimerMode::SingleShot, SOLVE_LINE_DELAY, move || {
            if SOLVE_WAITS.with(|waits| *waits)
                && let Some(ui) = ui_weak.upgrade()
            {
                write_line(&ui, REASON_ACTION_RUNNING, "");
            }
        });
    });
}

/// Asks the registered opener whether to open the selected row, and opens it when so.
fn try_open_selection(ui: &MainWindow) {
    if ui.global::<LibraryModel>().get_selected_entry_id() < 0 {
        return;
    }
    let open = OPEN_SELECTION.with(Clone::clone);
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
/// can say why: the open design has unsaved changes (1), a long run on the design
/// is going (2), a guide step locks file actions (no reason: the guide decides), a plain Solve runs
/// (the click waits for it, however long it takes). A held row is judged again later
/// ([`look_at_held_row`]); when nothing holds it any more the line says so (5). Otherwise the load starts as Load Selected does, with
/// [`Landing::FromSelection`], so neither the place nor the open tab changes. It never asks the
/// Save / Discard / Cancel question: a design with unsaved changes is held back instead.
pub(in crate::gui) fn open_selection_if_safe(ui: &MainWindow) {
    stop_solve_retry();
    try_open_selection(ui);
}

/// Gives up the wait of a click that met a running Solve.
pub(in crate::gui::editor) fn stop_solve_retry() {
    SOLVE_RETRY.with(Timer::stop);
    SOLVE_WAITS.set(false);
}

/// An explicit load (Load Selected, or any load that lands with [`Landing::ShowEditView`]) is the
/// person's own answer about which design to open: a selection that has not rested yet and a click
/// that waits for a Solve are not judged afterwards. Judged late, the selection made just before
/// the load (the Rough Planner's "Open in Editor" selects the row and loads it) would be held back
/// against the unsaved changes the load itself brings.
pub(super) fn stop_pending_selection(ui: &MainWindow) {
    crate::gui::library::diagram_list::cancel_open_for_editing(ui);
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
    let holds = HOLDS_ROW.with(Clone::clone);
    holds.is_some_and(|holds| holds(entry_id))
}

#[cfg(test)]
mod tests;
