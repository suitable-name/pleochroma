//! Optimize's completion handler, its "Cancel"/"Apply" buttons, and the
//! before/after "Preview" toggle for a pending (not yet applied) result.

use super::{OPTIMIZE_RUN, delivery::Delivery, optimize_run::LandedOptimize, run_slot::RunSlot};
use crate::{
    EditorModel, MainWindow, OptimizeModel, OptimizeRunState,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            auto_solve,
            baseline::{self, Origin},
            optimize_panel::{self, FinishedRun},
            optimize_solve::{OptimizeRunOutcome, SearchedRun},
            state::EditorState,
            stone_preview::{self, PreviewRequest},
            trials::{self, TrialOrigin},
            view::{refresh_all_now, try_build_optimize_preview_design},
        },
        keyboard_home, long_jobs,
        messages::MessageKind,
        show_toast,
        solid_preview::cut_slider,
        tutorial_events::raise,
    },
};
use pleochroma_cut_core::{Design, DesignSolveError, OptimizeOutcome};
use pleochroma_editor::{
    HistoryDesignId, ResultBasis, edit_intent::DRAIN_INTERVAL,
    guide::{InspectorTab, OptimizeView, solving_events::optimize_run_event},
    optimize_view::{
        RunEnding, applied_message, applied_status, optimize_run_status, run_ending, run_message,
        run_status,
    },
    stone_preview::PreviewOwner,
};
use slint::ComponentHandle;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex},
};

/// Where the cutter is when an Optimize run lands, for [`landing_shows_optimize_tab`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LandingPlace {
    /// The Design place is the page on screen.
    edit_view_showing: bool,
    /// The inspector is folded to its header.
    inspector_collapsed: bool,
    /// The inspector's tab (`EditorModel.inspector_tab`).
    inspector_tab: i32,
    /// A text field of the Design place has the keyboard focus.
    text_focus: bool,
}

/// Whether a run that landed with something to apply puts the inspector on the Optimize tab.
///
/// A run takes a while, and the cutter may have gone on to other work. The tab is switched
/// only where that replaces nothing in use: the Design place is not on screen (the tab is ready
/// on return), the inspector is folded, or the Optimize tab is the open one already. It is
/// never switched while a text field has the focus: a value is being typed. The toast reports
/// the result in every case.
#[must_use]
const fn landing_shows_optimize_tab(place: LandingPlace) -> bool {
    !place.text_focus
        && (!place.edit_view_showing
            || place.inspector_collapsed
            || place.inspector_tab == InspectorTab::Optimize.index())
}

/// Puts the inspector on the Optimize tab's Search view, where the candidates and Apply are,
/// when [`landing_shows_optimize_tab`] allows it. The page and the pane are left alone: a run
/// that lands does not move the cutter.
fn show_landed_result(ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let place = LandingPlace {
        edit_view_showing: crate::gui::commands::edit_view_showing(ui),
        inspector_collapsed: editor.get_inspector_collapsed(),
        inspector_tab: editor.get_inspector_tab(),
        text_focus: keyboard_home::typing(keyboard_home::holder(ui.window())),
    };
    if landing_shows_optimize_tab(place) {
        editor.set_inspector_tab(InspectorTab::Optimize.index());
        editor.set_inspector_collapsed(false);
        crate::gui::commands::show_optimize_view(ui, OptimizeView::Search);
    }
}

