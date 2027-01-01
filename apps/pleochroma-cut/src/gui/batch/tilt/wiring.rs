//! Top-level UI wiring for the tilt-curve batch: starting one, the confirm-step dialog,
//! and the Slint callback registrations. See `gui::batch::tilt` for the batch itself.

use super::{
    engine::{
        BatchContext, LaneShared, LiveProgress, RemoteFetch, local_sweep, remote_fetch,
        run_batch_lanes, storage_wait,
    },
    scan::spawn_missing_tilt_curve_scan,
    sizing::lane_sizing,
};
use crate::{
    BatchModel, LibraryModel, MainWindow,
    bridge::{library::source::LibrarySource, preview_render, render_thread::RenderContext},
    gui::{
        background::Lost,
        batch::{
            LibraryBatchEnd,
            batch_end::LibraryBatch,
            batch_queue::{
                BatchHandle as TiltBatchHandle, BatchStop, LanePlan, WorkQueue, local_lane_count,
                remote_lane_count,
            },
            design_tally::{DesignReport, Tally},
            failures::BatchFailures,
            lanes::{lost_batch_sentence, lost_lanes_sentence},
            remote_dispatch::LaneClock,
            remote_peer::RemotePeer,
            skipped_designs::SkippedDesigns,
            stored_materials::StoredMaterials,
            tell_hidden_end,
            regenerate_all::{
                Counted, NO_DESIGNS, OfferScope, ScanErrorAction, ScopeKind, all_choice_label,
                asked_by, confirmed_ids, missing_choice_label, next_scope_generation,
                offer_blocked, refused_for_remote_library, scan_error_action, scope_is_current,
                set_offered_ids, set_offered_missing,
            },
        },
        long_jobs::{self, JobSpec, JobTicket},
        messages::MessageKind,
    },
    settings::{LiveComputeTarget, SettingsPersister, WorkerSettings},
};
use pleochroma_editor::long_jobs::LongJob;
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model, Weak};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
};

/// The remote and compute-target settings of [`spawn_tilt_batch`], bundled to keep that
/// function under clippy's argument-count lint (as `PreviewBatchSettings` does).
pub struct TiltBatchSettings {
    /// The remote endpoint's connection (`AppSettings::remote`), if one is configured.
    pub worker: Option<WorkerSettings>,
    pub live_compute_target: LiveComputeTarget,
    /// How many designs the batch keeps in flight on the remote at once
    /// (`AppSettings::remote_batch_lanes`); read through [`remote_lane_count`], which
    /// limits it to `1..=32`.
    pub remote_batch_lanes: u32,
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
        // A count, not a bool: the preview batch, this batch and a hi-res export
        // queue can be in flight at once, so this releases only its own claim (see
        // `RenderContext::export_active_count`).
        RenderContext::lock(&self.render_ctx).export_active_count -= 1;
    }
}

/// What tells one batch from the next and lists it as running.
pub struct BatchRun {
    /// The id of this batch.
    batch_id: u64,
    /// The counter of the newest batch.
    current_batch_id: Arc<AtomicU64>,
    /// The batch's long job; the batch thread holds it until it ends.
    ticket: JobTicket,
}

/// Puts the dialog on its last step: how the batch ended, and `line` as the summary. A dialog
/// that is hidden says the line in a message, a warning when `designs_failed`.
fn end_dialog(ui: &MainWindow, end: LibraryBatchEnd, line: &str, designs_failed: bool) {
    let model = ui.global::<BatchModel>();
    model.set_tilt_heading(end.heading(LibraryBatch::TiltCurves).into());
    model.set_tilt_summary(line.into());
    model.set_tilt_done(true);
    tell_hidden_end(ui, !model.get_tilt_visible(), line, end, designs_failed);
}

/// The end of the sweep of the open design, on the dialog that the run owns.
pub(in crate::gui) fn end_single(ui: &MainWindow, end: LibraryBatchEnd, line: &str) {
    end_dialog(ui, end, line, false);
}

