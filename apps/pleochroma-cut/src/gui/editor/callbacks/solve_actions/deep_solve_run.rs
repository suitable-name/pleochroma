//! "Deep Solve"'s dispatch and completion handler.

use super::{
    DEEP_SOLVE_RUN, LAST_DEEP_SOLVE, RunProvenance,
    deep_solve_pin::cancel_deep_solve,
    deep_solve_result::{Shown, result_of, show},
    delivery::{Delivery, land},
};
use crate::{
    EditorModel, MainWindow,
    gui::{
        editor::{
            auto_solve, deep_solve, finished_stone, stall_guard::stall_guard, state::EditorState,
            view::format_deep_solve_report,
        },
        long_jobs::{self, JobId, JobSpec},
        messages::MessageKind,
        show_toast,
        tutorial_events::raise,
    },
};
use pleochroma::geometry::{meet_solver::SolvedTier, stone_metrics::ExternalProportions};
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    ResultBasis,
    deep_solve::{
        edited_since_load_caveat, format_tier_mast_deltas, format_verification_targets,
        tier_mast_deltas,
    },
    guide::solving_events::{DEEP_SOLVE_FINISHED, DEEP_SOLVE_STARTED},
    long_jobs::LongJob,
};
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

/// The status line of a run that has been going for `elapsed`.
#[must_use]
pub(super) fn running_text(elapsed: Duration) -> String {
    format!("Deep solving... {:.1}s elapsed", elapsed.as_secs_f32())
}

/// "Deep Solve": the explicit, off-thread, cancellable verified-solve action.
///
/// It is a read-only diagnostic and never mutates `design` (see `deep_solve`'s module doc). A
/// run that may not start because another job is in the way is refused with the reason.
pub(in crate::gui::editor) fn setup_deep_solve_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
) {
    let state = Rc::clone(state);
    // The completion closure must be `Send`, so it cannot capture this `Rc`. It fetches the
    // state on the UI thread through `auto_solve::editor_state()` (the same stash as
    // `auto_solve::activity()`).
    auto_solve::stash_editor_state(&state);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_deep_solve(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        stall_guard("on_deep_solve", || {
            begin_deep_solve_run(&ui, &state);
        });
    });
}

/// What [`begin_deep_solve_run`] captures from `state` before dispatching the worker, so the
/// completion handler never re-reads the live state. A struct keeps that function under clippy's
/// function-length lint.
struct DeepSolveRunPrep {
    /// The design this run solves, shared by the worker and the completion handler.
    /// `deep_solve::spawn_deep_solve` derives `gear_teeth_abs`/`meet_tier_inputs` from it
    /// internally.
    design: Arc<Design>,
    /// The design's plain solve, from the shared cache (`auto_solve::solid_last_solved`), when
    /// the cached design solves like this one ([`needs_background_baseline`]). `None`
    /// otherwise; the worker then computes it. It is never solved here, which would block the
    /// window. The completion handler uses it to show which tiers the verified repair
    /// disagreed with (see `pleochroma_editor::deep_solve::tier_mast_deltas`); see
    /// [`deep_solve::DeepSolveOutcome::Completed::baseline`] for how both sources are merged.
    current_masts: Option<Vec<SolvedTier>>,
    /// Whether an edit has landed since the design was loaded, created or replaced. `targets` is
    /// captured once at load and never re-derived, so a verdict describes the design as printed,
    /// not necessarily the one on screen (see
    /// `pleochroma_editor::deep_solve::edited_since_load_caveat`). It is `History::can_undo` at
    /// launch: a fresh `History` is made on every load. It is not `EditorState::is_dirty`, which
    /// saving clears while the figures still describe the printed design.
    edited_since_load: bool,
    /// The design's file name, so a verdict can say where its printed figures were recorded.
    source_label: Option<String>,
    provenance: RunProvenance,
}

