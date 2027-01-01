//! Skip marks for designs that have no usable preview material.

use super::{Database, bump_entry_stamp};
use crate::db::sqlite::entries::real_column_text;
use crate::model::{
    material_match::usable_index,
    preview::{PreviewMaterialSource, UnresolvedMaterial},
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

const STAND_IN_REPAIR: &str = "stand_in_preview_materials";

impl Database {
    /// Records that the material could not be resolved. Results drawn with an earlier
    /// refractive-index pick are cleared. Results drawn in the design's own material stay.
    /// A call that changes nothing only reads: it takes no write lock.
    ///
    /// # Errors
    ///
    /// Returns an error if the record cannot be read or changed.
    pub fn set_unresolved_preview_material(
        &self,
        entry_id: i64,
        name: Option<&str>,
        fingerprint: &str,
    ) -> Result<()> {
        // Asked before the transaction: a mark that stands is not written again.
        let row = self
            .conn
            .query_row(
                "SELECT preview_material, preview_material_source, params_fingerprint
                 FROM diagram_previews WHERE entry_id = ?1",
                params![entry_id],
                |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .optional()
            .with_context(|| format!("Failed to read the mark of entry_id: {entry_id}"))?;
        if row.is_some_and(|(stored_name, source, stored)| {
            source.as_deref() == Some(PreviewMaterialSource::Unresolved.as_column_text())
                && stored_name.as_deref() == name
                && stored.as_deref() == Some(fingerprint)
        }) {
            return Ok(());
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .context("Failed to start the unresolved material write")?;
        let before = self.get_preview_material_state(entry_id)?;
        let source = PreviewMaterialSource::Unresolved;
        tx.execute(
            "INSERT INTO diagram_previews
                 (entry_id, preview_material, preview_girdle_mm, preview_material_source, params_fingerprint)
             VALUES (?1, ?2, NULL, ?3, ?4)
             ON CONFLICT(entry_id) DO UPDATE SET
                 preview_material = excluded.preview_material,
                 preview_girdle_mm = NULL,
                 preview_material_source = excluded.preview_material_source,
                 params_fingerprint = excluded.params_fingerprint",
            params![entry_id, name, source.as_column_text(), fingerprint],
        ).with_context(|| format!("Failed to mark the material of entry {entry_id} unresolved"))?;
        if before.source == PreviewMaterialSource::RefractiveIndex && before.name.is_some() {
            tx.execute(
                "UPDATE diagram_previews SET
                     preview_front = NULL, preview_top = NULL, preview_generated_at = NULL
                 WHERE entry_id = ?1",
                [entry_id],
            ).with_context(|| format!("Failed to clear preview images for entry {entry_id}"))?;
            remove_derived_picks(&tx, entry_id)?;
        }
        if before.name.as_deref() != name || before.source != source {
            bump_entry_stamp(&tx, entry_id)?;
        }
        tx.commit()
            .with_context(|| format!("Failed to commit the unresolved material of entry {entry_id}"))
    }

    /// Lists unresolved material records in entry order with the current refractive index text.
    ///
    /// # Errors
    ///
    /// Returns an error if the query or a row read fails.
    pub fn unresolved_preview_materials(&self) -> Result<Vec<UnresolvedMaterial>> {
        let rows = self.conn.prepare_cached(
            "SELECT p.entry_id, p.preview_material, dd.refractive_index, p.params_fingerprint
             FROM diagram_previews p
             LEFT JOIN diagram_details dd ON dd.entry_id = p.entry_id
             WHERE p.preview_material_source = ?1
             ORDER BY p.entry_id",
        ).and_then(|mut stmt| {
            stmt.query_map([PreviewMaterialSource::Unresolved.as_column_text()], |row| {
                Ok(UnresolvedMaterial {
                    entry_id: row.get(0)?,
                    name: row.get(1)?,
                    refractive_index: real_column_text(row, 2)?,
                    fingerprint: row.get(3)?,
                })
            })?.collect::<rusqlite::Result<_>>()
        });
        rows.context("Failed to read the unresolved preview materials")
    }

    /// Removes cached results made from index picks on rows whose index cannot resolve.
    pub(in crate::db::sqlite) fn stand_in_preview_materials(&self) -> Result<()> {
        if Self::repair_done(&self.conn, STAND_IN_REPAIR)? {
            return Ok(());
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .context("Failed to start the stand-in preview material repair")?;
        if Self::repair_done(&tx, STAND_IN_REPAIR)? {
            return Ok(());
        }
        for entry_id in stand_in_ids(&tx)? {
            tx.execute("DELETE FROM diagram_previews WHERE entry_id = ?1", [entry_id])
                .with_context(|| format!("Failed to delete the stand-in preview for entry {entry_id}"))?;
            remove_derived_picks(&tx, entry_id)?;
        }
        Self::mark_repair_done(&tx, STAND_IN_REPAIR)?;
        tx.commit().context("Failed to commit the stand-in preview material repair")
    }
}

fn stand_in_ids(conn: &Connection) -> Result<Vec<i64>> {
    let mut statement = conn.prepare(
        "SELECT p.entry_id, p.preview_material_source, dd.refractive_index
         FROM diagram_previews p
         LEFT JOIN diagram_details dd ON dd.entry_id = p.entry_id
         WHERE p.preview_material IS NOT NULL",
    ).context("Failed to list materials for the stand-in preview repair")?;
    let rows = statement.query_map([], |row| {
        let id = row.get::<_, i64>(0)?;
        let source = row.get::<_, Option<String>>(1)?;
        let index = real_column_text(row, 2)?;
        let stand_in = PreviewMaterialSource::from_column_text(source.as_deref())
            == PreviewMaterialSource::RefractiveIndex
            && usable_index(index.as_deref()).is_none();
        Ok(stand_in.then_some(id))
    })?;
    let mut entries = Vec::new();
    for row in rows {
        entries.extend(row.context("Failed to read a material for the stand-in preview repair")?);
    }
    Ok(entries)
}

fn remove_derived_picks(conn: &Connection, entry_id: i64) -> Result<()> {
    conn.execute("DELETE FROM diagram_tilt_curves WHERE entry_id = ?1", [entry_id])
        .with_context(|| format!("Failed to clear tilt curves for entry {entry_id}"))?;
    conn.execute("DELETE FROM ri_ranges WHERE entry_id = ?1", [entry_id])
        .with_context(|| format!("Failed to clear the refractive-index range for entry {entry_id}"))?;
    Ok(())
}
