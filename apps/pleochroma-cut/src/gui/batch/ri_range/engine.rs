//! The per-design resolve, trace and save of the RI range batch, and the lanes that pull designs
//! from a shared work queue.
//!
//! A design is judged stale by what it stores, not by a list made beforehand: each claimed
//! design is resolved ([`resolve_entry`]), its geometry hashed with
//! `pleochroma_editor::ri_range::planes_hash`, its own index taken from the material it is shown
//! in (`pleochroma_editor::ri_range::n0_key`), and both compared with the stored row. A row of
//! the current `THRESHOLD_VERSION`, the same hash and the same index is skipped, so a cancelled
//! run resumes where it stopped, and an edited design or one shown in another material is
//! traced again. Both paths resolve through the same function, so
//! the skip rule holds for a design a local lane takes and for one a remote dispatcher takes; both
//! store through [`store_range`], so a remote range lands in the vault exactly as a local one.
//!
//! The local lanes run here ([`run_local_lane`]); the remote dispatchers are in
//! `super::remote_lane`, the request and the round trip in `super::remote`.

use super::{
    remote::{RemoteReply, fetch_range_remote},
    remote_lane::run_remote_lane,
};
use crate::{
    MainWindow, RiBatchModel,
    gui::{
        batch::{
            batch_queue::{LanePlan, WorkQueue},
            catalogue_material::catalogue_material,
            preview::target_ri_for_design,
            record_planes_with_frosting_for_batch,
            remote_dispatch::{DispatcherGroup, RemoteStatus},
        },
        progress_eta::{EtaEstimator, batch_eta_label},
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
    optics::materials::GemMaterial,
};
use pleochroma_editor::ri_range::{RiRange, THRESHOLD_VERSION, compute, n0_key, planes_hash};
use pleochroma_net::messages::RiRangeResult;
use pleochroma_vault::{
    db::sqlite::Database,
    model::{material_match::RiPresetCandidate, ri_range::StoredRiRange},
};
use slint::{ComponentHandle as _, Weak};
use std::{
    any::Any,
    collections::BTreeSet,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
    time::Duration,
};
use tracing::warn;

/// How long a local lane sleeps when the queue is empty but a remote dispatcher may still requeue
/// a design (see `gui::batch::batch_queue`'s module doc). Short, so the batch ends promptly.
const LOCAL_IDLE_POLL: Duration = Duration::from_millis(15);

/// What became of one design.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    /// The range was traced and stored.
    Computed,
    /// The stored range is of the current version and geometry.
    UpToDate,
    /// The design could not be resolved, traced or stored.
    Failed,
    /// The batch was cancelled while this design was traced; nothing was stored.
    Cancelled,
}

/// Read-only data shared by every design of a batch.
pub(super) struct BatchContext<'a> {
    /// The vault.
    pub(super) db: &'a Mutex<Database>,
    /// The built-in materials the refractive-index pick chooses among.
    pub(super) material_candidates: &'a [RiPresetCandidate],
    /// The vault's custom materials, read once per batch.
    pub(super) custom_materials: &'a [GemMaterial],
    /// The designs whose geometry came from the angle table (a set, so a design counts once).
    pub(super) angle_table_entries: &'a Mutex<BTreeSet<i64>>,
}

/// Running totals, updated by every lane.
#[derive(Default)]
pub(super) struct Tally {
    /// Designs traced and stored.
    pub(super) computed: AtomicU32,
    /// Designs skipped because their stored range is current.
    pub(super) up_to_date: AtomicU32,
    /// Designs that could not be done.
    pub(super) failed: AtomicU32,
}

/// Live progress, shared by the lanes.
#[derive(Default)]
pub(super) struct Progress {
    /// Designs fully accounted for, by any lane.
    completed: u32,
    /// Local lanes with a design claimed.
    local_active: u32,
    /// The remote dispatchers' side: how many run and how many designs are on the remote. Changed
    /// only through [`update_remote`].
    remote: RemoteStatus,
    /// Fed `completed / total` on every push.
    eta: EtaEstimator,
}

/// Everything a lane borrows across the `std::thread::scope`.
pub(super) struct LaneShared<'a> {
    pub(super) ctx: &'a BatchContext<'a>,
    pub(super) queue: &'a WorkQueue<i64>,
    pub(super) tally: &'a Tally,
    pub(super) progress: &'a Mutex<Progress>,
    pub(super) cancel: &'a AtomicBool,
    /// Whether the "remote paused" toast was shown yet: once per batch, not once per dispatcher.
    pub(super) sit_out_toasted: &'a AtomicBool,
    /// Designs in the batch.
    pub(super) design_total: u32,
    /// Local lanes spawned for the batch (`0` when only the remote computes).
    pub(super) local_lane_total: u32,
    /// Remote dispatchers spawned for the batch (`0` when none runs).
    pub(super) remote_lane_total: u32,
}

