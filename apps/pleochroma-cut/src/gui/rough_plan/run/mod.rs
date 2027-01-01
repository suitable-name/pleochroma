//! Worker thread orchestration and execution for rough planning.
//!
//! A run resolves the candidate designs, measures what the catalogue has no extents or
//! hull for, plans on scoped threads (the core's `plan_with`, with the [`Tracker`] as its hooks)
//! and formats the result rows on the same thread; the window thread then shows them. A run ends
//! as finished, cancelled or failed.

mod axis_plan;
mod compute;
#[cfg(test)]
mod hooks_tests;
mod results;
#[cfg(test)]
pub(in crate::gui::rough_plan) use results::{install_list, store_new_list};
mod scan;
mod shown;
mod stages;
mod start;
mod state;
#[cfg(test)]
mod tests;
mod tracker;

use super::{
    host::{self, Host, on_host},
    inputs::sorted_unique,
    saved::convert::CandidateSource,
};
use crate::{
    RoughPlanModel, RoughPlannerWindow,
    gui::{
        background::panic_text,
        library::search::{FilterSnapshot, resolve_filtered_entry_ids},
        thread_start::start_thread_sized,
        tutorial_events::raise,
    },
};
use pleochroma_cut_core::rough_plan::candidates::{
    Candidates, no_candidates_message, without_excluded,
};
use pleochroma_editor::guide::viewing_events::ROUGH_PLAN_FINISHED;
use pleochroma_vault::{
    db::sqlite::Database,
    model::{solid_extents::StoredSolidExtents, solid_hull::SolidHull},
};
use slint::{ComponentHandle, Weak};
use std::{
    collections::{BTreeMap, BTreeSet},
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tracing::warn;

use self::compute::run_plan;
pub(super) use self::{
    axis_plan::LibraryStore,
    results::show_layouts,
    start::{guard_unsaved_results, push_limit_field, start_plan},
    shown::{RowsBasis, ShownPlan},
    state::{
        Asked, ListKind, PoseSnapshot, ResultsRevision, ResultsSource, RunState, Screen,
        ShownLayouts,
    },
};
#[cfg(test)]
pub(in crate::gui::rough_plan) use self::start::restore_previous;
pub(super) use pleochroma_cut_core::rough_plan::{
    job::fit_in_original_frame, saved::staleness::DesignStatus,
};

/// The smallest gap between two progress pushes to the UI thread, unless forced.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(50);

/// The stage line while a cancel request is being honoured.
const CANCELLING_STAGE: &str = "Cancelling...";

/// The status line after a cancelled plan.
const CANCELLED_MESSAGE: &str = "Planning cancelled.";

/// Stack size of the planner's worker threads. Generous, since the core's layout
/// trees are built on them.
const WORKER_STACK_BYTES: usize = 8 * 1024 * 1024;

/// A progress sink every worker thread shares by reference: it throttles the pushes to
/// the UI thread and carries the cancel flag.
///
/// The `Weak<RoughPlannerWindow>` sits behind a `Mutex` so the sink is `Sync`: the scan's lanes
/// and the planner's lanes report through the one instance.
pub struct Reporter {
    ui_weak: Mutex<Weak<RoughPlannerWindow>>,
    last_push: Mutex<Option<Instant>>,
    cancel: Arc<AtomicBool>,
    /// The line under the progress bar (`RoughPlanModel.best_so_far_text`), pushed with the
    /// next stage line.
    best_text: Mutex<String>,
}

impl Reporter {
    /// A sink pushing to `ui_weak`'s window and stopping when `cancel` is set.
    pub const fn new(ui_weak: Weak<RoughPlannerWindow>, cancel: Arc<AtomicBool>) -> Self {
        Self {
            ui_weak: Mutex::new(ui_weak),
            last_push: Mutex::new(None),
            cancel,
            best_text: Mutex::new(String::new()),
        }
    }

    /// Sets the line under the progress bar that the next [`Reporter::report`] pushes.
    pub fn set_best_text(&self, text: String) {
        *self
            .best_text
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = text;
    }

    /// The line under the progress bar as it stands now.
    pub fn best_text(&self) -> String {
        self.best_text
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Whether the user asked to cancel.
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// The stage line to show for `stage`: once the user asked to cancel, "Cancelling..."
    /// stays on screen whatever the running stage reports.
    fn shown_stage<'a>(&self, stage: &'a str) -> &'a str {
        if self.cancelled() {
            CANCELLING_STAGE
        } else {
            stage
        }
    }

    /// Pushes a stage line and a progress fraction (`0..=1`) to the window. Unless
    /// `force` is set, a push within [`PROGRESS_INTERVAL`] of the previous one is
    /// dropped.
    pub fn report(&self, stage: &str, fraction: f32, force: bool) {
        {
            let mut last = self
                .last_push
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let now = Instant::now();
            if !force
                && last.is_some_and(|at| {
                    now.saturating_duration_since(at).as_millis() < PROGRESS_INTERVAL.as_millis()
                })
            {
                return;
            }
            *last = Some(now);
        }
        let stage = self.shown_stage(stage).to_string();
        let fraction = fraction.clamp(0.0, 1.0);
        let best = self.best_text();
        let weak = self.ui_weak.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let model = ui.global::<RoughPlanModel>();
            model.set_stage(stage.into());
            model.set_progress_fraction(fraction);
            model.set_best_so_far_text(best.into());
        });
    }
}

