//! The extents and convex hull scan: measures candidate designs whose solid extents or
//! hulls are not in the catalogue database yet and saves each result as it lands.
//!
//! # The measuring rule
//!
//! The rule itself lives in `pleochroma_cut_core::rough_plan::measure`: a design file's facet
//! planes (its preform planes left out) are measured into the cached extents and convex hull,
//! concave tiers from the carved mesh, and the angle-table fallback as it is (synthetic, with
//! no hull). This module supplies the per-record inputs from the catalogue
//! (`gui::editor::resolve_catalogue_planes`), decides what a design whose concave tiers do not
//! resolve means for the scan (see [`Loaded::ConcaveUnresolved`]), and keeps the database,
//! lane and epoch bookkeeping around it.
//!
//! A design that cannot be loaded or panics while measuring is left unsaved, so the
//! next run tries it again.
//!
//! A measurement is stored only while the design's geometry is the one it was measured
//! from: the invalidation epoch of the database and the design's revision stamp are read
//! in the same lock hold as the record, and the save re-reads both inside its write
//! transaction (so a design replaced or deleted through another window or process is seen
//! too) and stores nothing when either moved. A measurement whose save FAILED is not lost:
//! it is handed back in [`ScanOutcome::measured`] for this run to plan with.

use super::{Reporter, WORKER_STACK_BYTES, stages};
use crate::gui::{
    background::panic_text, batch::batch_queue::local_lane_count, editor::CataloguePlanesSource,
    thread_start::start_scoped_sized,
};
use pleochroma::geometry::stone_metrics::SolidIncompleteReason;
use pleochroma_cut_core::rough_plan::measure::DesignMeasure;
use pleochroma_editor::rough_planner::{progress::SCAN_BAND, texts::group_thousands};
use pleochroma_vault::{
    db::sqlite::{Database, SolidExtentsRevision},
    model::{
        entry::FullDiagramRecord,
        solid_extents::{SolidExtentsSource, StoredSolidExtents},
        solid_hull::SolidHull,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};
use tracing::{debug, warn};

/// A design's measured extents row and optional convex hull.
type Measured = DesignMeasure;

/// What measuring one record came to.
pub(super) enum Measurement {
    /// The figures, stored or planned with as they are.
    Done(Measured),
    /// The design's concave tiers could not be resolved, so its stone is unknown. Not
    /// measured and not saved (a later run tries again); carries the reason.
    ConcaveUnresolved(String),
    RecoveryUnresolved(String),
    /// Reconstruction stopped before producing usable geometry.
    Incomplete(SolidIncompleteReason),
}

/// The outcome for planes that are not the designed stone (`Approximate`), or `None` for measured
/// and schedule geometry, which are measured. The concave reason keeps its own variant.
fn unresolved_measurement(resolved: &crate::gui::editor::CataloguePlanes) -> Option<Measurement> {
    use crate::gui::editor::GeometryFidelity;
    match resolved.fidelity() {
        GeometryFidelity::Approximate(reason) if resolved.concave_error.is_some() => {
            Some(Measurement::ConcaveUnresolved(reason.to_owned()))
        }
        GeometryFidelity::Approximate(reason) => {
            Some(Measurement::RecoveryUnresolved(reason.to_owned()))
        }
        GeometryFidelity::Measured | GeometryFidelity::Schedule => None,
    }
}

/// Measures one record under the rule in this module's doc comment.
pub(super) fn measure_record(full: &FullDiagramRecord) -> Measurement {
    let resolved = crate::gui::editor::resolve_catalogue_planes(full);
    if let Some(unresolved) = unresolved_measurement(&resolved) {
        return unresolved;
    }
    let source = match resolved.source {
        CataloguePlanesSource::DesignFile => SolidExtentsSource::DesignFile,
        CataloguePlanesSource::AngleTable => SolidExtentsSource::AngleTable,
    };
    match pleochroma_cut_core::rough_plan::measure::measure_planes(
        source,
        resolved.preform_plane_count,
        &resolved.planes,
        &resolved.tools,
    ) {
        Ok(measured) => Measurement::Done(measured),
        Err(reason) => Measurement::Incomplete(reason),
    }
}

#[derive(Clone, Copy)]
pub(super) struct MeasurementRevision {
    vault_epoch: u64,
    entry_revision: Option<i64>,
}

/// What loading and measuring one design came to.
pub(super) enum Loaded {
    /// The design was measured. `epoch` is the database's invalidation count as read in
    /// the same lock hold as the record.
    Ready {
        /// The figures.
        measured: Measured,
        /// The invalidation epoch the record was read under.
        epoch: MeasurementRevision,
    },
    /// The design's concave tiers could not be resolved (see
    /// [`Measurement::ConcaveUnresolved`]); nothing is saved.
    ConcaveUnresolved,
    /// The design file does not give the designed stone (see
    /// [`Measurement::RecoveryUnresolved`]); nothing is saved.
    Unresolved,
    /// Reconstruction stopped before producing usable geometry.
    Incomplete(SolidIncompleteReason),
    /// The design no longer exists.
    Gone,
    /// The record could not be read.
    Failed,
}

/// Loads `entry_id` (holding the database lock only for the read, which also reads the
/// invalidation epoch) and measures it.
fn measure_entry(db: &Mutex<Database>, entry_id: i64) -> Loaded {
    let (vault_epoch, before, full, after) = {
        let guard = db.lock().unwrap_or_else(PoisonError::into_inner);
        (
            guard.solid_extents_epoch(),
            guard.entry_updated_at(entry_id),
            guard.get_diagram_full(entry_id),
            guard.entry_updated_at(entry_id),
        )
    };
    match full {
        Ok(Some(full)) => verified_measurement_revision(vault_epoch, before, after)
            .map_or(Loaded::Failed, |epoch| {
                measured_entry(entry_id, &full, epoch)
            }),
        Ok(None) => {
            debug!("Rough planner: design #{entry_id} no longer exists");
            Loaded::Gone
        }
        Err(e) => {
            warn!("Rough planner: could not load design #{entry_id}: {e}");
            Loaded::Failed
        }
    }
}

fn verified_measurement_revision(
    vault_epoch: u64,
    before: anyhow::Result<Option<i64>>,
    after: anyhow::Result<Option<i64>>,
) -> Option<MeasurementRevision> {
    let entry_revision = before.ok()?;
    (entry_revision == after.ok()?).then_some(MeasurementRevision {
        vault_epoch,
        entry_revision,
    })
}

fn measured_entry(entry_id: i64, full: &FullDiagramRecord, epoch: MeasurementRevision) -> Loaded {
    match measure_record(full) {
        Measurement::Done(measured) => Loaded::Ready { measured, epoch },
        Measurement::ConcaveUnresolved(reason) => {
            warn!(
                "Rough planner: design #{entry_id} skipped, its concave tiers do not resolve: {reason}"
            );
            Loaded::ConcaveUnresolved
        }
        Measurement::RecoveryUnresolved(reason) => {
            warn!("Rough planner: skipped recovered design #{entry_id} ({reason})");
            Loaded::Unresolved
        }
        Measurement::Incomplete(reason) => Loaded::Incomplete(reason),
    }
}

/// How saving one measurement ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Saved {
    /// The figures are in the database.
    Stored,
    /// The design's geometry was replaced since it was read, so the figures were dropped.
    Stale,
    /// The write failed.
    Failed,
}