/// `planes_hash` as the vault stores it: the same 64 bits as a signed integer.
const fn stored_hash(hash: u64) -> i64 {
    hash.cast_signed()
}

/// Whether `stored` is a range of the current thresholds for the geometry with `hash`, traced at
/// the design's own index `n0_e4` (`n0_key`). A row stored before the index was kept has none and
/// is never current.
pub(super) fn is_current(stored: &StoredRiRange, hash: i64, n0_e4: i64) -> bool {
    stored.threshold_version == i64::from(THRESHOLD_VERSION)
        && stored.planes_hash == hash
        && stored.n0_e4 == Some(n0_e4)
}

/// A design resolved for tracing, wherever the trace runs: its stone, the material the index is
/// taken from, and the hash its range is stored under.
pub(super) struct ResolvedDesign {
    /// The design's title, for the status line.
    pub(super) title: String,
    /// The facet planes.
    pub(super) planes: Vec<GpuFacetPlane>,
    /// The concave tools cut into `planes`, empty when the design is planar.
    pub(super) tools: Vec<ToolPrimitive>,
    /// The planes the design frosts (ascending indices into `planes`); empty for a polished
    /// design and on the angle-table path.
    pub(super) frosted: Vec<u32>,
    /// The material the design is shown in; its index is the range's `n0`.
    pub(super) material: GemMaterial,
    /// The design's own refractive index: `material`'s `n_d`.
    pub(super) n0: f64,
    /// `planes_hash` of the stone, as stored.
    pub(super) hash: i64,
    /// `n0` as stored (`n0_key`).
    pub(super) n0_e4: i64,
}

/// What [`resolve_entry`] found.
pub(super) enum Resolve {
    /// The stored range is of the current version and geometry: nothing to do.
    UpToDate,
    /// The design must be traced.
    Ready(Box<ResolvedDesign>),
    /// The design could not be resolved.
    Failed,
}

/// Resolves `entry_id` for tracing, or finds its stored range current.
///
/// This is the one place the skip rule lives: the geometry is hashed and the design's own index
/// taken from its material, and both are compared with the stored row, for a local lane and a
/// remote dispatcher alike.
///
/// The material is chosen even for a design whose range may be current, because its index is part
/// of the rule. That is cheap once the design has a preview material (a read); the first batch
/// that meets a catalog design with none stores the index pick as its preview material (see
/// `catalogue_material`), which traces a few rays WITHOUT the database lock.
pub(super) fn resolve_entry(ctx: &BatchContext<'_>, entry_id: i64) -> Resolve {
    let full = {
        let guard = ctx.db.lock().unwrap_or_else(PoisonError::into_inner);
        guard.get_diagram_full(entry_id)
    };
    let Ok(Some(full)) = full else {
        return Resolve::Failed;
    };
    let Some((resolved, frosted)) =
        record_planes_with_frosting_for_batch(&full, ctx.angle_table_entries)
    else {
        return Resolve::Failed;
    };
    let finishes = facet_finishes_with_frosted(&resolved.planes, false, &frosted);
    let stone = FinishedStone::new(
        StoneGeometry {
            planes: resolved.planes.as_slice(),
            tools: resolved.render_tools.as_slice(),
        },
        &finishes,
    );
    let hash = stored_hash(planes_hash(stone));
    let stored = {
        let guard = ctx.db.lock().unwrap_or_else(PoisonError::into_inner);
        guard.ri_range(entry_id)
    };

    // `catalogue_material` takes the database lock itself, only for its reads and writes: the
    // refractive-index pick traces rays and must not hold it.
    let chosen = catalogue_material(
        ctx.db,
        entry_id,
        &resolved,
        ctx.custom_materials,
        ctx.material_candidates,
        target_ri_for_design(&full),
    );
    let material = match chosen {
        Ok(Some(chosen)) => chosen.material,
        Ok(None) => return Resolve::Failed,
        Err(error) => {
            warn!("Could not choose the RI-range material for entry {entry_id}: {error}");
            return Resolve::Failed;
        }
    };
    let n0 = f64::from(material.dispersion.n_d());
    let n0_e4 = n0_key(n0);
    if matches!(&stored, Ok(Some(row)) if is_current(row, hash, n0_e4)) {
        return Resolve::UpToDate;
    }
    Resolve::Ready(Box::new(ResolvedDesign {
        title: full.title,
        planes: resolved.planes,
        tools: resolved.render_tools,
        frosted,
        n0,
        material,
        hash,
        n0_e4,
    }))
}

