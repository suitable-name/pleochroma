//! Top-level UI wiring for the preview batch: starting one, the answers of the confirm step and
//! the Slint callback registrations. The confirm step shared by every trigger is in `offer`.
//!
//! The batch itself is described in `gui::batch::preview`'s module doc.

mod ending;
mod offer;
#[cfg(test)]
mod tests;

use ending::land_batch;
#[cfg(test)]
use ending::{end_dialog, result_line};
pub(super) use ending::show_scan_error;
#[cfg(test)]
pub(super) use ending::summary_line;
pub use offer::offer_regeneration;
pub(super) use offer::{land_regeneration, open_offer, slint_len};

use crate::gui::messages::MessageKind;
use super::{
    engine::{
        BatchContext, DesignAccum, LaneShared, LiveProgress, Tally, build_items, run_batch_lanes,
    },
    import_choice::remember_choice,
    launch::{LaunchInputs, PreparedBatch},
    quality_controls,
    scan::{WantedPictures, spawn_missing_preview_scan},
};
use crate::{
    BatchModel, BuildDesignModel, GuideModel, LibraryModel, MainWindow,
    bridge::{library::source::LibrarySource, preview_render, render_thread::RenderContext},
    gui::{
        batch::{
            batch_queue::{BatchHandle as PreviewBatchHandle, BatchStop, WorkQueue},
            skipped_designs::SkippedDesigns,
            preview_cache::PreviewThumbnailCache,
            regenerate_all::{
                OfferEnv, OfferScope, ScopeKind, batch_dialog_open, confirmed_ids, offer_blocked,
                preview_dialog_closed, refused_for_remote_library, running_batch_now,
            },
            remote_lanes_setting::setup_remote_batch_lanes,
        },
        first_frame::run_after_first_frame,
        long_jobs::{self, JobSpec, JobTicket},
        thread_start::refusal_sentence,
    },
    settings::{ImportPreviewChoice, LiveComputeTarget, SettingsPersister, WorkerSettings},
};
use pleochroma_editor::long_jobs::LongJob;
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Weak};
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    rc::Rc,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

/// Which kind of picture a batch makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewMode {
    /// The traced previews, on every engine the Live Compute setting allows.
    Full,
    /// Fast solid stand-ins drawn on the CPU; the traced previews can follow later.
    Solid,
    /// Quick deterministic draft, distinct from the persistent thumbnail setting.
    Ray,
}

/// The final tally reported once to `on_done` when a batch ends, for any reason.
#[derive(Debug, Clone, Default)]
pub struct PreviewBatchOutcome {
    /// The first stored input that could not be read, if any (`BatchContext::note_unread`).
    pub unread_input: Option<String>,
    /// The batch's summary of skipped designs.
    pub skipped: String,
    pub generated: u32,
    pub failed: u32,
    /// Designs with only one of their two views stored.
    pub partial: u32,
    /// Designs whose geometry came from the angle table (no usable design file).
    pub angle_table: usize,
    pub cancelled: bool,
    /// Why the batch's picture size could not be drawn, if it was refused.
    pub size_refused: Option<preview_render::SolidPreviewError>,
    /// Pictures, drawn here or by the remote, that lost light to a failed field solve.
    pub lost_light: u32,
    /// Designs no lane finished: after a Cancel, or behind a lane that died.
    pub not_reached: u32,
    /// Lanes that ended by a panic.
    pub lanes_lost: u32,
    /// Why the remote could not be used any more, without a local lane.
    pub remote_over: Option<String>,
}

impl PreviewBatchOutcome {
    /// The outcome of a batch whose lanes have ended.
    pub(super) fn from_finished(
        ctx: &BatchContext<'_>,
        tally: &Tally,
        angle_table: usize,
        cancelled: bool,
    ) -> Self {
        Self {
            unread_input: ctx.unread_input.get().cloned(),
            skipped: ctx.skipped.summary(),
            ..Self::from_tally(tally, angle_table, cancelled)
        }
    }

