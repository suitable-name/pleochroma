//! Saves a design's full detail row, with its angle-setting and attached-file children, in one
//! transaction.
//!
//! Also the cheap existence check a caller uses to decide whether a detail fetch is needed.

use super::Database;
use crate::model::{
    angle::AngleSetting, damaged::DamagedRows, detail::FacetingDiagramDetail,
    facets::parse_facets_count, metadata_update::parse_optional_numeric,
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use tracing::{debug, info, warn};

/// One stored `angle_settings` row as far as the stone's shape goes: facet name, angle text,
/// index text, tool and tool line.
type StoredTier = (String, String, String, Option<String>, Option<String>);

impl Database {
    /// Saves the details of a faceting diagram, first deleting any existing detail,
    /// angle settings, and attached files for `entry_id` so the row set stays fresh
    /// and duplicate-free. Also bumps `entry_id`'s `diagram_entries.updated_at` (see
    /// [`Self::bump_entry_updated_at`]) for the "recently edited" sort.
    ///
    /// A caller that also saves the entry row in the same operation should call
    /// [`Self::save_design`] instead, which commits both in one transaction; this method
    /// is for a detail-only write against an entry that already exists.
    ///
    /// # Performance: one transaction per design, not one per row
    ///
    /// Lookup, delete, detail insert and every child insert run inside a single
    /// [`Connection::unchecked_transaction`] ("unchecked" only means the type system won't stop
    /// a nested one). Without it each `execute` is its own autocommit transaction with its own
    /// fsync, which dominates the cost of a design save (measured about 24x slower). Batching
    /// the inserts on top of the transaction measured slower (see
    /// [`Self::save_angle_settings`]). On any error the transaction rolls back on drop, so old
    /// data is never left deleted beside a half-written new one.
    ///
    /// A stored detail with a malformed attachment or angle row is never replaced, so the
    /// damaged row's bytes survive.
    ///
    /// # Errors
    ///
    /// Returns [`DamagedRows`] (by downcast) for a stored detail with a damaged child row, and
    /// an error if the transaction fails to start/commit, or any lookup, delete, or insert
    /// fails -- in every case it rolls back with no partial data left.
    pub fn save_diagram_detail(&self, detail: &FacetingDiagramDetail, entry_id: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction().with_context(|| {
            format!("Failed to start save transaction for entry_id: {entry_id}")
        })?;
        Self::save_diagram_detail_tx(&tx, detail, entry_id)?;
        tx.commit().with_context(|| {
            format!("Failed to commit save transaction for entry_id: {entry_id}")
        })?;
        info!(
            "Successfully saved diagram detail and associated data for entry_id: {}",
            entry_id
        );
        Ok(())
    }

    /// [`Self::save_diagram_detail`]'s body, minus starting/committing the
    /// transaction -- taking `conn: &Connection` (satisfied by `&Transaction<'_>` via
    /// deref, same convention as [`Self::save_angle_settings`]/
    /// [`Self::save_attached_files`] below) so [`super::Database::save_design`] can run
    /// this against an in-progress transaction it shares with
    /// `save_diagram_entry_conn`, rather than always opening/committing its own.
    ///
    /// # Errors
    ///
    /// Returns an error if any lookup, delete, or insert fails.
    pub(super) fn save_diagram_detail_tx(
        conn: &Connection,
        detail: &FacetingDiagramDetail,
        entry_id: i64,
    ) -> Result<()> {
        // A design file is stored without the payloads its rows hold (see `local::native_design`).
        let detail = &crate::local::stored_detail_form(detail);
        // ON DELETE CASCADE handles child rows in angle_settings/attached_files.
        let existing_detail_id: Option<i64> = conn
            .query_row(
                "SELECT id FROM diagram_details WHERE entry_id = ?1",
                params![entry_id],
                |row| row.get(0),
            )
            .optional()
            .with_context(|| {
                format!("Failed to check for existing diagram detail for entry_id: {entry_id}")
            })?;

        if let Some(old_detail_id) = existing_detail_id {
            // The rewrite replaces every child row: a damaged one would be lost with it, so the
            // whole save is refused and the caller's transaction rolls back.
            let damaged = Self::damaged_child_rows(conn, entry_id, old_detail_id)?;
            if !damaged.is_empty() {
                return Err(DamagedRows { rows: damaged }.into());
            }
            // The tilt curves are computed from the angle table and are keyed by the entry, so
            // they outlive the detail row. A new angle table makes them describe a design that
            // no longer exists; they go in this transaction, so no reader sees the new table
            // beside the old curves.
            if Self::angle_table_changed(conn, old_detail_id, &detail.angle_settings_table) {
                conn.execute(
                    "DELETE FROM diagram_tilt_curves WHERE entry_id = ?1",
                    params![entry_id],
                )
                .with_context(|| {
                    format!("Failed to delete the outdated tilt curves for entry_id: {entry_id}")
                })?;
            }
            debug!(
                "Deleting existing detail (ID: {}) and its associated data for entry_id: {}",
                old_detail_id, entry_id
            );
            conn.execute(
                "DELETE FROM diagram_details WHERE id = ?1",
                params![old_detail_id],
            )
            .with_context(|| {
                format!("Failed to delete old diagram detail (ID: {old_detail_id})")
            })?;
        }

        let detail_id = Self::insert_detail_row(conn, detail, entry_id)?;
        Self::save_angle_settings(conn, detail_id, &detail.angle_settings_table)?;
        Self::save_attached_files(conn, detail_id, &detail.attached_files)?;
        Self::bump_entry_updated_at(conn, entry_id)?;
        Ok(())
    }

    /// Whether the angle table stored under `detail_id` differs from `new` in anything that
    /// shapes the stone: the facet name, angle text, index text and tool of each row, in order.
    /// The notes do not count. A stored table that cannot be read counts as changed.
    fn angle_table_changed(conn: &Connection, detail_id: i64, new: &[AngleSetting]) -> bool {
        let stored = || -> rusqlite::Result<Vec<StoredTier>> {
            let mut stmt = conn.prepare_cached(
                "SELECT facet, angle, index_val, tool, tool_line FROM angle_settings
                 WHERE detail_id = ?1 ORDER BY order_idx, id",
            )?;
            stmt.query_map(params![detail_id], |row| -> rusqlite::Result<StoredTier> {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })?
            .collect()
        };
        let stored = match stored() {
            Ok(stored) => stored,
            Err(error) => {
                warn!("the stored angle table of detail {detail_id} cannot be compared: {error}");
                return true;
            }
        };
        let mut incoming: Vec<&AngleSetting> = new.iter().collect();
        incoming.sort_by_key(|setting| setting.order_index);
        stored.len() != incoming.len()
            || stored.iter().zip(&incoming).any(|(old, new)| {
                old.0 != new.facet
                    || old.1 != new.angle
                    || old.2 != new.index
                    || old.3 != new.tool
                    || old.4 != new.tool_line
            })
    }

    /// Inserts `detail`'s own row for `entry_id` and returns its new id. Split out of
    /// [`Self::save_diagram_detail_tx`] for clippy's function-length lint.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running the `INSERT` fails.
    fn insert_detail_row(
        conn: &Connection,
        detail: &FacetingDiagramDetail,
        entry_id: i64,
    ) -> Result<i64> {
        // facets/girdle_facets are derived from facets_count at write time (same
        // parse_facets_count the schema migration uses) so every newly-saved design
        // is immediately range-filterable by facet count.
        let (facets, girdle_facets) = parse_facets_count(detail.facets_count.as_deref());
        // The numeric columns are REAL/INTEGER; the detail carries them as text. Text that
        // is not a plain number would be stored as TEXT, which compares greater than every
        // number and so breaks the range filters and the slider statistics. It is stored as
        // NULL instead (with a log line), the same way the column migration treats it.
        let lw_ratio = lenient_real("lw_ratio", detail.lw_ratio.as_deref());
        let refractive_index = lenient_real("refractive_index", detail.refractive_index.as_deref());
        let index_gear = lenient_integer("index_gear", detail.index_gear.as_deref());
        let volume = lenient_real("volume", detail.volume.as_deref());
        let hw_ratio = lenient_real("hw_ratio", detail.hw_ratio.as_deref());
        let tw_ratio = lenient_real("tw_ratio", detail.tw_ratio.as_deref());
        let uw_ratio = lenient_real("uw_ratio", detail.uw_ratio.as_deref());
        let pw_ratio = lenient_real("pw_ratio", detail.pw_ratio.as_deref());
        let cw_ratio = lenient_real("cw_ratio", detail.cw_ratio.as_deref());
        let symmetry_order = lenient_integer("symmetry_order", detail.symmetry_order.as_deref());
        let shape_category = lenient_integer("shape_category", detail.shape_category.as_deref());
        let mut stmt_detail = conn.prepare_cached(
            "INSERT INTO diagram_details (
                entry_id, page_url, diagram_image_name, diagram_image_data,
                competition_diagram, lw_ratio, refractive_index, index_gear,
                volume, facets_count, facets, girdle_facets, shape, designer_info,
                hw_ratio, tw_ratio, uw_ratio, pw_ratio, cw_ratio, symmetry_order, mirror_symmetry,
                designer, source_citation, pdf_file, gem_file, shape_category,
                concave_tiers, concave_facets
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21,
                      ?22, ?23, ?24, ?25, ?26, ?27, ?28)",
        )?;

        stmt_detail
            .execute(params![
                entry_id,
                detail.page_url,
                detail.diagram_image_name,
                detail.diagram_image_data,
                detail.competition_diagram,
                lw_ratio,
                refractive_index,
                index_gear,
                volume,
                detail.facets_count,
                facets,
                girdle_facets,
                detail.shape,
                detail.designer_info,
                hw_ratio,
                tw_ratio,
                uw_ratio,
                pw_ratio,
                cw_ratio,
                symmetry_order,
                detail.mirror_symmetry,
                detail.designer,
                detail.source_citation,
                detail.pdf_file,
                detail.gem_file,
                shape_category,
                detail.concave_tiers,
                detail.concave_facets,
            ])
            .with_context(|| format!("Failed to insert diagram detail for entry_id: {entry_id}"))?;
        // prepare_cached borrows conn for the statement's lifetime; drop before reborrowing below.
        drop(stmt_detail);

        let detail_id = conn.last_insert_rowid();
        debug!(
            "Inserted diagram detail for entry_id {} with new detail_id: {}",
            entry_id, detail_id
        );
        Ok(detail_id)
    }

    /// Bumps `entry_id`'s `diagram_entries.updated_at` to now, inside `conn` (the
    /// in-progress [`Self::save_diagram_detail`] transaction) for the "recently
    /// edited" sort: a full detail re-sync is at least as much a content
    /// change as the hand-corrections [`Self::update_diagram_metadata`] already bumps
    /// for. Split out purely to keep `save_diagram_detail` under clippy's
    /// function-length lint, not because this is reused elsewhere.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `UPDATE` fails.
    fn bump_entry_updated_at(conn: &Connection, entry_id: i64) -> Result<()> {
        conn.execute(
            "UPDATE diagram_entries SET updated_at = MAX(?1, COALESCE(updated_at, 0) + 1) WHERE id = ?2",
            params![super::unix_now(), entry_id],
        )
        .with_context(|| format!("Failed to bump updated_at for entry_id: {entry_id}"))?;
        Ok(())
    }

    /// Inserts every angle-setting row for `detail_id`. Split out of `save_diagram_detail` for
    /// clippy's function-length lint; takes `conn: &Connection` so it runs inside that
    /// transaction. One `execute` per row, not a batched multi-row `INSERT`: batching measured
    /// slower, because SQLite is in-process (no round trip to amortize) and a variable-shape
    /// batch thrashes the `prepare_cached` cache.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing the statement or inserting any row fails.
    pub(super) fn save_angle_settings(
        conn: &Connection,
        detail_id: i64,
        angle_settings: &[crate::model::angle::AngleSetting],
    ) -> Result<()> {
        let mut stmt_angle = conn.prepare_cached(
            "INSERT INTO angle_settings
                (detail_id, order_idx, facet, angle, index_val, notes, tool, tool_line)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?;
        for setting in angle_settings {
            stmt_angle
                .execute(params![
                    detail_id,
                    setting.order_index,
                    setting.facet,
                    setting.angle,
                    setting.index,
                    setting.notes,
                    setting.tool,
                    setting.tool_line,
                ])
                .with_context(|| {
                    format!("Failed to insert angle setting for detail_id: {detail_id}")
                })?;
        }
        debug!(
            "Inserted {} angle settings for detail_id: {}",
            angle_settings.len(),
            detail_id
        );
        Ok(())
    }

    /// Inserts every attached-file row for `detail_id`. Same policy as
    /// [`Self::save_angle_settings`] (plain per-row loop, `&Connection`, split out
    /// for clippy's function-length lint) -- see its doc comment for why.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing the statement or inserting any row fails.
    fn save_attached_files(
        conn: &Connection,
        detail_id: i64,
        files: &[crate::model::file::AttachedFile],
    ) -> Result<()> {
        let mut stmt_file = conn.prepare_cached(
            "INSERT INTO attached_files (detail_id, name, url, content)
             VALUES (?1, ?2, ?3, ?4)",
        )?;
        for file in files {
            stmt_file
                .execute(params![
                    detail_id,
                    file.name,
                    file.url,
                    file.content, // Vec<u8> stored as BLOB
                ])
                .with_context(|| {
                    format!(
                        "Failed to insert attached file '{}' for detail_id: {}",
                        file.name, detail_id
                    )
                })?;
        }
        debug!(
            "Inserted {} attached files for detail_id: {}",
            files.len(),
            detail_id
        );
        Ok(())
    }

    /// Checks whether details for `entry_url` already exist, so a caller can skip
    /// re-fetching/processing.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `COUNT` query fails.
    pub fn has_detail_for_entry_url(&self, entry_url: &str) -> Result<bool> {
        let count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(dd.id)
             FROM diagram_details dd
             JOIN diagram_entries de ON dd.entry_id = de.id
             WHERE de.url = ?1",
                params![entry_url],
                |row| row.get(0),
            )
            .with_context(|| {
                format!("Failed to check if detail exists for entry URL: {entry_url}")
            })?;
        Ok(count > 0)
    }
}

