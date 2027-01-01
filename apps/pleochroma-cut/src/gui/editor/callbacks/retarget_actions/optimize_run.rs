//! Retarget "Optimize": the search the Optimize tab starts, run off the UI thread.
//!
//! The editor crate owns the search (`pleochroma_editor::retarget::search`); this module owns
//! everything around it that touches the window:
//!
//! - [`start_search`] gathers the inputs, starts a worker thread and a progress timer. The
//!   worker reads a cancel flag between steps and writes its step count into atomics; the
//!   timer turns them into the progress line on the UI thread.
//! - [`finish_search`] receives the report on the UI thread, keeps it in a results slot and
//!   fills the candidate list. The best option is picked at once.
//! - [`select_candidate`] makes one option the dialog's proposal: its rows, verdict, masts and
//!   optical table are copied to the places Apply, the embedded comparison and the compare
//!   window already read for a Shift result. Apply then commits it as one undo step.
//! - [`probe::begin_probe`] times one evaluation on a worker so the dialog can say how long a search
//!   will take before it is started. The editor crate has no clock; the time is taken here.
//!
//! A search is cancelled, and its results forgotten, by `RetargetAsyncRun::cancel_and_supersede`
//! (in the parent module), which every change of input (mode, target, crown) goes through.

use crate::gui::messages::MessageKind;
use super::{
    RETARGET_ASYNC, next_run_id,
    check_run::{PrevalidatedEdit, current_gem, reset_check, set_external_check},
    checked_target::CheckedTarget,
    material::{TargetForm, resolve_target},
    proposal::show_seed,
    proposal_view::{
        candidate_row_views, first_eligible, plan_view, push_candidates, push_retarget_view,
        push_target_error, push_target_readout, search_summary_line, shown_target_options,
        string_model,
    },
    sync_embedded_comparison,
};
use crate::{
    MainWindow, RetargetCandidateItem, RetargetModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::CancelOnDrop,
        editor::{
            retarget::{
                CrownShift, GirdleAllowance, RetargetPlan, build_shift_plan,
                check::RetargetCheck,
                search::{
                    EFFORT_CHOICES, RANGE_CHOICES_DEG, SearchError, SearchInputs, SearchReport,
                    SearchSettings, probe_evaluation, progress_text, run_search,
                },
            },
            stale::{self, ResultKind},
            state::EditorState,
        },
        long_jobs::{self, JobSpec, JobTicket},
        thread_start::{refusal_sentence, start_thread},
        window_local::window_local,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{Design, ObjectivePreset, optimize::SearchStage};
use pleochroma_editor::{
    DesignWatch, EditorSession, HistoryDesignId, ResultBasis, long_jobs::LongJob,
};
use slint::{ComponentHandle, ModelRc, Timer, TimerMode, VecModel};
use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering as AtomicOrdering},
    },
    time::{Duration, Instant},
};

mod estimate;
mod pick;
mod probe;

use estimate::NOTHING_TO_SEARCH;
pub(super) use estimate::{clear_probe, prepare_for_plan, refresh_estimate};
use probe::ProbeState;

/// How often the progress line is refreshed while a search runs.
const POLL_INTERVAL: Duration = Duration::from_millis(150);

/// The names of the effort choices, in the order of [`EFFORT_CHOICES`].
const EFFORT_NAMES: [&str; 3] = ["Quick", "Normal", "Thorough"];

/// What a finished search left, kept until an input changes.
struct FinishedSearch {
    report: SearchReport,
    /// The Shift plan the search started from; a picked option re-lists its rows.
    plan: Arc<RetargetPlan>,
    /// The live design the search ran against.
    design: Arc<Design>,
    /// The design identity captured when the search started.
    at: HistoryDesignId,
    /// The designs the options describe: `at` and those reached by edits they do not read.
    basis: ResultBasis,
    /// Each option's edit, validated on the search's worker (`Err`: why it has none), in the
    /// report's order.
    edits: Vec<Result<pleochroma_cut_core::Edit, String>>,
    /// The target the search ran for; a picked option is checked for exactly this one.
    target: CheckedTarget,
    /// Reads the identity of the open design when an option is picked.
    watch: DesignWatch,
}

