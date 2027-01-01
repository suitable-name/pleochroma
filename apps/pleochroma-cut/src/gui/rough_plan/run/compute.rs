//! Assemble and validate the combinations returned by the planning search.

use super::{
    Candidates, GatherStop, LibraryStore, PlanJob, PlanOutcome, Reporter, ResultsSource,
    RowsBasis, ShownPlan, gather, stages, tracker::Tracker,
};
use crate::{
    gui::{
        batch::batch_queue::local_lane_count,
        rough_plan::{
            format::load_titles,
            plan_color::PlanColor,
            saved::{dto::DesignShape, format::design_shape},
        },
    },
    plan_limit::{clamp_limit_secs, nothing_found_message, stop_note},
};
use pleochroma_cut_core::rough_plan::{
    PlanHooks, PlanPath, RoughLayout,
    job::{
        self, JobRun, LockedOnly, SkippedDesigns, leftover_settings, locked_extents,
        locked_only_run, run_job, validate_job as validate_core_job,
    },
    orientation::PlanSettingsOverrides,
    shaped::set_lane_start,
};
use pleochroma_editor::rough_planner::{
    progress::SCAN_BAND,
    texts::{ScanNotes, SearchFacts, plan_note, search_summary},
};
use pleochroma_vault::{
    db::sqlite::Database,
    model::solid_extents::{SolidExtents, StoredSolidExtents},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Mutex,
    time::Instant,
};

/// Whether the job's rough and its locked stones can be planned at all.
fn validate_job(job: &PlanJob) -> Result<(), String> {
    validate_core_job(&job.job)
}

/// What a run knows about its designs beside the core's answer.
struct Found {
    /// The rows the search planned with, the locked stones' rows added.
    stored: BTreeMap<i64, StoredSolidExtents>,
    /// The tail of `plan_note`.
    note: String,
    /// How many designs were selected.
    selected: usize,
    elapsed_secs: f64,
    /// Whether the time limit (and not a cancel) ended the search.
    stopped: bool,
}

/// The outcome of a finished search: the one place that words and packs it.
fn finish_run(db: &Mutex<Database>, job: &PlanJob, run: JobRun, found: Found) -> PlanOutcome {
    let Found {
        stored,
        note,
        selected,
        elapsed_secs,
        stopped,
    } = found;
    let limit_secs = u64::from(clamp_limit_secs(job.time_limit_secs));
    if stopped && run.layouts.is_empty() {
        return PlanOutcome::Failed(nothing_found_message(limit_secs));
    }
    let titles = load_titles(db, &run.layouts);
    let shapes = planned_shapes(&stored, &run.layouts);
    let stop = stopped.then(|| stop_note(limit_secs));
    let summary = search_summary(&SearchFacts {
        run: &run,
        selected,
        elapsed_secs,
        note: &note,
        stop_note: stop.as_deref(),
    });
    let skipped = run.skipped.excluded;
    let assembled = (run.layouts, run.labels);
    finished(job, assembled, titles, shapes, summary, skipped, stopped)
}

/// The plan path of `job`: a plain block is planned by the block planner unless locked stones
/// leave their pieces out of it (which makes the rough a shaped one).
fn plan_path(job: &job::PlanJob) -> PlanPath {
    if job.locked.is_empty() && job::is_plain_block(&job.model, &job.settings) {
        PlanPath::PlainBlock
    } else {
        PlanPath::Shaped
    }
}

/// A point of a run between two reads of the library: what another writer does there must not
/// reach the plan in part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReadPoint {
    /// The locked stones' rows are read; the candidate designs are not yet.
    LockedRead,
    /// The candidate designs are gathered; the search has not started.
    Gathered,
    /// The search has ended; the titles are not read yet.
    Searched,
}

/// What a run lets its caller watch and steer: the points between two reads of the library, and
/// the clock of the time limit.
struct Watch<'a> {
    reached: &'a mut dyn FnMut(ReadPoint),
    clock: &'a (dyn Fn() -> Instant + Sync),
}

