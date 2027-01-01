//! Deciding whether an edit is auto-solved after a debounce or skipped, what that solve
//! takes of the open design, and recording/reading the design's last measured solve time.

use super::{
    dispatch::dispatch_background_solve,
    run,
    runtime::{self, RUNTIME},
};
use crate::{
    EditorModel, MainWindow, SolverState, bridge::render_thread::RenderContext,
    gui::editor::state::EditorState,
};
use pleochroma_cut_core::Design;
use pleochroma_editor::solve_policy::AUTO_SOLVE_DEBOUNCE;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

// The pure policy (auto-solve eligibility and its "off for this design" note) lives in `pleochroma_editor::solve_policy`, shared with the web app.
pub(super) use pleochroma_editor::solve_policy::{auto_solve_off_note, should_schedule_auto_solve};

/// Records a just-completed solve's wall time as this design's new estimate for
/// [`should_schedule_auto_solve`]'s next decision.
pub(super) fn record_solve_duration(elapsed: Duration) {
    RUNTIME.with_mut(|rt| rt.of_design.last_solve = Some(elapsed));
}

/// The loaded design's last measured solve time, if any. Replacing the design wholesale
/// clears it, via [`reset_for_new_design`].
#[must_use]
pub(super) fn last_solve() -> Option<Duration> {
    RUNTIME.with(|rt| rt.of_design.last_solve)
}

/// What a dispatch solves: the open design as it was when this was made.
pub(in crate::gui::editor) struct LiveDesign {
    /// The one copy of the design; the solve, the caches and the preview share it.
    pub(in crate::gui::editor) design: Arc<Design>,
    /// The live generation counter of the editor.
    pub(in crate::gui::editor) generation: Arc<AtomicU64>,
    /// The generation `design` was copied at.
    pub(in crate::gui::editor) started_generation: u64,
    /// The cutter asked for this solve; `false` for the automatic one after an edit.
    pub(in crate::gui::editor) asked_for: bool,
}

impl LiveDesign {
    /// The design `state` has open now. The one place that copies it for a solve.
    #[must_use]
    pub(in crate::gui::editor) fn of(state: &EditorState) -> Self {
        Self {
            design: Arc::new(state.design.clone()),
            generation: Arc::clone(&state.generation),
            started_generation: state.generation.load(Ordering::Relaxed),
            asked_for: false,
        }
    }
}

/// The open design and its generation now; `None` while a callback holds the state.
pub(in crate::gui::editor) fn live_request(state: &RefCell<EditorState>) -> Option<LiveDesign> {
    state.try_borrow().ok().map(|state| LiveDesign::of(&state))
}

/// Replaces the solve wiring's state when `EditorState` is replaced wholesale (New, Load
/// Selected, Open): the solve of the design before is retired in the same turn
/// ([`run::retire_solve`]), then [`forget_design`] drops what was known of it.
pub(in crate::gui::editor) fn reset_for_new_design(ui: &MainWindow, generation: u64) {
    run::retire_solve(ui);
    forget_design(generation);
}

/// Forgets everything remembered of the design before ([`runtime::start_design`]).
/// `generation` is passed to the solid preview as a floor, so a frame queued for the old
/// design is not applied.
pub(super) fn forget_design(generation: u64) {
    if let Some(preview_state) = super::runtime::preview_state() {
        preview_state.bump_generation_floor(generation);
    }
    // Nothing picked on the replaced design's stone may act on the new one.
    crate::gui::solid_preview::facet_selection::forget_document();
    RUNTIME.with_mut(runtime::start_design);
}

/// Whether the design just loaded wholesale still waits to be framed in the picture (set by
/// [`reset_for_new_design`], cleared by [`clear_frame_pending`]): the first result of its
/// solve frames it when the cutter has not zoomed.
#[must_use]
pub(in crate::gui::editor) fn frame_pending() -> bool {
    RUNTIME.with(|rt| rt.of_design.frame_pending)
}

/// The new design has been framed (or the cutter's own zoom was kept): later results of the
/// same design leave the camera alone.
pub(super) fn clear_frame_pending() {
    RUNTIME.with_mut(|rt| rt.of_design.frame_pending = false);
}

/// Whether a solid-preview frame may push the design's solve status (the strip's
/// "Solved", the tier table's masts, the warnings, the yield figures) given the
/// Auto-Solve budget and the status the design shows right now.
///
/// With Auto-Solve Off (`budget_ms <= 0`) only pressing Solve (or New/Load/Open, which
/// solve through `view::refresh_all`) may mark the design solved: a design the last edit
/// left `"stale"` stays "Not solved" even though the preview worker re-solved it for
/// the picture. Every other budget, and every other state, is unchanged: a design that
/// shows "solved"/"failed"/"solving" already got there through a real solve.
#[must_use]
pub(in crate::gui::editor) fn preview_frame_may_push_status(
    budget_ms: i32,
    solve_state: SolverState,
) -> bool {
    !(budget_ms <= 0 && solve_state == SolverState::Stale)
}

