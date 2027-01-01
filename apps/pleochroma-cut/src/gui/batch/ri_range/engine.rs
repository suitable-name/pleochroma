//! The per-design resolve, trace and save of the RI range batch, and the lanes that pull designs
//! from a shared work queue.
//!
//! A design is judged stale by what it stores, not by a list made beforehand: each claimed
//! design is resolved ([`resolve_entry`]), its geometry hashed with
//! `pleochroma_editor::ri_range::stored_key`, its own index taken from the material it is shown
//! in (`pleochroma_editor::ri_range::n0_key`), and both compared with the stored row. A row of
//! the current `THRESHOLD_VERSION`, the same hash and the same index is skipped, so a cancelled
//! run resumes where it stopped, and an edited design or one shown in another material is
//! traced again. Both paths resolve through the same function, so
//! the skip rule holds for a design a local lane takes and for one a remote dispatcher takes; both
//! store through [`store_range`], so a remote range lands in the vault exactly as a local one.
//!
//! The local lanes run here ([`run_local_lane`]); the remote dispatchers are in
//! `super::remote_lane`, the request and the round trip in `super::remote`.

use super::{remote::RemoteReply, remote_lane::run_remote_lane};
use crate::{
    MainWindow, RiBatchModel,
    gui::{
        background::guarded,
        batch::{
            batch_queue::{LanePlan, WorkQueue},
            lanes::{run_lane, start_up_to},
            design_tally::{Outcome, Tally},
            failures::{BatchFailures, FailureKind},
            catalogue_material::{
                CheckedMaterial, RiPick, catalogue_material_checked,
            },
            stored_materials::StoredMaterials,
            preview::target_ri_for_design,
            record_planes_with_frosting_for_batch,
            remote_dispatch::{LaneClock, RemoteStatus, RemoteStep},
            remote_peer::RemotePeer,
            remote_phases::raised,
            skipped_designs::{SkippedDesigns, skip_geometry},
        },
        progress_eta::{EtaEstimator, batch_eta_label},
        thread_start::start_scoped,
    },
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
use pleochroma_editor::ri_range::{RiRange, THRESHOLD_VERSION, compute, n0_key, stored_key};
use pleochroma_net::messages::RiRangeResult;
use pleochroma_vault::{
    db::sqlite::Database,
    model::{material_match::RiPresetCandidate, ri_range::StoredRiRange},
};
use slint::{ComponentHandle as _, Weak};
use std::{
    collections::BTreeSet,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
};
use tracing::warn;

/// Read-only data shared by every design of a batch.
pub(super) struct BatchContext<'a> {
    /// The vault.
    pub(super) db: &'a Mutex<Database>,
    /// The built-in materials the refractive-index pick chooses among.
    pub(super) material_candidates: &'a [RiPresetCandidate],
    /// The library's material and optics snapshot captured at launch.
    pub(super) materials: &'a StoredMaterials,
    pub(super) skipped: SkippedDesigns,
    /// Why designs failed.
    pub(super) failures: BatchFailures,
    /// The designs whose geometry came from the angle table (a set, so a design counts once).
    pub(super) angle_table_entries: &'a Mutex<BTreeSet<i64>>,
}

#[cfg(test)]
impl<'a> BatchContext<'a> {
    /// A context with no candidates, no custom materials and no zones: a test names the fields it
    /// cares about and takes the rest from here (`..BatchContext::for_tests(..)`), so a new field
    /// never breaks every test.
    pub(super) fn for_tests(
        db: &'a Mutex<Database>,
        angle_table_entries: &'a Mutex<BTreeSet<i64>>,
    ) -> Self {
        Self {
            db,
            material_candidates: &[],
            materials: StoredMaterials::empty(),
            skipped: SkippedDesigns::default(),
            failures: BatchFailures::default(),
            angle_table_entries,
        }
    }
}

/// Live progress, shared by the lanes.
#[derive(Default)]
pub(super) struct Progress {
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
    /// What the batch knows about its remote.
    pub(super) peer: &'a RemotePeer,
    /// Asks the remote to trace one design; `None` without a coordinator.
    pub(super) fetch: Option<&'a RangeFetch<'a>>,
    /// The time and the waiting of the dispatchers.
    pub(super) clock: LaneClock<'a>,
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
    /// The design's revision stamp after the material's own writes: the range is stored only
    /// while the design still carries it (`Database::put_ri_range_at_stamp`).
    pub(super) stamp: Option<i64>,
}

