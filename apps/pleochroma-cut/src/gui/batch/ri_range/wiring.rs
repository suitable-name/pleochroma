//! The UI glue of the RI range batch: opening the dialog, counting the designs, starting and
//! cancelling a batch, and the summary. See `gui::batch::ri_range` for the batch itself.

use crate::gui::messages::MessageKind;
use super::{
    engine::{
        BatchContext, LaneShared, Progress, RangeFetch, ResolvedDesign, push_progress, run_lanes,
    },
    remote::fetch_range_remote,
};
use crate::{
    MainWindow, RiBatchModel,
    bridge::{library::source::LibrarySource, preview_render, render_thread::RenderContext},
    gui::{
        background::Lost,
        batch::{
            batch_end::{LibraryBatch, LibraryBatchEnd},
            batch_queue::{
                BatchHandle, BatchStop, LanePlan, Pool, WorkQueue, lane_totals, local_lane_count,
                remote_lane_count,
            },
            design_tally::{DesignReport, Tally},
            failures::BatchFailures,
            skipped_designs::SkippedDesigns,
            frosting_scan::still_skipped,
            lanes::{lost_batch_sentence, lost_lanes_sentence},
            regenerate_all::refused_for_remote_library,
            remote_dispatch::LaneClock,
            remote_peer::RemotePeer,
            stored_materials::StoredMaterials,
            tell_hidden_end,
        },
        long_jobs::{self, JobSpec, JobTicket},
        show_toast,
        thread_start::{refusal_sentence, start_or_tell},
    },
    settings::{LiveComputeTarget, SettingsPersister, WorkerSettings},
};
use pleochroma_editor::{long_jobs::LongJob, ri_range::THRESHOLD_VERSION};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle as _, Weak};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use tracing::warn;

/// The dialog's last line for the answer of the batch thread, a dead or refused one included.
fn result_line(answer: &Result<Result<DesignReport, String>, Lost>) -> String {
    match answer {
        Ok(Ok(report)) => report.line(),
        Ok(Err(sentence)) => sentence.clone(),
        Err(lost) => lost_batch_sentence(
            lost,
            "No RI ranges were computed",
            "The RI range batch ended early",
        ),
    }
}

/// Shows how a batch ended, unless a newer batch has taken the dialog over, and refreshes the
/// Material Reference list in any case: a batch that died has stored ranges too. `batch` is the
/// id of this batch and the counter of the newest one.
fn land_batch(
    ui: &MainWindow,
    batch: (u64, &AtomicU64),
    answer: &Result<Result<DesignReport, String>, Lost>,
) {
    crate::gui::material_reference::designs_changed();
    let (batch_id, newest) = batch;
    if newest.load(Ordering::SeqCst) != batch_id {
        return;
    }
    let line = result_line(answer);
    let end = LibraryBatchEnd::of(answer, |outcome| outcome.cancelled);
    end_dialog(ui, end, &line);
    let designs_failed = matches!(answer, Ok(Ok(report)) if report.counts.failed > 0);
    let hidden = !ui.global::<RiBatchModel>().get_visible();
    tell_hidden_end(ui, hidden, &line, end, designs_failed);
}

/// Puts the dialog on its last step: how the batch ended, and `line` as the summary.
fn end_dialog(ui: &MainWindow, end: LibraryBatchEnd, line: &str) {
    let model = ui.global::<RiBatchModel>();
    model.set_confirming(false);
    model.set_heading(end.heading(LibraryBatch::RiRanges).into());
    model.set_summary(line.into());
    model.set_done(true);
}

/// Ends the confirm step whose count failed; a question the cutter has closed or answered stays
/// as it is.
fn end_count(ui: &MainWindow, line: &str) {
    if !ui.global::<RiBatchModel>().get_confirming() {
        return;
    }
    end_dialog(ui, LibraryBatchEnd::Failed, line);
}