/// Saves one measurement if the design is unchanged since `epoch` was read: the extents
/// and the hull in one transaction (a design measured without a hull drops any older hull
/// row). The vault re-reads the design's revision stamp and the invalidation epoch inside
/// that transaction and stores nothing when either moved. The
/// database lock is held for the save only.
fn save_measurement(
    db: &Mutex<Database>,
    entry_id: i64,
    epoch: MeasurementRevision,
    measured: &Measured,
) -> Saved {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs().cast_signed());

    let guard = db.lock().unwrap_or_else(PoisonError::into_inner);
    match guard.save_solid_extents_and_hull_if_current(
        entry_id,
        SolidExtentsRevision {
            vault_epoch: epoch.vault_epoch,
            updated_at: epoch.entry_revision,
        },
        measured.stored.extents,
        measured.stored.source,
        measured.hull.as_ref(),
        now,
    ) {
        Ok(true) => Saved::Stored,
        Ok(false) => {
            debug!("Rough planner: design #{entry_id} changed while it was measured; not saved");
            Saved::Stale
        }
        Err(e) => {
            warn!("Rough planner: could not save the measurement of design #{entry_id}: {e}");
            Saved::Failed
        }
    }
}

/// Lays the measurements whose save failed over what the database read back, so this run
/// plans with them although the cache could not keep them. A measurement without a hull
/// also removes the hull read back for it.
pub(super) fn merge_measured(
    stored: &mut BTreeMap<i64, StoredSolidExtents>,
    hulls: &mut BTreeMap<i64, SolidHull>,
    measured: BTreeMap<i64, Measured>,
) {
    for (entry_id, measured) in measured {
        stored.insert(entry_id, measured.stored);
        match measured.hull {
            Some(hull) => {
                hulls.insert(entry_id, hull);
            }
            None => {
                hulls.remove(&entry_id);
            }
        }
    }
}