window_local! {
    /// The options of the last finished search; `None` after any change of input.
    static FINISHED: Option<FinishedSearch>, holds: |_| false;
    /// Refreshes the progress line while a search runs.
    static POLL: Timer, holds: Timer::running;
    /// The measured cost of one evaluation, in milliseconds, once the probe has run.
    static STEP_MS: Option<f64>, holds: |_| false;
    /// What the probe is doing or last measured (see [`probe`]).
    static PROBED: ProbeState, holds: |_| false;
}

/// Bumped by every probe; a probe whose number is no longer current drops its result.
/// Counts for the process; a release raises it, so a worker of a closed window stops.
pub(super) static PROBE_SERIAL: AtomicU64 = AtomicU64::new(0);

/// [`probe::claim`] for the tests of the other modules of the dialog.
#[cfg(test)]
pub(super) fn claim_probe_for_test(key: (u64, bool, u64)) -> bool {
    probe::claim(key)
}

/// What the worker and the UI thread share.
#[derive(Debug, Default)]
pub(super) struct SearchProgress {
    evaluations: AtomicUsize,
    stage: AtomicU8,
}

/// What the UI thread keeps of a running search.
pub(super) struct SearchHandle {
    progress: Arc<SearchProgress>,
    started: Instant,
    total_steps: usize,
    /// The worker's stop flag; raised when the handle goes, so no search outlives its window.
    cancel: CancelOnDrop,
}

/// A reading of a running search.
#[derive(Debug, Clone, Copy)]
struct Snapshot {
    evaluations: usize,
    stage: SearchStage,
    elapsed: Duration,
    total_steps: usize,
}

impl SearchHandle {
    /// Asks the worker to stop at its next step.
    pub(super) fn cancel(&self) {
        self.cancel.cancel();
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            evaluations: self.progress.evaluations.load(AtomicOrdering::Relaxed),
            stage: SearchStage::from_code(self.progress.stage.load(AtomicOrdering::Relaxed)),
            elapsed: self.started.elapsed(),
            total_steps: self.total_steps,
        }
    }
}

// --- Text ---

/// The name of effort choice `index`.
fn effort_label(index: usize, steps: usize) -> String {
    let name = EFFORT_NAMES.get(index).copied().unwrap_or("Custom");
    format!("{name} ({steps} Steps)")
}

// --- Settings and options ---

/// The dialog's three Optimize combo boxes as search settings.
fn settings_from_ui(ui: &MainWindow) -> SearchSettings {
    let model = ui.global::<RetargetModel>();
    let index = |value: i32| usize::try_from(value).unwrap_or(0);
    SearchSettings {
        keep_look: model.get_keep_look(),
        girdle: model.get_girdle_allowance().then(GirdleAllowance::standard),
        ..SearchSettings::from_choices(
            index(model.get_objective_index()),
            index(model.get_range_index()),
            index(model.get_effort_index()),
        )
    }
}

/// Fills the three combo boxes' option lists. Called when the dialog opens, which then puts
/// the indices at their defaults.
pub(super) fn push_options(ui: &MainWindow) {
    let model = ui.global::<RetargetModel>();
    model.set_objective_options(string_model(
        ObjectivePreset::ALL.into_iter().map(ObjectivePreset::label),
    ));
    model.set_range_options(string_model(
        RANGE_CHOICES_DEG
            .iter()
            .map(|degrees| format!("{degrees:.0} Degrees Either Side")),
    ));
    model.set_effort_options(string_model(
        EFFORT_CHOICES
            .iter()
            .enumerate()
            .map(|(index, steps)| effort_label(index, *steps)),
    ));
}

// --- Resetting ---

/// Carries the finished search over an edit that moved no geometry and no optics.
pub(super) fn carry_over(before: &HistoryDesignId, session: &EditorSession) {
    FINISHED.with_mut(|finished| {
        if let Some(finished) = finished.as_mut() {
            finished.basis.carry_over(before, session);
        }
    });
}