/// The bounds of a traced range: what is stored, however the range was traced.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct RangeBounds {
    /// The lowest index that works.
    pub(super) n_low: Option<f64>,
    /// The highest index that works.
    pub(super) n_high: Option<f64>,
    /// The `THRESHOLD_VERSION` the range was traced under.
    pub(super) threshold_version: u32,
}

impl From<&RiRange> for RangeBounds {
    fn from(range: &RiRange) -> Self {
        Self {
            n_low: range.n_low,
            n_high: range.n_high,
            threshold_version: range.threshold_version,
        }
    }
}

impl From<&RiRangeResult> for RangeBounds {
    fn from(result: &RiRangeResult) -> Self {
        Self {
            n_low: result.n_low,
            n_high: result.n_high,
            threshold_version: result.threshold_version,
        }
    }
}

/// The vault row of a range traced for `entry_id`'s geometry `hash` at the index `n0_e4`.
pub(super) fn stored_row(
    entry_id: i64,
    hash: i64,
    n0_e4: i64,
    bounds: RangeBounds,
) -> StoredRiRange {
    StoredRiRange {
        entry_id,
        planes_hash: hash,
        threshold_version: i64::from(bounds.threshold_version),
        n_low: bounds.n_low,
        n_high: bounds.n_high,
        n0_e4: Some(n0_e4),
    }
}

/// Stores a traced range through `put_ri_range`: the one write of the batch, for a range traced
/// on this computer and for one a worker traced.
pub(super) fn store_range(
    ctx: &BatchContext<'_>,
    entry_id: i64,
    hash: i64,
    n0_e4: i64,
    bounds: RangeBounds,
) -> Outcome {
    let row = stored_row(entry_id, hash, n0_e4, bounds);
    let saved = {
        let guard = ctx.db.lock().unwrap_or_else(PoisonError::into_inner);
        guard.put_ri_range(&row)
    };
    match saved {
        Ok(()) => Outcome::Computed,
        Err(error) => {
            warn!("Could not store the RI range of entry {entry_id}: {error}");
            Outcome::Failed
        }
    }
}

/// Resolves, traces and stores `entry_id`'s RI range on this computer, or skips it when the stored
/// one is current.
pub(super) fn process_entry(ctx: &BatchContext<'_>, entry_id: i64, cancel: &AtomicBool) -> Outcome {
    let design = match resolve_entry(ctx, entry_id) {
        Resolve::UpToDate => return Outcome::UpToDate,
        Resolve::Failed => return Outcome::Failed,
        Resolve::Ready(design) => design,
    };
    let finishes = facet_finishes_with_frosted(&design.planes, false, &design.frosted);
    let stone = FinishedStone::new(
        StoneGeometry {
            planes: design.planes.as_slice(),
            tools: design.tools.as_slice(),
        },
        &finishes,
    );
    let Some(range) = compute(stone, design.n0, cancel) else {
        return if cancel.load(Ordering::Relaxed) {
            Outcome::Cancelled
        } else {
            Outcome::Failed
        };
    };
    store_range(
        ctx,
        entry_id,
        design.hash,
        design.n0_e4,
        RangeBounds::from(&range),
    )
}

/// What a remote dispatcher's attempt on one design came to.
pub(super) enum RemoteStep {
    /// Settled without a local retry: a stored range found current, a design that cannot be
    /// resolved, a range the worker traced and the vault took (or refused), or a cancel.
    Settled(Outcome),
    /// The remote itself fell short (no worker, a connection or handshake failure, a bad reply, a
    /// lost worker, a timeout): the design goes back to the local lanes and the failure counts
    /// toward the remote's backoff.
    Shortfall(String),
    /// The remote answered with a per-design refusal (a busy coordinator, a refused scene, a
    /// panicked trace, other thresholds): the design goes back to the local lanes, and the remote
    /// is not counted as failing.
    Refused(String),
}