/// Asks the remote to trace one design's range, or says why it did not.
pub(super) type RangeFetch<'a> =
    dyn Fn(&ResolvedDesign, &AtomicBool) -> RemoteReply + Sync + 'a;

/// What [`resolve_entry`] found.
pub(super) enum Resolve {
    /// The stored range is of the current version and geometry: nothing to do.
    UpToDate,
    /// The design must be traced.
    Ready(Box<ResolvedDesign>),
    /// The design could not be resolved; `BatchContext::failures` holds the reason.
    Failed,
    /// The design was deleted after the batch listed it.
    Gone,
    /// No usable material or geometry.
    Skipped,
    /// The design changed while its material was resolved: nothing was written.
    Stale,
    /// The batch was cancelled while the material was chosen.
    Cancelled,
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
/// `catalogue_material_checked`), which traces a few rays WITHOUT the database lock.
pub(super) fn resolve_entry(
    ctx: &BatchContext<'_>,
    entry_id: i64,
    cancel: &AtomicBool,
) -> Resolve {
    // The record and its revision stamp are read under one lock hold, so the stamp describes
    // exactly this record.
    let read = {
        let guard = ctx.db.lock().unwrap_or_else(PoisonError::into_inner);
        match guard.get_diagram_full(entry_id) {
            Ok(Some(full)) => match guard.entry_updated_at(entry_id) {
                Ok(updated_at) => Ok(Some((full, updated_at))),
                Err(error) => Err((full.title, format!("{error:#}"))),
            },
            Ok(None) => Ok(None),
            // The record holds the frosting: an unreadable frosting is named as the reason.
            Err(error) => Err(crate::gui::batch::frosting_scan::unread_frosting(
                &guard, entry_id,
            )
            .unwrap_or_else(|| (String::new(), format!("{error:#}")))),
        }
    };
    let (full, updated_at) = match read {
        Ok(Some(found)) => found,
        Ok(None) => return Resolve::Gone,
        Err((title, reason)) => {
            ctx.failures
                .note(FailureKind::Unread, entry_id, &title, &reason);
            return Resolve::Failed;
        }
    };
    let (resolved, frosted) =
        match record_planes_with_frosting_for_batch(&full, ctx.angle_table_entries) {
            Ok(planes) => planes,
            Err(why) => {
                skip_geometry(ctx.db, &ctx.skipped, &full, updated_at, &why);
                return Resolve::Skipped;
            }
        };
    let finishes = facet_finishes_with_frosted(&resolved.planes, false, &frosted);
    let stone = FinishedStone::new(
        StoneGeometry {
            planes: resolved.planes.as_slice(),
            tools: resolved.render_tools.as_slice(),
        },
        &finishes,
    );
    let hash = stored_hash(stored_key(stone));
    let stored = {
        let guard = ctx.db.lock().unwrap_or_else(PoisonError::into_inner);
        guard.ri_range(entry_id)
    };
    if let Err(error) = &stored {
        warn!("Could not read the stored RI range of entry {entry_id}: {error:#}");
    }

    // `catalogue_material_checked` takes the database lock itself, only for its reads and writes: the
    // refractive-index pick traces rays and must not hold it.
    //
    // The checked path compares the stamp read above before each of its writes and returns the
    // stamp after them, which the range is stored under: a design reimported meanwhile (even with
    // the same id and another material) is skipped, never given the old geometry's material or
    // range.
    let cancelled = raised(cancel);
    let chosen = catalogue_material_checked(
        ctx.db,
        entry_id,
        updated_at,
        &resolved,
        ctx.materials,
        RiPick {
            candidates: ctx.material_candidates,
            target_ri: target_ri_for_design(&full),
            cancel: &cancelled,
        },
    );
    let (material, stamp) = match chosen {
        Ok(CheckedMaterial::Material { material, stamp }) => (material.material, stamp),
        Ok(CheckedMaterial::Untraceable(why)) => {
            ctx.skipped.note(entry_id, why);
            return Resolve::Skipped;
        }
        Ok(CheckedMaterial::Cancelled) => return Resolve::Cancelled,
        Ok(CheckedMaterial::Moved) => {
            warn!(
                "The design of entry {entry_id} changed while its RI-range material was resolved"
            );
            return Resolve::Stale;
        }
        Err(error) => {
            let reason = format!("{error:#}");
            ctx.failures
                .note(FailureKind::NoMaterial, entry_id, &full.title, &reason);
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
        stamp,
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

/// Stores a traced range through `put_ri_range_at_stamp`: the one write of the batch, for a range
/// traced on this computer and for one a worker traced. The range is written only while the design
/// still carries `stamp` ([`ResolvedDesign::stamp`]); otherwise it is [`Outcome::Stale`] and
/// nothing is stored.
pub(super) fn store_range(
    ctx: &BatchContext<'_>,
    entry_id: i64,
    title: &str,
    hash: i64,
    n0_e4: i64,
    stamp: Option<i64>,
    bounds: RangeBounds,
) -> Outcome {
    let row = stored_row(entry_id, hash, n0_e4, bounds);
    let saved = {
        let guard = ctx.db.lock().unwrap_or_else(PoisonError::into_inner);
        guard.put_ri_range_at_stamp(&row, stamp)
    };
    match saved {
        Ok(true) => Outcome::Computed,
        Ok(false) => {
            warn!(
                "The design of entry {entry_id} changed while its RI range was traced; not stored"
            );
            Outcome::Stale
        }
        Err(error) => {
            let reason = format!("{error:#}");
            ctx.failures
                .note(FailureKind::NotStored, entry_id, title, &reason);
            Outcome::Failed
        }
    }
}

/// Resolves, traces and stores `entry_id`'s RI range on this computer, or skips it when the stored
/// one is current.
pub(super) fn process_entry(ctx: &BatchContext<'_>, entry_id: i64, cancel: &AtomicBool) -> Outcome {
    let design = match resolve_entry(ctx, entry_id, cancel) {
        Resolve::UpToDate => return Outcome::UpToDate,
        Resolve::Failed => return Outcome::Failed,
        Resolve::Gone => return Outcome::Gone,
        Resolve::Skipped => return Outcome::Skipped,
        Resolve::Stale => return Outcome::Stale,
        Resolve::Cancelled => return Outcome::Cancelled,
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
    // `compute` answers `None` only for a cancel.
    let Some(range) = compute(stone, design.n0, cancel) else {
        return Outcome::Cancelled;
    };
    store_range(
        ctx,
        entry_id,
        &design.title,
        design.hash,
        design.n0_e4,
        design.stamp,
        RangeBounds::from(&range),
    )
}

/// Resolves `entry_id` and asks the remote (`fetch`) to trace its range, storing what comes back.
///
/// It reports the design's title as soon as it is known. A design whose stored range is current
/// never reaches the network.
pub(super) fn process_remote_entry(
    ctx: &BatchContext<'_>,
    fetch: &RangeFetch<'_>,
    entry_id: i64,
    cancel: &AtomicBool,
    mut on_title: impl FnMut(&str),
) -> RemoteStep {
    let design = match resolve_entry(ctx, entry_id, cancel) {
        Resolve::UpToDate => return RemoteStep::Unsent(Outcome::UpToDate),
        Resolve::Failed => return RemoteStep::Unsent(Outcome::Failed),
        Resolve::Gone => return RemoteStep::Unsent(Outcome::Gone),
        Resolve::Skipped => return RemoteStep::Unsent(Outcome::Skipped),
        Resolve::Stale => return RemoteStep::Unsent(Outcome::Stale),
        Resolve::Cancelled => return RemoteStep::Unsent(Outcome::Cancelled),
        Resolve::Ready(design) => design,
    };
    on_title(&design.title);
    match fetch(&design, cancel) {
        RemoteReply::Range(result) => RemoteStep::Answered(store_range(
            ctx,
            entry_id,
            &design.title,
            design.hash,
            design.n0_e4,
            design.stamp,
            RangeBounds::from(&result),
        )),
        RemoteReply::Cancelled => RemoteStep::Unsent(Outcome::Cancelled),
        RemoteReply::Short(short) => RemoteStep::Short {
            title: design.title,
            short,
        },
    }
}

/// Runs `work`, the local trace of `entry_id`; a panic counts the design as failed.
fn settle_local(
    ctx: &BatchContext<'_>,
    entry_id: i64,
    work: impl FnOnce() -> Outcome,
) -> Outcome {
    guarded("an RI range", work).unwrap_or_else(|text| {
        ctx.failures
            .note(FailureKind::Internal, entry_id, "", &text);
        Outcome::Failed
    })
}

/// Sends a snapshot of the progress to the UI thread.
///
/// "Lanes" counts what works at once: the busy local lanes plus the designs on the remote, out of
/// the local lanes plus the remote dispatchers.
pub(super) fn push_progress(ui_weak: &Weak<MainWindow>, shared: &LaneShared<'_>) {
    let completed = shared.tally.counts().completed();
    let (lanes_active, eta_text) = {
        let mut p = shared
            .progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let now = std::time::Instant::now();
        if shared.design_total > 0 {
            let fraction = f64::from(completed) / f64::from(shared.design_total);
            p.eta.observe(now, fraction);
        }
        let eta_text = batch_eta_label(completed, shared.design_total, p.eta.eta(now));
        (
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

/// Runs one LOCAL lane: claims designs (requeued remote shortfalls first, then fresh ones) until
/// nothing is left and nothing can come back, or the batch is cancelled. One bad design counts
/// as failed and never ends its lane.
fn run_local_lane(shared: &LaneShared<'_>, ui_weak: &Weak<MainWindow>) {
    while let Some(entry_id) = shared.queue.next_local(shared.cancel) {
        adjust_local_active(shared.progress, 1);
        push_progress(ui_weak, shared);

        let outcome = settle_local(shared.ctx, entry_id, || {
            process_entry(shared.ctx, entry_id, shared.cancel)
        });

        shared.tally.account(outcome);
        adjust_local_active(shared.progress, -1);
        push_progress(ui_weak, shared);
    }
}

/// What a lane of this batch is called in the log.
const LANE: &str = "an RI range lane";

/// Runs every lane of one batch in a `std::thread::scope` and blocks until all end: the local
/// lanes of `plan` and its remote dispatchers, all claiming from `shared.queue`. The calling
/// thread takes one share of the work itself, so a refused thread costs speed only. Returns the
/// number of lanes that ended by a panic.
///
/// Each dispatcher holds a guard of the queue while it runs, which is what keeps the local
/// lanes waiting for requeues.
pub(super) fn run_lanes(
    shared: &LaneShared<'_>,
    plan: LanePlan,
    ui_weak: &Weak<MainWindow>,
) -> u32 {
    let lost = AtomicU32::new(0);
    let lost = &lost;
    thread::scope(|scope| {
        // Held until every dispatcher is started, and made before the first local lane.
        let launcher = plan.run_remote.then(|| shared.queue.may_return());
        let remote_count = if plan.run_remote {
            shared
                .remote_lane_total
                .saturating_sub(u32::from(!plan.run_local))
        } else {
            0
        };
        let mut lanes = shared.fetch.map_or_else(Vec::new, |fetch| {
            start_up_to(remote_count, "ri-dispatcher", || {
                let dispatcher = shared.queue.may_return();
                let ui = ui_weak.clone();
                start_scoped("ri-dispatcher", scope, move || {
                    run_lane(lost, LANE, move || {
                        run_remote_lane(shared, &ui, fetch, dispatcher);
                    });
                })
            })
        });
        if plan.run_local {
            let helpers = shared.local_lane_total.saturating_sub(1);
            lanes.extend(start_up_to(helpers, "ri-lane", || {
                let ui = ui_weak.clone();
                start_scoped("ri-lane", scope, move || {
                    run_lane(lost, LANE, || run_local_lane(shared, &ui));
                })
            }));
            drop(launcher);
            run_lane(lost, LANE, || {
                run_local_lane(shared, ui_weak);
            });
        } else if let (Some(fetch), Some(launcher)) = (shared.fetch, launcher) {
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

#[cfg(test)]
mod tests;