/// The completion handler for [`super::optimize_run::setup_optimize_callback`]'s run.
///
/// It is split out to keep that callback under clippy's function-length lint. It runs only for a
/// run the window waited for, with the design still the same document (`delivery::land`), which
/// has ended the job. `landed.pending_optimize` is set here (by `optimize_panel::show_run`) to
/// the best candidate, outdated or not, or left empty when the run failed or found none.
///
/// `before_score` and `after_score` are both at `ObjectiveFidelity::Full`, while the search
/// compares candidates at `Fast`. So `after_score >= before_score` (both internal losses, lower
/// is better; the screen shows `100 - loss`) is a real regression. It is reported as a problem,
/// not as the success summary, since the per-tier table alone would read as success. Apply stays
/// available: a worse full-fidelity score is a warning, not a ban.
///
/// A non-stale outcome also toasts, so completion is visible when the Optimize tab is closed. If
/// a result is waiting for Apply, the inspector is put on the Optimize tab's Search view, unless
/// that would replace what the cutter is using ([`landing_shows_optimize_tab`]). A stale result
/// gets its own toast instead (see the `stale` branch below).
pub(super) fn handle_optimize_outcome(
    ui: &MainWindow,
    outcome: OptimizeRunOutcome,
    delivery: Delivery,
    landed: &LandedOptimize,
) {
    // Cleared on every path, or the progress readout would stay stuck mid-run, and the next
    // run's Cancel would be ignored.
    ui.global::<EditorModel>().set_optimize_cancelling(false);
    ui.global::<OptimizeModel>().set_progress(0.0);
    // For a current run, whether it left something to apply; `None` without a current result.
    let landed_current = match outcome {
        OptimizeRunOutcome::CancelledBeforeResult => {
            // Cancel stopped the run before the search produced any result (during the baseline
            // solve or scoring): like Deep Solve's cancel, the status says so and no error is
            // shown.
            optimize_panel::set_run_status(ui, OptimizeRunState::Stopped, "Optimize cancelled.");
            None
        }
        OptimizeRunOutcome::Panicked { message } => {
            tell_problem(ui, &format!("Optimize stopped unexpectedly: {message}."));
            None
        }
        OptimizeRunOutcome::Refused { message } => {
            // An unusable material or unusable settings: the editor's own sentence says what to
            // do. No other material was rated in its place.
            tell_problem(ui, &format!("Optimize cannot start: {message}"));
            None
        }
        OptimizeRunOutcome::NotStarted { sentence } => {
            tell_problem(ui, &sentence);
            None
        }
        OptimizeRunOutcome::Failed { error } => {
            tell_problem(ui, &failed_text(&error));
            None
        }
        OptimizeRunOutcome::Completed { run } | OptimizeRunOutcome::Cancelled { run } => {
            show_search_result(ui, run, delivery, landed)
        }
    };
    push_landed_state(ui);
    // After the state is written, so a lesson that hears of the end finds the button right.
    // The Optimize tab is prepared when there is something to apply, but never swapped in
    // under a cutter who moved on to other work (`landing_shows_optimize_tab`).
    if let Some(can_apply) = landed_current {
        landed_effects(
            can_apply,
            || show_landed_result(ui),
            |event| raise(ui, event),
        );
    }
}

/// Says why a run ended without a result, in the status line and in a toast.
fn tell_problem(ui: &MainWindow, status: &str) {
    optimize_panel::set_run_status(ui, OptimizeRunState::Failed, status);
    show_toast(ui, status, MessageKind::Error);
}

/// The status and toast of a run that failed: the error's own words, which name their own
/// remedy, with one full stop.
#[must_use]
fn failed_text(error: &DesignSolveError) -> String {
    format!(
        "Optimize failed: {}.",
        error.to_string().trim_end_matches('.')
    )
}

/// Writes what the stored run and the pending outcome mean for the open design, after a run
/// ended.
fn push_landed_state(ui: &MainWindow) {
    let Some(state) = auto_solve::editor_state() else {
        tracing::warn!("Optimize ended with no editor state installed");
        return;
    };
    optimize_panel::push_result_state(ui, &state.borrow());
}