/// Which of `ids` (sorted) still need measuring, and whether that scan is only for the
/// convex outlines.
///
/// An id needs a scan when it has no extents row, or when it is a design-file row with
/// usable extents but no cached hull. Unbounded and angle-table rows never get a hull,
/// so a missing hull there is not a reason to measure again. The scan is "outlines
/// only" when every id to measure already has its extents.
pub(super) fn ids_needing_scan(
    ids: &[i64],
    extents: &BTreeMap<i64, StoredSolidExtents>,
    hulls: &BTreeMap<i64, SolidHull>,
) -> (Vec<i64>, bool) {
    let mut missing = Vec::new();
    let mut every_id_has_extents = true;
    for &id in ids {
        match extents.get(&id) {
            None => {
                missing.push(id);
                every_id_has_extents = false;
            }
            Some(row) => {
                let wants_hull = row.source == SolidExtentsSource::DesignFile
                    && row.extents.is_some()
                    && !hulls.contains_key(&id);
                if wants_hull {
                    missing.push(id);
                }
            }
        }
    }
    let outlines_only = every_id_has_extents && !missing.is_empty();
    (missing, outlines_only)
}

/// What a scan left behind.
#[derive(Default)]
pub(super) struct ScanOutcome {
    /// Whether the user cancelled (what was measured so far stays saved).
    pub cancelled: bool,
    /// The measurements that could not be saved, by entry id: the run plans with them,
    /// but the next run measures those designs again.
    pub measured: BTreeMap<i64, Measured>,
    /// How many measurements could not be saved although the design was unchanged.
    pub save_failures: usize,
    /// How many designs could not be read from the database.
    pub load_failures: usize,
    /// How many designs panicked while being measured.
    pub panics: usize,
    /// How many designs were skipped because their concave tiers could not be resolved.
    pub concave_unresolved: usize,
    /// How many designs were skipped because their file does not give the designed stone.
    pub unresolved: usize,
    /// Designs whose reconstruction stopped before producing usable geometry.
    pub incomplete: BTreeSet<i64>,
    /// Designs the scan found gone, changed since they were read, whose file or concave tiers do
    /// not resolve, or whose measuring broke down: whatever the cache still holds for them
    /// describes geometry the plan must not use. A failed cache write is not among them: that
    /// design is current and is planned with.
    pub dropped: BTreeSet<i64>,
}

impl ScanOutcome {
    /// Excludes incomplete and dropped designs, including any extents already cached for them
    /// (a design selected for a missing outline keeps its old extents row otherwise).
    pub(super) fn remove_unusable(
        &self,
        extents: &mut BTreeMap<i64, StoredSolidExtents>,
        hulls: &mut BTreeMap<i64, SolidHull>,
    ) {
        for entry_id in self.incomplete.iter().chain(&self.dropped) {
            extents.remove(entry_id);
            hulls.remove(entry_id);
        }
    }
}

/// Loads and measures one design (see [`measure_entry`]); a parameter of the scan so a
/// test can stand in for the catalogue's geometry.
type MeasureFn<'a> = &'a (dyn Fn(&Mutex<Database>, i64) -> Loaded + Sync);