/// Where a run gets its candidate design ids. Resolved on the worker thread when the run
/// starts, so no library query ever runs on the UI thread and the ids are always the
/// library's current ones.
pub enum IdSource {
    /// The library filter, read off the window on the UI thread and queried here.
    Filter(Box<FilterSnapshot>),
    /// The whole library.
    Library,
}

impl IdSource {
    /// The candidates of the source: its sorted ids without the designs excluded from the
    /// planner, and how many were left out. `Err` is the message for the window's
    /// `error_text`.
    pub fn resolve(&self, db: &Mutex<Database>) -> Result<Candidates, String> {
        self.resolve_through(crate::gui::reader_path().as_deref(), db)
    }

    /// [`Self::resolve`] reading through a connection of its own to `read_path`, so the
    /// library-wide queries do not hold the shared lock. Both lists come from one snapshot.
    fn resolve_through(
        &self,
        read_path: Option<&str>,
        db: &Mutex<Database>,
    ) -> Result<Candidates, String> {
        let listed = Database::with_read_connection_for(read_path, db, |library| {
            library.in_read_snapshot(|library| self.listed_in(library))
        });
        let (ids, filtered, excluded_ids) =
            listed.map_err(|e| format!("Could not read the library: {e}"))??;
        let (ids, excluded) = without_excluded(ids, &excluded_ids);
        if ids.is_empty() {
            Err(no_candidates_message(filtered, excluded).to_string())
        } else {
            Ok(Candidates { ids, excluded })
        }
    }

    /// The source's sorted ids, whether a filter narrowed them, and the excluded designs.
    fn listed_in(&self, library: &Database) -> Result<(Vec<i64>, bool, BTreeSet<i64>), String> {
        let (ids, filtered) = match self {
            Self::Filter(snapshot) => (
                resolve_filtered_entry_ids(library, snapshot)
                    .map(sorted_unique)
                    .map_err(|e| format!("Could not resolve the filtered set: {e}"))?,
                true,
            ),
            Self::Library => (
                library
                    .all_entry_ids()
                    .map(sorted_unique)
                    .map_err(|e| format!("Could not list the library: {e}"))?,
                false,
            ),
        };
        let excluded_ids = library
            .planner_excluded_ids()
            .map_err(|e| format!("Could not read the designs excluded from planning: {e}"))?;
        Ok((ids, filtered, excluded_ids))
    }
}

/// One run's inputs: a snapshot, so editing the model while it runs changes nothing.
pub struct PlanJob {
    source_frame: Option<pleochroma_cut_core::rough_plan::shape::hull::SourceFrame>,
    /// Where the candidate design ids come from.
    pub ids: IdSource,
    /// The platform-free job: the modelled rough, settings, material name, Crystal Axis rules
    /// and locked stones. Its ids are filled in from [`Self::ids`] when the run starts.
    pub job: pleochroma_cut_core::rough_plan::job::PlanJob,
    /// The weighed carat of the rough, if one was entered.
    pub weighed_ct: Option<f64>,
    /// Whether the candidates were the library filter's designs or the whole library.
    pub candidate_source: CandidateSource,
    /// The scan plan time limit in seconds, `0` for none. A plan obeys it when the core's
    /// `job::obeys_time_limit` says so.
    pub time_limit_secs: u32,
}

/// How a run ended.
pub enum PlanOutcome {
    /// The plan finished; the layouts, with everything they were planned from and the summary
    /// line, are ready to show.
    Done(Box<ShownPlan>),
    /// The user cancelled.
    Cancelled,
    /// The plan could not run; the message is for the window's `error_text`.
    Failed(String),
}

/// Why gathering the designs stopped early.
enum GatherStop {
    Cancelled,
    Failed(String),
}

