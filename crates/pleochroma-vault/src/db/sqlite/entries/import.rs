//! What an import writes to the library in one step, and how a local file name finds its row.

use super::Database;
use crate::{
    db::sqlite::{
        ProvenanceOutcome, frosting::write_diagram_frosting, inclusion_effects::write_inclusion_effects,
        material_override::write_material_override_hash, mirror_state::write_mirror_state,
        preview_axis::write_preview_axis,
        surface_finish::write_surface_finish,
    },
    local::{
        ExtrasStated, FamilyPlace, ImportedExtras, SourceStamp, family_place, file_name_key,
    },
    model::{
        detail::FacetingDiagramDetail, entry::FacetingDiagramEntry, field_set::FieldSet,
        frosting::StoredTierFrosting, mirror::MirroredRow,
    },
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::atomic::Ordering,
};

/// The rows whose name key lies in a range: every name that starts with one stem. `?1` is the
/// lower bound, `?2` the upper one.
pub(in crate::db::sqlite) const FAMILY_SQL: &str = "SELECT id, url FROM diagram_entries \
     WHERE name_key(url) >= ?1 AND name_key(url) < ?2 ORDER BY id";

/// The lowest-id row with one name key.
pub(in crate::db::sqlite) const NAME_SQL: &str =
    "SELECT id FROM diagram_entries WHERE name_key(url) = ?1 ORDER BY id LIMIT 1";

/// One row of a local name family with its revision stamp, as an import approval saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FamilyRow {
    /// `diagram_entries.id`; ids are never reused.
    pub id: i64,
    /// `diagram_entries.updated_at`, which every edit and re-import moves upward.
    pub revision: Option<i64>,
    /// A hash of the row state that does not move the stamp: crystal axis, surface finish,
    /// inclusion choice, material override, tags and the two marks. Comparable only within one
    /// run of the program.
    pub side_state: u64,
}

/// The name family an import was decided about: the rows of `file_name` as they stood then.
#[derive(Debug, Clone, Copy)]
pub struct FamilyGuard<'a> {
    /// The file name whose numbered family is guarded.
    pub file_name: &'a str,
    /// The rows the decision saw, ordered by id (see [`Database::local_family_revisions`]).
    pub rows: &'a [FamilyRow],
}

/// What [`Database::store_import`] does with the row beyond writing it.
#[derive(Debug, Clone, Copy)]
pub enum ImportEffect<'a> {
    /// A new row; `stamp` is what the file says it was made from.
    New {
        /// The provenance stamp of the file, if it carries one.
        stamp: Option<&'a SourceStamp>,
    },
    /// The row of the url gets another design: what was computed from the old one is deleted.
    NewDesign,
    /// The row keeps its design; only what is read out of its files is written again.
    SameDesign,
}

/// Everything one imported design writes, for [`Database::store_import`].
#[derive(Debug, Clone, Copy)]
pub struct ImportWrite<'a> {
    /// The entry row.
    pub entry: &'a FacetingDiagramEntry,
    /// The detail row with its angle table and attachments.
    pub detail: &'a FacetingDiagramDetail,
    /// The row state the source states.
    pub extras: &'a ImportedExtras,
    /// The fields the imported file supplied a value for.
    pub file_fields: FieldSet,
    /// Where the design comes from.
    pub source_id: &'a str,
    /// What happens to the row besides the write.
    pub effect: ImportEffect<'a>,
}

