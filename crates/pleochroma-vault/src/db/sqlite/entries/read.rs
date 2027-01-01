//! Loads design records back out of `diagram_entries`/`diagram_details`.
//!
//! The full local record, the metadata-only form (no attachment bytes) that a remote-serving
//! caller uses (one attachment's content is fetched by id, see `lookups.rs`).
//!
//! The full loaders are strict and the metadata loaders are for browsing: see
//! [`crate::model::damaged`].

use super::Database;
use crate::model::{
    angle::AngleSetting,
    damaged::{DamagedItem, DamagedRow, DamagedRows},
    entry::AttachedFileMeta,
    field_set::FieldSet,
    file::AttachedFile,
};
use anyhow::{Context, Result};
use rusqlite::{
    Connection, Row, params,
    types::{Type, ValueRef},
};
use tracing::warn;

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
pub(in crate::db::sqlite) fn real_column_text(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<String>> {
    Ok(match row.get_ref(index)? {
        ValueRef::Null | ValueRef::Blob(_) => None,
        ValueRef::Real(value) => Some(format_real(value)),
        ValueRef::Integer(value) => Some(value.to_string()),
        ValueRef::Text(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
    })
}

/// The plain columns both record loaders read from [`RECORD_ROW_SQL`] and
/// [`RECORD_ROW_LITE_SQL`] (everything except the image and the detail id), decoded once by
/// [`read_record_head`]; both public record types are built from it.
struct RecordHead {
    entry_id: i64,
    title: String,
    url: String,
    design_id: Option<String>,
    page_url: String,
    diagram_image_name: Option<String>,
    competition_diagram: Option<String>,
    lw_ratio: Option<String>,
    refractive_index: Option<String>,
    index_gear: Option<String>,
    volume: Option<String>,
    facets_count: Option<String>,
    shape: Option<String>,
    designer_info: Option<String>,
    hw_ratio: Option<String>,
    tw_ratio: Option<String>,
    uw_ratio: Option<String>,
    pw_ratio: Option<String>,
    cw_ratio: Option<String>,
    symmetry_order: Option<String>,
    mirror_symmetry: Option<bool>,
    designer: Option<String>,
    source_citation: Option<String>,
    pdf_file: Option<String>,
    gem_file: Option<String>,
    shape_category: Option<String>,
}

/// Decodes the columns of a [`RECORD_ROW_SQL`] / [`RECORD_ROW_LITE_SQL`] row that the two
/// loaders share: the one place the column positions are indexed. Column 4 (the detail id)
/// and column 7 (the image, or its flag) differ in use and are read by the loaders.
fn read_record_head(row: &Row<'_>) -> rusqlite::Result<RecordHead> {
    Ok(RecordHead {
        entry_id: row.get(0)?,
        title: row.get(1)?,
        url: row.get(2)?,
        design_id: row.get(3)?,
        page_url: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
        diagram_image_name: row.get(6)?,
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
    })
}

/// One child row: decoded, or what it is and why it does not decode.
type Decoded<T> = std::result::Result<T, (DamagedItem, rusqlite::Error)>;

/// The rows of `rows` that decode, and the ones that do not, each logged. A failure to step the
/// query (or to read a row's id) is an error, not a damaged row.
fn keep_decoded<T>(
    rows: impl Iterator<Item = rusqlite::Result<Decoded<T>>>,
    entry_id: i64,
) -> rusqlite::Result<(Vec<T>, Vec<DamagedRow>)> {
    let mut kept = Vec::new();
    let mut damaged = Vec::new();
    for row in rows {
        match row? {
            Ok(value) => kept.push(value),
            Err((item, error)) => {
                let row = DamagedRow { entry_id, item };
                warn!("{row} does not decode: {error}");
                damaged.push(row);
            }
        }
    }
    Ok((kept, damaged))
}

/// The metadata of one attachment row. A content that is not a BLOB makes the row damaged, as a
/// name or url that is not text does: the file cannot be read back.
fn decode_attachment(row: &Row<'_>, id: i64) -> rusqlite::Result<AttachedFileMeta> {
    let meta = AttachedFileMeta {
        id,
        name: row.get(1)?,
        url: row.get(2)?,
        size: row.get(3)?,
    };
    if row.get::<_, String>(4)? != "blob" {
        return Err(rusqlite::Error::InvalidColumnType(
            4,
            "content".to_string(),
            Type::Text,
        ));
    }
    Ok(meta)
}

/// One angle-setting row.
fn decode_angle(row: &Row<'_>) -> rusqlite::Result<AngleSetting> {
    Ok(AngleSetting {
        facet: row.get(0)?,
        angle: row.get(1)?,
        index: row.get(2)?,
        notes: row.get(3)?,
        order_index: row.get(4)?,
        tool: row.get(5)?,
        tool_line: row.get(6)?,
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
    /// This is a FULL read and it is strict: a design with a malformed attachment or angle row
    /// is not returned at all, so a caller never rewrites a design from part of it.
    ///
    /// # Errors
    ///
    /// Returns [`DamagedRows`] (by downcast) when an attachment or angle row does not decode,
    /// and an error if any underlying query fails or another row fails to decode.
    pub fn get_diagram_full(
        &self,
        entry_id: i64,
    ) -> Result<Option<crate::model::entry::FullDiagramRecord>> {
        self.load_diagram_full(entry_id, false)
    }

    /// [`Self::get_diagram_full`] with only the design files among the attached files
    /// (`local::is_design_file_name`). The bytes of PDFs and pictures are never loaded. For a
    /// caller that settles a re-import or builds the stone.
    ///
    /// Strict as [`Self::get_diagram_full`], also for the attachments it leaves out: a
    /// re-import replaces every row, so a malformed one must stop it.
    ///
    /// # Errors
    ///
    /// As [`Self::get_diagram_full`].
    pub fn get_diagram_with_design_files(
        &self,
        entry_id: i64,
    ) -> Result<Option<crate::model::entry::FullDiagramRecord>> {
        self.load_diagram_full(entry_id, true)
    }

    /// The shared body of the two full loaders; `design_files_only` leaves every attachment
    /// that is not a design file out (its bytes are not selected).
    fn load_diagram_full(
        &self,
        entry_id: i64,
        design_files_only: bool,
    ) -> Result<Option<crate::model::entry::FullDiagramRecord>> {
        let mut stmt = self.conn.prepare_cached(RECORD_ROW_SQL)?;

        let mut rows = stmt.query(params![entry_id])?;
        if let Some(row) = rows.next()? {
            let detail_id_opt: Option<i64> = row.get(4)?;

            let (angles, files) = if let Some(detail_id) = detail_id_opt {
                self.read_full_children(entry_id, detail_id, design_files_only)?
            } else {
                (Vec::new(), Vec::new())
            };

            let (hand_edits, file_fields) = self.read_import_identity(entry_id)?;
            let head = read_record_head(row)?;
            return Ok(Some(crate::model::entry::FullDiagramRecord {
                entry_id: head.entry_id,
                title: head.title,
                url: head.url,
                design_id: head.design_id,
                page_url: head.page_url,
                diagram_image_name: head.diagram_image_name,
                diagram_image_data: row.get(7)?,
                competition_diagram: head.competition_diagram,
                lw_ratio: head.lw_ratio,
                refractive_index: head.refractive_index,
                index_gear: head.index_gear,
                volume: head.volume,
                facets_count: head.facets_count,
                shape: head.shape,
                designer_info: head.designer_info,
                hw_ratio: head.hw_ratio,
                tw_ratio: head.tw_ratio,
                uw_ratio: head.uw_ratio,
                pw_ratio: head.pw_ratio,
                cw_ratio: head.cw_ratio,
                symmetry_order: head.symmetry_order,
                mirror_symmetry: head.mirror_symmetry,
                designer: head.designer,
                source_citation: head.source_citation,
                pdf_file: head.pdf_file,
                gem_file: head.gem_file,
                shape_category: head.shape_category,
                angle_settings: angles,
                attached_files: files,
                frosting: self.diagram_frosting(entry_id)?,
                hand_edits,
                file_fields,
            }));
        }

        Ok(None)
    }

    /// The angle rows and the attached files (bytes included, in insertion order) of one
    /// design for a full read: [`DamagedRows`] if any row of either does not decode. With
    /// `design_files_only` the bytes of an attachment that is not a design file are never
    /// selected and the attachment is left out.
    fn read_full_children(
        &self,
        entry_id: i64,
        detail_id: i64,
        design_files_only: bool,
    ) -> Result<(Vec<AngleSetting>, Vec<AttachedFile>)> {
        let (angles, mut damaged) = Self::read_angle_settings(&self.conn, entry_id, detail_id)?;
        let (listed, damaged_files) = Self::read_attachment_metas(&self.conn, entry_id, detail_id)?;
        damaged.extend(damaged_files);
        if !damaged.is_empty() {
            return Err(DamagedRows { rows: damaged }.into());
        }
        let mut stmt_content = self
            .conn
            .prepare_cached("SELECT content FROM attached_files WHERE id = ?1")?;
        let mut files = Vec::with_capacity(listed.len());
        for AttachedFileMeta { id, name, url, .. } in listed {
            if design_files_only && !crate::local::is_design_file_name(&name) {
                continue;
            }
            let content = stmt_content
                .query_row(params![id], |crow| crow.get(0))
                .with_context(|| format!("Failed to load the content of attachment_id: {id}"))?;
            files.push(AttachedFile { name, url, content });
        }
        Ok((angles, files))
    }

    /// The rows of one design that do not decode: what a rewrite of the design would drop.
    pub(super) fn damaged_child_rows(
        conn: &Connection,
        entry_id: i64,
        detail_id: i64,
    ) -> Result<Vec<DamagedRow>> {
        let (_, mut damaged) = Self::read_angle_settings(conn, entry_id, detail_id)?;
        damaged.extend(Self::read_attachment_metas(conn, entry_id, detail_id)?.1);
        Ok(damaged)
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
            Err(_) if self.import_identity_columns_missing() => {
                Ok((FieldSet::EMPTY, FieldSet::EMPTY))
            }
            Err(error) => Err(error).with_context(|| {
                format!("Failed to read the import identity of entry_id: {entry_id}")
            }),
        }
    }

    /// Whether `diagram_entries` exists without its `hand_edits` or `file_fields` column: the
    /// layout of a library an older build wrote. Read from the schema, and only after the read
    /// of the two columns failed; a table that does not exist, or a schema that cannot be read,
    /// is not that layout.
    fn import_identity_columns_missing(&self) -> bool {
        Self::column_names(&self.conn, "diagram_entries").is_ok_and(|columns| {
            let has = |name: &str| columns.iter().any(|column| column == name);
            has("id") && !(has("hand_edits") && has("file_fields"))
        })
    }

    /// Loads the same record [`Self::get_diagram_full`] would, except attached files
    /// come back as [`crate::model::entry::AttachedFileMeta`] (id/name/url/size) --
    /// `content` is never selected, so no attachment bytes are loaded into memory.
    /// For a remote-serving caller (e.g. `pleochroma-worker`'s library protocol),
    /// attachments can be large and shared across designs, so loading every one's
    /// bytes on every design fetch would be wasteful when a caller only wants them
    /// lazily, one at a time, by id (see [`Self::get_attachment_content`]).
    ///
    /// This is a BROWSING read: unlike [`Self::get_diagram_full`], an attachment or angle row
    /// that does not decode does not fail it. The row is left out and named in
    /// [`crate::model::entry::FullDiagramMeta::damaged`], which marks the record as incomplete;
    /// such a record must not be shown as the whole design, and cannot be saved back.
    ///
    /// # Errors
    ///
    /// Returns an error if any underlying query fails.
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
            let mut damaged = Vec::new();

            if let Some(detail_id) = detail_id_opt {
                (angles, damaged) = Self::read_angle_settings(&self.conn, entry_id, detail_id)?;
                let (listed, damaged_files) =
                    Self::read_attachment_metas(&self.conn, entry_id, detail_id)?;
                files = listed;
                damaged.extend(damaged_files);
            }

            let (diagram_image_data, has_image) = if read_image {
                let data: Option<Vec<u8>> = row.get(7)?;
                let has_image = data.is_some();
                (data, has_image)
            } else {
                (None, row.get::<_, i64>(7)? != 0)
            };
            let head = read_record_head(row)?;
            let meta = crate::model::entry::FullDiagramMeta {
                entry_id: head.entry_id,
                title: head.title,
                url: head.url,
                design_id: head.design_id,
                page_url: head.page_url,
                diagram_image_name: head.diagram_image_name,
                diagram_image_data,
                competition_diagram: head.competition_diagram,
                lw_ratio: head.lw_ratio,
                refractive_index: head.refractive_index,
                index_gear: head.index_gear,
                volume: head.volume,
                facets_count: head.facets_count,
                shape: head.shape,
                designer_info: head.designer_info,
                hw_ratio: head.hw_ratio,
                tw_ratio: head.tw_ratio,
                uw_ratio: head.uw_ratio,
                pw_ratio: head.pw_ratio,
                cw_ratio: head.cw_ratio,
                symmetry_order: head.symmetry_order,
                mirror_symmetry: head.mirror_symmetry,
                designer: head.designer,
                source_citation: head.source_citation,
                pdf_file: head.pdf_file,
                gem_file: head.gem_file,
                shape_category: head.shape_category,
                angle_settings: angles,
                attached_files: files,
                frosting: self.diagram_frosting(entry_id)?,
                damaged,
            };
            return Ok(Some((meta, has_image)));
        }

        Ok(None)
    }

    /// The attachments of `detail_id` in insertion order, metadata only (the content itself is
    /// never selected), and the rows that do not decode. Every loader reads them here.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    fn read_attachment_metas(
        conn: &Connection,
        entry_id: i64,
        detail_id: i64,
    ) -> Result<(Vec<AttachedFileMeta>, Vec<DamagedRow>)> {
        let mut stmt_files = conn.prepare_cached(
            "SELECT id, name, url, length(content), typeof(content)
             FROM attached_files
             WHERE detail_id = ?1
             ORDER BY id",
        )?;
        let f_rows = stmt_files.query_map(params![detail_id], |frow| {
            let id: i64 = frow.get(0)?;
            Ok(decode_attachment(frow, id).map_err(|error| {
                let name = frow.get::<_, String>(1).ok();
                (DamagedItem::Attachment { id, name }, error)
            }))
        })?;
        keep_decoded(f_rows, entry_id)
            .with_context(|| format!("Failed to read the attached files of detail_id: {detail_id}"))
    }

    /// `detail_id`'s angle-setting rows in tier order (`order_idx`, then the row id, since
    /// `order_idx` is not unique), and the rows that do not decode. Every loader reads them
    /// here.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    pub(super) fn read_angle_settings(
        conn: &Connection,
        entry_id: i64,
        detail_id: i64,
    ) -> Result<(Vec<AngleSetting>, Vec<DamagedRow>)> {
        let mut stmt_angles = conn.prepare_cached(
            "SELECT facet, angle, index_val, notes, order_idx, tool, tool_line, id
             FROM angle_settings
             WHERE detail_id = ?1
             ORDER BY order_idx ASC, id ASC",
        )?;
        let a_rows = stmt_angles.query_map(params![detail_id], |arow| {
            let id: i64 = arow.get(7)?;
            Ok(decode_angle(arow).map_err(|error| (DamagedItem::AngleSetting { id }, error)))
        })?;
        keep_decoded(a_rows, entry_id)
            .with_context(|| format!("Failed to read the angle settings of detail_id: {detail_id}"))
    }

    /// Whether this file has the tables and columns a server that only reads it needs: the list
    /// row, the record rows, the attachments and the angles. [`Self::open_read_only`] runs no migration, so a library an older
    /// build wrote and no newer build opened passes the open and would then fail every request
    /// that names a newer column with a generic error. A server calls this at start and refuses
    /// such a library with the message.
    ///
    /// # Errors
    ///
    /// The first statement SQLite cannot prepare against this file, as a sentence naming what
    /// is missing.
    pub fn check_serving_schema(&self) -> Result<()> {
        let list_row = format!(
            "SELECT {} FROM diagram_entries de
             LEFT JOIN diagram_details dd ON de.id = dd.entry_id",
            super::super::search::LIST_COLUMNS
        );
        // The side tables that reads tolerate missing (frosting, previews) are not listed: a
        // library without them serves, those parts reading as empty.
        let statements: [(&str, &str); 5] = [
            ("the design list row", list_row.as_str()),
            ("the design record row", RECORD_ROW_SQL),
            (
                "the design record row without its image",
                RECORD_ROW_LITE_SQL,
            ),
            (
                "the attachment table",
                "SELECT id, detail_id, name, content FROM attached_files",
            ),
            ("the angle table", "SELECT detail_id FROM angle_settings"),
        ];
        for (what, sql) in statements {
            self.conn.prepare(sql).map(drop).map_err(|e| {
                anyhow::anyhow!(
                    "the library's schema is too old to serve: {what} cannot be read ({e}); \
                     open it once with a current Pleochroma to bring it up to date"
                )
            })?;
        }
        Ok(())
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

    /// [`Self::entry_updated_at`] for every id of `ids` in ONE statement (the ids travel as one
    /// JSON array bound to `json_each`). An id that names no row is ABSENT from the map; a
    /// present value is the row's stamp, `None` for a row that predates the column.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    pub fn entries_updated_at(
        &self,
        ids: &[i64],
    ) -> Result<std::collections::BTreeMap<i64, Option<i64>>> {
        let mut found = std::collections::BTreeMap::new();
        if ids.is_empty() {
            return Ok(found);
        }
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, updated_at FROM diagram_entries
                 WHERE id IN (SELECT value FROM json_each(?1))",
            )
            .context("Failed to prepare the updated_at batch lookup")?;
        let rows = stmt
            .query_map(
                params![crate::db::sqlite::solid_extents::ids_json(ids)],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?)),
            )
            .context("Failed to query the updated_at stamps")?;
        for row in rows {
            let (id, stamp) = row.context("Failed to read an updated_at stamp")?;
            found.insert(id, stamp);
        }
        Ok(found)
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
            .prepare_cached("SELECT id FROM diagram_entries WHERE ignored = 0 ORDER BY id")?;
        stmt.query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()
            .context("Failed to read the catalog's entry ids")
    }
}

#[cfg(test)]
mod tests;
