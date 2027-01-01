//! The per-item render engine and the local/remote lane runners that pull from a
//! shared [`WorkQueue`]. The design behind this shape is in `gui::batch::preview`'s
//! module doc.
//!
//! The live status lives in [`progress`], the storing of a finished pair in [`save`], and the
//! local lanes in [`local_lane`]. Traced previews skip designs with no usable material or index.

use super::remote_lane::{RemoteSide, run_first_dispatcher, run_remote_lane};
use crate::{
    MainWindow,
    bridge::preview_render::PreviewView,
    gui::{
        batch::{
            batch_queue::{LanePlan, MayReturn, WorkQueue},
            lanes::{run_lane, start_up_to},
            skipped_designs::SkippedDesigns,
            stored_materials::StoredMaterials,
        },
        thread_start::start_scoped,
    },
    settings::WorkerSettings,
};
use pleochroma::optics::raytracer::{DEFAULT_MAX_BOUNCES, surface::FacetingMachine};
use pleochroma_vault::db::sqlite::Database;
use slint::Weak;
use std::{
    collections::{BTreeSet, HashMap},
    io,
    sync::{
        Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::{self, Scope, ScopedJoinHandle},
};

mod accumulator;
mod local_lane;
mod pipeline;
mod progress;
mod ray;
mod resolve;
mod save;
#[cfg(test)]
pub(super) mod test_lane;
#[cfg(feature = "gpu")]
mod stream_lanes;

use local_lane::run_local_lane;
#[cfg(not(feature = "gpu"))]
use local_lane::run_stream_lanes;
use progress::{flush_ticker, push_progress_now};
#[cfg(feature = "gpu")]
use stream_lanes::run_stream_lanes;

pub(super) use accumulator::{DesignAccum, RecordRevision};
pub(super) use local_lane::LocalGpu;
pub(super) use pipeline::{PreviewPipeline, producer_count};
pub(super) use progress::{LiveProgress, Tally, push_progress, update_remote};
#[cfg(test)]
pub(super) use resolve::record_planes_with_frosting;
pub(super) use resolve::{ResolvedDesign, resolve_design};
#[cfg(test)]
pub(super) use save::preview_fingerprint;
pub(super) use save::{finish_item, finish_item_at_revision};

/// Every preview render's bounce cap. Unlike `preview_size`/`preview_spp` it is not a
/// setting: it is the raytracer's [`DEFAULT_MAX_BOUNCES`], the live viewport's default.
pub(super) const PREVIEW_MAX_BOUNCES: u32 = DEFAULT_MAX_BOUNCES;

/// How close a `GemMaterial` preset's RI must be to a design's own RI to count as a match.
///
/// The closeness is an absolute refractive-index difference, used by
/// `Database::ensure_preview_material` and `pick_ri_preset`. A judgement, not a
/// measurement: most named species' RI bands are
/// separated by well over this (Quartz ~1.55, Beryl ~1.58), while color varieties of one
/// species deliberately tie and are settled by `gui::batch::material_choice`. `0.02` covers
/// one species' RI spread without merging two species.
///
/// `pub` because `gui::batch::tilt` uses the same tolerance: both batches must pick the same
/// material for a design, since the choice is persisted once and reused.
pub const RI_MATCH_TOLERANCE: f64 = 0.02;

/// The design's stored refractive index when the batches can use it for a built-in pick.
#[must_use]
pub fn target_ri_for_design(
    full: &pleochroma_vault::model::entry::FullDiagramRecord,
) -> Option<f64> {
    pleochroma_vault::model::material_match::usable_index(full.refractive_index.as_deref())
}

/// Everything shared, read-only, across every design a batch processes, borrowed by both
/// lanes. It holds no `GpuBackend`: only the stream draws with it. `db`,
/// `material_candidates` and `materials` are acquired once per batch (see
/// `super::wiring::spawn_preview_batch`); `preview_size`/`preview_spp` are the settings
/// snapshot the whole batch started with.
pub(super) struct BatchContext<'a> {
    pub(super) db: &'a Mutex<Database>,
    pub(super) material_candidates:
        &'a [pleochroma_vault::model::material_match::RiPresetCandidate],
    /// The library's material and optics snapshot captured at launch.
    pub(super) materials: &'a StoredMaterials,
    pub(super) skipped: SkippedDesigns,
    pub(super) preview_size: u32,
    pub(super) preview_spp: u32,
    pub(super) engine: pleochroma::renderer::engine::EngineSpec,
    pub(super) ray_draft: bool,
    /// The faceting machine the batch started with: every picture is drawn with it and stored
    /// under it.
    pub(super) machine: FacetingMachine,
    /// Draw the fast solid stand-in pictures instead of the traced ones: no material is
    /// chosen, no GPU or remote lane is used, and the pictures are stored under a
    /// fingerprint that still counts the design as missing its traced preview.
    pub(super) solid: bool,
    /// The designs whose geometry came from the angle table rather than a design file (see
    /// `gui::batch::record_planes_with_frosting_for_batch`). Read once for the summary line.
    pub(super) angle_table_entries: &'a Mutex<BTreeSet<i64>>,
    /// The backdrop optics the batch started with: every picture of every design is drawn on
    /// them (`PreviewJob::optics`) and stored under their fingerprint
    /// (`preview_render::cache_fingerprint_with`), whatever the Preview Backdrop becomes while
    /// the batch runs.
    pub(super) optics: crate::bridge::preview_render::PreviewOptics,
    /// The first stored input a design could not be read or stored for, for the summary line.
    pub(super) unread_input: OnceLock<String>,
    /// Runs where a local lane starts to trace a view, inside the lane's panic guard: the tests
    /// raise the cancel or fail a view there.
    #[cfg(test)]
    pub(super) on_trace: Option<&'a (dyn Fn() + Sync)>,
    /// Runs with the entry id where a design is resolved, inside the guard of
    /// [`resolve_design`].
    #[cfg(test)]
    pub(super) on_resolve: Option<&'a (dyn Fn(i64) + Sync)>,
    /// Runs with the entry id where a design is saved, inside the guard of `finish_from`.
    #[cfg(test)]
    pub(super) on_save: Option<&'a (dyn Fn(i64) + Sync)>,
}

