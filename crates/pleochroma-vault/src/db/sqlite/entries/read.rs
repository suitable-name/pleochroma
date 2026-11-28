//! Loads design records back out of `diagram_entries`/`diagram_details`.
//!
//! The full local record, the metadata-only form (no attachment bytes) that a remote-serving
//! caller uses, and one attachment's content fetched lazily by id.

use super::Database;
use crate::model::field_set::FieldSet;
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, Row, params, types::ValueRef};

/// The entry/detail row both record loaders read, one design selected by `?1`.
///
/// The `INTEGER` columns (`index_gear`, `symmetry_order`, `shape_category`) are cast to
/// TEXT here so they surface as `Option<String>`, matching `FacetingDiagramDetail`'s
/// convention; the cast is exact for an integer. The `REAL` columns (the ratios, the
/// refractive index and the volume) are NOT cast: `CAST(real AS TEXT)` keeps only 15
/// significant digits, which loses the last digit of a stored double, so they are read
/// as numbers and formatted by [`real_column_text`] instead. `mirror_symmetry` and the
/// plain-TEXT columns need no conversion. The column positions are what the two loaders'
/// row mapping indexes by.
const RECORD_ROW_SQL: &str = "SELECT de.id, de.title, de.url, de.design_id,
            dd.id, dd.page_url, dd.diagram_image_name, dd.diagram_image_data,
            dd.competition_diagram, dd.lw_ratio, dd.refractive_index,
            CAST(dd.index_gear AS TEXT), dd.volume, dd.facets_count, dd.shape, dd.designer_info,
            dd.hw_ratio, dd.tw_ratio, dd.uw_ratio,
            dd.pw_ratio, dd.cw_ratio, CAST(dd.symmetry_order AS TEXT),
            dd.mirror_symmetry, dd.designer, dd.source_citation, dd.pdf_file, dd.gem_file,
            CAST(dd.shape_category AS TEXT)
     FROM diagram_entries de
     LEFT JOIN diagram_details dd ON de.id = dd.entry_id
     WHERE de.id = ?1";

/// [`RECORD_ROW_SQL`] with column 7 (`dd.diagram_image_data`) replaced by an is-not-null
/// flag, so the image BLOB is never read: for [`Database::get_diagram_full_meta_lite`].
/// Every other column keeps its position.
const RECORD_ROW_LITE_SQL: &str = "SELECT de.id, de.title, de.url, de.design_id,
            dd.id, dd.page_url, dd.diagram_image_name, (dd.diagram_image_data IS NOT NULL),
            dd.competition_diagram, dd.lw_ratio, dd.refractive_index,
            CAST(dd.index_gear AS TEXT), dd.volume, dd.facets_count, dd.shape, dd.designer_info,
            dd.hw_ratio, dd.tw_ratio, dd.uw_ratio,
            dd.pw_ratio, dd.cw_ratio, CAST(dd.symmetry_order AS TEXT),
            dd.mirror_symmetry, dd.designer, dd.source_citation, dd.pdf_file, dd.gem_file,
            CAST(dd.shape_category AS TEXT)
     FROM diagram_entries de
     LEFT JOIN diagram_details dd ON de.id = dd.entry_id
     WHERE de.id = ?1";

/// Formats a stored double as the shortest decimal text that parses back to exactly the
/// same double, with a `.0` appended to an integral value (as SQLite's own
/// `CAST(real AS TEXT)` writes it, so `2` and `2.0` do not change meaning on the way
/// through). Rust's `Display` for `f64` is that shortest round-trip form and never uses
/// an exponent.
fn format_real(value: f64) -> String {
    let text = value.to_string();
    if value.is_finite() && !text.contains('.') {
        format!("{text}.0")
    } else {
        text
    }
}