/// Files a finished search of `plan` over `design`, made at `at`, for the tests of the
/// dialog's other modules.
#[cfg(test)]
pub(super) fn file_finished_for_test(
    plan: RetargetPlan,
    design: Design,
    at: HistoryDesignId,
    watch: DesignWatch,
) {
    FINISHED.set(Some(FinishedSearch {
        report: pick::tests::report(pick::tests::baseline()),
        plan: Arc::new(plan),
        design: Arc::new(design),
        basis: ResultBasis::at(at.clone()),
        at,
        edits: Vec::new(),
        target: CheckedTarget::of(&pleochroma_cut_core::MaterialSelection::default(), &[]),
        watch,
    }));
}

/// The designs the filed search describes; `None` without one.
#[cfg(test)]
pub(super) fn finished_basis_for_test() -> Option<ResultBasis> {
    FINISHED.with(|finished| finished.as_ref().map(|finished| finished.basis.clone()))
}

/// Drops the options of a finished search and stops the progress timer.
pub(super) fn forget_results() {
    drop(FINISHED.take());
    POLL.with(Timer::stop);
}

/// Clears everything the Optimize tab shows about a search: the option list, the summary, the
/// notes, the error and the progress. Leaves the three combo boxes alone.
pub(super) fn reset_search_ui(ui: &MainWindow) {
    let model = ui.global::<RetargetModel>();
    model.set_candidates(ModelRc::new(VecModel::from(
        Vec::<RetargetCandidateItem>::new(),
    )));
    model.set_selected_candidate(-1);
    model.set_search_summary("".into());
    model.set_search_notes(string_model(Vec::<String>::new()));
    model.set_search_error("".into());
    model.set_search_progress_text("".into());
    model.set_search_done(false);
    model.set_is_busy(false);
}

/// "Cancel" while a search runs (the dialog's button or the status strip's chip): stops the
/// worker, forgets what it had and leaves the Shift angles listed.
pub(super) fn cancel_optimize_run(ui: &MainWindow) {
    super::supersede_run(ui);
    reset_search_ui(ui);
    reset_check(ui);
    ui.global::<RetargetModel>()
        .set_search_summary("The search was cancelled.".into());
    // Keep the certified Shift stage shown; its right side reads as waiting.
    sync_embedded_comparison(ui, true);
}

// --- Running a search ---

/// Feeds how far the search is to its chip in the status strip; without a total the chip shows
/// no share.
fn feed_chip(evaluations: usize, max_evaluations: usize) {
    if let Some(job) = RETARGET_ASYNC.with(|run| run.ticket.as_ref().map(JobTicket::id)) {
        let fraction = if max_evaluations == 0 {
            crate::gui::editor::activity::INDETERMINATE
        } else {
            (evaluations as f32 / max_evaluations as f32).min(1.0)
        };
        long_jobs::progress(job, fraction);
    }
}

/// The progress timer's tick: shows how far the running search has got.
fn poll_progress(ui: &MainWindow) {
    let Some(snapshot) =
        RETARGET_ASYNC.with(|run| run.handle.as_ref().map(SearchHandle::snapshot))
    else {
        return;
    };
    feed_chip(snapshot.evaluations, snapshot.total_steps);
    ui.global::<RetargetModel>().set_search_progress_text(
        progress_text(
            snapshot.stage,
            snapshot.evaluations,
            snapshot.total_steps,
            snapshot.elapsed.as_secs_f64(),
        )
        .into(),
    );
}

/// Enters the run in the window's list of long jobs, with its row on the status strip;
/// cancelling from there runs [`cancel_optimize_run`].
fn enter_job(ui: &MainWindow) -> JobTicket {
    let ui_weak = ui.as_weak();
    let cancel = Box::new(move || {
        if let Some(ui) = ui_weak.upgrade() {
            cancel_optimize_run(&ui);
        }
    });
    long_jobs::enter(
        ui,
        JobSpec::with_chip(LongJob::RetargetSearch, "Retarget Optimize", cancel),
    )
}