/// Resolves `entry_id` and asks `worker` to trace its range, storing what comes back.
///
/// It reports the design's title as soon as it is known. A design whose stored range is current
/// never reaches the network. With no worker (`None`) it is an immediate shortfall.
pub(super) fn process_remote_entry(
    ctx: &BatchContext<'_>,
    worker: Option<&WorkerSettings>,
    entry_id: i64,
    cancel: &AtomicBool,
    mut on_title: impl FnMut(&str),
) -> RemoteStep {
    let design = match resolve_entry(ctx, entry_id) {
        Resolve::UpToDate => return RemoteStep::Settled(Outcome::UpToDate),
        Resolve::Failed => return RemoteStep::Settled(Outcome::Failed),
        Resolve::Ready(design) => design,
    };
    on_title(&design.title);
    let Some(worker) = worker else {
        return RemoteStep::Shortfall("no remote worker is configured".to_string());
    };
    match fetch_range_remote(worker, &design, cancel) {
        RemoteReply::Range(result) => RemoteStep::Settled(store_range(
            ctx,
            entry_id,
            design.hash,
            design.n0_e4,
            RangeBounds::from(&result),
        )),
        RemoteReply::Cancelled => RemoteStep::Settled(Outcome::Cancelled),
        RemoteReply::Failed(why) => RemoteStep::Shortfall(why),
        RemoteReply::Refused(why) => RemoteStep::Refused(why),
    }
}

/// The message of a panic payload, for the log.
pub(super) fn panic_message(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_string())
}

/// Sends a snapshot of the progress to the UI thread.
///
/// "Lanes" counts what works at once: the busy local lanes plus the designs on the remote, out of
/// the local lanes plus the remote dispatchers.
pub(super) fn push_progress(ui_weak: &Weak<MainWindow>, shared: &LaneShared<'_>) {
    let (completed, lanes_active, eta_text) = {
        let mut p = shared
            .progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let now = std::time::Instant::now();
        if shared.design_total > 0 {
            let fraction = f64::from(p.completed) / f64::from(shared.design_total);
            p.eta.observe(now, fraction);
        }
        let eta_text = batch_eta_label(p.completed, shared.design_total, p.eta.eta(now));
        (
            p.completed,
            p.local_active.saturating_add(p.remote.in_flight()),
            eta_text,
        )
    };
    let design_total = shared.design_total;
    let lane_total = shared
        .local_lane_total
        .saturating_add(shared.remote_lane_total);
    let _ = ui_weak.upgrade_in_event_loop(move |ui| {
        let model = ui.global::<RiBatchModel>();
        model.set_eta(eta_text.into());
        model.set_design_index(completed.cast_signed());
        model.set_design_total(design_total.cast_signed());
        model.set_lanes_active(lanes_active.cast_signed());
        model.set_lanes_total(lane_total.cast_signed());
    });
}

/// Applies `change` to the shared remote status: every remote dispatcher goes through here, so no
/// two of them can interleave a half-finished update.
pub(super) fn update_remote(progress: &Mutex<Progress>, change: impl FnOnce(&mut RemoteStatus)) {
    change(
        &mut progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remote,
    );
}

/// Changes the busy-local-lane count by `delta`.
fn adjust_local_active(progress: &Mutex<Progress>, delta: i32) {
    let mut p = progress.lock().unwrap_or_else(PoisonError::into_inner);
    p.local_active = p.local_active.saturating_add_signed(delta);
}

/// Tallies and counts a settled design. A cancelled one is neither done nor failed: it stays
/// outstanding for the next run.
pub(super) fn account_outcome(shared: &LaneShared<'_>, outcome: Outcome) {
    match outcome {
        Outcome::Computed => {
            shared.tally.computed.fetch_add(1, Ordering::Relaxed);
        }
        Outcome::UpToDate => {
            shared.tally.up_to_date.fetch_add(1, Ordering::Relaxed);
        }
        Outcome::Failed => {
            shared.tally.failed.fetch_add(1, Ordering::Relaxed);
        }
        Outcome::Cancelled => return,
    }
    shared
        .progress
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .completed += 1;
}

