//! Storage for `diagram_surface_finish` and `diagram_edge_abrasion`: the surface finish a
//! library design's own file states.
//!
//! The finish of a tier (or of single facets of it) other than the ideal polish, and the edge
//! abrasion of the stone, have no notation in `.asc`, so a design imported from a design file
//! keeps them here, keyed by `entry_id` and the tier's position in the design's schedule. The
//! staleness scans never open a design file, so the cached renders' fingerprints and the batch
//! renders read the finish from here, as they read the frosting from `diagram_frosting`. See
//! `crate::model::surface_finish` for the model.
//!
//! Like `diagram_frosting` and `diagram_preview_axes` these are side tables cascading off
//! `diagram_entries`: writing them never touches the entry row or its `updated_at`, and a
//! `diagram_details` re-sync leaves them alone. A design without a row has the ideal polish
//! everywhere, which is also what every design that predates the tables reads as.

use super::{
    Database,
    frosting::write_diagram_frosting,
    preview_axis::{DesignFileTables, for_each_design_file, tolerate_missing_table},
};
use crate::model::{
    frosting::StoredTierFrosting,
    surface_finish::{
        StoredEdgeAbrasion, StoredSurfaceFinish, StoredSurfaceGrade, StoredTierSurface,
    },
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeMap;
use tracing::warn;

/// The `slot` of a row that holds the tier's own grade rather than a facet's.
const TIER_SLOT: i64 = -1;

/// The `CREATE TABLE IF NOT EXISTS` text of both tables. No BLOB column, so no `__reordered`
/// variant. `slot` is [`TIER_SLOT`] for the tier's own grade, else the facet's slot in the
/// tier's index list.
pub(super) const SURFACE_FINISH_TABLES_SQL: &str = "
    CREATE TABLE IF NOT EXISTS diagram_surface_finish (
        entry_id INTEGER NOT NULL,
        tier INTEGER NOT NULL,
        slot INTEGER NOT NULL,
        surface TEXT,
        rq_nm REAL,
        lap_deg REAL,
        aniso REAL,
        no_sweep INTEGER NOT NULL DEFAULT 0,
        ground_alpha REAL,
        PRIMARY KEY (entry_id, tier, slot),
        FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
    );
    CREATE TABLE IF NOT EXISTS diagram_edge_abrasion (
        entry_id INTEGER PRIMARY KEY,
        width REAL NOT NULL,
        alpha REAL NOT NULL,
        halo_rq_nm REAL NOT NULL,
        FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
    );
";

/// The name of the gear-twin repair in `library_repairs`.
const GEAR_TWIN_REPAIR: &str = "gear_twin_facets";

#[cfg(test)]
thread_local! {
    /// How many times the gear-twin repair scanned the stored design files on this thread (a
    /// probe for the tests: a library that has the repair recorded is not scanned).
    pub(super) static GEAR_TWIN_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One stored grade row: `(entry_id, tier, slot, grade)`.
type GradeRow = (i64, i64, i64, StoredSurfaceGrade);

/// What [`Database::migrate_gear_twin_facets`] rewrites for one design: the finish and/or the
/// frosting its design file states now.
struct GearTwinRepair {
    entry_id: i64,
    finish: Option<StoredSurfaceFinish>,
    frosting: Option<Vec<StoredTierFrosting>>,
}

/// Whether `bytes` mention a per-facet position at all: a file without one maps the same way
/// under both wheel rules, so it is not parsed.
fn names_single_facets(bytes: &[u8]) -> bool {
    [b"surface_facets".as_slice(), b"frosted_facets".as_slice()]
        .iter()
        .any(|key| bytes.windows(key.len()).any(|window| window == *key))
}
impl Database {
    /// Creates `diagram_surface_finish` and `diagram_edge_abrasion` for a database created
    /// before a library design could keep the surface finish its design file states. Adds
    /// nothing to any existing table; naturally idempotent via `CREATE TABLE IF NOT EXISTS`.
    ///
    /// When this call creates the tables, they are filled once from the design files the
    /// library stores, so existing renders show the finish their design file states. Creating
    /// and filling are one transaction, in the pass that `Self::migrate_preview_axis_table`
    /// documents (which has normally created and filled these tables already).
    ///
    /// # Errors
    ///
    /// Returns an error if creating the tables fails. A design file that cannot be read is
    /// logged and skipped (it states no finish), not an error.
    pub(in crate::db::sqlite) fn migrate_surface_finish_tables(&self) -> Result<()> {
        self.migrate_design_file_tables(DesignFileTables {
            axes: false,
            finish: true,
            effects: false,
        })
    }

    /// Repairs the finish and frosting rows of designs whose file names a facet by the gear twin
    /// of an index (`96` for the zero tooth on a 96 gear).
    ///
    /// An older build compared positions without the gear and dropped such an entry when it
    /// mapped the file to slots.
    ///
    /// For the first design file of every entry the rows are mapped both ways, with the old
    /// comparison (`legacy`) and the current one (`fixed`). Where they differ and the stored
    /// rows are still exactly `legacy` (nothing has edited them since the import), the `fixed`
    /// rows are written, for the finish and the frosting separately; any other rows are left,
    /// because an edit made since is the user's. Does not move `updated_at` (the design's own
    /// document is unchanged). All in one transaction and idempotent: afterwards the stored
    /// rows are `fixed`, which is not `legacy`.
    ///
    /// Runs once per library, on a writable open after [`Self::migrate_inclusion_effects_text`]:
    /// it is recorded in `library_repairs` in the same transaction (also for a library with
    /// nothing to repair), and a later open reads no design file. The files are read to look
    /// for the keys of single facets and parsed only when they hold one.
    ///
    /// # Errors
    ///
    /// Returns an error if the transaction cannot start or commit, or a read or write fails
    /// for a reason other than one unreadable file.
    pub(super) fn migrate_gear_twin_facets(&self) -> Result<()> {
        // Recorded in `library_repairs` with its work: every open after the first returns here,
        // before the write lock and before any design file is read.
        if Self::repair_done(&self.conn, GEAR_TWIN_REPAIR)? {
            return Ok(());
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the gear-twin facet repair")?;
        // Read again under the lock: another process may have repaired the rows meanwhile.
        if Self::repair_done(&tx, GEAR_TWIN_REPAIR)? {
            return Ok(());
        }
        for repair in self.gear_twin_repairs()? {
            if let Some(finish) = &repair.finish {
                write_surface_finish(&tx, repair.entry_id, finish)?;
            }
            if let Some(frosting) = &repair.frosting {
                write_diagram_frosting(&tx, repair.entry_id, frosting)?;
            }
        }
        Self::mark_repair_done(&tx, GEAR_TWIN_REPAIR)?;
        tx.commit()
            .context("Failed to commit the gear-twin facet repair")
    }

    /// The repairs [`Self::migrate_gear_twin_facets`] would write now.
    fn gear_twin_repairs(&self) -> Result<Vec<GearTwinRepair>> {
        #[cfg(test)]
        GEAR_TWIN_SCANS.with(|scans| scans.set(scans.get() + 1));
        let mut repairs = Vec::new();
        for_each_design_file(&self.conn, "", |entry_id, content| {
            if !names_single_facets(content) {
                return Ok(());
            }
            let Some(rows) = crate::local::gear_twin_rows(content) else {
                return Ok(());
            };
            let finish = (rows.legacy_finish != rows.fixed_finish
                && self.diagram_surface_finish(entry_id)? == rows.legacy_finish)
                .then_some(rows.fixed_finish);
            let frosting = (rows.legacy_frosting != rows.fixed_frosting
                && self.diagram_frosting(entry_id)? == rows.legacy_frosting)
                .then_some(rows.fixed_frosting);
            if finish.is_some() || frosting.is_some() {
                repairs.push(GearTwinRepair {
                    entry_id,
                    finish,
                    frosting,
                });
            }
            Ok(())
        })?;
        Ok(repairs)
    }

    /// Replaces the surface finish of design `entry_id` with `finish`; an empty finish makes
    /// the design ideal. `finish` is normalised first (one row per tier and slot, ascending), so
    /// the order and repeats of its lists do not matter.
    ///
    /// Does not bump `diagram_entries.updated_at`: the caller replaces the design with
    /// [`Self::save_design`] first, which already moved the stamp.
    ///
    /// # Errors
    ///
    /// Returns an error if a write fails, including a non-empty `finish` for an `entry_id` that
    /// matches no `diagram_entries` row (the tables' `FOREIGN KEY`); nothing is changed in that
    /// case.
    pub fn set_diagram_surface_finish(
        &self,
        entry_id: i64,
        finish: &StoredSurfaceFinish,
    ) -> Result<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the surface finish transaction")?;
        write_surface_finish(&tx, entry_id, finish)?;
        tx.commit().with_context(|| {
            format!("Failed to store the surface finish of diagram entry {entry_id}")
        })
    }

    /// The surface finish of design `entry_id`; empty for a design without any (and for an
    /// `entry_id` that matches no design).
    ///
    /// A read-only database of a file this build has not opened yet may lack the tables
    /// ([`Self::open_read_only`] runs no migration): that reads as ideal too.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running an underlying query fails.
    pub fn diagram_surface_finish(&self, entry_id: i64) -> Result<StoredSurfaceFinish> {
        let Some(rows) = tolerate_missing_table(
            self.conn
                .prepare_cached(
                    "SELECT entry_id, tier, slot, surface, rq_nm, lap_deg, aniso, no_sweep, ground_alpha
                     FROM diagram_surface_finish WHERE entry_id = ?1 ORDER BY tier, slot",
                )
                .and_then(|mut stmt| {
                    stmt.query_map(params![entry_id], grade_of_row)?
                        .collect::<rusqlite::Result<Vec<_>>>()
                })
                .map(Some),
            None,
        )
        .with_context(|| format!("Failed to read the surface finish of entry {entry_id}"))?
        else {
            return Ok(StoredSurfaceFinish::default());
        };
        let edge = tolerate_missing_table(
            self.conn
                .prepare_cached(
                    "SELECT width, alpha, halo_rq_nm FROM diagram_edge_abrasion
                     WHERE entry_id = ?1",
                )
                .and_then(|mut stmt| stmt.query_row(params![entry_id], edge_of_row).optional()),
            None,
        )
        .with_context(|| format!("Failed to read the edge abrasion of entry {entry_id}"))?;
        Ok(
            assemble(rows, edge.map(|edge| (entry_id, edge)).into_iter())
                .remove(&entry_id)
                .unwrap_or_default(),
        )
    }

    /// Every design's surface finish, keyed by entry id.
    ///
    /// One pair of queries instead of one [`Self::diagram_surface_finish`] per design. Designs
    /// without one are absent; the map is empty when the tables do not exist (a read-only
    /// database this build has not opened yet), like the per-design read.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running an underlying query fails.
    pub fn all_diagram_surface_finish(&self) -> Result<BTreeMap<i64, StoredSurfaceFinish>> {
        let Some(rows) = tolerate_missing_table(
            self.conn
                .prepare_cached(
                    "SELECT entry_id, tier, slot, surface, rq_nm, lap_deg, aniso, no_sweep, ground_alpha
                     FROM diagram_surface_finish ORDER BY entry_id, tier, slot",
                )
                .and_then(|mut stmt| {
                    stmt.query_map([], grade_of_row)?
                        .collect::<rusqlite::Result<Vec<_>>>()
                })
                .map(Some),
            None,
        )
        .context("Failed to read the stored surface finish")?
        else {
            return Ok(BTreeMap::new());
        };
        let edges = tolerate_missing_table(
            self.conn
                .prepare_cached(
                    "SELECT width, alpha, halo_rq_nm, entry_id FROM diagram_edge_abrasion
                     ORDER BY entry_id",
                )
                .and_then(|mut stmt| {
                    stmt.query_map([], |row| Ok((row.get::<_, i64>(3)?, edge_of_row(row)?)))?
                        .collect::<rusqlite::Result<Vec<_>>>()
                }),
            Vec::new(),
        )
        .context("Failed to read the stored edge abrasion")?;
        Ok(assemble(rows, edges.into_iter()))
    }
}

/// Replaces the surface finish of design `entry_id` on `conn`, which holds a transaction (or
/// a savepoint of one): the old rows go, then `finish`, normalised, is written. A number of the
/// finish that is not finite is stored as "not set", and an edge abrasion with a number that
/// is not finite is left out (the `NOT NULL` columns would refuse it, and with it the whole
/// finish).
pub(super) fn write_surface_finish(
    conn: &Connection,
    entry_id: i64,
    finish: &StoredSurfaceFinish,
) -> Result<()> {
    let finish = finish.clone().normalised();
    conn.execute(
        "DELETE FROM diagram_surface_finish WHERE entry_id = ?1",
        params![entry_id],
    )
    .with_context(|| format!("Failed to clear the surface finish of diagram entry {entry_id}"))?;
    conn.execute(
        "DELETE FROM diagram_edge_abrasion WHERE entry_id = ?1",
        params![entry_id],
    )
    .with_context(|| format!("Failed to clear the edge abrasion of diagram entry {entry_id}"))?;
    for tier in &finish.tiers {
        let position = i64::from(tier.tier);
        if !tier.grade.is_ideal() {
            insert_grade(conn, entry_id, position, TIER_SLOT, &tier.grade)?;
        }
        for (slot, grade) in &tier.facets {
            insert_grade(conn, entry_id, position, i64::from(*slot), grade)?;
        }
    }
    if let Some(edge) = finish.edge {
        if [edge.width, edge.alpha, edge.halo_rq_nm]
            .iter()
            .all(|value| value.is_finite())
        {
            conn.execute(
                "INSERT INTO diagram_edge_abrasion (entry_id, width, alpha, halo_rq_nm)
                 VALUES (?1, ?2, ?3, ?4)",
                params![entry_id, edge.width, edge.alpha, edge.halo_rq_nm],
            )
            .with_context(|| {
                format!("Failed to store the edge abrasion of diagram entry {entry_id}")
            })?;
        } else {
            warn!(
                "the edge abrasion of diagram entry {entry_id} has a number that is not finite and is not stored"
            );
        }
    }
    Ok(())
}

/// A stored number that is finite, else "not set": SQLite turns a bound NaN into `NULL`
/// silently, so the reading is made here.
fn finite(value: Option<f64>) -> Option<f64> {
    value.filter(|v| v.is_finite())
}

/// Writes one grade row.
fn insert_grade(
    conn: &Connection,
    entry_id: i64,
    tier: i64,
    slot: i64,
    grade: &StoredSurfaceGrade,
) -> Result<()> {
    conn.execute(
        "INSERT INTO diagram_surface_finish
            (entry_id, tier, slot, surface, rq_nm, lap_deg, aniso, no_sweep, ground_alpha)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            entry_id,
            tier,
            slot,
            grade.surface,
            finite(grade.rq_nm),
            finite(grade.lap_deg),
            finite(grade.aniso),
            i64::from(grade.no_sweep),
            finite(grade.ground_alpha)
        ],
    )
    .with_context(|| {
        format!("Failed to store the surface finish of tier {tier} of diagram entry {entry_id}")
    })?;
    Ok(())
}

/// The grade row in the nine columns `entry_id, tier, slot, surface, rq_nm, lap_deg, aniso,
/// no_sweep, ground_alpha`.
fn grade_of_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<GradeRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        StoredSurfaceGrade {
            surface: row.get(3)?,
            rq_nm: row.get(4)?,
            lap_deg: row.get(5)?,
            aniso: row.get(6)?,
            no_sweep: row.get::<_, i64>(7)? != 0,
            ground_alpha: row.get(8)?,
        },
    ))
}