/// The Search button: builds the Shift plan the search starts from, starts the worker and the
/// progress timer, and returns at once. [`finish_search`] hears the result.
pub(super) fn start_search(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    if ui.global::<RetargetModel>().get_validity_state() == 1 {
        ui.global::<RetargetModel>()
            .set_search_error("Wait for the Shift check to finish.".into());
        return;
    }
    // Another run of the design stands in the way; the dialog's own search is replaced below.
    if RETARGET_ASYNC.with(|run| run.ticket.is_none())
        && let Some(reason) = long_jobs::refusal(LongJob::RetargetSearch)
    {
        ui.global::<RetargetModel>()
            .set_search_error(reason.as_str().into());
        return;
    }
    // A new search replaces whatever the last one left.
    super::supersede_run(ui);
    reset_search_ui(ui);
    reset_check(ui);
    sync_embedded_comparison(ui, true);

    let (design, at, generation, watch) = {
        let st = state.borrow();
        (
            Arc::new(st.design.clone()),
            st.current_design_id(),
            st.generation.load(AtomicOrdering::Relaxed),
            st.design_watch(),
        )
    };
    let custom = RenderContext::custom_catalog(render_ctx);
    let model = ui.global::<RetargetModel>();
    // Resolved against the list the cutter sees: a catalogue that changed since is refused.
    let shown = shown_target_options(ui);
    let form = TargetForm {
        options: &shown,
        combo_index: model.get_target_material_index(),
        ri_override_text: &model.get_target_ri_override_text(),
    };
    let (selection, target) = match resolve_target(&design, &custom, form) {
        Ok(resolved) => resolved,
        Err(message) => {
            push_target_error(ui, &message);
            return;
        }
    };
    push_target_readout(ui, &selection, &target);
    let crown = CrownShift {
        fraction: f64::from(model.get_crown_fraction()),
        scale_by_ratio: model.get_scale_crown_by_ratio(),
        follow_pavilion: model.get_crown_follows_pavilion(),
    };
    let plan = match build_shift_plan(&design, &target, crown, &custom) {
        Ok(plan) => Arc::new(plan),
        Err(problem) => {
            push_target_error(ui, &problem.sentence());
            return;
        }
    };
    let settings = settings_from_ui(ui);
    let key = probe::key(generation, settings, plan.n_to());
    let Some(total_steps) = probe::search_steps(key, plan.moving_count(), settings, plan.part)
    else {
        model.set_search_error(NOTHING_TO_SEARCH.into());
        return;
    };
    // The table lists the plan the search starts from, made for the design of this moment.
    show_seed(ui, &plan, &design, &at);
    let target = CheckedTarget::of(&selection, &custom);
    let progress = Arc::new(SearchProgress::default());
    let run_id = RETARGET_ASYNC.with_mut(|run| {
        run.run_id = next_run_id();
        let id = run.run_id;
        run.tokens.claim_busy(id);
        id
    });

    let cancel = CancelOnDrop::new();
    let stop = cancel.shared();
    show_progress_start(ui, &progress, total_steps, cancel);
    spawn_worker(
        SearchJob {
            design,
            plan,
            custom,
            settings,
            at,
            run_id,
            progress,
            cancel: stop,
            target,
            watch,
        },
        ui.as_weak(),
    );
}

/// Shows the search as running: busy, the first progress line, the status-strip chip and the
/// progress timer, and keeps the handle [`cancel_optimize_run`] stops it by.
fn show_progress_start(
    ui: &MainWindow,
    progress: &Arc<SearchProgress>,
    total_steps: usize,
    cancel: CancelOnDrop,
) {
    ui.global::<RetargetModel>().set_is_busy(true);
    ui.global::<RetargetModel>()
        .set_search_progress_text("Starting the search...".into());
    let ticket = enter_job(ui);
    RETARGET_ASYNC.with_mut(|run| {
        run.ticket = Some(ticket);
        run.handle = Some(SearchHandle {
            progress: Arc::clone(progress),
            started: Instant::now(),
            total_steps,
            cancel,
        });
    });
    feed_chip(0, total_steps);
    POLL.with(|timer| {
        let ui_weak = ui.as_weak();
        timer.start(TimerMode::Repeated, POLL_INTERVAL, move || {
            if let Some(ui) = ui_weak.upgrade() {
                poll_progress(&ui);
            }
        });
    });
}