    pub(super) fn from_tally(tally: &Tally, angle_table: usize, cancelled: bool) -> Self {
        Self {
            generated: tally.generated.load(Ordering::Relaxed),
            failed: tally.failed.load(Ordering::Relaxed),
            partial: tally.partial.load(Ordering::Relaxed),
            angle_table,
            cancelled,
            size_refused: tally.size_refused.get().copied(),
            unread_input: None,
            skipped: String::new(),
            lost_light: tally.lost_light.load(Ordering::Relaxed),
            not_reached: 0,
            lanes_lost: 0,
            remote_over: None,
        }
    }
}

/// Every setting [`spawn_preview_batch`] needs beyond the id list itself -- bundled
/// purely to keep that function's own argument count under clippy's limit (it already
/// has `ui_weak`/`db`/`render_ctx`/`entry_ids` as genuinely separate concerns).
pub struct PreviewBatchSettings {
    /// Frozen persistent thumbnail renderer and fixed deterministic quality.
    pub engine: pleochroma::renderer::engine::EngineSpec,
    /// The faceting machine of the settings at the start of the batch.
    pub machine: pleochroma::optics::raytracer::surface::FacetingMachine,
    /// The remote endpoint's connection (`AppSettings::remote`), if one is configured.
    pub worker: Option<WorkerSettings>,
    pub live_compute_target: LiveComputeTarget,
    pub preview_size: u32,
    pub preview_spp: u32,
    /// How many pictures the batch keeps in flight on the remote at once
    /// (`AppSettings::remote_batch_lanes`); read through
    /// [`remote_lane_count`], which limits it to `1..=32`.
    pub remote_batch_lanes: u32,
    /// Whether the user ever set [`Self::remote_batch_lanes`]
    /// (`AppSettings::remote_batch_lanes_user_set`); if not, a GPU worker or a coordinator that
    /// takes batches gets one dispatcher, because the batched requests keep it busy.
    pub remote_batch_lanes_user_set: bool,
    /// Pictures per batched remote request (`AppSettings::remote_preview_batch_size`).
    pub remote_preview_batch_size: u32,
    /// Which kind of picture the batch makes.
    pub mode: PreviewMode,
    /// The library card thumbnail cache; invalidated per design once its previews are
    /// saved, so the card shows the new images immediately.
    pub thumbnail_cache: PreviewThumbnailCache,
}