/// Reports a library scan that could not read everything (it lists nothing) to whoever asked for
/// it: in the dialog whose confirm step waits for the count, as a toast when nobody waits, and
/// not at all when a newer dialog, or the closing of the question, (`generation`, see
/// [`asked_by`]) took over.
pub(super) fn show_scan_error(ui: &MainWindow, line: &str, generation: Option<u64>) {
    let model = ui.global::<BatchModel>();
    let asked = asked_by(ui, ScopeKind::Tilt, generation);
    match scan_error_action(model.get_tilt_confirming(), asked) {
        ScanErrorAction::ShowInDialog => {
            model.set_tilt_confirming(false);
            model.set_tilt_visible(true);
            end_dialog(ui, LibraryBatchEnd::Failed, line, false);
        }
        ScanErrorAction::Toast => crate::gui::show_toast(ui, line, MessageKind::Error),
        ScanErrorAction::Ignore => {}
    }
}

/// Runs the library search again when a tilt-performance filter is set, after curves were
/// stored: the list and the count of excluded designs are decided from the stored curves.
pub fn refresh_filtered_list(ui: &MainWindow) {
    let library = ui.global::<LibraryModel>();
    if library.get_performance_filters().row_count() > 0 {
        library.invoke_filters_changed();
    }
}

/// The dialog's last line for the answer of the batch thread, a dead or refused one included.
fn result_line(answer: &Result<Result<DesignReport, String>, Lost>) -> String {
    match answer {
        Ok(Ok(report)) => report.line(),
        Ok(Err(sentence)) => sentence.clone(),
        Err(lost) => lost_batch_sentence(
            lost,
            "No tilt curves were computed",
            "The tilt-curve batch ended early",
        ),
    }
}

/// Shows how a batch ended, unless a newer batch has taken the dialog over. `batch` is the id of
/// this batch and the counter of the newest one.
fn land_batch(
    ui: &MainWindow,
    batch: (u64, &AtomicU64),
    answer: &Result<Result<DesignReport, String>, Lost>,
) {
    let (batch_id, newest) = batch;
    if newest.load(Ordering::SeqCst) != batch_id {
        return;
    }
    let line = result_line(answer);
    let end = LibraryBatchEnd::of(answer, |outcome| outcome.cancelled);
    let designs_failed = matches!(answer, Ok(Ok(report)) if report.counts.failed > 0);
    end_dialog(ui, end, &line, designs_failed);
    if matches!(answer, Ok(Ok(report)) if report.counts.computed > 0) {
        refresh_filtered_list(ui);
    }
}