/// Runs a whole plan. Panics anywhere in it (including the scoped threads) reach the
/// caller, which catches them.
pub(super) fn run_plan(db: &Mutex<Database>, job: &PlanJob, reporter: &Reporter) -> PlanOutcome {
    // The harness may end this one plan at its time limit, by a clock of its own.
    #[cfg(feature = "ui-harness")]
    {
        if crate::harness_support::take_plan_limit_fault() {
            let clock = limit_after_found(reporter);
            let watch = Watch {
                reached: &mut |_| {},
                clock: &clock,
            };
            return run_plan_observed(db, job, reporter, watch);
        }
    }
    let watch = Watch {
        reached: &mut |_| {},
        clock: &Instant::now,
    };
    run_plan_observed(db, job, reporter, watch)
}

/// [`run_plan`], telling `watch` each [`ReadPoint`] as the run passes it (no lock is held
/// then), so a test can write to the library at exactly that point, and reading the time limit
/// from its clock.
fn run_plan_observed(
    db: &Mutex<Database>,
    job: &PlanJob,
    reporter: &Reporter,
    watch: Watch<'_>,
) -> PlanOutcome {
    let Watch { reached, clock } = watch;
    let started = Instant::now();
    if let Err(message) = validate_job(job) {
        return PlanOutcome::Failed(message);
    }
    let locked_ids: BTreeSet<_> = job.job.locked.iter().map(|stone| stone.entry_id).collect();
    let locked_extents = match locked_extents(&LibraryStore::new(db), &job.job, &locked_ids) {
        Ok(stored) => stored,
        Err(message) => return PlanOutcome::Failed(message),
    };
    reached(ReadPoint::LockedRead);
    match leftover_settings(&job.job.settings, job.job.locked.len(), locked_ids.len()) {
        Ok(Some(_)) => {}
        Ok(None) => {
            // Every stone slot is locked, so the library is not scanned.
            let store = LibraryStore::new(db);
            let run = match locked_only_run(&job.job, &store, LockedOnly::SlotsUsed) {
                Ok(run) => run,
                Err(message) => return PlanOutcome::Failed(message),
            };
            let found = Found {
                stored: locked_extents,
                note: String::new(),
                selected: 0,
                elapsed_secs: 0.0,
                stopped: false,
            };
            return finish_run(db, job, run, found);
        }
        Err(message) => return PlanOutcome::Failed(message),
    }
    let Candidates { ids, excluded } = match job.ids.resolve(db) {
        Ok(candidates) => candidates,
        Err(message) => return PlanOutcome::Failed(message),
    };
    let mut gathered = match gather(db, reporter, &ids) {
        Ok(gathered) => gathered,
        Err(GatherStop::Cancelled) => return PlanOutcome::Cancelled,
        Err(GatherStop::Failed(message)) => return PlanOutcome::Failed(message),
    };
    reached(ReadPoint::Gathered);
    let scan_band = if gathered.scanned { SCAN_BAND } else { 0.0 };
    let tracker = Tracker::new(reporter, scan_band, plan_path(&job.job))
        .with_limit(job.time_limit_secs)
        .with_clock(clock);
    set_lane_start(stages::lower_thread_priority);
    let mut core_job = job.job.clone();
    core_job.ids.clone_from(&ids);
    let store = LibraryStore::layered(db, &ids, &gathered);
    let run = match run_job(&core_job, &store, local_lane_count(), &tracker) {
        Ok(run) => run,
        Err(message) => return PlanOutcome::Failed(message),
    };
    reached(ReadPoint::Searched);
    if reporter.cancelled() {
        return PlanOutcome::Cancelled;
    }
    // No event follows the run.
    let stopped = tracker.time_stopped();
    if run.stopped && !stopped {
        return ended_without_layouts(tracker.lane_spawn_failed());
    }
    // Rows that exist but are not plannable (angle table, preform-bounded) are
    // "skipped"; ids with no row at all could not be loaded or measured (they are not
    // saved, so the next run retries them) and are named in the summary instead.
    let skipped = SkippedDesigns {
        excluded: run.skipped.excluded,
        unmeasured: ids
            .len()
            .saturating_sub(gathered.stored.len())
            .saturating_sub(gathered.concave_unresolved)
            .saturating_sub(gathered.unresolved)
            .saturating_sub(gathered.incomplete),
        concave: gathered.concave_unresolved,
        no_outline: run.skipped.no_outline,
    };
    let scan = ScanNotes {
        unresolved: gathered.unresolved,
        incomplete: gathered.incomplete,
        save_failures: gathered.save_failures,
    };
    let note = plan_note(excluded, &skipped, &scan);
    // A locked design that is also a candidate keeps the row the search planned with: the
    // locked rows were read before the gathering and may be of an older revision.
    for (id, row) in locked_extents {
        gathered.stored.entry(id).or_insert(row);
    }
    let found = Found {
        stored: gathered.stored,
        note,
        selected: ids.len(),
        elapsed_secs: started.elapsed().as_secs_f64(),
        stopped,
    };
    finish_run(db, job, run, found)
}

