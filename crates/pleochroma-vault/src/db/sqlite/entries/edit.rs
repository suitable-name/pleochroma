//! The small, targeted mutations a cutter can make to an already-imported design.
//!
//! These are rename, hand-corrected metadata, the design's own `url`, provenance, the
//! "ignored" flag, and deletion.

use super::{Database, DetailRowNotFound, EntryNotFound};
use crate::model::{
    field_set::FieldSet,
    metadata_patch::{FieldEdit, MetadataPatch},
    metadata_update::{MetadataUpdate, parse_optional_numeric},
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, ToSql, params};

/// Which of the twelve detail fields of a [`MetadataUpdate`] differ from the stored values of
/// `entry_id`, in the order of `new`. A blank text and a missing one are the same value.
fn differing_fields(conn: &Connection, entry_id: i64, new: &[&dyn ToSql; 12]) -> Result<[bool; 12]> {
    let mut args: Vec<&dyn ToSql> = new.to_vec();
    args.push(&entry_id);
    conn.query_row(
        "SELECT NULLIF(designer_info, '') IS NOT NULLIF(?1, ''),
                NULLIF(shape, '') IS NOT NULLIF(?2, ''),
                refractive_index IS NOT ?3,
                index_gear IS NOT ?4,
                NULLIF(facets_count, '') IS NOT NULLIF(?5, ''),
                symmetry_order IS NOT ?6,
                mirror_symmetry IS NOT ?7,
                lw_ratio IS NOT ?8,
                hw_ratio IS NOT ?9,
                cw_ratio IS NOT ?10,
                pw_ratio IS NOT ?11,
                volume IS NOT ?12
         FROM diagram_details WHERE entry_id = ?13",
        args.as_slice(),
        |row| {
            let mut differs = [false; 12];
            for (column, differs) in differs.iter_mut().enumerate() {
                *differs = row.get(column)?;
            }
            Ok(differs)
        },
    )
    .optional()
    .with_context(|| format!("Failed to compare the metadata of entry_id: {entry_id}"))?
    .ok_or_else(|| anyhow::Error::new(DetailRowNotFound { entry_id }))
}

/// Whether a `diagram_entries` row has the id.
fn entry_exists(conn: &Connection, entry_id: i64) -> Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM diagram_entries WHERE id = ?1)",
        params![entry_id],
        |row| row.get(0),
    )
    .with_context(|| format!("Failed to look up diagram entry {entry_id}"))
}

/// The edit of one field: [`FieldEdit::Keep`] when the new value does not differ.
fn edit_if<T>(differs: bool, value: Option<T>) -> FieldEdit<T> {
    if !differs {
        return FieldEdit::Keep;
    }
    value.map_or(FieldEdit::Clear, FieldEdit::Set)
}

/// A text of a [`MetadataUpdate`]; an empty one is no value.
fn filled(text: Option<&String>) -> Option<String> {
    text.filter(|text| !text.is_empty()).cloned()
}

impl Database {
    /// Renames a diagram entry -- the "Organize" library operation, works on any
    /// entry regardless of `source_id`. Bumps `updated_at` for the "recently
    /// edited" sort: a rename is a content edit to the entry, the same
    /// category of change [`Self::update_diagram_metadata`] already bumps for.
    ///
    /// A rename that changes the title also records the title as edited by hand
    /// ([`FieldSet::TITLE`] in `hand_edits`), so a later re-import of the design's file keeps it.
    /// A rename to the same title changes nothing, the stamp included.
    ///
    /// # Errors
    ///
    /// Returns an error if the title is blank, if the underlying `UPDATE` fails, or if
    /// `entry_id` does not match any row.
    pub fn rename_diagram_entry(&self, entry_id: i64, new_title: &str) -> Result<()> {
        Self::rename_diagram_entry_conn(&self.conn, entry_id, new_title).map(|_| ())
    }