/// What the scan lanes share by reference.
struct ScanShared<'a> {
    db: &'a Mutex<Database>,
    reporter: &'a Reporter,
    missing: &'a [i64],
    outlines_only: bool,
    measure: MeasureFn<'a>,
    next: AtomicUsize,
    done: AtomicUsize,
    outcome: Mutex<ScanOutcome>,
}

impl ScanShared<'_> {
    /// Applies `update` to the outcome collected so far.
    fn record(&self, update: impl FnOnce(&mut ScanOutcome)) {
        update(&mut self.outcome.lock().unwrap_or_else(PoisonError::into_inner));
    }

    /// Stores one measurement; a failed write keeps it for this run.
    fn store(&self, entry_id: i64, epoch: MeasurementRevision, measured: Measured) {
        match save_measurement(self.db, entry_id, epoch, &measured) {
            Saved::Stored => {}
            Saved::Stale => self.record(|outcome| {
                outcome.dropped.insert(entry_id);
            }),
            Saved::Failed => self.record(|outcome| {
                outcome.save_failures += 1;
                outcome.measured.insert(entry_id, measured);
            }),
        }
    }
}

/// One lane: claims the next unmeasured design until none is left or the user cancels.
fn scan_lane(shared: &ScanShared<'_>) {
    stages::lower_thread_priority();
    let total = shared.missing.len();
    loop {
        if shared.reporter.cancelled() {
            break;
        }
        let index = shared.next.fetch_add(1, Ordering::Relaxed);
        let Some(&entry_id) = shared.missing.get(index) else {
            break;
        };
        let loaded = catch_unwind(AssertUnwindSafe(|| (shared.measure)(shared.db, entry_id)));
        match loaded {
            Ok(Loaded::Ready { measured, epoch }) => shared.store(entry_id, epoch, measured),
            Ok(Loaded::ConcaveUnresolved) => {
                shared.record(|outcome| {
                    outcome.concave_unresolved += 1;
                    outcome.dropped.insert(entry_id);
                });
            }
            Ok(Loaded::Unresolved) => {
                shared.record(|outcome| {
                    outcome.unresolved += 1;
                    outcome.dropped.insert(entry_id);
                });
            }
            Ok(Loaded::Incomplete(reason)) => {
                warn!(
                    "Rough planner: design #{entry_id} skipped, reconstruction did not finish ({reason})"
                );
                shared.record(|outcome| {
                    outcome.incomplete.insert(entry_id);
                });
            }
            Ok(Loaded::Gone) => shared.record(|outcome| {
                outcome.dropped.insert(entry_id);
            }),
            Ok(Loaded::Failed) => shared.record(|outcome| outcome.load_failures += 1),
            Err(payload) => {
                warn!(
                    "Rough planner: measuring design #{entry_id} panicked ({}); skipped",
                    panic_text(&*payload)
                );
                shared.record(|outcome| {
                    outcome.panics += 1;
                    outcome.dropped.insert(entry_id);
                });
            }
        }
        let finished = shared.done.fetch_add(1, Ordering::Relaxed) + 1;
        let fraction = SCAN_BAND * (finished as f32 / total.max(1) as f32);
        let label = if shared.outlines_only {
            format!(
                "Measuring design outlines {} / {} (one-time)",
                group_thousands(finished),
                group_thousands(total)
            )
        } else {
            format!(
                "Measuring designs {} / {}",
                group_thousands(finished),
                group_thousands(total)
            )
        };
        shared.reporter.report(&label, fraction, finished == total);
    }
}

/// Measures and saves every design in `missing` on `local_lane_count()` scoped threads.
/// What was measured before a cancel stays saved.
pub(super) fn scan_missing(
    db: &Mutex<Database>,
    reporter: &Reporter,
    missing: &[i64],
    outlines_only: bool,
) -> ScanOutcome {
    scan_with(
        db,
        reporter,
        missing,
        outlines_only,
        local_lane_count(),
        &measure_entry,
    )
}