/// Shows what a search found, complete or cut short by Cancel: the status line, the candidate
/// rows and the toast. The arguments are those of [`handle_optimize_outcome`].
///
/// Returns whether a current run has something to apply, `None` for an outdated one.
fn show_search_result(
    ui: &MainWindow,
    run: SearchedRun,
    delivery: Delivery,
    landed: &LandedOptimize,
) -> Option<bool> {
    let SearchedRun { result, lanes } = run;
    // The result of an edited design describes it a few edits ago: shown for reference, with
    // Apply disabled until an Undo returns to that design.
    let stale = delivery == Delivery::EditedSince;
    let design = &landed.start.design;
    let elapsed_secs = landed.elapsed_secs;
    // A candidate gains only if its full-fidelity score is below the start's, so a tie does
    // not.
    let best_gains = result
        .candidates
        .first()
        .is_some_and(|best| best.score < result.outcome.before_score);
    let ending = run_ending(
        result.outcome.cancelled,
        !result.candidates.is_empty(),
        best_gains,
    );
    let status = run_status(
        ending,
        &optimize_run_status(&result, design, Some(elapsed_secs)),
    );
    optimize_panel::set_run_status(ui, optimize_panel::state_of(ending), &status);
    // Before the rows are shown: showing them starts the pattern measurement, whose own message
    // (a thread that did not start) must not be replaced by this one.
    show_landing_toast(ui, &status, stale, ending);
    // The candidate rows, the best candidate picked, its result and change tables (which tiers
    // Optimize wants to move, so a cutter can read the proposal before deciding whether to
    // apply it) and `pending_optimize`.
    let picked = optimize_panel::show_run(
        ui,
        &landed.pending_optimize,
        FinishedRun {
            result,
            design: Arc::clone(design),
            basis: landed.provenance.basis.clone(),
            stale,
            elapsed_secs,
            lanes,
            pattern_term: landed.start.pattern_term,
            custom_materials: Arc::clone(&landed.start.custom_materials),
        },
    );
    (!stale).then(|| picked.is_some())
}

/// The toast of a landed search. Always one, so completion is noticed wherever the cutter is.
fn show_landing_toast(ui: &MainWindow, status: &str, stale: bool, ending: RunEnding) {
    if stale {
        show_toast(
            ui,
            "The design changed while Optimize was running -- its result is \
             shown for reference but can no longer be applied. Run \
             Optimize again on the current design.",
            MessageKind::Info,
        );
    } else {
        show_toast(
            ui,
            &run_message(ending, status),
            if ending == RunEnding::Found {
                MessageKind::Success
            } else {
                MessageKind::Info
            },
        );
    }
}

/// What Apply says once the design is changed: the status names the applied candidate, which
/// is no problem any more, and a toast counts the changed tiers.
fn tell_applied(ui: &MainWindow, place: Option<(usize, usize)>, tiers: usize) {
    optimize_panel::set_run_status(ui, OptimizeRunState::Found, &applied_status(place, tiers));
    show_toast(ui, &applied_message(tiers), MessageKind::Success);
}

/// What a current run that landed does besides its status and toast: with something to
/// apply it shows the result and raises the lesson event. The lesson's next steps read and
/// apply a result, so a run with nothing to apply does neither.
fn landed_effects(can_apply: bool, show: impl FnOnce(), raise_event: impl FnOnce(&'static str)) {
    if can_apply {
        show();
    }
    if let Some(event) = optimize_run_event(can_apply) {
        raise_event(event);
    }
}

/// "Cancel", shown only while an Optimize run is in progress. See [`cancel_optimize`].
pub(in crate::gui::editor) fn setup_optimize_cancel_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
) {
    let state = Rc::clone(state);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_optimize_cancel(move || {
        if let Some(ui) = ui_weak.upgrade() {
            cancel_optimize(&ui, &state);
        }
    });
}

/// Cancels the Optimize run the window waits for, and says so at once; does nothing without a
/// run or when the run was told already. See
/// [`crate::gui::editor::optimize_solve::OptimizeSolveHandle::cancel`] for what it stops.
///
/// The job's ticket stays, so the running flag does too: the worker's own report still carries
/// the partial result and is what ends the run, after the evaluation it is in. Clearing the
/// flag early would let a second search start while the first is still finishing.
///
/// The tab's button, the status-strip chip and the palette command run this.
pub(super) fn cancel_optimize(ui: &MainWindow, state: &Rc<RefCell<EditorState>>) {
    let Some(run) = OPTIMIZE_RUN.with(RunSlot::run) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    if editor.get_optimize_cancelling() {
        return;
    }
    if let Some(handle) = state.borrow().optimize.as_ref() {
        handle.cancel();
    }
    editor.set_optimize_cancelling(true);
    optimize_panel::set_run_status(
        ui,
        OptimizeRunState::Running,
        "Cancelling. Optimize finishes the try it is in.",
    );
    long_jobs::stopping(run);
}