/// A clock for a plan that must end at its time limit WITH layouts. It stands still at the
/// moment it was made and jumps a day ahead once the line under the progress bar counts layouts
/// (the core's `PlanHint::Found` put them there). So neither the wall clock nor the number of
/// lanes decides where the plan stops.
#[cfg(any(test, feature = "ui-harness"))]
fn limit_after_found(reporter: &Reporter) -> impl Fn() -> Instant + Sync + '_ {
    let start = Instant::now();
    move || {
        if reporter.best_text().contains(" so far") {
            start + std::time::Duration::from_secs(u64::from(crate::plan_limit::MAX_LIMIT_SECS))
        } else {
            start
        }
    }
}

/// What the planner window says when the system would not start a planner thread.
pub(super) const LANE_SPAWN_MESSAGE: &str = "The operating system could not start a planner thread, so the plan stopped. Close other programs and plan again.";

/// The outcome of a search that gave nothing. The core ends a plan the same way for a cancel and
/// for a planner thread the system refused; `lane_spawn_failed` says which.
fn ended_without_layouts(lane_spawn_failed: bool) -> PlanOutcome {
    if lane_spawn_failed {
        PlanOutcome::Failed(LANE_SPAWN_MESSAGE.to_string())
    } else {
        PlanOutcome::Cancelled
    }
}

/// The shape of every design the layouts use, as this run measured it (designs whose
/// planes did not close have no shape).
fn planned_shapes(
    stored: &BTreeMap<i64, StoredSolidExtents>,
    layouts: &[RoughLayout],
) -> BTreeMap<i64, DesignShape> {
    shapes_of(
        layouts
            .iter()
            .flat_map(|layout| layout.stones.iter().map(|stone| stone.entry_id)),
        stored,
        design_shape,
    )
}

/// [`planned_shapes`] for the ids of every stone: each distinct id is measured ONCE (a plan of
/// 500 stones of 5 designs formats floats 5 times, not 500).
fn shapes_of(
    ids: impl IntoIterator<Item = i64>,
    stored: &BTreeMap<i64, StoredSolidExtents>,
    mut shape: impl FnMut(&SolidExtents) -> DesignShape,
) -> BTreeMap<i64, DesignShape> {
    let distinct: BTreeSet<i64> = ids.into_iter().collect();
    distinct
        .into_iter()
        .filter_map(|id| {
            let extents = stored.get(&id)?.extents.as_ref()?;
            Some((id, shape(extents)))
        })
        .collect()
}