/// Whether [`capture_deep_solve_run_prep`]'s cache read left `current_masts` usable as-is
/// (`false`), or whether the worker must compute a plain baseline solve first (`true`).
/// A pure function, so a test can call it without an `EditorState`. `cache` is the caller's
/// `Option<&[SolvedTier]>`, `cache_design` the design those masts were solved for, and `design`
/// the design being verified. The masts are usable only when `cache_design` solves like
/// `design` (a tier count alone would let a depth edit keep the masts of another design); an
/// unknown `cache_design` proves nothing.
#[must_use]
fn needs_background_baseline(
    cache: Option<&[SolvedTier]>,
    cache_design: Option<&Design>,
    design: &Design,
) -> bool {
    cache.is_none_or(|solved| {
        solved.len() != design.tiers.len() || !cache_design.is_some_and(|d| d.solves_like(design))
    })
}

/// [`begin_deep_solve_run`]'s prelude -- see [`DeepSolveRunPrep`]'s own doc
/// comment. `st` is the already-borrowed `EditorState`; nothing here mutates it.
fn capture_deep_solve_run_prep(st: &EditorState) -> DeepSolveRunPrep {
    let cached = auto_solve::solid_last_solved().and_then(|cache| {
        cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    });
    // The cache is generation-tagged (`LastSolved`); only the masts matter here.
    let current_masts = cached.and_then(|held| {
        (!needs_background_baseline(
            Some(held.masts.as_slice()),
            held.design.as_deref(),
            &st.design,
        ))
        .then_some(held.masts)
    });
    DeepSolveRunPrep {
        design: finished_stone::shared_design(st),
        current_masts,
        edited_since_load: st.history().can_undo(),
        source_label: st.asc_filename.clone(),
        provenance: RunProvenance::capture(st),
    }
}

/// Marks the run as started on screen: status line, empty table and the started event.
fn show_deep_solve_started(ui: &MainWindow, state: &Rc<RefCell<EditorState>>) {
    state.borrow_mut().deep_solve_end = None;
    show(ui, &state.borrow(), Shown::Running);
    raise(ui, DEEP_SOLVE_STARTED);
}

/// The `on_deep_solve` handler's body, split out of [`setup_deep_solve_callback`] to keep that
/// function under clippy's function-length lint.
fn begin_deep_solve_run(ui: &MainWindow, state: &Rc<RefCell<EditorState>>) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let (targets, prep) = {
        let st = state.borrow();
        let Some(targets) = st.session.printed_proportions() else {
            show_toast(
                ui,
                "Deep Solve needs this design's printed proportions; none are available.",
                MessageKind::Error,
            );
            return;
        };
        (targets, capture_deep_solve_run_prep(&st))
    };
    let cancel_ui = ui.as_weak();
    let cancel_state = Rc::clone(state);
    let spec = JobSpec::with_chip(
        LongJob::DeepSolve,
        "Deep Solve",
        Box::new(move || {
            if let Some(ui) = cancel_ui.upgrade() {
                cancel_deep_solve(&ui, &cancel_state);
            }
        }),
    );
    // The ticket holds the busy flag, the render hold and the status-strip chip.
    let Some(ticket) = long_jobs::begin_or_tell(ui, spec) else {
        return;
    };
    let run = DEEP_SOLVE_RUN.with_mut(|slot| slot.hold(ticket));
    let DeepSolveRunPrep {
        design,
        current_masts,
        edited_since_load,
        source_label,
        provenance,
    } = prep;
    // `current_masts` is `None` when no cached solve is of a design that solves like this one.
    // It is never solved here, which would block the window; the worker computes it instead.
    let need_baseline = current_masts.is_none();

    show_deep_solve_started(ui, state);
    #[cfg(feature = "ui-harness")]
    {
        crate::harness_support::DEEP_SOLVE_LANDINGS.opened(run.number());
        crate::harness_support::DEEP_SOLVE_PROGRESS.opened(run.number());
    }

    let ui_weak = ui.as_weak();
    let finished = FinishedRun {
        run,
        provenance,
        targets,
        source_label,
        edited_since_load,
        current_masts,
        design_snapshot: Arc::clone(&design),
    };
    let handle = deep_solve::spawn_deep_solve(
        ui_weak,
        design,
        targets,
        need_baseline,
        move |ui: &MainWindow, progress: deep_solve::DeepSolveProgress| {
            deliver_deep_solve_progress(ui, run, progress.elapsed);
        },
        move |ui: &MainWindow, outcome: deep_solve::DeepSolveOutcome| {
            deliver_deep_solve(ui, outcome, finished);
        },
    );
    state.borrow_mut().deep_solve = handle;
}