impl BatchContext<'_> {
    /// Logs a storage failure that names its input and keeps the first one for the summary.
    pub(super) fn note_unread(&self, sentence: String) {
        tracing::warn!("Previews not rendered or not saved: {sentence}");
        // Already set: the summary names the first failure; every one is logged.
        let _ = self.unread_input.set(sentence);
    }
}

#[cfg(test)]
impl<'a> BatchContext<'a> {
    /// A traced 8 px, 1 sample context with no candidates, custom materials or zones: a test
    /// names the fields it cares about (`..BatchContext::for_tests(..)`), so a new field never
    /// breaks every test.
    pub(super) fn for_tests(
        db: &'a Mutex<Database>,
        angle_table_entries: &'a Mutex<BTreeSet<i64>>,
    ) -> Self {
        Self {
            db,
            material_candidates: &[],
            materials: StoredMaterials::empty(),
            skipped: SkippedDesigns::default(),
            preview_size: 8,
            preview_spp: 1,
            engine: pleochroma::renderer::engine::EngineSpec::default(),
            ray_draft: false,
            machine: FacetingMachine::DEFAULT,
            solid: false,
            angle_table_entries,
            optics: crate::bridge::preview_render::PreviewOptics::current(),
            unread_input: OnceLock::new(),
            on_trace: None,
            on_resolve: None,
            on_save: None,
        }
    }
}

/// One claimable unit of work: one view of one design, finer than the tilt batch's
/// whole-design item (see `gui::batch::preview`'s module doc).
#[derive(Debug, Clone, Copy)]
pub(super) struct PreviewItem {
    pub(super) entry_id: i64,
    pub(super) view: PreviewView,
    /// It was on a remote connection that was lost.
    pub(super) second_try: bool,
}

/// The pipeline a batch of this kind runs: Stream for a path-traced batch in a build with the
/// `gpu` feature, else the lanes.
pub(super) const fn pipeline_for(solid: bool, ray: bool) -> PreviewPipeline {
    if cfg!(feature = "gpu") && !solid && !ray {
        PreviewPipeline::Stream
    } else {
        PreviewPipeline::Lanes
    }
}