/// The finished run of `job` with `layouts`; `stopped` is whether the time limit ended it.
fn finished(
    job: &PlanJob,
    (layouts, labels): (Vec<RoughLayout>, Vec<String>),
    titles: BTreeMap<i64, String>,
    shapes: BTreeMap<i64, DesignShape>,
    summary: String,
    skipped: usize,
    stopped: bool,
) -> PlanOutcome {
    PlanOutcome::Done(Box::new(ShownPlan {
        skipped,
        summary,
        base: layouts.clone(),
        // A fresh plan has no changed layout and no pose (a lock is no pose).
        basis: RowsBasis::default(),
        rows: std::sync::Arc::default(),
        data: None,
        layouts,
        plan_model: Some(job.job.model.clone()),
        source_frame: job.source_frame,
        plan_settings: Some(job.job.settings),
        material_name: job.job.material_name.clone(),
        weighed_ct: job.weighed_ct,
        candidate_source: job.candidate_source,
        titles,
        statuses: BTreeMap::new(),
        shapes,
        source: ResultsSource::Planned,
        plan_overrides: PlanSettingsOverrides {
            stones: BTreeMap::new(),
            ..job.job.overrides.clone()
        },
        labels,
        stopped_at_limit: stopped.then_some(clamp_limit_secs(job.time_limit_secs)),
        color: PlanColor::default(),
    }))
}

#[cfg(test)]
mod answer_tests;

#[cfg(test)]
mod snapshot_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Weak;
    use std::{
        sync::{Arc, atomic::AtomicBool},
        time::Duration,
    };

    #[test]
    fn the_test_clock_jumps_when_the_line_counts_layouts() {
        let reporter = Reporter::new(Weak::default(), Arc::new(AtomicBool::new(false)));
        let clock = limit_after_found(&reporter);
        let start = clock();
        reporter.set_best_text("1:10 left".to_string());
        assert_eq!(clock(), start);
        let found = "1 layout so far \u{b7} best 6.48 ct \u{b7} 1:10 left";
        reporter.set_best_text(found.to_string());
        assert_eq!(clock(), start + Duration::from_hours(24));
        assert_eq!(reporter.best_text(), found);
    }

    /// A search that gave nothing is a failure with the thread message when the system
    /// refused a planner thread, and a cancel otherwise.
    #[test]
    fn a_refused_planner_thread_is_a_failure_and_not_a_cancel() {
        assert!(matches!(
            ended_without_layouts(true),
            PlanOutcome::Failed(message) if message == LANE_SPAWN_MESSAGE
        ));
        assert!(matches!(
            ended_without_layouts(false),
            PlanOutcome::Cancelled
        ));
    }

    /// A plan of many stones of few designs measures each design once; the result is the same
    /// map a walk over every stone would give.
    #[test]
    fn each_distinct_design_of_a_plan_is_measured_once() {
        use pleochroma_vault::model::solid_extents::SolidExtentsSource;
        let extents = SolidExtents {
            width_caliper: 6.0,
            length_caliper: 8.0,
            width_axis: 6.0,
            length_axis: 8.0,
            height: 4.0,
            volume: 150.0,
        };
        let row = |extents| StoredSolidExtents {
            extents,
            source: SolidExtentsSource::DesignFile,
        };
        let stored = BTreeMap::from([
            (1, row(Some(extents))),
            (2, row(Some(extents))),
            (3, row(None)),
        ]);
        let ids: Vec<i64> = (0..500).map(|n| [1, 2, 3, 4, 2][n % 5]).collect();
        let mut calls = 0;
        let shapes = shapes_of(ids.iter().copied(), &stored, |e| {
            calls += 1;
            design_shape(e)
        });
        assert_eq!(
            calls, 2,
            "designs 1 and 2 only: 3 is unusable and 4 is unknown"
        );
        assert_eq!(shapes.keys().copied().collect::<Vec<_>>(), [1, 2]);
        assert_eq!(shapes[&1], design_shape(&extents));
    }
}
