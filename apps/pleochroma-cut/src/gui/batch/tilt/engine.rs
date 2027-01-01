//! The per-design resolve, compute and dispatch engine, and the local and remote lane
//! runners that pull designs from a shared [`WorkQueue`].

use crate::{
    bridge::{
        preview_render::{EffectsKey, FingerprintMaterial},
    },
    gui::{
        background::panic_text,
        batch::{
            UnusableGeometry,
            batch_queue::{LanePlan, WorkQueue},
            failures::{BatchFailures, FailureKind},
            lanes::{run_lane, start_up_to},
            catalogue_material::{
                CatalogueMaterial, CatalogueMaterialSource, CheckedMaterial, RiPick,
                catalogue_material_checked,
            },
            design_tally::{Outcome, Tally},
            stored_materials::StoredMaterials,
            preview::target_ri_for_design,
            remote_backoff::{REMOTE_WAIT_SLICE, wait_unless},
            remote_dispatch::{LaneClock, RemoteStep},
            remote_peer::RemotePeer,
            remote_phases::raised,
            skipped_designs::{SkippedDesigns, skip_geometry},
        },
        editor::CataloguePlanes,
        thread_start::start_scoped,
    },
    settings::WorkerSettings,
};
use pleochroma::{
    color::metrics::FinishedStone,
    geometry::{
        facet_finishes_with_frosted,
        plane::GpuFacetPlane,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::{materials::GemMaterial, raytracer::FacetFinish},
};
use pleochroma_vault::model::tilt_curves::TiltPerformanceCurves;
use slint::Weak;
use std::{
    collections::BTreeSet,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
    time::Duration,
};
use tracing::debug;

#[cfg(test)]
mod frosting_tests;
#[cfg(test)]
pub(super) mod lane_tests;
mod outcome;
mod progress;
#[cfg(test)]
mod reply_tests;
mod save;
mod single;
mod sweep;
#[cfg(test)]
mod zoning_tests;

use super::remote_lane::run_remote_lane;
pub(super) use outcome::FetchEnd;
use outcome::{SaveOutcome, store_with_retry};
use progress::adjust_local_active;
pub(super) use progress::{LiveProgress, push_progress, update_remote};
pub use save::HeldRow;
use save::save_curves;
pub use single::{SingleOutcome, compute_saved_design};
use sweep::{compute_tilt_curves_locally_with, fetch_tilt_curves_remote};

/// Read-only data shared by every design in a batch.
///
/// It holds no worker, queue or progress state (those live in [`LaneShared`]), so both lanes
/// can borrow `&BatchContext` across the `std::thread::scope` of [`run_batch_lanes`]
/// without an `Arc`.
pub(super) struct BatchContext<'a> {
    pub(super) db: &'a Mutex<pleochroma_vault::db::sqlite::Database>,
    pub(super) material_candidates:
        &'a [pleochroma_vault::model::material_match::RiPresetCandidate],
    /// The library's material and optics snapshot captured at launch.
    pub(super) materials: &'a StoredMaterials,
    pub(super) skipped: SkippedDesigns,
    /// How a save waits before it is tried again.
    pub(super) retry_wait: &'a RetryWait<'a>,
    /// The designs whose geometry came from the angle table rather than a design file
    /// (see `gui::batch::record_planes_with_frosting_for_batch`). Read once at the end for
    /// the batch's summary line.
    pub(super) angle_table_entries: &'a Mutex<BTreeSet<i64>>,
    /// Why designs failed, for the summary line.
    pub(super) failures: BatchFailures,
}

#[cfg(test)]
impl<'a> BatchContext<'a> {
    /// A context with no candidates, no custom materials and no zones; a test names the fields it
    /// cares about (`..BatchContext::for_tests(..)`), so a new field never breaks every test.
    pub(super) fn for_tests(
        db: &'a Mutex<pleochroma_vault::db::sqlite::Database>,
        angle_table_entries: &'a Mutex<BTreeSet<i64>>,
    ) -> Self {
        Self {
            db,
            material_candidates: &[],
            materials: StoredMaterials::empty(),
            skipped: SkippedDesigns::default(),
            retry_wait: &|_, _| true,
            angle_table_entries,
            failures: BatchFailures::default(),
        }
    }
}