/// What both lane runners share by plain reference across the `std::thread::scope` in
/// [`run_batch_lanes`]. It excludes `GpuBackend` (see [`BatchContext`]) and
/// `Weak<MainWindow>`, which each lane takes as its own clone. It also bundles the arguments
/// `finish_item` needs, to keep that call short.
pub(super) struct LaneShared<'a> {
    pub(super) ctx: &'a BatchContext<'a>,
    pub(super) queue: &'a WorkQueue<PreviewItem>,
    pub(super) design_state: &'a Mutex<HashMap<i64, DesignAccum>>,
    pub(super) tally: &'a Tally,
    pub(super) progress: &'a Mutex<LiveProgress>,
    pub(super) cancel: &'a AtomicBool,
    pub(super) design_total: u32,
    /// How many local lanes this batch spawned -- see `batch_queue::local_lane_count`'s
    /// own doc comment. Fixed for the whole batch; threaded through here (rather than
    /// read fresh by each lane) purely so every `push_progress` call site has it without
    /// needing its own separate parameter.
    pub(super) local_lane_total: u32,
    /// The largest number of remote dispatchers this batch runs -- see
    /// `batch_queue::lane_totals`. `0` when no remote lane runs (`LocalOnly`).
    pub(super) remote_lane_total: u32,
    /// Pictures one batched remote request carries (`AppSettings::remote_preview_batch_size`);
    /// `remote_lane::remote_batch` claims that many at a time.
    pub(super) remote_batch_size: usize,
    /// The local pipeline of this batch (see [`PreviewPipeline`] and [`pipeline_for`]).
    pub(super) pipeline: PreviewPipeline,
    /// Set by the first remote dispatcher to start sitting a failing remote out, so the
    /// "remote lane paused" toast shows once per batch however many dispatchers (each
    /// with its own failure count) reach their own sit-out.
    pub(super) sit_out_toasted: AtomicBool,
    /// Why the remote could not be used any more, without a local lane. The first dispatcher
    /// that gives up sets it, and all of them stop.
    pub(super) remote_over: OnceLock<String>,
    /// The library card thumbnail cache, invalidated per design in `finish_item` once
    /// its previews are saved.
    pub(super) thumbnail_cache: &'a crate::gui::batch::preview_cache::PreviewThumbnailCache,
}

/// One [`PreviewItem`] per view (front, then top) of every id in `entry_ids` -- the
/// initial contents of `super::wiring::spawn_preview_batch`'s shared queue.
pub(super) fn build_items(entry_ids: &[i64]) -> Vec<PreviewItem> {
    entry_ids
        .iter()
        .flat_map(|&entry_id| {
            [
                PreviewItem {
                    entry_id,
                    view: PreviewView::Front,
                    second_try: false,
                },
                PreviewItem {
                    entry_id,
                    view: PreviewView::Top,
                    second_try: false,
                },
            ]
        })
        .collect()
}

/// What a lane of this batch is called in the log.
const LANE: &str = "a preview lane";

/// What one remote dispatcher of a batch needs; each gets a clone of its own.
#[derive(Clone)]
struct Dispatch<'scope, 'a> {
    shared: &'scope LaneShared<'a>,
    side: RemoteSide<'scope>,
    ui_weak: Weak<MainWindow>,
    lost: &'scope AtomicU32,
}

impl<'scope> Dispatch<'scope, '_> {
    /// Starts one dispatcher on a thread of `scope`; a refused start counts it out again. `first`
    /// is the only dispatcher of a batch that starts with one, so it starts the others.
    fn start(
        &self,
        scope: &'scope Scope<'scope, '_>,
        first: bool,
    ) -> io::Result<ScopedJoinHandle<'scope, ()>> {
        let dispatcher = self.shared.queue.may_return();
        let own = self.clone();
        start_scoped("preview-dispatcher", scope, move || {
            own.run(scope, first, dispatcher);
        })
    }

    /// Runs one dispatcher on the calling thread.
    fn run(
        &self,
        scope: &'scope Scope<'scope, '_>,
        first: bool,
        dispatcher: MayReturn<'scope, PreviewItem>,
    ) {
        run_lane(self.lost, LANE, move || {
            if first {
                run_first_dispatcher(
                    self.shared.remote_lane_total,
                    || self.start(scope, false),
                    |met| {
                        run_remote_lane(
                            self.shared,
                            &self.ui_weak,
                            self.side,
                            Some(met),
                            dispatcher,
                        );
                    },
                );
            } else {
                run_remote_lane(self.shared, &self.ui_weak, self.side, None, dispatcher);
            }
        });
    }
}