/// Runs one LOCAL lane: claims designs (requeued remote shortfalls first, then fresh ones) until
/// both piles are empty and `remote_lane_done` says no more work is coming, or the batch is
/// cancelled. One bad design counts as failed and never ends its lane.
fn run_local_lane(
    shared: &LaneShared<'_>,
    ui_weak: &Weak<MainWindow>,
    remote_lane_done: &AtomicBool,
) {
    loop {
        if shared.cancel.load(Ordering::Relaxed) {
            break;
        }
        // Read BEFORE the claim: a remote dispatcher raises the flag only after its last requeue,
        // so a claim that follows an observed `true` sees every requeue and an empty answer is
        // final (see `gui::batch::batch_queue`'s module doc).
        let remote_finished = remote_lane_done.load(Ordering::Acquire);
        let Some(entry_id) = shared.queue.claim_local() else {
            if remote_finished {
                break;
            }
            thread::sleep(LOCAL_IDLE_POLL);
            continue;
        };
        adjust_local_active(shared.progress, 1);
        push_progress(ui_weak, shared);

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            process_entry(shared.ctx, entry_id, shared.cancel)
        }));
        let outcome = result.unwrap_or_else(|payload| {
            warn!(
                "RI range computation panicked for a design: {}",
                panic_message(&*payload)
            );
            Outcome::Failed
        });

        account_outcome(shared, outcome);
        adjust_local_active(shared.progress, -1);
        push_progress(ui_weak, shared);
    }
}