/// The cached extents and hulls of the candidate designs.
pub(super) struct Gathered {
    stored: BTreeMap<i64, StoredSolidExtents>,
    hulls: BTreeMap<i64, SolidHull>,
    /// Whether a scan ran (it takes a share of the progress bar).
    scanned: bool,
    /// Measurements that were planned with but could not be saved to the cache.
    save_failures: usize,
    /// Designs skipped because their concave tiers could not be resolved.
    concave_unresolved: usize,
    /// Designs skipped because their file does not give the designed stone.
    unresolved: usize,
    /// Designs skipped because their reconstruction stopped before producing geometry.
    incomplete: usize,
}

/// Loads the cached extents and hulls of `ids` and measures whatever has none. What the
/// scan measured but could not save is laid over the cache read back, so a failed cache
/// write costs the next run a measurement, not this run a design.
fn gather(db: &Mutex<Database>, reporter: &Reporter, ids: &[i64]) -> Result<Gathered, GatherStop> {
    let (mut stored, mut hulls) =
        scan::load_extents_and_hulls(db, ids).map_err(GatherStop::Failed)?;
    let (missing, outlines_only) = scan::ids_needing_scan(ids, &stored, &hulls);
    let outcome = scan::scan_missing(db, reporter, &missing, outlines_only);
    if outcome.cancelled {
        return Err(GatherStop::Cancelled);
    }
    if !missing.is_empty() {
        let (fresh_extents, fresh_hulls) =
            scan::load_extents_and_hulls(db, &missing).map_err(GatherStop::Failed)?;
        stored.extend(fresh_extents);
        hulls.extend(fresh_hulls);
    }
    outcome.remove_unusable(&mut stored, &mut hulls);
    scan::merge_measured(&mut stored, &mut hulls, outcome.measured);
    Ok(Gathered {
        stored,
        hulls,
        scanned: !missing.is_empty(),
        save_failures: outcome.save_failures,
        concave_unresolved: outcome.concave_unresolved,
        unresolved: outcome.unresolved,
        incomplete: outcome.incomplete.len(),
    })
}

/// Takes the window out of the running state, however the run ended: the job's ticket ends
/// and the progress display is cleared, with the bar at `progress`.
pub(super) fn leave_running(host: &Rc<Host>, progress: f32) {
    start::end_plan_job(host);
    let model = host.window.global::<RoughPlanModel>();
    model.set_running(false);
    model.set_stage("".into());
    model.set_best_so_far_text("".into());
    model.set_progress_fraction(progress);
}

/// How a run ended for the cutter.
#[derive(Debug, PartialEq, Eq)]
enum RunEnd {
    /// The layouts of the plan are on screen.
    Finished,
    /// The cutter asked for the end.
    Cancelled,
    /// The plan could not run or could not be shown; the message is for the window's
    /// `error_text`.
    Failed(String),
}

/// The run is over: the progress goes, and the window says how it ended. A tutorial step may
/// wait for a finished plan, and the result cards are on screen by now.
fn end_run(host: &Rc<Host>, end: RunEnd) {
    let progress = if end == RunEnd::Finished { 1.0 } else { 0.0 };
    #[cfg(feature = "ui-harness")]
    let receipt = plan_receipt(host, &end);
    leave_running(host, progress);
    match end {
        RunEnd::Finished => {
            if let Some(main) = host.main.upgrade() {
                raise(&main, ROUGH_PLAN_FINISHED);
            }
        }
        // The results the run set aside come back, so a run without layouts of its own
        // never leaves an empty list behind.
        RunEnd::Cancelled => {
            start::restore_previous(host);
            super::saved::show_status(host, CANCELLED_MESSAGE);
        }
        RunEnd::Failed(message) => {
            start::restore_previous(host);
            super::saved::show_error(host, &message);
        }
    }
    // The material list that waited for the run is shown now.
    host::run_over(host);
    #[cfg(feature = "ui-harness")]
    if let Some((action, receipt)) = receipt {
        crate::harness_support::note_plan_ended(action, receipt);
    }
}

#[cfg(feature = "ui-harness")]
fn plan_receipt(host: &Host, end: &RunEnd) -> Option<(u64, crate::harness_effects::PlanReceipt)> {
    use crate::harness_effects::{PlanEnd, PlanReceipt};

    let mut session = host.session.borrow_mut();
    let action = session.plan_action.take()?;
    let end = match end {
        RunEnd::Finished => PlanEnd::Finished,
        RunEnd::Cancelled => PlanEnd::Cancelled,
        RunEnd::Failed(_) => PlanEnd::Failed,
    };
    let result_identity =
        (end == PlanEnd::Finished).then(|| session.run.revision.identity());
    Some((action, PlanReceipt { end, result_identity }))
}