/// One design's sweep on this computer: `None` for a cancel or a stone with nothing to measure.
pub(super) type LocalSweep<'a> =
    dyn Fn(&ResolvedDesign, &AtomicBool) -> Option<TiltPerformanceCurves> + Sync + 'a;

/// One design's sweep on the coordinator.
pub(super) type RemoteFetch<'a> = dyn Fn(&ResolvedDesign, &AtomicBool) -> Result<TiltPerformanceCurves, FetchEnd>
    + Sync
    + 'a;

/// Waits before the next try of a save; `true` ends the tries (a Cancel).
pub(super) type RetryWait<'a> = dyn Fn(Duration, &AtomicBool) -> bool + Sync + 'a;

/// The wait of a shipped batch: Cancel is seen within [`REMOTE_WAIT_SLICE`].
pub(super) fn storage_wait(delay: Duration, cancel: &AtomicBool) -> bool {
    wait_unless(delay, REMOTE_WAIT_SLICE, || cancel.load(Ordering::Relaxed))
}

/// The sweep of a shipped batch, on `inner_threads` threads per design.
pub(super) fn local_sweep(
    inner_threads: usize,
) -> impl Fn(&ResolvedDesign, &AtomicBool) -> Option<TiltPerformanceCurves> + Sync {
    move |resolved: &ResolvedDesign, cancel: &AtomicBool| {
        let finishes = resolved.finishes();
        compute_tilt_curves_locally_with(
            FinishedStone::new(resolved.stone(), &finishes),
            &resolved.material,
            cancel,
            Some(inner_threads),
        )
    }
}

/// The fetch of a shipped batch from `worker`.
pub(super) fn remote_fetch(
    worker: &WorkerSettings,
) -> impl Fn(&ResolvedDesign, &AtomicBool) -> Result<TiltPerformanceCurves, FetchEnd> + Sync + '_
{
    move |resolved: &ResolvedDesign, cancel: &AtomicBool| {
        fetch_tilt_curves_remote(
            worker,
            resolved.stone(),
            &resolved.frosted,
            &resolved.material,
            cancel,
        )
    }
}

/// One design's resolved geometry and material, the prelude of both [`process_local_entry`]
/// and [`process_remote_entry`].
pub(super) struct ResolvedDesign {
    title: String,
    planes: Vec<GpuFacetPlane>,
    /// The concave tools cut into `planes` (`CataloguePlanes::render_tools`), empty when
    /// the design is planar: the curves are those of the stone WITH its tools.
    tools: Vec<ToolPrimitive>,
    /// The planes the design frosts (ascending indices into `planes`, from its stored
    /// frosting); empty for a polished design and on the angle-table path. A frosted facet
    /// scatters light, so the curves are those of the frosted stone.
    frosted: Vec<u32>,
    material: GemMaterial,
    /// Name of `material`, part of the fingerprint the curves are stored with.
    material_name: String,
    /// Girdle width in millimetres `material` was sized with (`0.0`: not set).
    girdle_mm: f64,
    /// How `material_name` was decided.
    material_source: CatalogueMaterialSource,
    /// The catalogue row's `updated_at`, read with the record `planes` come from. It is the
    /// compare-and-swap token of `Database::save_tilt_curves`: curves swept from a superseded
    /// record are refused.
    updated_at: Option<i64>,
    /// `frosting_scan::curve_inputs_digest_with` of the stored inputs the sweep runs with, read when
    /// the design was resolved; the save refuses curves when they changed since.
    inputs: u64,
}