/// "Apply", enabled only while `EditorState::pending_optimize` holds a result for the open
/// design.
/// It commits the held [`pleochroma_cut_core::OptimizeOutcome`] through `optimize_panel::apply_pending` as one undo
/// step (the candidate's angles and masts, plus the tiers that follow a relation). It is the
/// only place an Optimize result becomes an edit.
///
/// The design is checked again here as a second guard, so a stale tier index is never read
/// against a design it does not describe.
///
/// `pending_optimize` is peeked, not taken, and consumed only after the apply succeeds. Taking
/// it first would lose the result for good after a late Apply click, while the rows stay on
/// screen. A failed Apply changes nothing and keeps the result, so the cutter can pick another
/// candidate or remove what stands in the way, and press Apply again.
pub(in crate::gui::editor) fn setup_optimize_apply_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_optimize_apply(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        let mut st = state.borrow_mut();
        let snapshot = st
            .pending_optimize
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let Some((outcome, basis)) = snapshot else {
            return;
        };
        if !basis.describes(&st.current_design_id()) {
            optimize_panel::push_result_state(&ui, &st);
            // Amber ("warning"), not "error": nothing failed. The design moved on
            // before this result could be trusted.
            show_toast(
                &ui,
                "This result was made for the design before your last change, so it was not \
                 applied. Undo the change, or run Optimize again.",
                MessageKind::Warning,
            );
            return;
        }
        // The design as it is before the apply, kept as a trial once the apply went through.
        let before = trials::hold(
            &st,
            TrialOrigin::BeforeOptimize,
            Some("Before Optimize".to_owned()),
        );
        // The picked candidate: angles and masts in one undo step, with the tiers that
        // follow a relation moved along.
        match optimize_panel::apply_pending(&mut st, &outcome) {
            Ok(applied) => {
                // The design before, then the candidate now (its figures arrive with the strip's
                // next score).
                trials::record_held(&ui, &st, before);
                trials::record_after_apply(&ui, &st, TrialOrigin::OptimizeCandidate);
                // Only consumed now that the apply actually went through.
                *st.pending_optimize
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                // The candidate list described the design before this apply. The place of the
                // applied candidate in it is read before it goes.
                let place = optimize_panel::picked_place();
                optimize_panel::clear_results(&ui);
                optimize_panel::push_result_state(&ui, &st);
                // The applied design is the new Baseline, so hand-tuning starts from the result.
                baseline::install(Origin::Optimize, &st);
                // `refresh_all_now` dispatches a real solve, so the table and viewport read
                // solved once it lands. A plain panel refresh would show "Not solved" with "-"
                // masts, as if the commit were still pending.
                drop(st);
                refresh_all_now(&ui, &render_ctx, &state, false);
                tell_applied(&ui, place, applied);
            }
            Err(e) => show_toast(&ui, &e, MessageKind::Error),
        }
    });
}

/// The "Preview" toggle: shows the pending Optimize result's candidate geometry on the stone
/// before Apply, and restores the real design as soon as it is switched off or the result can
/// no longer be applied. Wired to `EditorModel.optimize_preview_toggled(bool)`.
///
/// What to do is [`preview_step`]; the picture itself belongs to `gui::editor::stone_preview`.
///
/// The checkbox raises this on a click, and Rust raises it while it refreshes the tab
/// (`optimize_panel`), which can happen while a writer holds the editor state. The state is
/// therefore only `try_borrow`ed. A busy state is retried a few
/// ticks later ([`cut_slider::retries_after_busy`]), as the Cut slider's replan is.
pub(in crate::gui::editor) fn setup_optimize_preview_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
) {
    let preview = Rc::new(OptimizePreview {
        ui_weak: ui.as_weak(),
        state: Rc::clone(state),
        latest_toggle: LatestToggle::default(),
    });
    ui.global::<EditorModel>()
        .on_optimize_preview_toggled(move |enabled: bool| {
            preview.latest_toggle.set(enabled);
            run_optimize_preview(&preview, cut_slider::REPLAN_RETRIES);
        });
}