/// Runs every lane of one batch in a `std::thread::scope` and blocks until all end: the local
/// lanes of `plan` and its remote dispatchers, all claiming from `shared.queue`.
///
/// `remote_lane_done` is raised when the last dispatcher ends (pre-set by the caller when none
/// runs), which is what lets the local lanes stop waiting for requeues.
pub(super) fn run_lanes(
    shared: &LaneShared<'_>,
    plan: LanePlan,
    worker: Option<&WorkerSettings>,
    ui_weak: &Weak<MainWindow>,
    remote_lane_done: &AtomicBool,
) {
    // Built before the scope: the scoped dispatchers borrow it for the scope's whole lifetime.
    let dispatchers = DispatcherGroup::new(shared.remote_lane_total as usize, remote_lane_done);
    let dispatchers = &dispatchers;
    thread::scope(|scope| {
        if plan.run_remote {
            for _ in 0..shared.remote_lane_total {
                let remote_ui_weak = ui_weak.clone();
                scope.spawn(move || {
                    run_remote_lane(
                        shared,
                        &remote_ui_weak,
                        worker,
                        plan.fallback_to_local,
                        dispatchers,
                    );
                });
            }
        }
        if plan.run_local {
            for _ in 0..shared.local_lane_total {
                let local_ui_weak = ui_weak.clone();
                scope.spawn(move || run_local_lane(shared, &local_ui_weak, remote_lane_done));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_editor::ri_range::RiGridRow;
    use pleochroma_vault::model::entry::FacetingDiagramEntry;

    /// The index of a quartz-like stone, as stored.
    const N0_E4: i64 = 15_446;

    fn row(version: i64, hash: i64) -> StoredRiRange {
        StoredRiRange {
            entry_id: 1,
            planes_hash: hash,
            threshold_version: version,
            n_low: Some(1.63),
            n_high: None,
            n0_e4: Some(N0_E4),
        }
    }

    /// A traced range with the given bounds and nothing else.
    fn local_range(n_low: Option<f64>, n_high: Option<f64>) -> RiRange {
        let own = RiGridRow {
            n: 1.77,
            windowing_table_up: 3.0,
            windowing_tilt: 4.0,
            brilliance_tilt: 60.0,
            extinction_tilt: 20.0,
        };
        RiRange {
            n0: 1.77,
            own,
            rows: vec![own],
            n_low,
            n_high,
            threshold_version: THRESHOLD_VERSION,
        }
    }

    /// A row of the current version and hash is current; another version or hash is stale.
    #[test]
    fn a_row_is_current_only_for_its_version_geometry_and_index() {
        let version = i64::from(THRESHOLD_VERSION);
        assert!(is_current(&row(version, 7), 7, N0_E4));
        assert!(
            !is_current(&row(version, 7), 8, N0_E4),
            "the geometry changed"
        );
        assert!(
            !is_current(&row(version + 1, 7), 7, N0_E4),
            "the thresholds changed"
        );
        assert!(
            !is_current(&row(version - 1, 7), 7, N0_E4),
            "an older version"
        );
        assert!(
            !is_current(&row(version, 7), 7, n0_key(1.77)),
            "the design is shown in another material"
        );
        let old = StoredRiRange {
            n0_e4: None,
            ..row(version, 7)
        };
        assert!(!is_current(&old, 7, N0_E4), "a row stored without an index");
    }

    /// The stored hash keeps all 64 bits.
    #[test]
    fn the_stored_hash_keeps_every_bit() {
        assert_eq!(stored_hash(0), 0);
        assert_eq!(stored_hash(u64::MAX), -1);
        assert_eq!(stored_hash(1 << 63).cast_unsigned(), 1 << 63);
    }

    /// A range traced here and the same range answered by a worker make the same vault row.
    #[test]
    fn a_remote_range_is_stored_as_the_same_row_as_a_local_one() {
        for (n_low, n_high) in [(Some(1.63), Some(2.31)), (Some(1.63), None), (None, None)] {
            let local = RangeBounds::from(&local_range(n_low, n_high));
            let remote = RangeBounds::from(&RiRangeResult {
                request_id: 1,
                n_low,
                n_high,
                threshold_version: THRESHOLD_VERSION,
            });
            assert_eq!(local, remote);
            assert_eq!(
                stored_row(9, -5, N0_E4, local),
                stored_row(9, -5, N0_E4, remote)
            );
        }
        let row = stored_row(
            9,
            -5,
            N0_E4,
            RangeBounds::from(&local_range(Some(1.63), Some(2.31))),
        );
        assert_eq!(row.entry_id, 9);
        assert_eq!(row.planes_hash, -5);
        assert_eq!(row.threshold_version, i64::from(THRESHOLD_VERSION));
        assert_eq!((row.n_low, row.n_high), (Some(1.63), Some(2.31)));
        assert_eq!(row.n0_e4, Some(N0_E4));
        assert!(
            is_current(&row, -5, N0_E4),
            "the skip rule reads what was stored"
        );
        assert!(!is_current(&row, -6, N0_E4));
        assert!(!is_current(&row, -5, N0_E4 + 1));
    }

    /// `store_range` writes the row `stored_row` describes, with the geometry hash and the
    /// threshold version, so the next run skips the design and an edit does not.
    #[test]
    fn store_range_writes_the_vault_row_for_the_hash_and_version() {
        let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
        let entry_id = db
            .lock()
            .expect("the database lock is never poisoned in a test")
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "Stored".to_string(),
                    url: "local://stored.asc".to_string(),
                    design_id: String::new(),
                },
                "local-import",
            )
            .expect("the entry saves");
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext {
            db: &db,
            material_candidates: &[],
            custom_materials: &[],
            angle_table_entries: &angle_table_entries,
        };
        let bounds = RangeBounds {
            n_low: Some(1.63),
            n_high: None,
            threshold_version: THRESHOLD_VERSION,
        };
        assert_eq!(
            store_range(&ctx, entry_id, 77, N0_E4, bounds),
            Outcome::Computed
        );
        let stored = db
            .lock()
            .expect("the database lock is never poisoned in a test")
            .ri_range(entry_id)
            .expect("the lookup runs")
            .expect("a row was stored");
        assert_eq!(stored, stored_row(entry_id, 77, N0_E4, bounds));
        assert!(is_current(&stored, 77, N0_E4));
        assert!(
            !is_current(&stored, 78, N0_E4),
            "an edited design is traced again"
        );
        assert!(
            !is_current(&stored, 77, N0_E4 + 100),
            "a design in another material is traced again"
        );
        // A design that is not in the vault cannot be stored: a failure, not a panic.
        assert_eq!(
            store_range(&ctx, 999_999, 77, N0_E4, bounds),
            Outcome::Failed
        );
    }

    /// An entry that is not in the vault fails cleanly and stores nothing.
    #[test]
    fn a_missing_entry_fails_without_storing() {
        let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext {
            db: &db,
            material_candidates: &[],
            custom_materials: &[],
            angle_table_entries: &angle_table_entries,
        };
        let cancel = AtomicBool::new(false);
        assert_eq!(process_entry(&ctx, 999_999, &cancel), Outcome::Failed);
        let stored = db
            .lock()
            .expect("the database lock is never poisoned in a test")
            .ri_range(999_999)
            .expect("the lookup runs");
        assert!(stored.is_none());
    }

    /// The remote path resolves through the same function, so a missing entry settles as failed
    /// without a worker being asked or the local lanes being given a retry.
    #[test]
    fn a_missing_entry_settles_as_failed_on_the_remote_path_too() {
        let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext {
            db: &db,
            material_candidates: &[],
            custom_materials: &[],
            angle_table_entries: &angle_table_entries,
        };
        let cancel = AtomicBool::new(false);
        let mut titled = false;
        let step = process_remote_entry(&ctx, None, 999_999, &cancel, |_| titled = true);
        assert!(matches!(step, RemoteStep::Settled(Outcome::Failed)));
        assert!(!titled, "nothing resolved, so no title and nothing sent");
    }
}