/// Releases a batch's claim on the render context and ends its long job when dropped,
/// whatever ended the batch.
struct BusyGuard {
    render_ctx: Arc<Mutex<RenderContext>>,
    /// Lists the batch as running until it is dropped.
    _ticket: JobTicket,
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        // A count, not a bool: the preview batch, the tilt batch and a hi-res export can be
        // in flight together, so this releases only its own claim.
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

/// Tells the user that the graphics card could not be prepared, so this batch draws without it.
fn tell_gpu_refused(ui_weak: &Weak<MainWindow>, error: &std::io::Error) {
    let what = "The graphics card could not be prepared, so the processor draws";
    let sentence = refusal_sentence(what, error);
    let _ = ui_weak.upgrade_in_event_loop(move |ui| {
        crate::gui::show_toast(&ui, &sentence, MessageKind::Warning);
    });
}

/// Starts a preview batch over the requested library entries on a background thread. The
/// returned handle cancels it.
pub fn spawn_preview_batch(
    ui: &MainWindow,
    db: Arc<Mutex<Database>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    settings: PreviewBatchSettings,
    entry_ids: Vec<i64>,
    run: BatchRun,
) -> PreviewBatchHandle {
    let BatchRun {
        batch_id,
        current_batch_id,
        ticket,
    } = run;
    let work_ctx = Arc::clone(&render_ctx);
    let ui_weak = ui.as_weak();
    let solid = settings.mode == PreviewMode::Solid;

    PreviewBatchHandle::start(
        "preview-batch",
        ui,
        &render_ctx,
        move |stop| {
            run_preview_work(
                &ui_weak,
                &db,
                &work_ctx,
                settings,
                &entry_ids,
                stop,
                ticket,
            )
        },
        move |ui: &MainWindow, answer| {
            land_batch(ui, (batch_id, &current_batch_id), &answer, solid);
        },
    )
}

/// The work of the batch thread.
///
/// # Errors
///
/// The sentence of a batch that could not start its work.
fn run_preview_work(
    ui_weak: &Weak<MainWindow>,
    db: &Mutex<Database>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    mut settings: PreviewBatchSettings,
    entry_ids: &[i64],
    stop: &BatchStop,
    ticket: JobTicket,
) -> Result<PreviewBatchOutcome, String> {
    let cancel = stop.flag();
    let design_total = u32::try_from(entry_ids.len()).unwrap_or(u32::MAX);
    if cancel.load(Ordering::Acquire) {
        return Ok(PreviewBatchOutcome {
            not_reached: design_total,
            cancelled: true,
            ..PreviewBatchOutcome::default()
        });
    }
    RenderContext::lock(render_ctx).export_active_count += 1;
    let _busy_guard = BusyGuard {
        render_ctx: Arc::clone(render_ctx),
        _ticket: ticket,
    };
    #[cfg(any(test, feature = "ui-harness"))]
    assert!(
        !crate::harness_support::take_batch_panic("preview-batch"),
        "the batch dies as the test asked"
    );
    let material_candidates = preview_render::ri_candidates();
    // Refused before anything is read when nobody could draw.
    let prepared = PreparedBatch::new(&mut settings, entry_ids.len())?;
    // The custom materials and zones, read once for the whole batch.
    let inputs = LaunchInputs::read(db)?;
    if cancel.load(Ordering::Acquire) {
        return Ok(PreviewBatchOutcome {
            not_reached: design_total,
            cancelled: true,
            ..PreviewBatchOutcome::default()
        });
    }
    let (solid, engine, plan) = (prepared.solid, prepared.engine, prepared.plan);
    let (gpu, gpu_refused) = prepared.start_gpu();
    if let Some(error) = gpu_refused {
        tell_gpu_refused(ui_weak, &error);
    }
    let thumbnail_cache = settings.thumbnail_cache;
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        db,
        material_candidates: &material_candidates,
        materials: &inputs.materials,
        preview_size: settings.preview_size,
        preview_spp: engine.target_samples(settings.preview_spp),
        engine,
        ray_draft: prepared.ray_draft,
        machine: settings.machine,
        solid,
        angle_table_entries: &angle_table_entries,
        optics: crate::bridge::preview_render::PreviewOptics::current(),
        unread_input: std::sync::OnceLock::new(),
        skipped: SkippedDesigns::default(),
        #[cfg(test)]
        on_trace: None,
        #[cfg(test)]
        on_resolve: None,
        #[cfg(test)]
        on_save: None,
    };

    let queue = Arc::new(WorkQueue::new(build_items(entry_ids)));
    stop.watch(&queue);
    let design_state: Mutex<HashMap<i64, DesignAccum>> = Mutex::new(HashMap::new());
    let tally = Tally::default();
    let progress = Mutex::new(LiveProgress::default());

    let shared = LaneShared {
        ctx: &ctx,
        queue: &queue,
        design_state: &design_state,
        tally: &tally,
        progress: &progress,
        cancel,
        design_total,
        local_lane_total: prepared.local_lane_total,
        remote_lane_total: prepared.remote_lane_total,
        remote_batch_size: prepared.remote_batch_size,
        pipeline: prepared.pipeline,
        sit_out_toasted: AtomicBool::new(false),
        remote_over: std::sync::OnceLock::new(),
        thumbnail_cache: &thumbnail_cache,
    };

    // Every lane borrows `shared`/`gpu` by plain reference --
    // `std::thread::scope` (inside `run_batch_lanes`) guarantees every spawned thread
    // is joined before that call returns, so those borrows never need to outlive it.
    // `gpu` sits in an `Arc` only for its unjoined acquisition thread. Each lane gets
    // its OWN cloned `Weak<MainWindow>` (owned, not borrowed) -- see `LaneShared`'s
    // own doc comment for why.
    let lanes_lost = run_batch_lanes(
        &shared,
        &gpu,
        plan,
        prepared.remote_worker.as_ref(),
        ui_weak,
        prepared.dispatchers_at_start,
    );