impl ResolvedDesign {
    /// The stone the curves are swept over: the planes with their concave tools.
    const fn stone(&self) -> StoneGeometry<'_> {
        StoneGeometry {
            planes: self.planes.as_slice(),
            tools: self.tools.as_slice(),
        }
    }

    /// The per-facet finishes of [`Self::stone`]: frosted where the design authors frosting,
    /// empty (every facet polished) otherwise. The girdle toggle is a live-view setting no
    /// catalogue design stores, so only the authored frosting counts.
    fn finishes(&self) -> Vec<FacetFinish> {
        facet_finishes_with_frosted(&self.planes, false, &self.frosted)
    }

    /// The material part of the fingerprint the design's curves are stored with: the same
    /// name, size and source the scans rebuild from the persisted row.
    fn fingerprint_material(&self) -> FingerprintMaterial<'_> {
        FingerprintMaterial {
            name: Some(self.material_name.as_str()),
            girdle_mm: self.girdle_mm,
            from_design_file: self.material_source == CatalogueMaterialSource::DesignFile,
            // The design's stored frosting is added when the curves are saved
            // (`save::save_curves`), under the same lock as the write; the compare-and-swap
            // on `updated_at` there refuses curves swept before a re-import or save moved it.
            frosting: 0,
            // The design's own axis is added from the checked inputs of the curves.
            axis: None,
            // Tilt curves draw no surface finish, no abraded edge and no inclusion, so their key
            // never names one.
            effects: EffectsKey::NONE,
            // The design file's own overrides, likewise added in `save::save_curves`.
            design_override: 0,
            optics: None,
        }
    }
}

/// `full`'s facet planes for a tilt-curve sweep.
///
/// The design file comes first and the angle table only as the fallback
/// (`gui::batch::record_planes_with_frosting_for_batch`, shared with the preview batch and
/// the library detail view). A remote `TILT_CURVES` request ships these planes in its scene,
/// so the worker never resolves a record itself.
///
/// The second value is the design's frosted planes: the ascending indices into the returned
/// planes the design frosts, the form the sweep's finishes and a remote scene's
/// `frosted_planes` take. Empty for a polished design and on the angle-table path.
pub(super) fn record_planes_with_frosting(
    ctx: &BatchContext<'_>,
    full: &pleochroma_vault::model::entry::FullDiagramRecord,
) -> Result<(CataloguePlanes, Vec<u32>), UnusableGeometry> {
    super::super::record_planes_with_frosting_for_batch(full, ctx.angle_table_entries)
}

/// The material a design is swept in, or what the design ends as without one.
fn chosen_or_outcome(
    ctx: &BatchContext<'_>,
    entry_id: i64,
    title: &str,
    chosen: anyhow::Result<CheckedMaterial>,
) -> Result<(CatalogueMaterial, Option<i64>), Outcome> {
    match chosen {
        Ok(CheckedMaterial::Material { material, stamp }) => Ok((*material, stamp)),
        Ok(CheckedMaterial::Untraceable(why)) => {
            ctx.skipped.note(entry_id, why);
            Err(Outcome::Skipped)
        }
        Ok(CheckedMaterial::Moved) => {
            debug!("The design of entry {entry_id} changed while its material was resolved");
            Err(Outcome::Stale)
        }
        Ok(CheckedMaterial::Cancelled) => Err(Outcome::Cancelled),
        Err(e) => {
            ctx.failures.note(
                FailureKind::NoMaterial,
                entry_id,
                title,
                &format!("{e:#}"),
            );
            Err(Outcome::Failed)
        }
    }
}