/// Everything the worker thread needs.
struct SearchJob {
    design: Arc<Design>,
    plan: Arc<RetargetPlan>,
    custom: Arc<Vec<GemMaterial>>,
    settings: SearchSettings,
    at: HistoryDesignId,
    run_id: u64,
    progress: Arc<SearchProgress>,
    /// The stop flag the search reads between steps.
    cancel: Arc<AtomicBool>,
    target: CheckedTarget,
    watch: DesignWatch,
}

/// Runs `job` on a worker thread; the report comes back through [`finish_search`].
fn spawn_worker(job: SearchJob, ui_weak: slint::Weak<MainWindow>) {
    let ui_refused = ui_weak.clone();
    let run = job.run_id;
    let refused = FinishedInputs {
        plan: Arc::clone(&job.plan),
        design: Arc::clone(&job.design),
        at: job.at.clone(),
        edits: Vec::new(),
        target: job.target.clone(),
        watch: job.watch.clone(),
    };
    let started = start_thread("retarget-search", move || {
        let SearchJob {
            design,
            plan,
            custom,
            settings,
            at,
            run_id,
            progress,
            cancel,
            target,
            watch,
        } = job;
        let current = current_gem(&design, &custom);
        // A panic inside the search must not leave the dialog busy forever.
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let inputs = SearchInputs {
                design: &design,
                plan: &plan,
                current_gem: current.as_ref(),
                settings: &settings,
                checked: None,
            };
            let search = || {
                run_search(&inputs, &cancel, &|evaluations, stage| {
                    progress
                        .evaluations
                        .store(evaluations, AtomicOrdering::Relaxed);
                    progress
                        .stage
                        .store(stage.to_code(), AtomicOrdering::Relaxed);
                })
            };
            #[cfg(feature = "ui-harness")]
            {
                pick::repeat_a_lone_option(search(), &inputs, &|| {
                    cancel.load(AtomicOrdering::Relaxed)
                })
            }
            #[cfg(not(feature = "ui-harness"))]
            {
                search()
            }
        }))
        .unwrap_or_else(|_| {
            Err(SearchError::Solve(
                "the search stopped unexpectedly".to_string(),
            ))
        });
        // Validated here, once, so picking or applying an option never solves on the UI thread.
        // A panic here only loses the head start: the first Apply validates itself.
        let edits = catch_unwind(AssertUnwindSafe(|| {
            outcome
                .as_ref()
                .map_or_default(|report| pick::prevalidated_edits(report, &design))
        }))
        .unwrap_or_default();
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            finish_search(
                &ui,
                run_id,
                FinishedInputs {
                    plan,
                    design,
                    at,
                    edits,
                    target,
                    watch,
                },
                outcome,
            );
        });
    });
    if let Err(error) = started
        && let Some(ui) = ui_refused.upgrade()
    {
        // The same end as a failed search (busy, timer and activity go back), with the
        // sentence of the refusal as its error.
        let sentence = refusal_sentence("The search could not start", &error);
        finish_search(&ui, run, refused, Err(SearchError::Solve(sentence.clone())));
        ui.global::<RetargetModel>()
            .set_search_error(sentence.as_str().into());
        crate::gui::show_toast(&ui, &sentence, MessageKind::Error);
    }
}

/// What [`finish_search`] needs to keep with a report.
struct FinishedInputs {
    plan: Arc<RetargetPlan>,
    design: Arc<Design>,
    at: HistoryDesignId,
    edits: Vec<Result<pleochroma_cut_core::Edit, String>>,
    target: CheckedTarget,
    watch: DesignWatch,
}