    let completed = progress
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .completed();
    // `_busy_guard` drops after this and ends the long job.
    Ok(PreviewBatchOutcome {
        not_reached: design_total.saturating_sub(completed),
        lanes_lost,
        remote_over: shared.remote_over.get().cloned(),
        ..PreviewBatchOutcome::from_finished(
            &ctx,
            &tally,
            super::super::angle_table_count(&angle_table_entries),
            cancel.load(Ordering::Relaxed),
        )
    })
}

/// The per-window state every [`start_batch`] call site shares, bundled to keep that
/// function's argument count under clippy's limit: the running batch's cancel handle,
/// the "most recently started batch" counter and the card thumbnail cache the batch
/// invalidates as designs finish.
struct BatchSlots {
    handle_slot: Rc<RefCell<Option<PreviewBatchHandle>>>,
    current_batch_id: Arc<AtomicU64>,
    thumbnail_cache: PreviewThumbnailCache,
}

/// Starts a batch for `entry_ids`. The preview size, samples, remote endpoint and
/// `LiveComputeTarget` come from `settings_store`'s current snapshot: the same "Live Compute"
/// preference the live viewport uses (`AppSettings::live_compute_target`), not a picker of
/// this batch's own. Every trigger goes through here. It refuses while another batch runs: a
/// second start would overwrite the first one's handle and reset the dialog under it. Each
/// accepted start bumps `current_batch_id`, which the end of the batch compares before it writes
/// the summary.
fn start_batch(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    slots: &BatchSlots,
    entry_ids: Vec<i64>,
    mode: PreviewMode,
) {
    let BatchSlots {
        handle_slot,
        current_batch_id,
        thumbnail_cache,
    } = slots;
    if entry_ids.is_empty() {
        return;
    }
    let Some(ticket) = long_jobs::begin_or_tell(ui, JobSpec::plain(LongJob::PreviewBatch)) else {
        return;
    };
    let snapshot = settings_store.snapshot();
    ui.global::<BatchModel>().set_preview_visible(true);
    ui.global::<BatchModel>().set_preview_confirming(false);
    ui.global::<BatchModel>().set_preview_done(false);
    ui.global::<BatchModel>().set_preview_design_index(0);
    ui.global::<BatchModel>()
        .set_preview_eta(String::new().into());
    ui.global::<BatchModel>()
        .set_preview_design_total(slint_len(entry_ids.len()));
    ui.global::<BatchModel>().set_preview_local_active(0);
    ui.global::<BatchModel>().set_preview_local_lane_total(0);
    ui.global::<BatchModel>().set_preview_stream_mode(false);
    ui.global::<BatchModel>().set_preview_gpu_busy_percent(0);
    ui.global::<BatchModel>()
        .set_preview_remote_title(String::new().into());
    ui.global::<BatchModel>().set_preview_remote_active(false);
    ui.global::<BatchModel>().set_preview_remote_in_flight(0);
    ui.global::<BatchModel>()
        .set_preview_summary(String::new().into());

    let batch_id = current_batch_id.fetch_add(1, Ordering::SeqCst) + 1;
    let handle = spawn_preview_batch(
        ui,
        Arc::clone(db),
        Arc::clone(render_ctx),
        PreviewBatchSettings {
            engine: thumbnail_engine(&snapshot.settings),
            machine: snapshot.settings.faceting_machine.to_machine(),
            worker: snapshot.settings.remote_worker(),
            live_compute_target: snapshot.settings.live_compute_target,
            preview_size: snapshot.settings.preview_size,
            preview_spp: snapshot.settings.preview_spp,
            remote_batch_lanes: snapshot.settings.remote_batch_lanes,
            remote_batch_lanes_user_set: snapshot.settings.remote_flags.remote_batch_lanes_user_set,
            remote_preview_batch_size: snapshot.settings.remote_preview_batch_size,
            mode,
            thumbnail_cache: thumbnail_cache.clone(),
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

/// What the confirm step's answers need to start a batch.
struct ConfirmEnv {
    db: Arc<Mutex<Database>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    settings_store: Arc<SettingsPersister>,
    slots: BatchSlots,
}

/// Starts the batch the confirm step offered, in `mode`. When an import opened the
/// question and its "remember my choice" box is ticked, the answer is stored first.
fn confirm_offer(ui: &MainWindow, env: &ConfirmEnv, mode: PreviewMode) {
    let model = ui.global::<BatchModel>();
    // A start the running batch refuses must not store the answer either.
    if offer_blocked(ui, ScopeKind::Preview) {
        return;
    }
    if model.get_preview_offer_from_import() && model.get_preview_remember_choice() {
        let choice = match mode {
            PreviewMode::Full => ImportPreviewChoice::Full,
            PreviewMode::Solid => ImportPreviewChoice::Solid,
            PreviewMode::Ray => ImportPreviewChoice::Ray,
        };
        remember_choice(ui, &env.settings_store, choice);
    }
    // The exact ids, from the offer's texts.
    let ids = confirmed_ids(ui, ScopeKind::Preview);
    start_batch(
        ui,
        &env.db,
        &env.render_ctx,
        &env.settings_store,
        &env.slots,
        ids,
        mode,
    );
}

/// Wires up every preview-batch callback on `ui`:
///
/// - `preview_cancel`: Cancel of the progress view.
/// - `preview_close`: Close of the summary.
/// - `preview_dismiss_offer`: "Not now" on the confirm step.
/// - `preview_generate_confirmed`: the full answer of the confirm step.
/// - `preview_generate_ray_confirmed`: the Ray-Traced answer of the confirm step.
/// - `preview_generate_solid_confirmed`: the solid answer of the confirm step.
/// - `generate_previews_for_entry`: the row menus of the library list and Library >
///   Selected Design; starts at once, without the confirm step.
///
/// Then it starts the once-per-session scan for designs with no previews yet.
///
/// `thumbnail_cache` is the library card thumbnail cache; every batch wired here invalidates it
/// per saved design, so the cards refresh at once.
pub fn setup_preview_batch_callbacks(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    thumbnail_cache: &PreviewThumbnailCache,
    drafts: &crate::gui::optics::draft_session::DraftSession,
) {
    let handle: Rc<RefCell<Option<PreviewBatchHandle>>> = Rc::new(RefCell::new(None));
    // Shared by every `start_batch` call site below -- see that function's own doc
    // comment for why the completion push in `spawn_preview_batch` compares against
    // it.
    let current_batch_id: Arc<AtomicU64> = Arc::new(AtomicU64::new(0));

    quality_controls::setup(ui, db, settings_store, drafts);
    // The remote coordinator panel's "Remote Lanes for Batches" spin box -- the lane
    // count both batches read when they start. Registered beside the other
    // batch-setting callbacks, rather than with the rest of the remote panel.
    setup_remote_batch_lanes(ui, settings_store);

    let handle_cancel = Rc::clone(&handle);
    ui.global::<BatchModel>().on_preview_cancel(move || {
        if let Some(h) = handle_cancel.borrow().as_ref() {
            h.cancel();
        }
    });

    setup_close_and_dismiss(ui, db, settings_store);

    // The confirm step's two answers share everything but the mode they start.
    let env = Rc::new(ConfirmEnv {
        db: Arc::clone(db),
        render_ctx: Arc::clone(render_ctx),
        settings_store: Arc::clone(settings_store),
        slots: BatchSlots {
            handle_slot: handle,
            current_batch_id,
            thumbnail_cache: thumbnail_cache.clone(),
        },
    });
    let (env_full, ui_weak_full) = (Rc::clone(&env), ui.as_weak());
    ui.global::<BatchModel>()
        .on_preview_generate_confirmed(move || {
            if let Some(ui) = ui_weak_full.upgrade() {
                confirm_offer(&ui, &env_full, PreviewMode::Full);
            }
        });
    let (env_ray, ui_weak_ray) = (Rc::clone(&env), ui.as_weak());
    ui.global::<BatchModel>()
        .on_preview_generate_ray_confirmed(move || {
            if let Some(ui) = ui_weak_ray.upgrade() {
                confirm_offer(&ui, &env_ray, PreviewMode::Ray);
            }
        });
    let (env_solid, ui_weak_solid) = (Rc::clone(&env), ui.as_weak());
    ui.global::<BatchModel>()
        .on_preview_generate_solid_confirmed(move || {
            if let Some(ui) = ui_weak_solid.upgrade() {
                confirm_offer(&ui, &env_solid, PreviewMode::Solid);
            }
        });

    wire_entry_start(ui, source, env);

    defer_startup_scan(ui, db, settings_store);
}

/// Wires the start of a batch for one library row. A remote library is refused: the row's id
/// means another design in the local library.
fn wire_entry_start(ui: &MainWindow, source: &Arc<Mutex<LibrarySource>>, env: Rc<ConfirmEnv>) {
    let source = Arc::clone(source);
    let ui_weak = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_generate_previews_for_entry(move |id: i32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if refused_for_remote_library(&ui, &source, "generate previews") {
                return;
            }
            start_batch(
                &ui,
                &env.db,
                &env.render_ctx,
                &env.settings_store,
                &env.slots,
                vec![i64::from(id)],
                PreviewMode::Full,
            );
        });
}

/// Wires the finished dialog's Close and the confirm step's "Not now". Both end the preview
/// dialog, so both offer the tilt curves a "Regenerate Both" is holding.
fn setup_close_and_dismiss(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    settings_store: &Arc<SettingsPersister>,
) {
    let offer_env = OfferEnv {
        db: Arc::clone(db),
        settings: Arc::clone(settings_store),
    };

    let (env_close, ui_weak_close) = (offer_env.clone(), ui.as_weak());
    ui.global::<BatchModel>().on_preview_close(move || {
        if let Some(ui) = ui_weak_close.upgrade() {
            ui.global::<BatchModel>().set_preview_visible(false);
            ui.global::<BatchModel>().set_preview_done(false);
            preview_dialog_closed(&ui, &env_close);
        }
    });

    let ui_weak_dismiss = ui.as_weak();
    ui.global::<BatchModel>().on_preview_dismiss_offer(move || {
        if let Some(ui) = ui_weak_dismiss.upgrade() {
            let model = ui.global::<BatchModel>();
            if model.get_preview_offer_from_import() && model.get_preview_remember_choice() {
                remember_choice(&ui, &offer_env.settings, ImportPreviewChoice::Skip);
            }
            model.set_preview_visible(false);
            model.set_preview_confirming(false);
            preview_dialog_closed(&ui, &offer_env);
        }
    });
}

/// Starts the startup scan once the window has drawn its first frame (see
/// [`run_after_first_frame`]), so the scan's database walk never competes with the first frame.
/// It is called from the setup, not from `run_gui_with_args`: the library can open after `show()`
/// (the blocked-library path installs the wiring later), and the hook works either way.
///
/// The offer the scan ends in is dropped while a batch or a tutorial occupies the window:
/// the startup scan was not requested by the user.
fn defer_startup_scan(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    settings_store: &Arc<SettingsPersister>,
) {
    // Weak handles until the first frame: a window let go before that must not leave the
    // scan holding its library.
    let (weak, db_weak, settings_store) =
        (ui.as_weak(), Arc::downgrade(db), Arc::clone(settings_store));
    run_after_first_frame(ui.window(), move || {
        let Some(db_scan) = db_weak.upgrade() else {
            return;
        };
        let scan_settings = settings_store.snapshot().settings;
        spawn_missing_preview_scan(
            weak,
            db_scan,
            WantedPictures::of(&scan_settings),
            OfferScope::Library,
            None,
            |ui, counted| startup_scan_landed(ui, &counted.missing),
        );
    });
}

/// Opens the offer of the start-up scan, unless it would replace something.
fn startup_scan_landed(ui: &MainWindow, ids: &[i64]) {
    let guide = ui.global::<GuideModel>();
    if guide.get_open()
        || guide.get_launch_pending()
        || ui.global::<BuildDesignModel>().get_busy()
        || running_batch_now(ScopeKind::Preview).is_some()
        || batch_dialog_open(ui)
    {
        return;
    }
    open_offer(ui, ids, false);
}

/// The engine for the persistent thumbnails: the thumbnail renderer with the default ray
/// settings (8 AA taps, Fire on). The path sample settings do not apply.
pub(super) fn thumbnail_engine(
    settings: &crate::settings::model::AppSettings,
) -> pleochroma::renderer::engine::EngineSpec {
    pleochroma::renderer::engine::EngineSpec {
        engine: settings.thumbnail_renderer,
        ..Default::default()
    }
}