/// Resolves `entry_id`'s geometry and material, or says what the design ends as.
///
/// A step fails on a row that is gone or cannot be read, unreconstructable geometry or no matched
/// material. Both lanes call it, so each resolves its own copy; nothing is cached across lanes.
///
/// The material is the one `gui::batch::catalogue_material::catalogue_material_checked` decides:
/// the design file's own, else the refractive-index pick, sized by the girdle width.
/// The curves are thus scored on the stone the design's thumbnail shows. A raised `cancel`
/// ends the material pick and gives [`Outcome::Cancelled`] without a sentence.
fn resolve_design(
    ctx: &BatchContext<'_>,
    entry_id: i64,
    cancel: &AtomicBool,
) -> Result<ResolvedDesign, Outcome> {
    // The record and its revision stamp are read under one lock hold, so the stamp
    // describes exactly this record.
    let (full, updated_at) = {
        let guard = ctx.db.lock().unwrap_or_else(PoisonError::into_inner);
        (
            guard.get_diagram_full(entry_id),
            guard.entry_updated_at(entry_id),
        )
    };
    let (full, updated_at) = match (full, updated_at) {
        (Ok(Some(full)), Ok(updated_at)) => (full, updated_at),
        // The row is gone: nothing failed to read.
        (Ok(None), _) => return Err(Outcome::Gone),
        (Err(e), _) => {
            note_unread_record(ctx, entry_id, &e);
            return Err(Outcome::Failed);
        }
        (Ok(Some(full)), Err(e)) => {
            ctx.failures
                .note(FailureKind::Unread, entry_id, &full.title, &format!("{e:#}"));
            return Err(Outcome::Failed);
        }
    };
    let (resolved, frosted) = match record_planes_with_frosting(ctx, &full) {
        Ok(planes) => planes,
        Err(why) => {
            skip_geometry(ctx.db, &ctx.skipped, &full, updated_at, &why);
            return Err(Outcome::Skipped);
        }
    };

    let target_ri = target_ri_for_design(&full);
    // The material pick traces rays, so `catalogue_material_checked` takes the database lock itself, only
    // for its reads and writes.
    // The material's own writes move the revision stamp, so the stamp read above is checked
    // against and replaced by the one after them: a design replaced meanwhile is skipped, and the
    // compare-and-swap of the save below is keyed on the stamp the material was resolved at.
    let cancelled = raised(cancel);
    let chosen = catalogue_material_checked(
        ctx.db,
        entry_id,
        updated_at,
        &resolved,
        ctx.materials,
        RiPick {
            candidates: ctx.material_candidates,
            target_ri,
            cancel: &cancelled,
        },
    );
    let (chosen, updated_at) = chosen_or_outcome(ctx, entry_id, &full.title, chosen)?;

    let inputs = {
        let guard = ctx.db.lock().unwrap_or_else(PoisonError::into_inner);
        // Compare with the material stamp from the catalog this sweep used.
        crate::gui::batch::frosting_scan::curve_inputs_digest_with(
            &guard,
            entry_id,
            ctx.materials.stamp(Some(&chosen.name)),
        )
    };
    let inputs = match inputs {
        Ok(inputs) => inputs,
        Err(sentence) => {
            ctx.failures
                .note(FailureKind::Unread, entry_id, &full.title, &sentence);
            return Err(Outcome::Failed);
        }
    };

    Ok(ResolvedDesign {
        title: full.title,
        planes: resolved.planes,
        tools: resolved.render_tools,
        frosted,
        material: chosen.material,
        material_name: chosen.name,
        girdle_mm: chosen.girdle_mm,
        material_source: chosen.source,
        updated_at,
        inputs,
    })
}

/// Counts a design whose record could not be read.
///
/// The record holds the frosting, so a frosting that cannot be read fails the whole record: the
/// design is then named with its title and the frosting.
fn note_unread_record(ctx: &BatchContext<'_>, entry_id: i64, error: &anyhow::Error) {
    let guard = ctx.db.lock().unwrap_or_else(PoisonError::into_inner);
    let frosting = crate::gui::batch::frosting_scan::unread_frosting(&guard, entry_id);
    drop(guard);
    let (title, reason) = frosting.unwrap_or_else(|| (String::new(), format!("{error:#}")));
    ctx.failures
        .note(FailureKind::Unread, entry_id, &title, &reason);
}