/// What one Preview toggle needs, shared by the callback and its retries.
struct OptimizePreview {
    ui_weak: slint::Weak<MainWindow>,
    state: Rc<RefCell<EditorState>>,
    /// What the checkbox said at its newest toggle. A retry reads it when it runs, never
    /// the value the click carried when it first met a held editor state: the cutter may
    /// have switched the box the other way since, and replaying the old value would show
    /// the ghost with the box unticked (or put the real design back over a ticked box).
    latest_toggle: LatestToggle,
}

/// The Preview checkbox's newest value, written by every toggle and read by whichever
/// attempt (the click itself or a later retry) is running.
#[derive(Default)]
struct LatestToggle(Cell<bool>);

impl LatestToggle {
    fn set(&self, enabled: bool) {
        self.0.set(enabled);
    }

    const fn get(&self) -> bool {
        self.0.get()
    }
}

/// The pending Optimize result the Preview may show, or `None` for the real design.
///
/// `pending` is the result and the designs it describes (`EditorState::pending_optimize`). Only
/// a switched-on toggle whose result describes `now` previews it: a result of another design
/// holds tier indices that no longer name the same tiers.
#[must_use]
fn preview_candidate<T>(
    enabled: bool,
    pending: Option<(T, ResultBasis)>,
    now: &HistoryDesignId,
) -> Option<T> {
    pending
        .filter(|_| enabled)
        .and_then(|(outcome, basis)| basis.describes(now).then_some(outcome))
}

/// What one Preview toggle does with the stone.
enum PreviewStep {
    /// Show the candidate on the stone.
    Show(Box<Design>),
    /// Put the design back; the text says why nothing can be shown, when that needs saying.
    End(Option<String>),
}

/// The step of a Preview toggle that reads `enabled`, with `pending` waiting for Apply and
/// `design` (identity `now`) open.
#[must_use]
fn preview_step(
    enabled: bool,
    pending: Option<(OptimizeOutcome, ResultBasis)>,
    now: &HistoryDesignId,
    design: &Design,
) -> PreviewStep {
    preview_candidate(enabled, pending, now).map_or(PreviewStep::End(None), |outcome| {
        match try_build_optimize_preview_design(design, &outcome) {
            Ok(candidate) => PreviewStep::Show(Box::new(candidate)),
            Err(error) => PreviewStep::End(Some(error)),
        }
    })
}

/// One Preview toggle: shows the pending result's ghost, or puts the real design back, as
/// the checkbox's newest value says ([`OptimizePreview::latest_toggle`]). When a writer
/// holds the editor state it tries again on the next tick, until `retries_left` runs out;
/// the retry re-reads the checkbox's value then.
fn run_optimize_preview(preview: &Rc<OptimizePreview>, retries_left: u8) {
    let Some(ui) = preview.ui_weak.upgrade() else {
        return;
    };
    let Ok(st) = preview.state.try_borrow() else {
        if let Some(next) = cut_slider::retries_after_busy(retries_left) {
            let again = Rc::clone(preview);
            slint::Timer::single_shot(DRAIN_INTERVAL, move || {
                run_optimize_preview(&again, next);
            });
        }
        return;
    };
    let enabled = preview.latest_toggle.get();
    let pending = enabled
        .then(|| {
            st.pending_optimize
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        })
        .flatten();
    // The design is checked: a result of an older one holds tier indices for a tier list that has
    // since changed, so it must not preview. Apply is greyed out for the same reason.
    let now = st.current_design_id();
    let step = preview_step(enabled, pending, &now, &st.design);
    drop(st);
    match step {
        PreviewStep::Show(candidate) => {
            // The service says itself why it shows nothing.
            let _ = stone_preview::show(
                &ui,
                PreviewRequest {
                    owner: PreviewOwner::OptimizeCandidate,
                    design: *candidate,
                    reveal: true,
                },
            );
        }
        PreviewStep::End(reason) => {
            stone_preview::end(&ui, &PreviewOwner::OptimizeCandidate);
            if let Some(reason) = reason {
                show_toast(&ui, &reason, MessageKind::Error);
            }
        }
    }
}

#[cfg(test)]
mod tests;