/// [`preview_frame_may_push_status`] for the live `EditorModel`: the gate
/// `editor::apply_matching_preview_frame` applies before it pushes a frame's status.
#[must_use]
pub(in crate::gui::editor) fn preview_may_push_status(ui: &MainWindow) -> bool {
    let model = ui.global::<EditorModel>();
    preview_frame_may_push_status(
        model.get_auto_solve_budget_ms(),
        model.get_solve_state(),
    )
}

/// Drops the armed debounce timer of an earlier eligible edit once the policy turned
/// ineligible, so it cannot launch a solve the policy no longer allows.
pub(super) fn disarm_debounce() {
    RUNTIME.with_mut(|rt| rt.of_design.debounce = None);
}

/// Whether the policy (the live budget in ms and this design's last solve time) still allows an
/// auto-solve: the one rule `on_edit` and the debounce timer both ask.
#[must_use]
fn auto_solve_allowed(budget_ms: i32, last_solve: Option<Duration>) -> bool {
    // Harness seam: the policy of a design too slow to auto-solve, without timing one.
    #[cfg(feature = "ui-harness")]
    if crate::harness_support::auto_solve_held_off() {
        return false;
    }
    let budget = Duration::from_millis(u64::try_from(budget_ms).unwrap_or(0));
    should_schedule_auto_solve(last_solve, budget)
}

/// The budget setting changed: when the policy no longer allows an auto-solve, the armed
/// debounce timer of an earlier edit goes, so no edit has to follow to disarm it. A running
/// solve stays: the cutter or an edit that was allowed started it, and Cancel is there.
pub(in crate::gui::editor) fn on_policy_change(budget_ms: i32) {
    if !auto_solve_allowed(budget_ms, last_solve()) {
        disarm_debounce();
    }
}

/// What a fired debounce leads to.
pub(super) enum Fired {
    /// Solve this design.
    Dispatch(LiveDesign),
    /// The state is held: fire once more.
    Again,
    /// The policy forbids an auto-solve now.
    Off,
}

/// What a fired debounce does: nothing when the policy forbids it now, once more when the state
/// is held (`live` answers `None`), else the solve of the design that is open now.
pub(super) fn debounce_fired(
    budget_ms: i32,
    last_solve: Option<Duration>,
    live: impl FnOnce() -> Option<LiveDesign>,
) -> Fired {
    if !auto_solve_allowed(budget_ms, last_solve) {
        return Fired::Off;
    }
    live().map_or(Fired::Again, Fired::Dispatch)
}

/// The body of the debounce timer. Without an editor state the window is going.
fn run_debounced(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let Some(state) = runtime::editor_state() else {
        disarm_debounce();
        return;
    };
    // The budget is read here: it may have changed since the edit.
    let budget_ms = ui.global::<EditorModel>().get_auto_solve_budget_ms();
    match debounce_fired(budget_ms, last_solve(), || live_request(&state)) {
        Fired::Dispatch(live) => dispatch_background_solve(ui, render_ctx, live),
        Fired::Again => arm_debounce(ui, render_ctx),
        Fired::Off => disarm_debounce(),
    }
}

/// Starts the debounce timer, replacing an armed one. It holds no design: the one open when
/// it fires is the one to solve.
pub(super) fn arm_debounce(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let ui_weak = ui.as_weak();
    let render_ctx = Arc::clone(render_ctx);
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::SingleShot,
        AUTO_SOLVE_DEBOUNCE,
        move || {
            if let Some(ui) = ui_weak.upgrade() {
                run_debounced(&ui, &render_ctx);
            }
        },
    );
    RUNTIME.with_mut(|rt| rt.of_design.debounce = Some(timer));
}

/// Called at the end of `super::super::view::refresh_editor_panel_stale` -- every edit
/// callback's stale-refresh path calls that function with a fixed, already-established
/// signature, so this hook reads everything it needs (the budget property, `state`'s
/// design/generation) rather than asking for new parameters. See
/// [`should_schedule_auto_solve`] for the eligibility rule.
pub(in crate::gui::editor) fn on_edit(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &EditorState,
) {
    // A solve of the stone before this edit can never be shown. This holds with Auto-Solve
    // off too.
    run::retire_obsolete(ui, state.current_generation());

    let budget_ms =
        u64::try_from(ui.global::<EditorModel>().get_auto_solve_budget_ms()).unwrap_or(0);
    let budget = Duration::from_millis(budget_ms);
    let last_solve = last_solve();

    if !auto_solve_allowed(
        ui.global::<EditorModel>().get_auto_solve_budget_ms(),
        last_solve,
    ) {
        // Only worth a dedicated note when THIS design is the reason (its own last
        // solve exceeded a real, nonzero budget) -- a `0` budget is a deliberate,
        // global "auto-solve off" choice that the ordinary stale banner already
        // covers without needing an extra explanation.
        if !budget.is_zero()
            && let Some(last) = last_solve
        {
            ui.global::<EditorModel>()
                .set_status_text(auto_solve_off_note(last, budget).into());
            ui.global::<EditorModel>().set_status_is_problem(true);
        }
        // An armed debounce names an older design and must not fire once auto-solve is not
        // eligible. The next eligible edit arms a fresh one.
        disarm_debounce();
        return;
    }

    arm_debounce(ui, render_ctx);
}
