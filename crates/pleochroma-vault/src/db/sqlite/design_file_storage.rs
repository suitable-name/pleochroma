//! The one-time repair that strips the stored `.psdd` files of the payloads their rows hold.
//!
//! An older build stored the whole file, attachments inline, beside the same attachments as
//! rows of their own. [`Database::migrate_stored_design_files`] brings those files into the form
//! `crate::local::store_design_files` gives every new write. The design document itself is
//! unchanged, so no `updated_at` moves and no cache is touched.

use super::Database;
use crate::{
    local::{is_native_design_name, store_design_files},
    model::{detail::FacetingDiagramDetail, file::AttachedFile},
};
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use tracing::info;

/// The name of this repair in `library_repairs`.
const REPAIR_NAME: &str = "stored_design_files";

#[cfg(test)]
thread_local! {
    /// How many stored design-file rows the repair read on this thread (a probe for the tests:
    /// a library that has the repair recorded reads none).
    pub(super) static DESIGN_FILE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The details with a `.psdd` row that mentions `[[attachments]]` (a false positive costs one
/// parse), ascending.
fn candidate_details(conn: &Connection) -> Result<Vec<i64>> {
    let mut stmt = conn
        .prepare(
            "SELECT DISTINCT af.detail_id FROM attached_files af
             WHERE lower(af.name) LIKE '%.psdd'
               AND instr(CAST(af.content AS TEXT), '[[attachments]]') > 0
             ORDER BY af.detail_id",
        )
        .context("Failed to prepare the stored design file query")?;
    stmt.query_map([], |row| row.get(0))
        .context("Failed to run the stored design file query")?
        .collect::<rusqlite::Result<Vec<i64>>>()
        .context("Failed to read the stored design file query")
}

/// `detail_id`'s attached files with their row ids, in id order.
fn attached_rows(conn: &Connection, detail_id: i64) -> Result<Vec<(i64, AttachedFile)>> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, url, content FROM attached_files
             WHERE detail_id = ?1 ORDER BY id",
        )
        .context("Failed to prepare the attached file query")?;
    stmt.query_map(params![detail_id], |row| {
        Ok((
            row.get(0)?,
            AttachedFile {
                name: row.get(1)?,
                url: row.get(2)?,
                content: row.get(3)?,
            },
        ))
    })
    .context("Failed to run the attached file query")?
    .collect::<rusqlite::Result<_>>()
    .context("Failed to read the attached files")
}

impl Database {
    /// Strips every stored `.psdd` of the payloads its rows hold, lifts the embedded attachments
    /// the rows lack into rows of their own (after the existing ones, as an import orders them),
    /// and fills the image columns when they were empty.
    ///
    /// Run once per library: the repair is recorded in `library_repairs` in the same transaction
    /// as its work, and a later open returns before it takes the write lock or reads a file. A
    /// file that does not read is logged and left as it is. A read-only open runs no migration,
    /// so a serving worker serves the old form until a current build opens the library once.
    ///
    /// # Errors
    ///
    /// Returns an error if the transaction cannot start or commit, or a read or write fails.
    pub(super) fn migrate_stored_design_files(&self) -> Result<()> {
        if Self::repair_done(&self.conn, REPAIR_NAME)? {
            return Ok(());
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the stored design file repair")?;
        // Read again under the lock: another process may have repaired the library meanwhile.
        if Self::repair_done(&tx, REPAIR_NAME)? {
            return Ok(());
        }
        let mut stored = 0_usize;
        for detail_id in candidate_details(&tx)? {
            stored += usize::from(Self::strip_design_files_of(&tx, detail_id)?);
        }
        Self::mark_repair_done(&tx, REPAIR_NAME)?;
        tx.commit()
            .context("Failed to commit the stored design file repair")?;
        if stored > 0 {
            info!(
                "{stored} designs now store their design file without the payloads their rows hold"
            );
        }
        Ok(())
    }

    /// Brings the design files of detail `detail_id` into their stored form; whether anything
    /// was written.
    fn strip_design_files_of(conn: &Connection, detail_id: i64) -> Result<bool> {
        #[cfg(test)]
        DESIGN_FILE_READS.with(|reads| reads.set(reads.get() + 1));
        let rows = attached_rows(conn, detail_id)?;
        let (image_name, image_data): (Option<String>, Option<Vec<u8>>) = conn
            .query_row(
                "SELECT diagram_image_name, diagram_image_data FROM diagram_details WHERE id = ?1",
                params![detail_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .with_context(|| format!("Failed to read the image of detail {detail_id}"))?;
        let had_image = image_data.is_some();
        let stored_before: Vec<Option<Vec<u8>>> = rows
            .iter()
            .map(|(_, file)| is_native_design_name(&file.name).then(|| file.content.clone()))
            .collect();
        let ids: Vec<i64> = rows.iter().map(|(id, _)| *id).collect();
        let mut detail = FacetingDiagramDetail {
            attached_files: rows.into_iter().map(|(_, file)| file).collect(),
            diagram_image_name: image_name,
            diagram_image_data: image_data,
            ..FacetingDiagramDetail::default()
        };
        if !store_design_files(&mut detail) {
            return Ok(false);
        }
        for (index, id) in ids.iter().enumerate() {
            let file = &detail.attached_files[index];
            if stored_before[index]
                .as_ref()
                .is_some_and(|old| *old != file.content)
            {
                conn.execute(
                    "UPDATE attached_files SET content = ?1 WHERE id = ?2",
                    params![file.content, id],
                )
                .context("Failed to store a design file")?;
            }
        }
        for file in &detail.attached_files[ids.len()..] {
            conn.execute(
                "INSERT INTO attached_files (detail_id, name, url, content) VALUES (?1, ?2, ?3, ?4)",
                params![detail_id, file.name, file.url, file.content],
            )
            .context("Failed to lift an attachment of a design file")?;
        }
        if !had_image && detail.diagram_image_data.is_some() {
            conn.execute(
                "UPDATE diagram_details SET diagram_image_name = ?1, diagram_image_data = ?2
                 WHERE id = ?3",
                params![
                    detail.diagram_image_name,
                    detail.diagram_image_data,
                    detail_id
                ],
            )
            .context("Failed to lift the diagram image of a design file")?;
        }
        Ok(true)
    }
}