/// What the worker of a run hands back.
enum RunAnswer {
    /// The plan and its formatted rows, or why they could not be formatted.
    Layouts {
        /// The plan of the run.
        plan: Box<ShownPlan>,
        /// Its rows.
        rendered: Result<results::Rendered, String>,
    },
    /// The cutter asked for the end.
    Cancelled,
    /// The plan could not run; the message is for the window's `error_text`.
    Failed(String),
}

/// The answer for `outcome`: a finished plan gets its rows here, on the run's own thread, so no
/// second thread can be refused.
fn answer_of(db: &Mutex<Database>, outcome: PlanOutcome, reporter: &Reporter) -> RunAnswer {
    match outcome {
        PlanOutcome::Done(_) if reporter.cancelled() => RunAnswer::Cancelled,
        PlanOutcome::Done(plan) => {
            reporter.report("Preparing the layouts...", 1.0, true);
            #[cfg(feature = "ui-harness")]
            crate::harness_support::PLAN_FORMAT_WORKERS.wait();
            #[cfg(feature = "ui-harness")]
            if crate::harness_support::take_plan_format_fault() {
                return RunAnswer::Layouts {
                    plan,
                    rendered: Err("Could not format the layouts.".to_owned()),
                };
            }
            let rendered = results::render_result(db, &plan, None, None);
            RunAnswer::Layouts { plan, rendered }
        }
        PlanOutcome::Cancelled => RunAnswer::Cancelled,
        PlanOutcome::Failed(message) => RunAnswer::Failed(message),
    }
}

/// The answer that counts: once the cutter asked for the end, it is a cancel, whatever the
/// worker sent.
fn unless_cancelled(answer: RunAnswer, cancelled: bool) -> RunAnswer {
    if cancelled {
        RunAnswer::Cancelled
    } else {
        answer
    }
}

/// Shows a finished run on the UI thread. The window keeps its progress display until
/// the result rows are pushed, so it never flashes an empty result list.
fn apply_outcome(host: &Rc<Host>, answer: RunAnswer) {
    match answer {
        RunAnswer::Layouts { plan, rendered } => {
            let end = results::show_run(host, *plan, rendered);
            end_run(host, end);
        }
        RunAnswer::Cancelled => end_run(host, RunEnd::Cancelled),
        RunAnswer::Failed(message) => end_run(host, RunEnd::Failed(message)),
    }
}

/// Runs [`run_plan`] on a named worker thread. Whatever happens there, the one
/// completion push runs afterwards (a panic is caught and reported as an error).
pub fn spawn_worker(
    ui_weak: Weak<RoughPlannerWindow>,
    db: Arc<Mutex<Database>>,
    job: PlanJob,
    cancel: Arc<AtomicBool>,
) -> std::io::Result<()> {
    start_thread_sized("rough-plan", WORKER_STACK_BYTES, move || {
        #[cfg(feature = "ui-harness")]
        crate::harness_support::PLAN_WORKERS.wait();
        let run_flag = Arc::clone(&cancel);
        let reporter = Reporter::new(ui_weak.clone(), cancel);
        let answer = catch_unwind(AssertUnwindSafe(|| {
            answer_of(&db, run_plan(&db, &job, &reporter), &reporter)
        }))
        .unwrap_or_else(|payload| {
            let message = panic_text(&*payload);
            warn!("Rough planner panicked: {message}");
            RunAnswer::Failed(format!("Internal error: {message}"))
        });
        let _ = ui_weak.upgrade_in_event_loop(move |_ui| {
            on_host(|host| {
                // A window closed and opened again meanwhile is a new host: the old
                // run's outcome is not its own.
                let is_this_run = host
                    .session
                    .borrow()
                    .cancel
                    .as_ref()
                    .is_some_and(|flag| Arc::ptr_eq(flag, &run_flag));
                if is_this_run {
                    let cancelled = run_flag.load(Ordering::Relaxed);
                    apply_outcome(host, unless_cancelled(answer, cancelled));
                }
            });
        });
    })
    .map(|_handle| ())
}

/// Registers the Plan, Cancel, keep-toggle, re-plan and Plan Again with More Time callbacks
/// on the planner window.
pub(super) fn setup_run_callbacks(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    model.on_plan(|| on_host(start_plan));
    model.on_replan_loaded(|| on_host(start_plan));
    model.on_plan_more_time(|| on_host(start::plan_more_time));
    model.on_cancel(|| on_host(start::cancel_plan));
    model.on_toggle_keep(|index| on_host(|host| start::toggle_keep(host, index)));
    model.on_confirm_replace(|replace| on_host(|host| start::answer_replace(host, replace)));
}