/// Reads the `REAL` column at `index` as text without losing a digit: `NULL` is `None`, a
/// stored double goes through [`format_real`], and a value SQLite kept as TEXT (a
/// non-numeric legacy entry) is passed through untouched, exactly as the `CAST` this
/// replaces would have.
fn real_column_text(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<String>> {
    Ok(match row.get_ref(index)? {
        ValueRef::Null | ValueRef::Blob(_) => None,
        ValueRef::Real(value) => Some(format_real(value)),
        ValueRef::Integer(value) => Some(value.to_string()),
        ValueRef::Text(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
    })
}

impl Database {
    /// Loads the full record for one diagram entry -- its entry/detail row plus all
    /// associated angle settings and attached files -- or `None` if `entry_id`
    /// doesn't exist.
    ///
    /// The ratio, refractive-index and volume fields are the shortest decimal text that
    /// reads back as the stored double bit-for-bit, so a caller that round-trips them
    /// (an edit that changes one field and writes the rest back) loses nothing.
    ///
    /// # Errors
    ///
    /// Returns an error if any underlying query fails, or a row fails to decode.
    pub fn get_diagram_full(
        &self,
        entry_id: i64,
    ) -> Result<Option<crate::model::entry::FullDiagramRecord>> {
        let mut stmt = self.conn.prepare_cached(RECORD_ROW_SQL)?;

        let mut rows = stmt.query(params![entry_id])?;
        if let Some(row) = rows.next()? {
            let detail_id_opt: Option<i64> = row.get(4)?;

            let (angles, files) = if let Some(detail_id) = detail_id_opt {
                let angles = self.read_angle_settings(detail_id, false)?;

                // Attachment order is insertion order: the backfills define "the first
                // `.psdd`" by it.
                let mut stmt_files = self.conn.prepare_cached(
                    "SELECT name, url, content
                     FROM attached_files
                     WHERE detail_id = ?1
                     ORDER BY id",
                )?;
                let f_rows = stmt_files.query_map(params![detail_id], |frow| {
                    Ok(crate::model::file::AttachedFile {
                        name: frow.get(0)?,
                        url: frow.get(1)?,
                        content: frow.get(2)?,
                    })
                })?;
                let files: Vec<_> =
                    f_rows
                        .collect::<rusqlite::Result<Vec<_>>>()
                        .with_context(|| {
                            format!(
                                "Failed to decode an attached-file row for detail_id: {detail_id}"
                            )
                        })?;

                (angles, files)
            } else {
                (Vec::new(), Vec::new())
            };

            let (hand_edits, file_fields) = self.read_import_identity(entry_id)?;
            return Ok(Some(crate::model::entry::FullDiagramRecord {
                entry_id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                design_id: row.get(3)?,
                page_url: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                diagram_image_name: row.get(6)?,
                diagram_image_data: row.get(7)?,
                competition_diagram: row.get(8)?,
                lw_ratio: real_column_text(row, 9)?,
                refractive_index: real_column_text(row, 10)?,
                index_gear: row.get(11)?,
                volume: real_column_text(row, 12)?,
                facets_count: row.get(13)?,
                shape: row.get(14)?,
                designer_info: row.get(15)?,
                hw_ratio: real_column_text(row, 16)?,
                tw_ratio: real_column_text(row, 17)?,
                uw_ratio: real_column_text(row, 18)?,
                pw_ratio: real_column_text(row, 19)?,
                cw_ratio: real_column_text(row, 20)?,
                symmetry_order: row.get(21)?,
                mirror_symmetry: row.get(22)?,
                designer: row.get(23)?,
                source_citation: row.get(24)?,
                pdf_file: row.get(25)?,
                gem_file: row.get(26)?,
                shape_category: row.get(27)?,
                angle_settings: angles,
                attached_files: files,
                frosting: self.diagram_frosting(entry_id)?,
                hand_edits,
                file_fields,
            }));
        }

        Ok(None)
    }

    /// The fields of `entry_id` edited by hand and the fields its last imported file supplied
    /// (`diagram_entries.hand_edits` and `file_fields`), as [`FieldSet`]s.
    ///
    /// A read-only database of a file this build has not opened yet may lack the columns
    /// ([`Self::open_read_only`] runs no migration): that reads as two empty sets, which is
    /// what a design stored before the library tracked them has.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails for a reason other than the missing columns.
    fn read_import_identity(&self, entry_id: i64) -> Result<(FieldSet, FieldSet)> {
        let read = self
            .conn
            .prepare_cached("SELECT hand_edits, file_fields FROM diagram_entries WHERE id = ?1")
            .and_then(|mut stmt| {
                stmt.query_row(params![entry_id], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
                })
            });
        match read {
            Ok((hand_edits, file_fields)) => Ok((
                FieldSet::from_stored(hand_edits),
                FieldSet::from_stored(file_fields),
            )),
            Err(error) if error.to_string().contains("no such column") => {
                Ok((FieldSet::EMPTY, FieldSet::EMPTY))
            }
            Err(error) => Err(error).with_context(|| {
                format!("Failed to read the import identity of entry_id: {entry_id}")
            }),
        }
    }

    /// Loads the same record [`Self::get_diagram_full`] would, except attached files
    /// come back as [`crate::model::entry::AttachedFileMeta`] (id/name/url/size) --
    /// `content` is never selected, so no attachment bytes are loaded into memory.
    /// For a remote-serving caller (e.g. `pleochroma-worker`'s library protocol),
    /// attachments can be large and shared across designs, so loading every one's
    /// bytes on every design fetch would be wasteful when a caller only wants them
    /// lazily, one at a time, by id (see [`Self::get_attachment_content`]).
    ///
    /// # Errors
    ///
    /// Returns an error if any underlying query fails. Unlike [`Self::get_diagram_full`], a row
    /// that fails to decode in the angle-settings or attached-files loops is skipped rather than
    /// propagated, and remote library listings rely on that.
    pub fn get_diagram_full_meta(
        &self,
        entry_id: i64,
    ) -> Result<Option<crate::model::entry::FullDiagramMeta>> {
        Ok(self
            .load_diagram_meta(entry_id, true)?
            .map(|(meta, _has_image)| meta))
    }

    /// [`Self::get_diagram_full_meta`] for a local detail pane that only needs to know
    /// whether an image exists: the image BLOB is never selected (column 7 is
    /// `diagram_image_data IS NOT NULL` instead, see `RECORD_ROW_LITE_SQL`), so the
    /// returned record has `diagram_image_data: None` and the flag says whether the
    /// column holds an image. Every other field is identical to
    /// [`Self::get_diagram_full_meta`]'s.
    ///
    /// # Errors
    ///
    /// Returns an error if any underlying query fails, as [`Self::get_diagram_full_meta`].
    pub fn get_diagram_full_meta_lite(
        &self,
        entry_id: i64,
    ) -> Result<Option<(crate::model::entry::FullDiagramMeta, bool)>> {
        self.load_diagram_meta(entry_id, false)
    }

    /// The shared body of the two metadata loaders: `read_image` selects the full
    /// `RECORD_ROW_SQL` (image bytes in column 7) or `RECORD_ROW_LITE_SQL` (an
    /// is-not-null flag in column 7). Returns the record and whether an image exists.
    fn load_diagram_meta(
        &self,
        entry_id: i64,
        read_image: bool,
    ) -> Result<Option<(crate::model::entry::FullDiagramMeta, bool)>> {
        // Same row and the same exact-digits treatment of the REAL columns as
        // get_diagram_full, above.
        let mut stmt = self.conn.prepare_cached(if read_image {
            RECORD_ROW_SQL
        } else {
            RECORD_ROW_LITE_SQL
        })?;

        let mut rows = stmt.query(params![entry_id])?;
        if let Some(row) = rows.next()? {
            let detail_id_opt: Option<i64> = row.get(4)?;

            let mut angles = Vec::new();
            let mut files = Vec::new();

            if let Some(detail_id) = detail_id_opt {
                angles = self.read_angle_settings(detail_id, true)?;

                // length(content), never content itself, keeps this metadata-only.
                let mut stmt_files = self.conn.prepare_cached(
                    "SELECT id, name, url, length(content)
                     FROM attached_files
                     WHERE detail_id = ?1
                     ORDER BY id",
                )?;
                let f_rows = stmt_files.query_map(params![detail_id], |frow| {
                    Ok(crate::model::entry::AttachedFileMeta {
                        id: frow.get(0)?,
                        name: frow.get(1)?,
                        url: frow.get(2)?,
                        size: frow.get(3)?,
                    })
                })?;
                files.extend(f_rows.flatten());
            }

            let (diagram_image_data, has_image) = if read_image {
                let data: Option<Vec<u8>> = row.get(7)?;
                let has_image = data.is_some();
                (data, has_image)
            } else {
                (None, row.get::<_, i64>(7)? != 0)
            };
            let meta = crate::model::entry::FullDiagramMeta {
                entry_id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                design_id: row.get(3)?,
                page_url: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                diagram_image_name: row.get(6)?,
                diagram_image_data,
                competition_diagram: row.get(8)?,
                lw_ratio: real_column_text(row, 9)?,
                refractive_index: real_column_text(row, 10)?,
                index_gear: row.get(11)?,
                volume: real_column_text(row, 12)?,
                facets_count: row.get(13)?,
                shape: row.get(14)?,
                designer_info: row.get(15)?,
                hw_ratio: real_column_text(row, 16)?,
                tw_ratio: real_column_text(row, 17)?,
                uw_ratio: real_column_text(row, 18)?,
                pw_ratio: real_column_text(row, 19)?,
                cw_ratio: real_column_text(row, 20)?,
                symmetry_order: row.get(21)?,
                mirror_symmetry: row.get(22)?,
                designer: row.get(23)?,
                source_citation: row.get(24)?,
                pdf_file: row.get(25)?,
                gem_file: row.get(26)?,
                shape_category: row.get(27)?,
                angle_settings: angles,
                attached_files: files,
                frosting: self.diagram_frosting(entry_id)?,
            };
            return Ok(Some((meta, has_image)));
        }

        Ok(None)
    }

    /// `detail_id`'s angle-setting rows in tier order (`order_idx`, then the row id, since
    /// `order_idx` is not unique). `skip_damaged` is the loaders' decode policy: `false`
    /// fails on a row that does not decode ([`Self::get_diagram_full`]), `true` leaves it
    /// out ([`Self::get_diagram_full_meta`], which remote library listings rely on).
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails, or, with `skip_damaged` false, if a row fails
    /// to decode.
    fn read_angle_settings(
        &self,
        detail_id: i64,
        skip_damaged: bool,
    ) -> Result<Vec<crate::model::angle::AngleSetting>> {
        let mut stmt_angles = self.conn.prepare_cached(
            "SELECT facet, angle, index_val, notes, order_idx, tool, tool_line
             FROM angle_settings
             WHERE detail_id = ?1
             ORDER BY order_idx ASC, id ASC",
        )?;
        let a_rows = stmt_angles.query_map(params![detail_id], |arow| {
            Ok(crate::model::angle::AngleSetting {
                facet: arow.get(0)?,
                angle: arow.get(1)?,
                index: arow.get(2)?,
                notes: arow.get(3)?,
                order_index: arow.get(4)?,
                tool: arow.get(5)?,
                tool_line: arow.get(6)?,
            })
        })?;
        if skip_damaged {
            Ok(a_rows.flatten().collect())
        } else {
            a_rows
                .collect::<rusqlite::Result<Vec<_>>>()
                .with_context(|| {
                    format!("Failed to decode an angle setting row for detail_id: {detail_id}")
                })
        }
    }

    /// Loads exactly one attachment's name and content by id -- never a whole design's
    /// attachment set (see [`Self::get_diagram_full_meta`] for why that split exists).
    /// Bounds per-request memory use to one attachment's size.
    ///
    /// `None` if `attachment_id` doesn't exist.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` fails.
    pub fn get_attachment_content(&self, attachment_id: i64) -> Result<Option<(String, Vec<u8>)>> {
        self.conn
            .query_row(
                "SELECT name, content FROM attached_files WHERE id = ?1",
                params![attachment_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .with_context(|| {
                format!("Failed to load attachment content for attachment_id: {attachment_id}")
            })
    }

    /// `entry_id`'s revision stamp (`diagram_entries.updated_at`, Unix seconds), `None`
    /// for a row that predates the column and was never re-saved.
    ///
    /// A long computation over a design (a preview render, a tilt sweep) reads this in
    /// the same locked section as the record it is about to work on, and hands it back
    /// to [`Self::save_preview_images`] / [`Self::save_tilt_curves`] as the
    /// compare-and-swap token: every write that replaces or edits a design bumps the
    /// stamp, so a result computed from a superseded record is refused rather than
    /// stored over the invalidation that should have removed it.
    ///
    /// # Errors
    ///
    /// Returns an error if `entry_id` names no row, or the query fails.
    pub fn entry_updated_at(&self, entry_id: i64) -> Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT updated_at FROM diagram_entries WHERE id = ?1",
                params![entry_id],
                |row| row.get::<_, Option<i64>>(0),
            )
            .with_context(|| format!("Failed to read updated_at for entry_id: {entry_id}"))
    }

    /// How many of `entry_id`'s tiers are concave (`diagram_details.concave_tiers`); `0`
    /// for a planar design, or one with no detail row. A primary-key lookup, so a search
    /// reply can carry it per row without widening the list query.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    pub fn entry_concave_tiers(&self, entry_id: i64) -> Result<u32> {
        let count: Option<i64> = self
            .conn
            .query_row(
                "SELECT COALESCE(
                     (SELECT concave_tiers FROM diagram_details WHERE entry_id = ?1), 0)",
                params![entry_id],
                |row| row.get(0),
            )
            .with_context(|| format!("Failed to read concave_tiers for entry_id: {entry_id}"))?;
        Ok(u32::try_from(count.unwrap_or(0)).unwrap_or(0))
    }

    /// The stored concave counts of `entry_id`: how many tiers are concave
    /// (`diagram_details.concave_tiers`) and how many facets those tiers hold
    /// (`diagram_details.concave_facets`). `(0, 0)` for a planar design, or one with no
    /// detail row. A primary-key lookup, like [`Self::entry_concave_tiers`].
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    pub fn entry_concave_counts(&self, entry_id: i64) -> Result<(u32, u32)> {
        let counts: Option<(i64, i64)> = self
            .conn
            .query_row(
                "SELECT concave_tiers, concave_facets FROM diagram_details WHERE entry_id = ?1",
                params![entry_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .with_context(|| {
                format!("Failed to read the concave counts for entry_id: {entry_id}")
            })?;
        let (tiers, facets) = counts.unwrap_or((0, 0));
        Ok((
            u32::try_from(tiers).unwrap_or(0),
            u32::try_from(facets).unwrap_or(0),
        ))
    }

    /// Every non-ignored `diagram_entries.id`, ordered by id: the whole local
    /// catalogue, for the "regenerate all previews / tilt curves" batches.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying query fails.
    pub fn all_entry_ids(&self) -> Result<Vec<i64>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM diagram_entries WHERE ignored = 0 ORDER BY id")?;
        stmt.query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()
            .context("Failed to read the catalog's entry ids")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry};

    fn temp_db() -> (Database, std::path::PathBuf) {
        let path = crate::db::sqlite::tests::fixtures::temp_db_path("entry_read");
        let db = Database::new(Some(path.to_str().unwrap())).unwrap();
        (db, path)
    }

    fn add_entry_with_detail(db: &Database) -> i64 {
        let entry_id = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "Read Test".to_string(),
                    url: "local://read-test.asc".to_string(),
                    design_id: String::new(),
                },
                "local-import",
            )
            .unwrap();
        db.save_diagram_detail(&FacetingDiagramDetail::default(), entry_id)
            .unwrap();
        entry_id
    }

    #[test]
    fn entry_concave_counts_reads_the_stored_tiers_and_facets() {
        let (db, path) = temp_db();
        let planar = add_entry_with_detail(&db);
        assert_eq!(db.entry_concave_counts(planar).unwrap(), (0, 0));

        let scooped = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "Scooped".to_string(),
                    url: "local://scooped.asc".to_string(),
                    design_id: String::new(),
                },
                "local-import",
            )
            .unwrap();
        assert_eq!(
            db.entry_concave_counts(scooped).unwrap(),
            (0, 0),
            "no detail row"
        );
        db.save_diagram_detail(
            &FacetingDiagramDetail {
                concave_tiers: 2,
                concave_facets: 12,
                ..Default::default()
            },
            scooped,
        )
        .unwrap();
        assert_eq!(db.entry_concave_counts(scooped).unwrap(), (2, 12));
        assert_eq!(db.entry_concave_counts(planar).unwrap(), (0, 0));
        drop(db);
        let _ = std::fs::remove_file(&path);
    }

    /// A double that needs all 17 significant digits to be told apart from its
    /// neighbours: `0.1 + 0.2`, which is `0.30000000000000004`.
    fn seventeen_digit_value() -> f64 {
        0.1 + 0.2
    }

    #[test]
    fn a_stored_double_with_seventeen_significant_digits_reads_back_bit_for_bit() {
        let (db, path) = temp_db();
        let entry_id = add_entry_with_detail(&db);
        let value = seventeen_digit_value();
        assert_ne!(
            format!("{value:.14}").parse::<f64>().unwrap().to_bits(),
            value.to_bits(),
            "the fixture must not survive 15 significant digits"
        );
        // Bound as a double, so SQLite stores exactly these bits (a TEXT bind would go
        // through SQLite's own decimal parser instead).
        db.conn
            .execute(
                "UPDATE diagram_details SET refractive_index = ?1, lw_ratio = ?1, volume = ?1,
                     hw_ratio = ?1, tw_ratio = ?1, uw_ratio = ?1, pw_ratio = ?1, cw_ratio = ?1
                 WHERE entry_id = ?2",
                params![value, entry_id],
            )
            .unwrap();

        let full = db.get_diagram_full(entry_id).unwrap().unwrap();
        let meta = db.get_diagram_full_meta(entry_id).unwrap().unwrap();
        let read_back = |text: Option<&str>| text.unwrap().parse::<f64>().unwrap().to_bits();
        for (name, full_text, meta_text) in [
            (
                "refractive_index",
                &full.refractive_index,
                &meta.refractive_index,
            ),
            ("lw_ratio", &full.lw_ratio, &meta.lw_ratio),
            ("volume", &full.volume, &meta.volume),
            ("hw_ratio", &full.hw_ratio, &meta.hw_ratio),
            ("tw_ratio", &full.tw_ratio, &meta.tw_ratio),
            ("uw_ratio", &full.uw_ratio, &meta.uw_ratio),
            ("pw_ratio", &full.pw_ratio, &meta.pw_ratio),
            ("cw_ratio", &full.cw_ratio, &meta.cw_ratio),
        ] {
            assert_eq!(read_back(full_text.as_deref()), value.to_bits(), "{name}");
            assert_eq!(read_back(meta_text.as_deref()), value.to_bits(), "{name}");
        }

        drop(db);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn an_integral_double_keeps_its_point_zero_and_a_null_stays_none() {
        let (db, path) = temp_db();
        let entry_id = add_entry_with_detail(&db);
        db.conn
            .execute(
                "UPDATE diagram_details SET hw_ratio = 1.0, refractive_index = 2.417
                 WHERE entry_id = ?1",
                params![entry_id],
            )
            .unwrap();

        let full = db.get_diagram_full(entry_id).unwrap().unwrap();
        assert_eq!(full.hw_ratio.as_deref(), Some("1.0"));
        assert_eq!(full.refractive_index.as_deref(), Some("2.417"));
        assert_eq!(full.cw_ratio, None);

        drop(db);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn a_non_numeric_text_value_in_a_real_column_passes_through_unchanged() {
        let (db, path) = temp_db();
        let entry_id = add_entry_with_detail(&db);
        db.conn
            .execute(
                "UPDATE diagram_details SET lw_ratio = 'v2-updated' WHERE entry_id = ?1",
                params![entry_id],
            )
            .unwrap();

        let full = db.get_diagram_full(entry_id).unwrap().unwrap();
        assert_eq!(full.lw_ratio.as_deref(), Some("v2-updated"));

        drop(db);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn format_real_writes_the_shortest_round_trip_text() {
        assert_eq!(format_real(1.762), "1.762");
        assert_eq!(format_real(2.0), "2.0");
        assert_eq!(format_real(-0.5), "-0.5");
        assert_eq!(format_real(seventeen_digit_value()), "0.30000000000000004");
        assert_eq!(format_real(1.0e-7), "0.0000001");
    }

    /// A design with an image BLOB, a ratio, one angle row and one attachment.
    fn add_entry_with_image(db: &Database) -> i64 {
        let entry_id = add_entry_with_detail(db);
        db.conn
            .execute(
                "UPDATE diagram_details SET diagram_image_name = 'figure.png',
                     diagram_image_data = ?1, hw_ratio = 1.25, refractive_index = 1.762
                 WHERE entry_id = ?2",
                params![vec![7_u8; 4096], entry_id],
            )
            .unwrap();
        let detail_id: i64 = db
            .conn
            .query_row(
                "SELECT id FROM diagram_details WHERE entry_id = ?1",
                params![entry_id],
                |row| row.get(0),
            )
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO angle_settings
                     (order_idx, detail_id, facet, angle, index_val, notes)
                 VALUES (0, ?1, 'P1', '43.00', '96', 'first')",
                params![detail_id],
            )
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO attached_files (detail_id, name, url, content)
                 VALUES (?1, 'design.psdd', 'local://design.psdd', ?2)",
                params![detail_id, vec![1_u8; 300]],
            )
            .unwrap();
        entry_id
    }

    #[test]
    fn the_lite_metadata_read_reports_the_image_without_loading_it() {
        let (db, path) = temp_db();
        let entry_id = add_entry_with_image(&db);

        let full = db.get_diagram_full_meta(entry_id).unwrap().unwrap();
        assert_eq!(full.diagram_image_data.as_ref().map(Vec::len), Some(4096));
        let (lite, has_image) = db.get_diagram_full_meta_lite(entry_id).unwrap().unwrap();
        assert!(has_image);
        assert!(lite.diagram_image_data.is_none());

        // Every other field is the same record: compare the whole Debug form with the
        // image zeroed on the full side.
        let mut full_without_image = full;
        full_without_image.diagram_image_data = None;
        assert_eq!(format!("{lite:?}"), format!("{full_without_image:?}"));
        assert_eq!(lite.attached_files.len(), 1);
        assert_eq!(lite.attached_files[0].size, 300);
        assert_eq!(lite.angle_settings.len(), 1);

        drop(db);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn the_lite_metadata_read_says_no_image_when_there_is_none_or_no_detail_row() {
        let (db, path) = temp_db();
        let entry_id = add_entry_with_detail(&db);
        let (lite, has_image) = db.get_diagram_full_meta_lite(entry_id).unwrap().unwrap();
        assert!(!has_image);
        assert!(lite.diagram_image_data.is_none());

        let bare = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "No detail".to_string(),
                    url: "local://no-detail.asc".to_string(),
                    design_id: String::new(),
                },
                "local-import",
            )
            .unwrap();
        let (_, bare_has_image) = db.get_diagram_full_meta_lite(bare).unwrap().unwrap();
        assert!(!bare_has_image);
        assert!(
            db.get_diagram_full_meta_lite(bare + 1000)
                .unwrap()
                .is_none()
        );

        drop(db);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn the_lite_sql_differs_from_the_full_sql_only_in_the_image_column() {
        assert_eq!(
            RECORD_ROW_SQL.replace(
                "dd.diagram_image_data",
                "(dd.diagram_image_data IS NOT NULL)"
            ),
            RECORD_ROW_LITE_SQL
        );
    }

    #[test]
    fn entry_updated_at_reads_the_stamp_and_errors_for_a_missing_entry() {
        let (db, path) = temp_db();
        let entry_id = add_entry_with_detail(&db);
        assert!(db.entry_updated_at(entry_id).unwrap().is_some());

        db.conn
            .execute(
                "UPDATE diagram_entries SET updated_at = NULL WHERE id = ?1",
                params![entry_id],
            )
            .unwrap();
        assert_eq!(db.entry_updated_at(entry_id).unwrap(), None);
        assert!(db.entry_updated_at(entry_id + 1000).is_err());

        drop(db);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn two_edits_in_the_same_second_strictly_advance_the_revision_stamp() {
        let (db, path) = temp_db();
        let entry_id = add_entry_with_detail(&db);
        db.rename_diagram_entry(entry_id, "First").unwrap();
        let first = db.entry_updated_at(entry_id).unwrap().unwrap();
        db.rename_diagram_entry(entry_id, "Second").unwrap();
        let second = db.entry_updated_at(entry_id).unwrap().unwrap();
        assert!(second > first);

        drop(db);
        std::fs::remove_file(&path).ok();
    }
}