    /// [`Self::rename_diagram_entry`] on the transaction `conn` of the caller. Returns whether
    /// the title was another one.
    ///
    /// # Errors
    ///
    /// As [`Self::rename_diagram_entry`].
    pub fn rename_diagram_entry_conn(
        conn: &Connection,
        entry_id: i64,
        new_title: &str,
    ) -> Result<bool> {
        let trimmed = new_title.trim();
        if trimmed.is_empty() {
            return Err(anyhow::anyhow!("Title cannot be empty."));
        }
        // A title that changes is a hand edit a re-import keeps.
        let changed = conn
            .execute(
                "UPDATE diagram_entries SET title = ?1,
                    hand_edits = hand_edits | ?4,
                    updated_at = MAX(?2, COALESCE(updated_at, 0) + 1)
                 WHERE id = ?3 AND title IS NOT ?1",
                params![
                    trimmed,
                    super::unix_now(),
                    entry_id,
                    FieldSet::TITLE.to_stored()
                ],
            )
            .with_context(|| format!("Failed to rename diagram entry {entry_id}"))?;
        if changed == 0 {
            if !entry_exists(conn, entry_id)? {
                return Err(anyhow::Error::new(EntryNotFound { entry_id }));
            }
            return Ok(false);
        }
        Ok(true)
    }