/// Starts `count` local lanes; the queue is their only coordination.
fn start_local_lanes<'scope>(
    scope: &'scope Scope<'scope, '_>,
    count: u32,
    shared: &'scope LaneShared<'_>,
    ui_weak: &'scope Weak<MainWindow>,
    lost: &'scope AtomicU32,
) -> Vec<ScopedJoinHandle<'scope, ()>> {
    start_up_to(count, "preview-lane", || {
        let ui = ui_weak.clone();
        start_scoped("preview-lane", scope, move || {
            run_lane(lost, LANE, || {
                run_local_lane(shared, &ui);
            });
        })
    })
}

/// Runs every lane of one batch attempt inside a `std::thread::scope`, blocking until all of
/// them finish, and returns the number of lanes that ended by a panic. Kept out of
/// `super::wiring::spawn_preview_batch` to keep that function short.
///
/// Up to `shared.remote_lane_total` remote dispatchers run at once, all claiming from the same
/// queue; `dispatchers_at_start` of them are started here, and when that is fewer, the first one
/// starts the others once it has met the server. Each dispatcher holds a guard of the queue
/// while it runs. The local side is the lanes
/// or, by `shared.pipeline`, the Stream pipeline (`stream_lanes`). The calling thread takes one
/// share of the work itself, so a refused thread costs speed only. A flush ticker sends
/// the progress the 10 Hz throttle held back, and the last snapshot goes out when the lanes end.
pub(super) fn run_batch_lanes(
    shared: &LaneShared<'_>,
    gpu: &LocalGpu,
    plan: LanePlan,
    remote_worker: Option<&WorkerSettings>,
    ui_weak: &Weak<MainWindow>,
    dispatchers_at_start: u32,
) -> u32 {
    let stream = shared.pipeline == PreviewPipeline::Stream;
    tracing::info!(
        target: "pleochroma_cut::render_bench",
        pipeline = ?shared.pipeline,
        "preview batch pipeline"
    );
    shared
        .progress
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .begin(std::time::Instant::now(), shared.design_total);
    let stop_ticker = AtomicBool::new(false);
    let stop_ticker = &stop_ticker;
    let lost = AtomicU32::new(0);
    let lost = &lost;
    thread::scope(|scope| {
        let ticker_ui_weak = ui_weak.clone();
        let ticker = start_scoped("preview-ticker", scope, move || {
            flush_ticker(shared, &ticker_ui_weak, stop_ticker);
        })
        .inspect_err(|error| {
            tracing::warn!("The progress ticker of the preview batch did not start: {error}");
        })
        .ok();
        // Held until every dispatcher here is started, and made before the first local lane.
        let launcher = plan.run_remote.then(|| shared.queue.may_return());
        // The dispatchers beside the calling thread, which runs one itself when there is no
        // local side.
        let remote = remote_worker.filter(|_| plan.run_remote).map(|worker| Dispatch {
            shared,
            side: RemoteSide {
                worker,
                fallback_to_local: plan.fallback_to_local,
            },
            ui_weak: ui_weak.clone(),
            lost,
        });
        let first = dispatchers_at_start < shared.remote_lane_total;
        let mut lanes = remote.as_ref().map_or_else(Vec::new, |remote| {
            let count = dispatchers_at_start.saturating_sub(u32::from(!plan.run_local));
            start_up_to(count, "preview-dispatcher", || remote.start(scope, first))
        });
        if plan.run_local && !stream {
            lanes.extend(start_local_lanes(
                scope,
                shared.local_lane_total.saturating_sub(1),
                shared,
                ui_weak,
                lost,
            ));
        }
        // The calling thread's own share.
        if plan.run_local {
            drop(launcher);
            run_lane(lost, LANE, || {
                if stream {
                    run_stream_lanes(
                        shared,
                        gpu,
                        ui_weak,
                        shared.local_lane_total as usize,
                        lost,
                    );
                } else {
                    run_local_lane(shared, ui_weak);
                }
            });
        } else if let (Some(remote), Some(launcher)) = (&remote, launcher) {
            remote.run(scope, first, launcher);
        }
        for lane in lanes {
            // `run_lane` has caught a panic already.
            let _ = lane.join();
        }
        stop_ticker.store(true, Ordering::Release);
        if ticker.is_some_and(|ticker| ticker.join().is_err()) {
            tracing::warn!("The progress ticker of the preview batch ended by a panic");
        }
    });
    push_progress_now(
        ui_weak,
        shared.design_total,
        shared.local_lane_total,
        shared.progress,
    );
    lost.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests;