/// [`scan_missing`] on `lanes` threads, with `measure` loading and measuring each design.
fn scan_with(
    db: &Mutex<Database>,
    reporter: &Reporter,
    missing: &[i64],
    outlines_only: bool,
    lanes: usize,
    measure: MeasureFn<'_>,
) -> ScanOutcome {
    if missing.is_empty() {
        return ScanOutcome::default();
    }
    let shared = ScanShared {
        db,
        reporter,
        missing,
        outlines_only,
        measure,
        next: AtomicUsize::new(0),
        done: AtomicUsize::new(0),
        outcome: Mutex::new(ScanOutcome::default()),
    };
    let initial_label = if outlines_only {
        format!(
            "Measuring design outlines 0 / {} (one-time)",
            group_thousands(missing.len())
        )
    } else {
        format!("Measuring designs 0 / {}", group_thousands(missing.len()))
    };
    reporter.report(&initial_label, 0.0, true);

    let lanes = lanes.min(missing.len()).max(1);
    std::thread::scope(|scope| {
        let mut started = 0_usize;
        for _ in 0..lanes {
            let spawned = start_scoped_sized("rough-plan-scan", WORKER_STACK_BYTES, scope, || {
                scan_lane(&shared);
            });
            match spawned {
                Ok(_) => started += 1,
                Err(error) => {
                    warn!("Rough planner: {started} of {lanes} measuring threads ({error})");
                    break;
                }
            }
        }
        // The planner's own thread has a lane's stack (`run`), so it measures alone.
        if started == 0 {
            scan_lane(&shared);
        }
    });
    let mut outcome = shared
        .outcome
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    outcome.cancelled = reporter.cancelled();
    if outcome.load_failures > 0
        || outcome.panics > 0
        || outcome.save_failures > 0
        || outcome.concave_unresolved > 0
        || outcome.unresolved > 0
        || !outcome.incomplete.is_empty()
    {
        warn!(
            "Rough planner: of {} designs, {} could not be read, {} panicked while measured, {} \
             had unresolved concave tiers, {} had a file that does not solve, {} had incomplete \
             reconstruction and {} measurements could not be saved",
            missing.len(),
            outcome.load_failures,
            outcome.panics,
            outcome.concave_unresolved,
            outcome.unresolved,
            outcome.incomplete.len(),
            outcome.save_failures
        );
    }
    outcome
}

/// The cached extents and hulls of some designs, by entry id.
type Cached = (BTreeMap<i64, StoredSolidExtents>, BTreeMap<i64, SolidHull>);

/// Reads cached extents and hulls for `ids` from the database.
pub(super) fn load_extents_and_hulls(db: &Mutex<Database>, ids: &[i64]) -> Result<Cached, String> {
    load_extents_and_hulls_through(crate::gui::reader_path().as_deref(), db, ids)
}

/// [`load_extents_and_hulls`] through a connection of its own to `read_path`: `ids` can be the
/// whole library, so the shared lock is not held for the read. Both come from one snapshot.
fn load_extents_and_hulls_through(
    read_path: Option<&str>,
    db: &Mutex<Database>,
    ids: &[i64],
) -> Result<Cached, String> {
    let (extents, hulls) = Database::with_read_connection_for(read_path, db, |library| {
        library.in_read_snapshot(|library| {
            (library.solid_extents_for(ids), library.solid_hulls_for(ids))
        })
    })
    .map_err(|e| format!("Could not read the cached measurements: {e}"))?;
    let extents = extents.map_err(|e| format!("Could not read cached extents: {e}"))?;
    let hulls = hulls.map_err(|e| format!("Could not read cached hulls: {e}"))?;
    Ok((extents, hulls))
}

/// Measures design `entry_id` from its solid, without saving, as the extents and hulls of that
/// one design (the shape `prepare_design_hulls` takes). `None` when it cannot be loaded or
/// measured, or panics while measured.
pub(super) fn measure_for_outline(db: &Mutex<Database>, entry_id: i64) -> Option<Cached> {
    let loaded = catch_unwind(AssertUnwindSafe(|| measure_entry(db, entry_id))).ok()?;
    let Loaded::Ready { measured, .. } = loaded else {
        return None;
    };
    let (mut stored, mut hulls) = (BTreeMap::new(), BTreeMap::new());
    merge_measured(
        &mut stored,
        &mut hulls,
        BTreeMap::from([(entry_id, measured)]),
    );
    Some((stored, hulls))
}

#[cfg(test)]
mod cache_tests;

#[cfg(test)]
mod tests;