/// A search's result, back on the UI thread. Dropped when a newer request has superseded the
/// run (cancel, a change of input, a new search).
fn finish_search(
    ui: &MainWindow,
    run_id: u64,
    inputs: FinishedInputs,
    outcome: Result<SearchReport, SearchError>,
) {
    if RETARGET_ASYNC.with(|run| run.run_id) != run_id {
        return;
    }
    RETARGET_ASYNC.with_mut(|run| run.handle = None);
    POLL.with(Timer::stop);
    // The search has ended on its own: its job goes with it.
    let ticket = RETARGET_ASYNC.with_mut(|run| run.ticket.take());
    if let Some(ticket) = ticket {
        ticket.finish(ui);
    }
    let model = ui.global::<RetargetModel>();
    // Only the run that still owns busy clears it.
    if RETARGET_ASYNC.with_mut(|run| run.tokens.release_busy(run_id)) {
        model.set_is_busy(false);
    }
    model.set_search_progress_text("".into());
    model.set_search_done(true);

    let report = match outcome {
        Ok(mut report) => {
            // One eligibility rule for the list, the summary and the pick.
            pick::refuse_unvalidated_options(&mut report, &inputs.edits);
            report
        }
        Err(SearchError::Cancelled) => {
            model.set_search_summary("The search was cancelled.".into());
            return;
        }
        Err(error) => {
            model.set_search_error(error.to_string().as_str().into());
            return;
        }
    };

    push_candidates(ui, candidate_row_views(&report.candidates));
    model.set_search_summary(search_summary_line(&report).as_str().into());
    model.set_search_notes(string_model(report.notes()));
    let first = first_eligible(&report.candidates);
    FINISHED.set(Some(FinishedSearch {
        report,
        plan: inputs.plan,
        design: inputs.design,
        basis: ResultBasis::at(inputs.at.clone()),
        at: inputs.at,
        edits: inputs.edits,
        target: inputs.target,
        watch: inputs.watch,
    }));
    // The first option Apply would accept; none when none is (the summary says why).
    if let Some(index) = first {
        select_candidate(ui, index);
    }
}

// --- Picking an option ---

/// Everything picking an option changes, worked out before any of it is applied.
struct Pick {
    proposal: pleochroma_editor::retarget::RetargetProposal,
    view: pleochroma_editor::retarget::view::RetargetView,
    check: RetargetCheck,
    /// The option's edit, validated already, with the design it was validated against.
    edit: Option<PrevalidatedEdit>,
    at: HistoryDesignId,
    /// The designs the search's options describe.
    basis: ResultBasis,
    /// The design open at the moment of the pick.
    now: HistoryDesignId,
    /// The target the search ran for.
    target: CheckedTarget,
    /// The design the search ran against, kept as the check's source.
    source: Arc<Design>,
}

/// Makes option `index` of the finished search the dialog's proposal: its rows replace the
/// table, its verdict, masts and optical table replace the validity block, and the embedded
/// comparison is pointed at it. Apply then commits it, as one undo step.
///
/// The caller must not hold a borrow of the editor state: the comparison's handler reads it.
pub(super) fn select_candidate(ui: &MainWindow, index: usize) {
    let pick = FINISHED.with(|finished| {
        let finished = finished.as_ref()?;
        let candidate = finished.report.candidates.get(index)?;
        let plan = finished
            .plan
            .with_angles(&finished.design, &candidate.angles);
        Some(Pick {
            proposal: plan.proposal(),
            view: plan_view(&plan).with_tier_names(&finished.design),
            // The search's own baseline (no solve here); a report without one blocks Apply
            // with a verdict that says so.
            check: pick::candidate_check(&finished.report, index)?,
            edit: finished
                .edits
                .get(index)
                .cloned()
                .and_then(Result::ok)
                .map(|edit| (Arc::clone(&finished.design), edit)),
            at: finished.at.clone(),
            basis: finished.basis.clone(),
            now: finished.watch.now(),
            target: finished.target.clone(),
            source: Arc::clone(&finished.design),
        })
    });
    let Some(pick) = pick else {
        return;
    };
    let basis = pick.basis;
    RETARGET_ASYNC.with_mut(|run| run.pending = Some((pick.proposal, basis.clone())));
    stale::stamp(ui, ResultKind::Retarget, basis, &pick.now);
    push_retarget_view(ui, pick.view);
    set_external_check(
        ui,
        pick.at,
        pick.check,
        pick.edit,
        pick.target,
        &pick.source,
    );
    ui.global::<RetargetModel>()
        .set_selected_candidate(i32::try_from(index).unwrap_or(0));
    sync_embedded_comparison(ui, true);
}

#[cfg(test)]
mod tests;
