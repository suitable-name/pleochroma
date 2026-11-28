//! What an import writes to the library in one step, and how a local file name finds its row.

use super::Database;
use crate::{
    db::sqlite::{
        frosting::write_diagram_frosting, inclusion_effects::write_inclusion_effects,
        planner_exclusions::write_planner_excluded, preview_axis::write_preview_axis,
        surface_finish::write_surface_finish,
    },
    local::{ExtrasStated, ImportedExtras, file_name_key},
    model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry, field_set::FieldSet},
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};

impl Database {
    /// Saves an import completely in ONE transaction: the entry row, the detail row with its angle
    /// table and attachments, the fields the imported file supplied, and the row state of
    /// `extras` (the frosting, the crystal axis, the surface finish, the inclusion choice, the
    /// tags, the ignored mark and the Rough Planner exclusion). Either everything lands, or
    /// nothing does: a failure in the middle leaves the old row and its side rows as they were.
    ///
    /// This is [`Self::save_design`] followed by `crate::local::apply_imported_extras`, which
    /// are two steps (and, for the extras, a handful of separate transactions) that a failure
    /// can split. Both stay for callers that need only one of them.
    ///
    /// `file_fields` is the set of fields the imported file supplied a value for
    /// (`crate::local::supplied_fields`, taken from the fresh parse BEFORE it is merged with the
    /// stored row); it becomes the row's `file_fields`, which the next re-import reads to tell a
    /// value the file dropped from one the owner typed. `hand_edits` of the row is not touched.
    ///
    /// The frosting, the crystal axis, the surface finish and the inclusion choice replace the
    /// row's when [`ImportedExtras::stated`] says the source states them; the tags and the two
    /// marks only set, as `apply_imported_extras` does.
    ///
    /// Returns the entry's id (new or existing, as [`Self::save_design`] does).
    ///
    /// # Errors
    ///
    /// Returns an error, with nothing committed, if the transaction cannot start or commit, or
    /// any of the writes fails.
    pub fn save_design_with_extras(
        &self,
        entry: &FacetingDiagramEntry,
        detail: &FacetingDiagramDetail,
        extras: &ImportedExtras,
        file_fields: FieldSet,
        source_id: &str,
    ) -> Result<i64> {
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the import transaction")?;
        let entry_id = Self::save_diagram_entry_conn(&tx, entry, source_id)?;
        Self::save_diagram_detail_tx(&tx, detail, entry_id)?;
        tx.execute(
            "UPDATE diagram_entries SET file_fields = ?1 WHERE id = ?2",
            params![file_fields.to_stored(), entry_id],
        )
        .with_context(|| format!("Failed to record the file fields of diagram entry {entry_id}"))?;
        Self::write_extras(&tx, entry_id, extras)?;
        tx.commit()
            .context("Failed to commit the import transaction")?;
        Ok(entry_id)
    }

    /// Writes the row state of `extras` onto `entry_id` on `conn`, which is inside a transaction.
    fn write_extras(conn: &Connection, entry_id: i64, extras: &ImportedExtras) -> Result<()> {
        if extras.stated >= ExtrasStated::Frosting {
            write_diagram_frosting(conn, entry_id, &extras.frosting)?;
        }
        if extras.stated >= ExtrasStated::Design {
            write_preview_axis(conn, entry_id, extras.preview_axis)?;
            write_surface_finish(conn, entry_id, &extras.surface_finish)?;
            write_inclusion_effects(conn, entry_id, extras.inclusion_effects.as_deref())?;
        }
        for tag in &extras.tags {
            Self::add_tag_to_entry_conn(conn, entry_id, tag)?;
        }
        if extras.ignored {
            Self::set_diagram_ignored_conn(conn, entry_id, true)?;
        }
        if extras.planner_excluded {
            write_planner_excluded(conn, entry_id, true)?;
        }
        Ok(())
    }

    /// The row of the locally imported file `file_name`: the row whose url is exactly
    /// `local://<file_name>`, else the lowest-id row whose url is the same after case folding
    /// and the composition of Latin letters with their accents (`file_name_key`), so
    /// `Round.asc` finds the row of `round.asc` and a decomposed `e` plus an acute accent finds
    /// the row of the composed letter. `None` when no row matches.
    ///
    /// An import looks its file up with this instead of [`Self::diagram_entry_id_for_url`]: the
    /// url of a local design is its bare file name, and the same file name in another letter case
    /// or Unicode form is the same file on every file system that keeps one name per file.
    ///
    /// # Errors
    ///
    /// Returns an error if a lookup fails.
    pub fn local_entry_id_for_file_name(&self, file_name: &str) -> Result<Option<i64>> {
        let url = format!("local://{file_name}");
        if let Some(id) = self.diagram_entry_id_for_url(&url)? {
            return Ok(Some(id));
        }
        self.conn
            .prepare_cached(
                "SELECT id FROM diagram_entries WHERE name_key(url) = ?1 ORDER BY id LIMIT 1",
            )
            .and_then(|mut stmt| {
                stmt.query_row(params![file_name_key(&url)], |row| row.get(0))
                    .optional()
            })
            .with_context(|| format!("Failed to look up the local design file {file_name}"))
    }
}