/// Hands a posted progress update to the same status guard in both builds.
fn deliver_deep_solve_progress(ui: &MainWindow, run: JobId, elapsed: Duration) {
    #[cfg(feature = "ui-harness")]
    crate::harness_support::DEEP_SOLVE_PROGRESS.deliver(run.number(), ui, move |ui| {
        land_deep_solve_progress(ui, run, elapsed)
    });
    #[cfg(not(feature = "ui-harness"))]
    land_deep_solve_progress(ui, run, elapsed);
}

/// A tick of a run nobody waits for any more must not repaint the status.
fn land_deep_solve_progress(ui: &MainWindow, run: JobId, elapsed: Duration) -> bool {
    let current = DEEP_SOLVE_RUN.with(|slot| slot.awaits(run));
    #[cfg(feature = "ui-harness")]
    crate::harness_support::DEEP_SOLVE_TICKS.note(current);
    if current {
        ui.global::<EditorModel>()
            .set_deep_solve_status(running_text(elapsed).into());
    }
    current
}

/// What a finished run's report is checked and applied against.
struct FinishedRun {
    run: JobId,
    provenance: RunProvenance,
    targets: ExternalProportions,
    source_label: Option<String>,
    edited_since_load: bool,
    current_masts: Option<Vec<SolvedTier>>,
    design_snapshot: Arc<Design>,
}

#[cfg(test)]
impl FinishedRun {
    /// A run of the open design with nothing to compare with and no printed figures.
    fn for_test(st: &EditorState, run: JobId) -> Self {
        Self {
            run,
            provenance: RunProvenance::capture(st),
            targets: ExternalProportions::default(),
            source_label: None,
            edited_since_load: false,
            current_masts: None,
            design_snapshot: Arc::new(st.design.clone()),
        }
    }
}

/// Hands a finished run's report to [`land_deep_solve`] on the UI thread.
#[cfg(not(feature = "ui-harness"))]
fn deliver_deep_solve(ui: &MainWindow, outcome: deep_solve::DeepSolveOutcome, run: FinishedRun) {
    land_deep_solve(ui, outcome, run);
}

/// The harness build's delivery: the report waits at its gate while a scenario holds it, and
/// one mast of it can be set beforehand.
#[cfg(feature = "ui-harness")]
fn deliver_deep_solve(
    ui: &MainWindow,
    mut outcome: deep_solve::DeepSolveOutcome,
    run: FinishedRun,
) {
    if let deep_solve::DeepSolveOutcome::Completed { solved, .. } = &mut outcome {
        crate::harness_support::override_deep_solve_mast(solved);
    }
    crate::harness_support::DEEP_SOLVE_LANDINGS.deliver(run.run.number(), ui, move |ui| {
        land_deep_solve(ui, outcome, run)
    });
}

/// The completion of a Deep Solve run on the UI thread. Returns whether the report was applied
/// (`false`: nobody waits for the run any more, or its design was replaced).
fn land_deep_solve(
    ui: &MainWindow,
    outcome: deep_solve::DeepSolveOutcome,
    finished: FinishedRun,
) -> bool {
    let FinishedRun {
        run,
        provenance,
        targets,
        source_label,
        edited_since_load,
        current_masts,
        design_snapshot,
    } = finished;
    let delivery = land(
        ui,
        DEEP_SOLVE_RUN.with_mut(|slot| slot.take_run(run)),
        &provenance,
    );
    if matches!(delivery, Delivery::NotAwaited | Delivery::DesignReplaced) {
        return false;
    }
    // Fetched on the UI thread, not captured. It is stashed by the `setup_*` call, so `None` is
    // unreachable; it is still handled.
    let Some(state_for_done) = auto_solve::editor_state() else {
        tracing::warn!("deep solve finished before the editor state was stashed");
        return false;
    };
    apply_deep_solve_outcome(
        ui,
        outcome,
        &DeepSolveRunContext {
            delivery,
            provenance: &provenance,
            targets,
            source_label: source_label.as_deref(),
            edited_since_load,
            current_masts: current_masts.as_deref(),
            design_snapshot: &design_snapshot,
            state: &state_for_done,
        },
    );
    true
}