/// Starts a tilt-curve batch over `entry_ids` on a background thread and returns a handle
/// that cancels it.
pub fn spawn_tilt_batch(
    ui: &MainWindow,
    db: Arc<Mutex<Database>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    settings: TiltBatchSettings,
    entry_ids: Vec<i64>,
    // The landing shows the summary only while the batch is still the newest (see
    // [`start_batch`]).
    run: BatchRun,
) -> TiltBatchHandle {
    let BatchRun {
        batch_id,
        current_batch_id,
        ticket,
    } = run;
    let work_ctx = Arc::clone(&render_ctx);
    let ui_weak = ui.as_weak();

    TiltBatchHandle::start(
        "tilt-batch",
        ui,
        &render_ctx,
        move |stop| {
            run_tilt_work(
                &ui_weak,
                &db,
                &work_ctx,
                &settings,
                entry_ids,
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
fn run_tilt_work(
    ui_weak: &Weak<MainWindow>,
    db: &Mutex<Database>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings: &TiltBatchSettings,
    entry_ids: Vec<i64>,
    stop: &BatchStop,
    ticket: JobTicket,
) -> Result<DesignReport, String> {
    let cancel = stop.flag();
    let design_total = u32::try_from(entry_ids.len()).unwrap_or(u32::MAX);
    if cancel.load(Ordering::Acquire) {
        return Ok(DesignReport {
            design_total,
            what: "tilt curves",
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
        !crate::harness_support::take_batch_panic("tilt-batch"),
        "the batch dies as the test asked"
    );
    let remote_worker = settings.worker.as_ref();
    // See `gui::batch::batch_queue::LanePlan` for what each `LiveComputeTarget` runs.
    let plan = LanePlan::for_target(settings.live_compute_target, remote_worker.is_some())
        .map_err(|none| none.sentence("No tilt curves were computed"))?;
    let material_candidates = preview_render::ri_candidates();
    let materials = StoredMaterials::read(db)
        .map_err(|e| format!("No tilt curves were computed: {e:#}."))?;
    // Lanes follow the work: a pool is capped by its setting (`local_lane_count`, one less
    // than the parallelism; `remote_lane_count`) and by the designs, and the cores are shared
    // among the local lanes that run, so one design is swept on all of them.
    let sizing = lane_sizing(
        plan,
        entry_ids.len(),
        local_lane_count(),
        remote_lane_count(settings.remote_batch_lanes),
        thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get),
    );

    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        db,
        material_candidates: &material_candidates,
        materials: &materials,
        retry_wait: &storage_wait,
        angle_table_entries: &angle_table_entries,
        failures: BatchFailures::default(),
        skipped: SkippedDesigns::default(),
    };

    let queue = Arc::new(WorkQueue::new(entry_ids));
    stop.watch(&queue);
    let tally = Tally::default();
    let progress = Mutex::new(LiveProgress::default());
    let sweep = local_sweep(sizing.inner_threads);
    let fetch = remote_worker.map(remote_fetch);

    let peer = RemotePeer::new(plan.fallback_to_local);
    let shared = LaneShared {
        ctx: &ctx,
        queue: &queue,
        tally: &tally,
        progress: &progress,
        cancel,
        design_total,
        local_lane_total: sizing.local_lanes,
        remote_lane_total: sizing.remote_lanes,
        sweep: &sweep,
        fetch: fetch.as_ref().map(|fetch| fetch as &RemoteFetch<'_>),
        peer: &peer,
        clock: LaneClock::real(),
    };

    // Lanes borrow `shared`, `queue`, `tally` and `progress` by reference:
    // `run_batch_lanes` joins every lane before it returns. Each lane takes its own
    // `Weak<MainWindow>` clone (see `LaneShared`).
    let lanes_lost = run_batch_lanes(&shared, plan, ui_weak);

    let cancelled = cancel.load(Ordering::Relaxed);
    // `_busy_guard` drops after this, releasing the render-context claim and ending the long
    // job.
    Ok(report_of(
        &ctx,
        &tally,
        &peer,
        design_total,
        lanes_lost,
        cancelled,
    ))
}

/// What the dialog says when the lanes have ended.
pub(super) fn report_of(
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
        what: "tilt curves",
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

/// Starts a batch for `entry_ids`.
///
/// It reads the remote endpoint and the persisted `LiveComputeTarget`
/// (`AppSettings::live_compute_target`, the live viewport's "Live Compute" setting) from
/// `settings_store`'s current snapshot. It mirrors `gui::batch::preview::wiring::start_batch`,
/// minus its preview-size settings.
///
/// Refuses (with a toast) while another batch runs. The running batch's handle must stay
/// reachable for cancel, so a second start would orphan it. Every accepted start bumps
/// `current_batch_id`, which [`spawn_tilt_batch`] compares before its final push.
fn start_batch(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    handle_slot: &Rc<RefCell<Option<TiltBatchHandle>>>,
    current_batch_id: &Arc<AtomicU64>,
    entry_ids: Vec<i64>,
) {
    if entry_ids.is_empty() {
        return;
    }
    let Some(ticket) = long_jobs::begin_or_tell(ui, JobSpec::plain(LongJob::TiltBatch)) else {
        return;
    };
    let snapshot = settings_store.snapshot();
    ui.global::<BatchModel>().set_tilt_single(false);
    ui.global::<BatchModel>().set_tilt_visible(true);
    ui.global::<BatchModel>().set_tilt_confirming(false);
    ui.global::<BatchModel>().set_tilt_done(false);
    ui.global::<BatchModel>().set_tilt_design_index(0);
    ui.global::<BatchModel>().set_tilt_eta(String::new().into());
    // `entry_ids.len()` is at most one catalogue's worth of rows (a few thousand in
    // the real corpus), nowhere near `i32::MAX`; saturate rather than wrap regardless.
    ui.global::<BatchModel>()
        .set_tilt_design_total(i32::try_from(entry_ids.len()).unwrap_or(i32::MAX));
    ui.global::<BatchModel>().set_tilt_local_active(0);
    ui.global::<BatchModel>().set_tilt_local_lane_total(0);
    ui.global::<BatchModel>()
        .set_tilt_remote_title(String::new().into());
    ui.global::<BatchModel>().set_tilt_remote_active(false);
    ui.global::<BatchModel>().set_tilt_remote_in_flight(0);
    ui.global::<BatchModel>()
        .set_tilt_summary(String::new().into());

    let batch_id = current_batch_id.fetch_add(1, Ordering::SeqCst) + 1;
    let handle = spawn_tilt_batch(
        ui,
        Arc::clone(db),
        Arc::clone(render_ctx),
        TiltBatchSettings {
            worker: snapshot.settings.remote_worker(),
            live_compute_target: snapshot.settings.live_compute_target,
            remote_batch_lanes: snapshot.settings.remote_batch_lanes,
        },
        entry_ids,
        BatchRun {
            batch_id,
            current_batch_id: Arc::clone(current_batch_id),
            ticket,
        },
    );
    *handle_slot.borrow_mut() = Some(handle);
}

/// A length as the `int` a Slint property holds, saturating instead of wrapping.
fn slint_len(len: usize) -> i32 {
    i32::try_from(len).unwrap_or(i32::MAX)
}

/// Opens the tilt question for `count` designs (`None` while they are still being counted),
/// without their ids. The answer is its ticket, `None` when a batch runs.
fn open_question(ui: &MainWindow, count: Option<usize>) -> Option<u64> {
    if offer_blocked(ui, ScopeKind::Tilt) {
        return None;
    }
    let ticket = next_scope_generation(ui, ScopeKind::Tilt);
    let model = ui.global::<BatchModel>();
    model.set_tilt_offer_count(count.map_or(-1, slint_len));
    model.set_tilt_offer_regenerate(false);
    model.set_tilt_single(false);
    // A new question: the result of the batch or count before it is not this one's.
    model.set_tilt_done(false);
    model.set_tilt_summary(String::new().into());
    model.set_tilt_confirming(true);
    model.set_tilt_visible(true);
    Some(ticket)
}

/// Opens the confirm step as a REGENERATION of `scope`.
///
/// The dialog offers "missing or outdated only" or "all". The missing set is the same scan
/// the filter panel's "Compute missing tilt curves" runs (`spawn_missing_tilt_curve_scan`),
/// done off the UI thread and restricted to the scope. Until it lands the pills read
/// "counting...". The answer is whether a question opened: none does for an empty set of
/// designs or while a batch runs.
pub fn offer_regeneration(ui: &MainWindow, db: &Arc<Mutex<Database>>, scope: OfferScope) -> bool {
    if matches!(&scope, OfferScope::Designs(ids) if ids.is_empty()) {
        return false;
    }
    let Some(generation) = open_question(ui, scope.known_count()) else {
        return false;
    };
    set_offered_ids(ui, ScopeKind::Tilt, scope.known_ids());
    let model = ui.global::<BatchModel>();
    model.set_tilt_offer_regenerate(true);
    model.set_tilt_offer_missing_only(true);
    model.set_tilt_offer_missing_count(-1);
    model.set_tilt_offer_missing_label(missing_choice_label(None).into());
    model.set_tilt_offer_all_label(all_choice_label(scope.known_count()).into());

    spawn_missing_tilt_curve_scan(
        ui.as_weak(),
        Arc::clone(db),
        scope,
        Some(generation),
        move |ui, counted| {
            if scope_is_current(ui, ScopeKind::Tilt, generation) {
                land_regeneration(ui, &counted);
            }
        },
    );
    true
}

/// Fills the open regeneration question with what the count found, or closes it for a library
/// without designs.
fn land_regeneration(ui: &MainWindow, counted: &Counted) {
    let model = ui.global::<BatchModel>();
    if counted.all.is_empty() {
        model.set_tilt_confirming(false);
        model.set_tilt_visible(false);
        crate::gui::show_toast(ui, NO_DESIGNS, MessageKind::Info);
        return;
    }
    set_offered_ids(ui, ScopeKind::Tilt, &counted.all);
    set_offered_missing(ui, ScopeKind::Tilt, &counted.missing);
    model.set_tilt_offer_count(slint_len(counted.all.len()));
    model.set_tilt_offer_missing_count(slint_len(counted.missing.len()));
    model.set_tilt_offer_all_label(all_choice_label(Some(counted.all.len())).into());
    model.set_tilt_offer_missing_label(missing_choice_label(Some(counted.missing.len())).into());
}

/// Wires up every tilt-curve-batch-related callback on `ui`:
///
/// - `tilt_cancel`/`tilt_close` -- the progress dialog's Cancel/Close.
///   Close also leaves single-design mode (`tilt_single`).
/// - `tilt_dismiss_offer`/`tilt_generate_confirmed` -- the confirm step's
///   two buttons.
/// - `compute_tilt_curves_for_entry` -- the "Compute Tilt Curves" entry of the two design
///   menus (`app.slint`, `diagram_list.slint`). It starts at once,
///   with no confirm step.
/// - `compute_missing_tilt_curves` -- the filter panel's "Compute Missing Tilt Curves"
///   button. It opens the confirm step at once and counts inside it with
///   [`super::scan::spawn_missing_tilt_curve_scan`]; when all is covered the question closes
///   with a message.
///
/// Called once at window setup. Unlike `gui::batch::preview::setup_preview_batch_callbacks`,
/// it starts no scan at startup (see [`super::scan::spawn_missing_tilt_curve_scan`]).
pub fn setup_tilt_batch_callbacks(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    let handle: Rc<RefCell<Option<TiltBatchHandle>>> = Rc::new(RefCell::new(None));
    // Shared by every `start_batch` call site below -- see that function's own doc
    // comment for why the completion push in `spawn_tilt_batch` compares against it.
    let current_batch_id: Arc<AtomicU64> = Arc::new(AtomicU64::new(0));

    let handle_cancel = Rc::clone(&handle);
    ui.global::<BatchModel>().on_tilt_cancel(move || {
        if let Some(h) = handle_cancel.borrow().as_ref() {
            h.cancel();
        }
    });

    let ui_weak_close = ui.as_weak();
    ui.global::<BatchModel>().on_tilt_close(move || {
        if let Some(ui) = ui_weak_close.upgrade() {
            ui.global::<BatchModel>().set_tilt_visible(false);
            ui.global::<BatchModel>().set_tilt_done(false);
            ui.global::<BatchModel>().set_tilt_single(false);
        }
    });

    let ui_weak_dismiss = ui.as_weak();
    ui.global::<BatchModel>().on_tilt_dismiss_offer(move || {
        if let Some(ui) = ui_weak_dismiss.upgrade() {
            // The count of the closed question is not wanted any more.
            next_scope_generation(&ui, ScopeKind::Tilt);
            ui.global::<BatchModel>().set_tilt_visible(false);
            ui.global::<BatchModel>().set_tilt_confirming(false);
        }
    });

    let db_confirm = Arc::clone(db);
    let render_ctx_confirm = Arc::clone(render_ctx);
    let settings_store_confirm = Arc::clone(settings_store);
    let handle_confirm = Rc::clone(&handle);
    let current_batch_id_confirm = Arc::clone(&current_batch_id);
    let ui_weak_confirm = ui.as_weak();
    ui.global::<BatchModel>()
        .on_tilt_generate_confirmed(move || {
            if let Some(ui) = ui_weak_confirm.upgrade() {
                // The exact ids, not the saturating `int` models the dialog shows.
                let ids = confirmed_ids(&ui, ScopeKind::Tilt);
                start_batch(
                    &ui,
                    &db_confirm,
                    &render_ctx_confirm,
                    &settings_store_confirm,
                    &handle_confirm,
                    &current_batch_id_confirm,
                    ids,
                );
            }
        });

    wire_library_starts(
        ui,
        source,
        db,
        render_ctx,
        settings_store,
        &handle,
        &current_batch_id,
    );
}

/// Wires the two starts that act on library rows: one design's curves, and the scan for the
/// designs that have none. A remote library is refused: the batch works on the local one.
fn wire_library_starts(
    ui: &MainWindow,
    source: &Arc<Mutex<LibrarySource>>,
    db: &Arc<Mutex<Database>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    handle: &Rc<RefCell<Option<TiltBatchHandle>>>,
    current_batch_id: &Arc<AtomicU64>,
) {
    let source_entry = Arc::clone(source);
    let db_entry = Arc::clone(db);
    let render_ctx_entry = Arc::clone(render_ctx);
    let settings_store_entry = Arc::clone(settings_store);
    let handle_entry = Rc::clone(handle);
    let current_batch_id_entry = Arc::clone(current_batch_id);
    let ui_weak_entry = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_compute_tilt_curves_for_entry(move |id: i32| {
            let Some(ui) = ui_weak_entry.upgrade() else {
                return;
            };
            if refused_for_remote_library(&ui, &source_entry, "compute tilt curves") {
                return;
            }
            start_batch(
                &ui,
                &db_entry,
                &render_ctx_entry,
                &settings_store_entry,
                &handle_entry,
                &current_batch_id_entry,
                vec![i64::from(id)],
            );
        });

    let source_scan = Arc::clone(source);
    let db_scan = Arc::clone(db);
    let ui_weak_scan = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_compute_missing_tilt_curves(move || {
            let Some(ui) = ui_weak_scan.upgrade() else {
                return;
            };
            if refused_for_remote_library(&ui, &source_scan, "compute tilt curves") {
                return;
            }
            let Some(ticket) = open_question(&ui, None) else {
                return;
            };
            set_offered_ids(&ui, ScopeKind::Tilt, &[]);
            spawn_missing_tilt_curve_scan(
                ui.as_weak(),
                Arc::clone(&db_scan),
                OfferScope::Library,
                Some(ticket),
                move |ui, counted| {
                    if scope_is_current(ui, ScopeKind::Tilt, ticket) {
                        land_missing(ui, &counted);
                    }
                },
            );
        });
}

/// Fills the open question of Compute Missing Tilt Curves with the designs the count found
/// without curves, or closes it when there are none.
fn land_missing(ui: &MainWindow, counted: &Counted) {
    let model = ui.global::<BatchModel>();
    if counted.missing.is_empty() {
        model.set_tilt_confirming(false);
        model.set_tilt_visible(false);
        crate::gui::show_toast(
            ui,
            "Every design in the library has current tilt curves.",
            MessageKind::Success,
        );
    } else {
        set_offered_ids(ui, ScopeKind::Tilt, &counted.missing);
        model.set_tilt_offer_count(slint_len(counted.missing.len()));
    }
}

#[cfg(test)]
mod tests;