/// `raw` as a finite `f64` for a REAL column: blank text and text that is not a plain
/// number are `None` (the latter logged), never the raw text.
fn lenient_real(field: &str, raw: Option<&str>) -> Option<f64> {
    lenient(field, parse_optional_numeric::<f64>(field, raw)).filter(|value| value.is_finite())
}

/// `raw` as an `i64` for an INTEGER column: blank text and text that is not a whole
/// number are `None` (the latter logged), never the raw text. A whole number written with
/// a decimal point (`"96.0"`) is accepted, as the column's own affinity would.
fn lenient_integer(field: &str, raw: Option<&str>) -> Option<i64> {
    if let Ok(parsed) = parse_optional_numeric::<i64>(field, raw) {
        return parsed;
    }
    let value = lenient_real(field, raw)?;
    if value.fract() != 0.0 || value.abs() >= 9.0e18 {
        return None;
    }
    // A whole `f64` prints exactly with no decimals, and the text parses back to the same
    // `i64`; a value outside the `i64` range fails the parse and is stored as NULL.
    let whole = format!("{value:.0}").parse::<i64>().ok();
    if whole.is_none() {
        warn!("diagram detail field {field} stored as empty: {value} is outside the integer range");
    }
    whole
}

/// The value of a parse result, or `None` with a log line naming the unparsable text.
fn lenient<T>(field: &str, parsed: Result<Option<T>>) -> Option<T> {
    match parsed {
        Ok(value) => value,
        Err(e) => {
            warn!("diagram detail field {field} stored as empty: {e:#}");
            None
        }
    }
}