/// The designs of a batch: those with no current stored range first, then the rest. A design
/// listed twice is kept once. Each list arrives "Mine" first, then catalog, so a batch cancelled
/// early has done the user's own designs.
fn queue_order(missing: Vec<i64>, current: impl IntoIterator<Item = i64>) -> Vec<i64> {
    let mut seen: BTreeSet<i64> = BTreeSet::new();
    missing
        .into_iter()
        .chain(current)
        .filter(|id| seen.insert(*id))
        .collect()
}

/// The designs a batch goes through: every design of the library, "Mine" and catalog, that is
/// not ignored. The second value counts the designs that can get a range and have no current
/// one. A skipped design whose reason still holds is not counted and goes to the end of the
/// queue, so that the summary still names it.
///
/// The lists are library-wide, so they are read through a connection of their own to
/// `read_path` (one snapshot), and the shared lock is not held for them; only a library
/// without a file is read through `db`.
///
/// # Errors
///
/// The text shown to the user when the vault cannot be read: a failed scan is an error, never
/// "0 designs".
fn collect_designs(
    read_path: Option<&str>,
    db: &Mutex<Database>,
) -> Result<(Vec<i64>, usize), String> {
    let version = i64::from(THRESHOLD_VERSION);
    let lists = Database::with_read_connection_for(read_path, db, |library| {
        library.in_read_snapshot(|library| {
            (
                library.entries_missing_ri_range(version),
                library.library_ri_ranges(version),
                marked_designs(library),
            )
        })
    });
    let (missing, current, marked) = lists.map_err(|error| {
        warn!("Could not read the library for an RI range batch: {error:#}");
        format!("Could not read the library to list the designs: {error:#}")
    })?;
    let missing = missing.map_err(|error| {
        warn!("Could not list the designs without an RI range: {error:#}");
        format!("Could not read the library to list the designs without an RI range: {error:#}")
    })?;
    let current = current.map_err(|error| {
        warn!("Could not list the stored RI ranges: {error:#}");
        format!("Could not read the stored RI ranges from the library: {error:#}")
    })?;
    let marked = marked.map_err(|error| {
        warn!("Could not list the skipped designs: {error}");
        format!("Could not read the library to list the designs that are skipped: {error}")
    })?;
    let (skipped, missing): (Vec<i64>, Vec<i64>) =
        missing.into_iter().partition(|id| marked.contains(id));
    let missing_count = missing.len();
    let ids = queue_order(
        missing,
        current.into_iter().map(|(id, _, _)| id).chain(skipped),
    );
    Ok((ids, missing_count))
}

/// The designs of `library` whose skip mark still holds, judged by the materials of today.
///
/// # Errors
///
/// Why the materials or the marks could not be read.
fn marked_designs(library: &Database) -> Result<BTreeSet<i64>, String> {
    let materials = StoredMaterials::read_from(library).map_err(|error| format!("{error:#}"))?;
    still_skipped(library, &materials)
}

/// Shows `message` as the dialog's result when the design count of the confirm step failed, so
/// a failed read is not reported as an empty library. A dialog declined meanwhile stays closed.
fn push_scan_error(ui_weak: &Weak<MainWindow>, message: String) {
    let _ = ui_weak.upgrade_in_event_loop(move |ui| end_count(&ui, &message));
}

/// Releases the batch's claim on the render context and ends its long job when dropped,
/// however the batch ended.
struct BusyGuard {
    render_ctx: Arc<Mutex<RenderContext>>,
    /// Lists the batch as running until it is dropped.
    _ticket: JobTicket,
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        // A count, not a bool: other batches and exports can be in flight at once.
        RenderContext::lock(&self.render_ctx).export_active_count -= 1;
    }
}

/// The remote and compute-target settings of [`spawn_batch`], read from the settings snapshot when
/// a batch starts (so a change takes effect on the next batch and never touches a running one),
/// bundled as the tilt batch's `TiltBatchSettings` is.
struct RiBatchSettings {
    /// The remote endpoint's connection (`AppSettings::remote`), if one is configured.
    worker: Option<WorkerSettings>,
    /// Where the batch computes (`AppSettings::live_compute_target`, the "Live Compute" setting).
    live_compute_target: LiveComputeTarget,
    /// How many designs the batch keeps in flight on the remote at once
    /// (`AppSettings::remote_batch_lanes`); read through [`remote_lane_count`].
    remote_batch_lanes: u32,
}

