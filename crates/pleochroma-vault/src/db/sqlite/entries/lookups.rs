//! Single-value reads of one design or one attachment, beside the record loaders of `read.rs`.

use super::Database;
use crate::{
    local::{assembled_design_file, is_native_design_name},
    model::file::AttachedFile,
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};

impl Database {
    /// The file `attachment_id` of the design `entry_id` as an export writes it: a stored design
    /// file complete with the files and the picture the row holds, any other file as stored.
    /// `None` when the design has no such file under `name`. Read on `conn`, so a caller can
    /// check the revision in the same transaction.
    ///
    /// # Errors
    ///
    /// Returns an error if a `SELECT` fails, or a stored design file cannot be assembled.
    pub fn attachment_for_export(
        conn: &Connection,
        entry_id: i64,
        attachment_id: i64,
        name: &str,
    ) -> Result<Option<Vec<u8>>> {
        let found: Option<(i64, Vec<u8>)> = conn
            .query_row(
                "SELECT a.detail_id, a.content FROM attached_files AS a \
                 JOIN diagram_details AS d ON a.detail_id = d.id \
                 WHERE d.entry_id = ?1 AND a.id = ?2 AND a.name = ?3",
                params![entry_id, attachment_id, name],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((detail_id, bytes)) = found else {
            return Ok(None);
        };
        if !is_native_design_name(name) {
            return Ok(Some(bytes));
        }
        let mut statement = conn.prepare(
            "SELECT name, url, content FROM attached_files WHERE detail_id = ?1 ORDER BY id",
        )?;
        let attachments = statement
            .query_map([detail_id], |row| {
                Ok(AttachedFile {
                    name: row.get(0)?,
                    url: row.get(1)?,
                    content: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let (image_name, image): (Option<String>, Option<Vec<u8>>) = conn.query_row(
            "SELECT diagram_image_name, diagram_image_data FROM diagram_details WHERE id = ?1",
            [detail_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assembled_design_file(
            &bytes,
            &attachments,
            image_name.as_deref().zip(image.as_deref()),
        )
        .map(|text| Some(text.into_bytes()))
        .map_err(|error| anyhow::anyhow!("{error}"))
    }

    /// The stored size in bytes of one attachment (`length(content)`), without loading the
    /// BLOB; `None` if `attachment_id` doesn't exist. For a caller that refuses a file over a
    /// limit before it reads it.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` fails.
    pub fn attachment_size(&self, attachment_id: i64) -> Result<Option<u64>> {
        let size: Option<Option<i64>> = self
            .conn
            .query_row(
                "SELECT length(content) FROM attached_files WHERE id = ?1",
                params![attachment_id],
                |row| row.get(0),
            )
            .optional()
            .with_context(|| {
                format!("Failed to read the size of attachment_id: {attachment_id}")
            })?;
        Ok(size.map(|bytes| u64::try_from(bytes.unwrap_or(0)).unwrap_or(0)))
    }

    /// The `diagram_entries.id` of the design `attachment_id` belongs to; `None` if the
    /// attachment doesn't exist. For a caller that needs the rest of the design's row to
    /// serve one file (a stored design file is assembled from its row).
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` fails.
    pub fn attachment_entry_id(&self, attachment_id: i64) -> Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT dd.entry_id FROM attached_files af \
                 JOIN diagram_details dd ON dd.id = af.detail_id WHERE af.id = ?1",
                params![attachment_id],
                |row| row.get(0),
            )
            .optional()
            .with_context(|| format!("Failed to read the design of attachment_id: {attachment_id}"))
    }

    /// Loads exactly one attachment's name and content by id -- never a whole design's
    /// attachment set (see [`Self::get_diagram_full_meta`] for why that split exists).
    /// Bounds per-request memory use to one attachment's size.
    ///
    /// `None` if `attachment_id` doesn't exist. A row whose name or content does not decode is
    /// an error.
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

    /// How many of `entry_id`'s tiers are concave (`diagram_details.concave_tiers`); `0`
    /// for a planar design, or one with no detail row. A lookup through the unique index on
    /// `entry_id`, so a search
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
    /// detail row. A lookup through the unique index on `entry_id`, like
    /// [`Self::entry_concave_tiers`].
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
}