    /// Sets the shape label of `entry_id` on the transaction `conn` of the caller (`None` or
    /// blank: no shape). Returns whether it was another one; only then is the shape recorded as
    /// edited by hand ([`FieldSet::SHAPE`]) and the revision stamp moved.
    ///
    /// # Errors
    ///
    /// Returns a [`DetailRowNotFound`] if `entry_id` has no detail row, or an error if a
    /// statement fails.
    pub fn set_diagram_shape_conn(
        conn: &Connection,
        entry_id: i64,
        shape: Option<&str>,
    ) -> Result<bool> {
        let shape = shape.map(str::trim).filter(|shape| !shape.is_empty());
        let changed = conn
            .execute(
                "UPDATE diagram_details SET shape = ?1
                 WHERE entry_id = ?2 AND NULLIF(shape, '') IS NOT NULLIF(?1, '')",
                params![shape, entry_id],
            )
            .with_context(|| format!("Failed to set the shape of diagram entry {entry_id}"))?;
        if changed == 0 {
            let has_detail: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM diagram_details WHERE entry_id = ?1)",
                    params![entry_id],
                    |row| row.get(0),
                )
                .with_context(|| format!("Failed to look up the detail of entry {entry_id}"))?;
            if !has_detail {
                return Err(anyhow::Error::new(DetailRowNotFound { entry_id }));
            }
            return Ok(false);
        }
        conn.execute(
            "UPDATE diagram_entries SET hand_edits = hand_edits | ?1 WHERE id = ?2",
            params![FieldSet::SHAPE.to_stored(), entry_id],
        )
        .with_context(|| format!("Failed to mark the shape of diagram entry {entry_id}"))?;
        super::bump_entry_stamp(conn, entry_id)?;
        Ok(true)
    }

    /// Renames `entry_id` and applies `update` to its detail row in ONE transaction: either
    /// both land or neither does, so a rejected numeric field cannot leave the title committed.
    ///
    /// # Errors
    ///
    /// Returns an error, with nothing committed, if the title is blank, `entry_id`
    /// names no entry or no detail row, a numeric field of `update` does not parse (see
    /// [`Self::update_diagram_metadata`]), or an `UPDATE` or the transaction itself
    /// fails.
    pub fn rename_and_update_metadata(
        &self,
        entry_id: i64,
        new_title: &str,
        update: &MetadataUpdate,
    ) -> Result<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the rename-and-metadata transaction")?;
        Self::rename_diagram_entry_conn(&tx, entry_id, new_title)?;
        Self::update_diagram_metadata_conn(&tx, entry_id, update)?;
        tx.commit()
            .context("Failed to commit the rename-and-metadata transaction")
    }

    /// Updates exactly the metadata fields a user might legitimately hand-correct on an
    /// already-imported design -- see [`MetadataUpdate`]'s own doc comment for which
    /// fields that is and why title isn't one of them.
    ///
    /// # Why not read, edit and re-save the whole detail
    ///
    /// [`Database::get_diagram_full`] returns a [`crate::model::entry::FullDiagramRecord`], which
    /// does not carry every field of [`crate::model::detail::FacetingDiagramDetail`] (the
    /// concave-tier counts, for one). [`Self::save_diagram_detail`] replaces the whole detail
    /// row, so a read-edit-rebuild-save would silently zero the fields the record lacks. This
    /// method writes only those fields of [`MetadataUpdate`] whose stored value differs, through
    /// [`Self::apply_metadata_patch`] (plus `facets` and `girdle_facets`, kept in sync below).
    /// Every other column and all child rows survive.
    ///
    /// `facets`/`girdle_facets` are a queryable split of `facets_count` (see
    /// [`parse_facets_count`]; the search range filter reads them directly, never the
    /// text) -- re-deriving them here keeps that filter from desyncing after an edit.
    ///
    /// `designer` and `source_citation` are the split of `designer_info`; when the edit
    /// changes `designer_info`, both are cleared, so a search no longer matches the old
    /// name through the split column. An edit that leaves `designer_info` as it was keeps
    /// them.
    ///
    /// Every field whose stored value the edit changes (the cleared `designer` and
    /// `source_citation` included) is added to the entry's `hand_edits`, so a later re-import of
    /// the design's file keeps the edited value; a field the edit resubmits unchanged is not.
    ///
    /// # Hand-typed numeric fields are parsed, never bound as raw text
    ///
    /// Eight fields (`refractive_index`, `index_gear`, `symmetry_order`, `lw_ratio`, `hw_ratio`,
    /// `cw_ratio`, `pw_ratio`, `volume`) are `Option<String>` on [`MetadataUpdate`] but REAL or
    /// INTEGER columns. Bound as text, SQLite's column affinity stores a value that is not a
    /// plain number (a hand-typed `"1,76"`) as TEXT, which then sorts and filters wrongly. Each
    /// is therefore parsed through [`parse_optional_numeric`] first. A blank field still clears
    /// the value, and any other unparsable text is an error naming the field, with nothing
    /// written. `facets_count` is not in the list: its column is TEXT, and it keeps
    /// [`parse_facets_count`]'s tolerant split, since a partial value such as `"45+R"` is valid
    /// scraped data.
    ///
    /// # Errors
    ///
    /// Returns an error if any of the eight numeric fields above is non-blank and
    /// fails to parse (see [`parse_optional_numeric`]; nothing is written in that
    /// case), if the underlying `UPDATE` fails, if the revision stamp cannot be advanced,
    /// or if `entry_id` has no `diagram_details` row (zero rows affected -- e.g. an entry
    /// whose import never got as far as writing one; the error is a [`DetailRowNotFound`]). The
    /// detail edit and the revision
    /// stamp are one transaction: either both land or neither does.
    pub fn update_diagram_metadata(&self, entry_id: i64, update: &MetadataUpdate) -> Result<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the metadata-update transaction")?;
        Self::update_diagram_metadata_conn(&tx, entry_id, update)?;
        tx.commit()
            .context("Failed to commit the metadata-update transaction")
    }

    /// [`Self::update_diagram_metadata`]'s body, taking `conn: &Connection` so
    /// [`Self::update_diagram_metadata`] and [`Self::rename_and_update_metadata`] can run
    /// it inside their own transaction. Every numeric field is parsed before the first
    /// write.
    fn update_diagram_metadata_conn(
        conn: &Connection,
        entry_id: i64,
        update: &MetadataUpdate,
    ) -> Result<()> {
        let refractive_index =
            parse_optional_numeric::<f64>("refractive_index", update.refractive_index.as_deref())?;
        let index_gear = parse_optional_numeric::<i64>("index_gear", update.index_gear.as_deref())?;
        let symmetry_order =
            parse_optional_numeric::<i64>("symmetry_order", update.symmetry_order.as_deref())?;
        let lw_ratio = parse_optional_numeric::<f64>("lw_ratio", update.lw_ratio.as_deref())?;
        let hw_ratio = parse_optional_numeric::<f64>("hw_ratio", update.hw_ratio.as_deref())?;
        let cw_ratio = parse_optional_numeric::<f64>("cw_ratio", update.cw_ratio.as_deref())?;
        let pw_ratio = parse_optional_numeric::<f64>("pw_ratio", update.pw_ratio.as_deref())?;
        let volume = parse_optional_numeric::<f64>("volume", update.volume.as_deref())?;

        let new: [&dyn ToSql; 12] = [
            &update.designer_info,
            &update.shape,
            &refractive_index,
            &index_gear,
            &update.facets_count,
            &symmetry_order,
            &update.mirror_symmetry,
            &lw_ratio,
            &hw_ratio,
            &cw_ratio,
            &pw_ratio,
            &volume,
        ];
        let [
            designer_info,
            shape,
            ri,
            gear,
            facets,
            symmetry,
            mirror,
            lw,
            hw,
            cw,
            pw,
            size,
        ] = differing_fields(conn, entry_id, &new)?;
        let patch = MetadataPatch {
            title: None,
            designer_info: edit_if(designer_info, filled(update.designer_info.as_ref())),
            shape: edit_if(shape, filled(update.shape.as_ref())),
            facets_count: edit_if(facets, filled(update.facets_count.as_ref())),
            refractive_index: edit_if(ri, refractive_index),
            index_gear: edit_if(gear, index_gear),
            symmetry_order: edit_if(symmetry, symmetry_order),
            mirror_symmetry: edit_if(mirror, update.mirror_symmetry),
            lw_ratio: edit_if(lw, lw_ratio),
            hw_ratio: edit_if(hw, hw_ratio),
            cw_ratio: edit_if(cw, cw_ratio),
            pw_ratio: edit_if(pw, pw_ratio),
            volume: edit_if(size, volume),
        };
        if Self::apply_metadata_patch(conn, entry_id, &patch)?.is_empty() {
            // An update that changes nothing still moves the revision stamp.
            super::bump_entry_stamp(conn, entry_id)?;
        }
        Ok(())
    }

    /// Updates `entry_id`'s own `url` directly, by id, and bumps `updated_at` -- for a
    /// caller (Save's catalogue write-back) that already knows exactly which
    /// row to update and must not risk [`Self::save_diagram_entry`]'s
    /// url-keyed upsert silently creating a SECOND row when the design's file name (and
    /// so its synthetic `local://` url) changed since this row was created -- e.g. "Save
    /// As..." to a new file name for a design that already has a catalogue row.
    /// `title`/`design_id`/`source_id`/`created_at` are all left untouched: title in
    /// particular is a field a cutter hand-corrects (`rename_diagram_entry`), same
    /// precedent as [`Self::update_diagram_metadata`]'s own doc comment, never silently
    /// overwritten by a geometry write-back that merely changed where the file lives.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `UPDATE` fails, or if `entry_id` does not
    /// match any row (zero rows affected).
    pub fn update_diagram_entry_url(&self, entry_id: i64, url: &str) -> Result<()> {
        let changed = self
            .conn
            .execute(
                "UPDATE diagram_entries SET url = ?1, updated_at = MAX(?2, COALESCE(updated_at, 0) + 1) WHERE id = ?3",
                params![url, super::unix_now(), entry_id],
            )
            .with_context(|| format!("Failed to update url for diagram entry {entry_id}"))?;
        if changed == 0 {
            return Err(anyhow::Error::new(EntryNotFound { entry_id }));
        }
        Ok(())
    }

    /// The id and title of the source `entry_id` was derived from (see
    /// [`Self::set_derived_from_entry_id`]), for a "Derived from" link. `None` when no source is
    /// recorded or the recorded source row no longer exists, so a caller renders nothing.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` fails.
    pub fn get_derived_from_title(&self, entry_id: i64) -> Result<Option<(i64, String)>> {
        self.conn
            .query_row(
                "SELECT source.id, source.title \
                 FROM diagram_entries AS entry \
                 JOIN diagram_entries AS source ON source.id = entry.derived_from_entry_id \
                 WHERE entry.id = ?1",
                params![entry_id],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()
            .with_context(|| format!("Failed to read derived-from title for entry_id: {entry_id}"))
    }

    /// Records that `entry_id` was derived from `derived_from`, e.g. an
    /// export-then-reimport of an existing catalogue design. Pass
    /// `None` to clear a recorded value. The link is recorded as UNVERIFIED (any proof flag
    /// is cleared); [`Self::set_verified_derived_from_entry_id`] records a proved one. Deliberately takes an explicit,
    /// already-known source id rather than inferring one -- see
    /// `migrate_diagram_entries_provenance`'s doc comment for why this crate never
    /// guesses provenance from titles or other heuristics.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `UPDATE` fails, or if `entry_id` does not
    /// match any row (zero rows affected).
    pub fn set_derived_from_entry_id(
        &self,
        entry_id: i64,
        derived_from: Option<i64>,
    ) -> Result<()> {
        // The proof flag belongs to one link: a new or cleared link starts unproved. A file
        // this build has not migrated has no flag column and nothing to clear.
        let clear_flag =
            Self::column_exists(&self.conn, "diagram_entries", "derived_from_verified")?;
        let sql = if clear_flag {
            "UPDATE diagram_entries SET derived_from_entry_id = ?1, derived_from_verified = NULL \
             WHERE id = ?2"
        } else {
            "UPDATE diagram_entries SET derived_from_entry_id = ?1 WHERE id = ?2"
        };
        let changed = self
            .conn
            .execute(sql, params![derived_from, entry_id])
            .with_context(|| {
                format!("Failed to set derived_from_entry_id for diagram entry {entry_id}")
            })?;
        if changed == 0 {
            return Err(anyhow::Error::new(EntryNotFound { entry_id }));
        }
        Ok(())
    }

    /// Sets or clears `entry_id`'s `ignored` flag, backing
    /// `crate::model::filter::RangeFilter::include_ignored`'s exclude-by-default
    /// search behaviour. Works on any entry regardless of `source_id`.
    ///
    /// Deliberately does NOT bump `diagram_entries.updated_at` (unlike
    /// [`Self::rename_diagram_entry`]/[`Self::save_diagram_detail`]/
    /// [`Self::update_diagram_metadata`]): "recently edited" means
    /// a change to the design's own recorded content, and hiding/restoring a design
    /// from the library view changes neither its title nor its detail data -- treating
    /// an ignore/un-ignore toggle as an "edit" would let a cutter's Show/Hide clicks
    /// reorder the catalogue's recently-edited list with no actual content change
    /// behind any of the moves.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `UPDATE` fails, or if `entry_id` does not
    /// match any row (zero rows affected).
    pub fn set_diagram_ignored(&self, entry_id: i64, ignored: bool) -> Result<()> {
        Self::set_diagram_ignored_conn(&self.conn, entry_id, ignored).map(|_| ())
    }

    /// [`Self::set_diagram_ignored`] on the transaction `conn` of the caller. Returns whether
    /// the flag was another one. `updated_at` stays, because the design itself does not change.
    ///
    /// # Errors
    ///
    /// As [`Self::set_diagram_ignored`].
    pub fn set_diagram_ignored_conn(
        conn: &Connection,
        entry_id: i64,
        ignored: bool,
    ) -> Result<bool> {
        let changed = conn
            .execute(
                "UPDATE diagram_entries SET ignored = ?1 WHERE id = ?2 AND ignored IS NOT ?1",
                params![ignored, entry_id],
            )
            .with_context(|| {
                format!("Failed to set ignored={ignored} for diagram entry {entry_id}")
            })?;
        if changed == 0 {
            if !entry_exists(conn, entry_id)? {
                return Err(anyhow::Error::new(EntryNotFound { entry_id }));
            }
            return Ok(false);
        }
        Ok(true)
    }

    /// Whether `entry_id` is marked ignored (see [`Self::set_diagram_ignored`]); `false`
    /// for an `entry_id` that names no row.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` fails.
    pub fn is_diagram_ignored(&self, entry_id: i64) -> Result<bool> {
        let ignored: Option<bool> = self
            .conn
            .query_row(
                "SELECT ignored FROM diagram_entries WHERE id = ?1",
                params![entry_id],
                |row| row.get(0),
            )
            .optional()
            .with_context(|| {
                format!("Failed to read the ignored flag of diagram entry {entry_id}")
            })?;
        Ok(ignored.unwrap_or(false))
    }

    /// Permanently deletes a diagram entry and everything attached to it (detail,
    /// angle settings, attached files cascade via `ON DELETE CASCADE`, see
    /// `create_tables_if_not_exist`). Works on any entry regardless of `source_id`.
    ///
    /// # Mirror-state semantics: "local delete wins"
    ///
    /// `crate::model::mirror::MirrorState`/`library_mirror_state` is keyed by `url`,
    /// not `entry_id`, and has no `FOREIGN KEY` back to `diagram_entries` -- deleting a
    /// design synced from a remote mirror keeps its `library_mirror_state` row and
    /// marks it `deleted_locally` (a tombstone), in the same transaction as the
    /// delete. This is deliberate: if a later sync saw no mirror-state row at all for
    /// that url, it would treat the design as never seen before and re-download it,
    /// silently undoing the user's deletion.
    ///
    /// The tombstone, not the stored hashes, is what keeps the deletion in force: a
    /// mirror pass skips every tombstoned url whatever the remote hashes are, so a
    /// later change to the remote design cannot resurrect it. A url without a
    /// mirror-state row (a hand-imported design) has nothing to tombstone. The cost:
    /// the row is now permanently orphaned (no `diagram_entries` row will match its
    /// `url` again unless the exact same design is deliberately re-imported), which is
    /// invisible to a sync UI unless it asks -- see
    /// [`Self::count_mirror_states_without_entry`].
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `DELETE` fails, or if `entry_id` does not
    /// match any row (zero rows affected). Nothing is changed in either case.
    pub fn delete_diagram_entry(&self, entry_id: i64) -> Result<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .with_context(|| format!("Failed to start the delete of diagram entry {entry_id}"))?;
        Self::delete_diagram_entry_conn(&tx, entry_id)?;
        tx.commit()
            .with_context(|| format!("Failed to commit the delete of diagram entry {entry_id}"))
    }

    /// [`Self::delete_diagram_entry`] on the caller's connection, which should be inside a
    /// transaction: the mark of the mirror state and the delete of the row belong together.
    ///
    /// # Errors
    ///
    /// As [`Self::delete_diagram_entry`], without the errors of a transaction.
    pub fn delete_diagram_entry_conn(conn: &Connection, entry_id: i64) -> Result<()> {
        // Before the DELETE: the url is only known while the row still exists.
        conn.execute(
            "UPDATE library_mirror_state SET deleted_locally = 1
             WHERE url = (SELECT url FROM diagram_entries WHERE id = ?1)",
            params![entry_id],
        )
        .with_context(|| {
            format!("Failed to tombstone the mirror state of diagram entry {entry_id}")
        })?;
        let changed = conn
            .execute(
                "DELETE FROM diagram_entries WHERE id = ?1",
                params![entry_id],
            )
            .with_context(|| format!("Failed to delete diagram entry {entry_id}"))?;
        if changed == 0 {
            return Err(anyhow::Error::new(EntryNotFound { entry_id }));
        }
        Ok(())
    }
}