/// What tells one batch from the next and lists it as running.
struct BatchRun {
    /// The id of this batch.
    batch_id: u64,
    /// The counter of the newest batch.
    current_batch_id: Arc<AtomicU64>,
    /// The batch's long job; the batch thread holds it until it ends.
    ticket: JobTicket,
}

/// Starts a batch on a background thread and returns a handle that cancels it.
///
/// The thread lists the designs itself, so the vault is read off the UI thread. The final summary
/// is shown only while the batch id of `run` is still the newest.
fn spawn_batch(
    ui: &MainWindow,
    db: Arc<Mutex<Database>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    settings: RiBatchSettings,
    run: BatchRun,
) -> BatchHandle {
    let BatchRun {
        batch_id,
        current_batch_id,
        ticket,
    } = run;
    let work_ctx = Arc::clone(&render_ctx);
    let ui_weak = ui.as_weak();
    BatchHandle::start(
        "ri-batch",
        ui,
        &render_ctx,
        move |stop| {
            run_ri_work(
                &ui_weak,
                &db,
                &work_ctx,
                &settings,
                stop,
                ticket,
            )
        },
        move |ui: &MainWindow, answer| {
            land_batch(ui, (batch_id, &current_batch_id), &answer);
        },
    )
}

/// The work of the batch thread.
///
/// # Errors
///
/// The sentence of a batch that could not start its work.
fn run_ri_work(
    ui_weak: &Weak<MainWindow>,
    db: &Mutex<Database>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings: &RiBatchSettings,
    stop: &BatchStop,
    ticket: JobTicket,
) -> Result<DesignReport, String> {
    let cancel = stop.flag();
    if cancel.load(Ordering::Acquire) {
        return Ok(DesignReport {
            what: "RI ranges",
            cancelled: true,
            ..DesignReport::default()
        });
    }
    RenderContext::lock(render_ctx).export_active_count += 1;
    let _busy_guard = BusyGuard {
        render_ctx: Arc::clone(render_ctx),
        _ticket: ticket,
    };
    #[cfg(any(test, feature = "ui-harness"))]
    assert!(
        !crate::harness_support::take_batch_panic("ri-batch"),
        "the batch dies as the test asked"
    );
    let worker = settings.worker.as_ref();
    // See `gui::batch::batch_queue::LanePlan` for what each `LiveComputeTarget` runs.
    let plan = LanePlan::for_target(settings.live_compute_target, worker.is_some())
        .map_err(|none| none.sentence("No RI ranges were computed"))?;
    let (ids, _) = collect_designs(crate::gui::reader_path().as_deref(), db)?;
    let design_total = u32::try_from(ids.len()).unwrap_or(u32::MAX);
    if cancel.load(Ordering::Acquire) {
        return Ok(DesignReport {
            design_total,
            what: "RI ranges",
            cancelled: true,
            ..DesignReport::default()
        });
    }
    let (local_lane_total, remote_lane_total) = lane_totals(
        plan,
        Pool {
            cap: local_lane_count(),
            work: ids.len(),
        },
        Pool {
            cap: remote_lane_count(settings.remote_batch_lanes),
            work: ids.len(),
        },
    );
    let peer = RemotePeer::new(plan.fallback_to_local);
    let fetch = worker.map(|worker| {
        move |design: &ResolvedDesign, cancel: &AtomicBool| {
            fetch_range_remote(worker, design, cancel)
        }
    });
    let material_candidates = preview_render::ri_candidates();
    // Read once for the whole batch, so every design resolves a material name against the
    // same custom-material list.
    let materials =
        StoredMaterials::read(db).map_err(|e| format!("No RI ranges were computed: {e:#}."))?;
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        db,
        material_candidates: &material_candidates,
        materials: &materials,
        skipped: SkippedDesigns::default(),
        failures: BatchFailures::default(),
        angle_table_entries: &angle_table_entries,
    };
    let queue = Arc::new(WorkQueue::new(ids));
    stop.watch(&queue);
    let tally = Tally::default();
    let progress = Mutex::new(Progress::default());
    let shared = LaneShared {
        ctx: &ctx,
        queue: &queue,
        tally: &tally,
        progress: &progress,
        cancel,
        peer: &peer,
        fetch: fetch.as_ref().map(|fetch| fetch as &RangeFetch<'_>),
        clock: LaneClock::real(),
        design_total,
        local_lane_total,
        remote_lane_total,
    };
    push_progress(ui_weak, &shared);
    // Lanes borrow `shared`, the queue and the flags by reference: `run_lanes` joins every
    // lane before it returns.
    let lanes_lost = run_lanes(&shared, plan, ui_weak);

    let cancelled = cancel.load(Ordering::Relaxed);
    // `_busy_guard` drops after this: the render-context claim is released and the long job
    // ends.
    Ok(report_of(
        &ctx,
        &tally,
        &peer,
        design_total,
        lanes_lost,
        cancelled,
    ))
}