/// Stores a finished sweep; a refused write is tried again without computing anything twice.
fn save_sweep(
    ctx: &BatchContext<'_>,
    entry_id: i64,
    resolved: &ResolvedDesign,
    curves: &TiltPerformanceCurves,
    cancel: &AtomicBool,
) -> SaveOutcome {
    let saved = store_with_retry(
        || {
            save_curves(
                ctx.db,
                entry_id,
                curves,
                resolved.fingerprint_material(),
                resolved.updated_at,
                Some(resolved.inputs),
            )
        },
        |delay| (ctx.retry_wait)(delay, cancel),
    );
    if let SaveOutcome::StorageFailed(sentence) = &saved {
        ctx.failures
            .note(FailureKind::NotStored, entry_id, &resolved.title, sentence);
    }
    saved
}

/// Notes a design whose stone has no facets, so that neither lane got curves from it.
fn note_no_stone(ctx: &BatchContext<'_>, entry_id: i64, title: &str) {
    ctx.failures
        .note(FailureKind::NoStone, entry_id, title, "it has no facets");
}

/// Resolves and computes `entry_id`'s tilt curves on this computer with `sweep`, and says how
/// the design ended.
///
/// Reports no title: with several local lanes no single title is meaningful. [`run_local_lane`]
/// reports only that a lane is busy (`local_active`).
fn process_local_entry(
    ctx: &BatchContext<'_>,
    sweep: &LocalSweep<'_>,
    entry_id: i64,
    cancel: &AtomicBool,
) -> Outcome {
    let resolved = match resolve_design(ctx, entry_id, cancel) {
        Ok(resolved) => resolved,
        Err(outcome) => return outcome,
    };
    let Some(curves) = sweep(&resolved, cancel) else {
        if cancel.load(Ordering::Relaxed) {
            return Outcome::Cancelled;
        }
        note_no_stone(ctx, entry_id, &resolved.title);
        return Outcome::Failed;
    };
    if cancel.load(Ordering::Acquire) {
        return Outcome::Cancelled;
    }
    save_sweep(ctx, entry_id, &resolved, &curves, cancel).outcome()
}

/// Resolves `entry_id` and dispatches its tilt curves through `fetch`.
///
/// It reports the design's title as soon as it is known. Curves that arrived are stored; a write
/// the database keeps refusing is retried on the curves already fetched and never dispatched
/// again. A shortfall of the coordinator is handed back for the dispatcher loop to act on.
pub(super) fn process_remote_entry(
    ctx: &BatchContext<'_>,
    fetch: &RemoteFetch<'_>,
    entry_id: i64,
    cancel: &AtomicBool,
    mut on_title: impl FnMut(&str),
) -> RemoteStep {
    let resolved = match resolve_design(ctx, entry_id, cancel) {
        Ok(resolved) => resolved,
        Err(outcome) => return RemoteStep::Unsent(outcome),
    };
    on_title(&resolved.title);
    let curves = match fetch(&resolved, cancel) {
        Ok(curves) => curves,
        Err(FetchEnd::Cancelled) => return RemoteStep::Unsent(Outcome::Cancelled),
        Err(FetchEnd::NotMeasurable) => {
            note_no_stone(ctx, entry_id, &resolved.title);
            return RemoteStep::Unsent(Outcome::Failed);
        }
        Err(FetchEnd::Short(short)) => {
            return RemoteStep::Short {
                title: resolved.title,
                short,
            };
        }
    };
    RemoteStep::Answered(save_sweep(ctx, entry_id, &resolved, &curves, cancel).outcome())
}

/// Per-batch state every lane borrows across the `std::thread::scope`.
///
/// It excludes `Weak<MainWindow>`: each lane gets its own clone, so this struct needs no
/// `Sync` bound on Slint's `Weak`.
pub(super) struct LaneShared<'a> {
    pub(super) ctx: &'a BatchContext<'a>,
    pub(super) queue: &'a WorkQueue<i64>,
    pub(super) tally: &'a Tally,
    pub(super) progress: &'a Mutex<LiveProgress>,
    pub(super) cancel: &'a AtomicBool,
    pub(super) design_total: u32,
    /// Local lanes spawned for this batch (`batch_queue::local_lane_count`), fixed for the batch.
    pub(super) local_lane_total: u32,
    /// Remote dispatchers spawned for this batch (`batch_queue::remote_lane_count`). `0` when
    /// no remote lane runs (`LocalOnly`).
    pub(super) remote_lane_total: u32,
    /// The sweep a local lane runs.
    pub(super) sweep: &'a LocalSweep<'a>,
    /// The fetch a dispatcher runs (`None`: no coordinator is set up).
    pub(super) fetch: Option<&'a RemoteFetch<'a>>,
    /// What the batch knows about its one coordinator, shared by all dispatchers.
    pub(super) peer: &'a RemotePeer,
    /// The time and the waiting of the dispatchers.
    pub(super) clock: LaneClock<'a>,
}