/// The edge in the first three columns of `row` (`width`, `alpha`, `halo_rq_nm`).
fn edge_of_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredEdgeAbrasion> {
    Ok(StoredEdgeAbrasion {
        width: row.get(0)?,
        alpha: row.get(1)?,
        halo_rq_nm: row.get(2)?,
    })
}

/// The finishes the grade rows and the edge rows describe, keyed by entry id and normalised. A
/// row with a tier or slot outside the stored ranges is skipped and logged: the ideal polish
/// it leaves in its place is the one reading that never claims a finish the file did not state.
fn assemble(
    rows: Vec<GradeRow>,
    edges: impl Iterator<Item = (i64, StoredEdgeAbrasion)>,
) -> BTreeMap<i64, StoredSurfaceFinish> {
    let mut by_entry: BTreeMap<i64, BTreeMap<u32, StoredTierSurface>> = BTreeMap::new();
    for (entry_id, tier, slot, grade) in rows {
        let Ok(tier) = u32::try_from(tier) else {
            warn!(
                "a surface finish row of entry {entry_id} has the tier {tier}, which is out of range, and is skipped"
            );
            continue;
        };
        let slot = if slot == TIER_SLOT {
            None
        } else if let Ok(slot) = u32::try_from(slot) {
            Some(slot)
        } else {
            warn!(
                "a surface finish row of entry {entry_id} has the slot {slot}, which is out of range, and is skipped"
            );
            continue;
        };
        let entry = by_entry
            .entry(entry_id)
            .or_default()
            .entry(tier)
            .or_insert_with(|| StoredTierSurface {
                tier,
                ..StoredTierSurface::default()
            });
        match slot {
            None => entry.grade = grade,
            Some(slot) => entry.facets.push((slot, grade)),
        }
    }
    let mut finishes: BTreeMap<i64, StoredSurfaceFinish> = by_entry
        .into_iter()
        .map(|(entry_id, tiers)| {
            (
                entry_id,
                StoredSurfaceFinish {
                    tiers: tiers.into_values().collect(),
                    edge: None,
                },
            )
        })
        .collect();
    for (entry_id, edge) in edges {
        finishes.entry(entry_id).or_default().edge = Some(edge);
    }
    finishes
        .into_iter()
        .map(|(entry_id, finish)| (entry_id, finish.normalised()))
        .filter(|(_, finish)| !finish.is_empty())
        .collect()
}