/// What the finished batch of `design_total` designs tells the cutter.
fn report_of(
    ctx: &BatchContext<'_>,
    tally: &Tally,
    peer: &RemotePeer,
    design_total: u32,
    lanes_lost: u32,
    cancelled: bool,
) -> DesignReport {
    let counts = tally.counts();
    let not_reached = counts.not_reached(design_total);
    DesignReport {
        what: "RI ranges",
        counts,
        design_total,
        angle_table: super::super::angle_table_count(ctx.angle_table_entries),
        cancelled,
        details: format!(
            "{}{}{}{}",
            lost_lanes_sentence(lanes_lost, not_reached, cancelled),
            ctx.skipped.summary(),
            ctx.failures.summary(),
            peer.end_sentence()
        ),
    }
}

/// Counts the designs for the confirm step off the UI thread and shows the counts, unless the
/// dialog was declined meanwhile.
fn spawn_count(ui_weak: Weak<MainWindow>, db: Arc<Mutex<Database>>) {
    let refused = |ui: &MainWindow, error: &std::io::Error| {
        let sentence = refusal_sentence("The designs could not be counted", error);
        end_count(ui, &sentence);
    };
    start_or_tell("ri-count", &ui_weak.clone(), refused, move || {
        let (total, missing) = match collect_designs(crate::gui::reader_path().as_deref(), &db) {
            Ok((ids, missing)) => (ids.len(), missing),
            Err(message) => {
                push_scan_error(&ui_weak, message);
                return;
            }
        };
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            let model = ui.global::<RiBatchModel>();
            if !model.get_confirming() {
                return;
            }
            model.set_design_count(i32::try_from(total).unwrap_or(i32::MAX));
            model.set_missing_count(i32::try_from(missing).unwrap_or(i32::MAX));
        });
    });
}

/// Opens the dialog: the progress of a batch that is already running, or the confirm step with
/// its counts. A batch that runs works on the local library, so its progress opens whatever
/// library is shown; a new one is refused while a remote library is shown or another library
/// batch runs.
fn open_dialog(ui: &MainWindow, db: &Arc<Mutex<Database>>, source: &Mutex<LibrarySource>) {
    let model = ui.global::<RiBatchModel>();
    if model.get_running() {
        model.set_visible(true);
        model.set_confirming(false);
        return;
    }
    if refused_for_remote_library(ui, source, "compute RI ranges") {
        return;
    }
    if let Some(sentence) = long_jobs::refusal(LongJob::RiRangeBatch) {
        show_toast(ui, &sentence, MessageKind::Info);
        return;
    }
    model.set_visible(true);
    model.set_done(false);
    model.set_design_count(-1);
    model.set_missing_count(-1);
    model.set_confirming(true);
    spawn_count(ui.as_weak(), Arc::clone(db));
}