/// What [`apply_deep_solve_outcome`] needs beyond `ui` and `outcome`, bundled to satisfy clippy's
/// `too_many_arguments`. Each field is what the dispatch closure captured.
#[derive(Clone, Copy)]
struct DeepSolveRunContext<'a> {
    /// What [`land`] said; never `NotAwaited` or `DesignReplaced` here.
    delivery: Delivery,
    provenance: &'a RunProvenance,
    targets: ExternalProportions,
    source_label: Option<&'a str>,
    edited_since_load: bool,
    current_masts: Option<&'a [SolvedTier]>,
    design_snapshot: &'a Design,
    /// Lets the `Completed` arm stamp [`EditorState::deep_solve_result_basis`].
    state: &'a Rc<RefCell<EditorState>>,
}

/// Records that a run without a result ended, for the design that is open now.
pub(super) fn tell_end_for_open_design(state: &Rc<RefCell<EditorState>>) {
    let end = ResultBasis::of(&state.borrow().session);
    state.borrow_mut().deep_solve_end = Some(end);
}

/// The Deep Solve completion handler, split out of the closure passed to
/// [`deep_solve::spawn_deep_solve`] to keep that function under clippy's function-length lint.
/// `ctx` holds what the closure captured at dispatch.
fn apply_deep_solve_outcome(
    ui: &MainWindow,
    outcome: deep_solve::DeepSolveOutcome,
    ctx: &DeepSolveRunContext<'_>,
) {
    let DeepSolveRunContext {
        delivery,
        provenance,
        targets,
        source_label,
        edited_since_load,
        current_masts,
        design_snapshot,
        state,
    } = *ctx;
    match outcome {
        deep_solve::DeepSolveOutcome::Cancelled => {
            tell_end_for_open_design(state);
            show(ui, &state.borrow(), Shown::Cancelled);
        }
        deep_solve::DeepSolveOutcome::Failed(message) => {
            tell_end_for_open_design(state);
            show(
                ui,
                &state.borrow(),
                Shown::Failed { message: &message },
            );
        }
        deep_solve::DeepSolveOutcome::Completed {
            solved,
            report,
            baseline,
        } => {
            // Reached only for an edit, so the caveat is that a few edits have landed since.
            let edited = delivery == Delivery::EditedSince;
            let mut status = format_deep_solve_report(&report, edited, design_snapshot);
            // Names which printed figures the verdict used and where they came from, and warns
            // when edits since load are not reflected in them.
            status.push_str(&format_verification_targets(&targets, source_label));
            status.push_str(edited_since_load_caveat(edited_since_load));
            // The per-tier breakdown behind the verdict. The Log popup's row model below is the
            // fuller view. `current_masts` (the cache read at dispatch) and `baseline` (the
            // worker's solve, computed only when that cache was unusable) are mutually exclusive.
            // If neither is available (an unsolvable design) the table is omitted.
            let current_masts = current_masts.map(<[SolvedTier]>::to_vec).or(baseline);
            let deltas = current_masts
                .as_deref()
                .map(|current| tier_mast_deltas(design_snapshot, current, &solved));
            if let Some(deltas) = deltas.as_deref() {
                status.push_str(&format_tier_mast_deltas(deltas, design_snapshot));
            }
            LAST_DEEP_SOLVE.set(Some(result_of(
                status,
                report.accepted,
                deltas,
                design_snapshot,
            )));
            // Stamps what this verdict describes (the design the run started from), so later
            // edits can mark it stale.
            {
                let mut st = state.borrow_mut();
                st.deep_solve_result_basis = Some(provenance.basis.clone());
                st.deep_solve_end = Some(provenance.basis.clone());
            }
            show(ui, &state.borrow(), Shown::Complete);
            raise(ui, DEEP_SOLVE_FINISHED);
        }
    }
}

#[cfg(test)]
mod tests;