/// What [`Database::store_import`] left behind.
#[derive(Debug, PartialEq, Eq)]
pub struct StoredImport {
    /// `diagram_entries.id` of the written row.
    pub id: i64,
    /// What became of the file's provenance stamp; `None` without one.
    pub provenance: Option<ProvenanceOutcome>,
    /// The row as the write left it, read inside the same transaction.
    pub row: FamilyRow,
}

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
        let entry_id = Self::write_import(&tx, entry, detail, extras, file_fields, source_id)?;
        tx.commit()
            .context("Failed to commit the import transaction")?;
        Ok(entry_id)
    }

    /// Stores one imported design with everything that belongs to it in ONE transaction: the
    /// rows and extras of [`Self::save_design_with_extras`], then the effect of `write` (the
    /// caches of a replaced design are deleted, a new row is linked to the design its file
    /// states), then the read of the row as it now stands. A failure in any of them leaves the
    /// library as it was.
    ///
    /// With a `guard` the rows of its name family must still be exactly `guard.rows`. They are
    /// read again inside the write transaction, so no other connection can change them between
    /// the check and the write. Returns `None`, with nothing written, when a row was added,
    /// removed or edited; without a guard the answer is always `Some`.
    ///
    /// For [`ImportEffect::NewDesign`] the extents epoch ([`Self::solid_extents_epoch`]) moves
    /// first, so a measurement of the old geometry cannot be stored afterwards.
    ///
    /// # Errors
    ///
    /// Returns an error, with nothing committed, if the transaction cannot start or commit, the
    /// family cannot be read, or any of the writes fails.
    pub fn store_import(
        &self,
        guard: Option<FamilyGuard<'_>>,
        write: &ImportWrite<'_>,
    ) -> Result<Option<StoredImport>> {
        if matches!(write.effect, ImportEffect::NewDesign) {
            self.extents_epoch.fetch_add(1, Ordering::SeqCst);
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the import transaction")?;
        if let Some(guard) = guard
            && self.local_family_revisions(guard.file_name)? != guard.rows
        {
            return Ok(None);
        }
        let id = Self::write_import(
            &tx,
            write.entry,
            write.detail,
            write.extras,
            write.file_fields,
            write.source_id,
        )?;
        let provenance = match write.effect {
            ImportEffect::NewDesign => {
                Self::delete_design_caches(&tx, id)?;
                None
            }
            // Runs on this connection, so inside the transaction; it opens none of its own.
            ImportEffect::New { stamp: Some(stamp) } => {
                Some(self.record_stamped_provenance(id, stamp)?)
            }
            ImportEffect::New { stamp: None } | ImportEffect::SameDesign => None,
        };
        let row = self.family_row(id)?;
        tx.commit()
            .context("Failed to commit the import transaction")?;
        Ok(Some(StoredImport {
            id,
            provenance,
            row,
        }))
    }

    /// The rows of the name family of `file_name` (see [`Self::local_family_for_file_name`])
    /// with their revision stamps, ordered by id.
    ///
    /// # Errors
    ///
    /// Returns an error if a lookup fails.
    pub fn local_family_revisions(&self, file_name: &str) -> Result<Vec<FamilyRow>> {
        let mut rows = self
            .local_family_for_file_name(file_name)?
            .into_iter()
            .map(|id| self.family_row(id))
            .collect::<Result<Vec<_>>>()?;
        rows.sort_unstable_by_key(|row| row.id);
        Ok(rows)
    }

    /// The [`FamilyRow`] of `entry_id` as it stands.
    ///
    /// # Errors
    ///
    /// Returns an error if a read fails.
    pub fn family_row(&self, entry_id: i64) -> Result<FamilyRow> {
        let side = (
            self.preview_axis(entry_id)?,
            self.diagram_surface_finish(entry_id)?,
            self.diagram_inclusion_effects(entry_id)?,
            self.material_override_hash(entry_id)?,
            self.tags_for_entry(entry_id)?,
            self.is_diagram_ignored(entry_id)?,
            !self.planner_excluded_among(&[entry_id])?.is_empty(),
        );
        let mut hasher = DefaultHasher::new();
        format!("{side:?}").hash(&mut hasher);
        Ok(FamilyRow {
            id: entry_id,
            revision: self.entry_updated_at(entry_id)?,
            side_state: hasher.finish(),
        })
    }

    /// The writes of one import on `conn`, which is inside a transaction.
    fn write_import(
        conn: &Connection,
        entry: &FacetingDiagramEntry,
        detail: &FacetingDiagramDetail,
        extras: &ImportedExtras,
        file_fields: FieldSet,
        source_id: &str,
    ) -> Result<i64> {
        let entry_id = Self::save_diagram_entry_conn(conn, entry, source_id)?;
        Self::save_diagram_detail_tx(conn, detail, entry_id)?;
        conn.execute(
            "UPDATE diagram_entries SET file_fields = ?1 WHERE id = ?2",
            params![file_fields.to_stored(), entry_id],
        )
        .with_context(|| format!("Failed to record the file fields of diagram entry {entry_id}"))?;
        Self::write_extras(conn, entry_id, extras)?;
        Ok(entry_id)
    }

    /// [`Self::save_design`] with the design's frosting written in the SAME transaction: the
    /// entry row, the detail row and the frosting rows land together or not at all, and the
    /// revision stamp the save moves belongs to all of them.
    ///
    /// A reader that opens the design between a [`Self::save_design`] and a separate
    /// [`Self::set_diagram_frosting`] sees the new stamp with the old frosting, and the stamp
    /// never moves again, so a client that keys on it keeps the wrong frosting for good. A caller
    /// that replaces a design and states its frosting (a mirror of another library) uses this
    /// instead of the two calls. `frosting` replaces the stored rows, an empty list clears them.
    /// `mirror` is what a sync knows beside the design; row and record are never stored apart,
    /// because a row without its record reads as the owner's own.
    ///
    /// A design that was stored under this url before loses its cached pictures, curves, extents
    /// and hull in the same transaction.
    ///
    /// Returns the entry's id (new or existing, as [`Self::save_design`] does).
    ///
    /// # Errors
    ///
    /// Returns an error, with nothing committed, if the transaction cannot start or commit, or
    /// any of the writes fails.
    pub fn save_design_with_frosting(
        &self,
        entry: &FacetingDiagramEntry,
        detail: &FacetingDiagramDetail,
        frosting: &[StoredTierFrosting],
        source_id: &str,
        mirror: Option<&MirroredRow<'_>>,
    ) -> Result<i64> {
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the save-with-frosting transaction")?;
        // Asked before the first write: only a design that existed has caches to lose.
        let replaces = self.diagram_entry_id_for_url(&entry.url)?.is_some();
        if replaces {
            self.extents_epoch.fetch_add(1, Ordering::SeqCst);
        }
        let entry_id = Self::save_diagram_entry_conn(&tx, entry, source_id)?;
        Self::save_diagram_detail_tx(&tx, detail, entry_id)?;
        write_diagram_frosting(&tx, entry_id, frosting)?;
        if replaces {
            Self::delete_design_caches(&tx, entry_id)?;
        }
        if let Some(mirror) = mirror {
            write_surface_finish(&tx, entry_id, mirror.surface_finish)?;
            write_inclusion_effects(&tx, entry_id, mirror.inclusion_effects)?;
            write_mirror_state(&tx, mirror.state)?;
        }
        tx.commit()
            .context("Failed to commit the save-with-frosting transaction")?;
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
            write_material_override_hash(conn, entry_id, Some(extras.material_override))?;
        }
        for tag in &extras.tags {
            Self::add_tag_to_entry_conn(conn, entry_id, tag)?;
        }
        if extras.ignored {
            Self::set_diagram_ignored_conn(conn, entry_id, true)?;
        }
        if extras.planner_excluded {
            Self::set_planner_excluded_conn(conn, entry_id, true)?;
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
            .prepare_cached(NAME_SQL)
            .and_then(|mut stmt| {
                stmt.query_row(params![file_name_key(&url)], |row| row.get(0))
                    .optional()
            })
            .with_context(|| format!("Failed to look up the local design file {file_name}"))
    }

    /// The ids of the rows of the name family of `file_name`: the rows of the name and of its
    /// numbered names (`round.asc`, `round (2).asc`, ... `round (999).asc`), in all four design
    /// kinds; the file's own kind first. Names are compared by `file_name_key` (so letter case
    /// and accent form do not matter), and within a kind the rows are ordered by number, then by
    /// id.
    ///
    /// A re-import is settled against all of them, not only the first: the other design stored
    /// as `round (2).asc` is the row an unchanged second import of it belongs to.
    ///
    /// # Errors
    ///
    /// Returns an error if the lookup fails.
    pub fn local_family_for_file_name(&self, file_name: &str) -> Result<Vec<i64>> {
        let stem = file_name
            .rfind('.')
            .map_or(file_name, |dot| file_name.split_at(dot).0);
        let low = file_name_key(&format!("local://{stem}"));
        let high = format!("{low}{}", char::MAX);
        let context = || format!("Failed to look up the local design family of {file_name}");
        let mut stmt = self
            .conn
            .prepare_cached(FAMILY_SQL)
            .with_context(context)?;
        let rows = stmt
            .query_map(params![low, high], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .with_context(context)?;
        let mut family: Vec<(FamilyPlace, i64)> = Vec::new();
        for row in rows {
            let (id, url) = row.with_context(context)?;
            let place = url
                .strip_prefix("local://")
                .and_then(|name| family_place(file_name, name));
            if let Some(place) = place {
                family.push((place, id));
            }
        }
        family.sort_unstable();
        Ok(family.into_iter().map(|(_, id)| id).collect())
    }
}