/// Starts a batch from the confirm step.
///
/// The remote endpoint, the compute target and the remote lane count come from `settings_store`'s
/// current snapshot, as the tilt batch's start reads them.
fn start_batch(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    handle_slot: &Rc<RefCell<Option<BatchHandle>>>,
    current_batch_id: &Arc<AtomicU64>,
) {
    let model = ui.global::<RiBatchModel>();
    if model.get_running() {
        return;
    }
    let Some(ticket) = long_jobs::begin_or_tell(ui, JobSpec::plain(LongJob::RiRangeBatch)) else {
        return;
    };
    let snapshot = settings_store.snapshot();
    let total = model.get_design_count().max(0);
    model.set_confirming(false);
    model.set_done(false);
    model.set_design_index(0);
    model.set_design_total(total);
    model.set_eta(String::new().into());
    model.set_lanes_active(0);
    model.set_lanes_total(0);
    model.set_summary(String::new().into());
    model.set_heading(String::new().into());
    let batch_id = current_batch_id.fetch_add(1, Ordering::SeqCst) + 1;
    let handle = spawn_batch(
        ui,
        Arc::clone(db),
        Arc::clone(render_ctx),
        RiBatchSettings {
            worker: snapshot.settings.remote_worker(),
            live_compute_target: snapshot.settings.live_compute_target,
            remote_batch_lanes: snapshot.settings.remote_batch_lanes,
        },
        BatchRun {
            batch_id,
            current_batch_id: Arc::clone(current_batch_id),
            ticket,
        },
    );
    *handle_slot.borrow_mut() = Some(handle);
}

/// Wires every `RiBatchModel` callback: `open_batch`, `start`, `cancel` and `close`.
///
/// `cancel` stops a running batch, its local lanes and its remote dispatchers alike (what is
/// finished stays stored), and otherwise declines the confirm step. Called once at window setup.
/// `settings_store` supplies the remote endpoint, the compute target and the remote lane count
/// each time a batch starts.
pub(in crate::gui) fn setup(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    let handle: Rc<RefCell<Option<BatchHandle>>> = Rc::new(RefCell::new(None));
    // The completion push compares against it, so a finished older batch never overwrites the
    // dialog of a newer one.
    let current_batch_id: Arc<AtomicU64> = Arc::new(AtomicU64::new(0));
    let model = ui.global::<RiBatchModel>();

    let ui_weak_open = ui.as_weak();
    let db_open = Arc::clone(db);
    let source_open = Arc::clone(source);
    model.on_open_batch(move || {
        if let Some(ui) = ui_weak_open.upgrade() {
            open_dialog(&ui, &db_open, &source_open);
        }
    });

    let ui_weak_start = ui.as_weak();
    let db_start = Arc::clone(db);
    let render_ctx_start = Arc::clone(render_ctx);
    let settings_store_start = Arc::clone(settings_store);
    let handle_start = Rc::clone(&handle);
    let current_batch_id_start = Arc::clone(&current_batch_id);
    model.on_start(move || {
        if let Some(ui) = ui_weak_start.upgrade() {
            start_batch(
                &ui,
                &db_start,
                &render_ctx_start,
                &settings_store_start,
                &handle_start,
                &current_batch_id_start,
            );
        }
    });

    let ui_weak_cancel = ui.as_weak();
    let handle_cancel = Rc::clone(&handle);
    model.on_cancel(move || {
        let Some(ui) = ui_weak_cancel.upgrade() else {
            return;
        };
        let model = ui.global::<RiBatchModel>();
        if model.get_running() {
            if let Some(handle) = handle_cancel.borrow().as_ref() {
                handle.cancel();
            }
        } else {
            model.set_visible(false);
            model.set_confirming(false);
        }
    });

    let ui_weak_close = ui.as_weak();
    model.on_close(move || {
        if let Some(ui) = ui_weak_close.upgrade() {
            let model = ui.global::<RiBatchModel>();
            model.set_visible(false);
            model.set_done(false);
        }
    });
}

#[cfg(test)]
mod tests;