/// Runs one LOCAL lane.
///
/// It claims designs via `WorkQueue::next_local` (requeued remote failures first, then fresh
/// ones) until nothing is left and nothing can come back. N lanes share `shared.queue` and
/// balance through it alone.
pub(super) fn run_local_lane(shared: &LaneShared<'_>, ui_weak: &Weak<crate::MainWindow>) {
    while let Some(entry_id) = shared.queue.next_local(shared.cancel) {
        adjust_local_active(shared.progress, 1);
        push_progress(ui_weak, shared);

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            process_local_entry(shared.ctx, shared.sweep, entry_id, shared.cancel)
        }));
        let outcome = result.unwrap_or_else(|payload| {
            shared
                .ctx
                .failures
                .note(FailureKind::Internal, entry_id, "", panic_text(&*payload));
            Outcome::Failed
        });

        shared.tally.account(outcome);
        adjust_local_active(shared.progress, -1);
        push_progress(ui_weak, shared);
    }
}

/// What a lane of this batch is called in the log.
const LANE: &str = "a tilt lane";

/// Runs every lane of one batch in a `std::thread::scope`, blocks until all finish and returns
/// the number of lanes that ended by a panic.
///
/// `shared.remote_lane_total` remote dispatchers run at once, all claiming from the same
/// queue; each holds a guard of the queue while it runs. The calling thread takes one share of
/// the work itself, so a refused thread costs speed only. Without a fetch no dispatcher runs.
pub(super) fn run_batch_lanes(
    shared: &LaneShared<'_>,
    plan: LanePlan,
    ui_weak: &Weak<crate::MainWindow>,
) -> u32 {
    let lost = AtomicU32::new(0);
    let lost = &lost;
    thread::scope(|scope| {
        // Held until every dispatcher is started, and made before the first local lane.
        let launcher = plan.run_remote.then(|| shared.queue.may_return());
        let fetch = shared.fetch.filter(|_| plan.run_remote);
        let remote_count = shared
            .remote_lane_total
            .saturating_sub(u32::from(!plan.run_local));
        let mut lanes = fetch.map_or_else(Vec::new, |fetch| {
            start_up_to(remote_count, "tilt-dispatcher", || {
                let dispatcher = shared.queue.may_return();
                let ui = ui_weak.clone();
                start_scoped("tilt-dispatcher", scope, move || {
                    run_lane(lost, LANE, move || {
                        run_remote_lane(shared, &ui, fetch, dispatcher);
                    });
                })
            })
        });
        if plan.run_local {
            // Independently claiming local lanes; `WorkQueue` keeps them from claiming the
            // same design.
            let helpers = shared.local_lane_total.saturating_sub(1);
            lanes.extend(start_up_to(helpers, "tilt-lane", || {
                let ui = ui_weak.clone();
                start_scoped("tilt-lane", scope, move || {
                    run_lane(lost, LANE, || run_local_lane(shared, &ui));
                })
            }));
            drop(launcher);
            run_lane(lost, LANE, || {
                run_local_lane(shared, ui_weak);
            });
        } else if let (Some(fetch), Some(launcher)) = (fetch, launcher) {
            run_lane(lost, LANE, move || {
                run_remote_lane(shared, ui_weak, fetch, launcher);
            });
        }
        for lane in lanes {
            // `run_lane` has caught a panic already.
            let _ = lane.join();
        }
    });
    lost.load(Ordering::Relaxed)
}
