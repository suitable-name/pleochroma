//! The write of single metadata fields, which marks every field it changes as edited by hand.

use super::{Database, DetailRowNotFound, EntryNotFound};
use crate::model::{
    facets::parse_facets_count,
    field_set::FieldSet,
    metadata_patch::{FieldEdit, MetadataPatch},
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, ToSql, params, types::Null};

/// The value to write for `edit`; `None` when the field stays as it is.
fn bound<T: ToSql>(edit: &FieldEdit<T>) -> Option<&dyn ToSql> {
    match edit {
        FieldEdit::Keep => None,
        FieldEdit::Clear => Some(&Null),
        FieldEdit::Set(value) => Some(value),
    }
}

/// Writes one column of the detail row of `entry_id`; no row is a [`DetailRowNotFound`].
fn write_column(conn: &Connection, entry_id: i64, column: &str, value: &dyn ToSql) -> Result<()> {
    let args: [&dyn ToSql; 2] = [value, &entry_id];
    let changed = conn
        .execute(
            &format!("UPDATE diagram_details SET {column} = ?1 WHERE entry_id = ?2"),
            args.as_slice(),
        )
        .with_context(|| format!("Failed to write {column} of entry_id: {entry_id}"))?;
    if changed == 0 {
        return Err(anyhow::Error::new(DetailRowNotFound { entry_id }));
    }
    Ok(())
}

/// Empties `designer` and `source_citation`, the machine split of the designer line, and
/// returns the fields that held a value.
fn clear_designer_split(conn: &Connection, entry_id: i64) -> Result<FieldSet> {
    let (designer, citation): (bool, bool) = conn
        .query_row(
            "SELECT designer IS NOT NULL, source_citation IS NOT NULL
             FROM diagram_details WHERE entry_id = ?1",
            params![entry_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .with_context(|| format!("Failed to read the designer of entry_id: {entry_id}"))?
        .ok_or_else(|| anyhow::Error::new(DetailRowNotFound { entry_id }))?;
    write_column(conn, entry_id, "designer", &Null)?;
    write_column(conn, entry_id, "source_citation", &Null)?;
    let mut cleared = FieldSet::EMPTY;
    cleared.insert_if(designer, FieldSet::DESIGNER);
    cleared.insert_if(citation, FieldSet::SOURCE_CITATION);
    Ok(cleared)
}

/// Keeps `facets` and `girdle_facets`, the split of `facets_count`, in step with `edit`.
fn write_facet_split(conn: &Connection, entry_id: i64, edit: &FieldEdit<String>) -> Result<()> {
    let (facets, girdle_facets) = match edit {
        FieldEdit::Keep => return Ok(()),
        FieldEdit::Clear => (None, None),
        FieldEdit::Set(text) => parse_facets_count(Some(text)),
    };
    write_column(conn, entry_id, "facets", &facets)?;
    write_column(conn, entry_id, "girdle_facets", &girdle_facets)
}

impl Database {
    /// Applies `patch` to the design `entry_id` on `conn`, which must be inside a transaction of
    /// the caller. Returns the fields it changed, all of them now edited by hand; empty when the
    /// patch names nothing.
    ///
    /// A new designer line empties `designer` and `source_citation`, which were taken from the
    /// old one, and marks those of them that held a value.
    ///
    /// # Errors
    ///
    /// [`DetailRowNotFound`] or [`EntryNotFound`] (by downcast), a blank title, or a statement
    /// that fails.
    pub fn apply_metadata_patch(
        conn: &Connection,
        entry_id: i64,
        patch: &MetadataPatch,
    ) -> Result<FieldSet> {
        let title = patch.title.as_deref().map(str::trim);
        if title == Some("") {
            return Err(anyhow::anyhow!("Title cannot be empty."));
        }
        let mut changed = FieldSet::EMPTY;
        if patch.designer_info != FieldEdit::Keep {
            changed.insert(clear_designer_split(conn, entry_id)?);
        }
        let fields: [(&str, FieldSet, Option<&dyn ToSql>); 12] = [
            (
                "designer_info",
                FieldSet::DESIGNER_INFO,
                bound(&patch.designer_info),
            ),
            ("shape", FieldSet::SHAPE, bound(&patch.shape)),
            (
                "facets_count",
                FieldSet::FACETS_COUNT,
                bound(&patch.facets_count),
            ),
            (
                "refractive_index",
                FieldSet::REFRACTIVE_INDEX,
                bound(&patch.refractive_index),
            ),
            ("index_gear", FieldSet::INDEX_GEAR, bound(&patch.index_gear)),
            (
                "symmetry_order",
                FieldSet::SYMMETRY_ORDER,
                bound(&patch.symmetry_order),
            ),
            (
                "mirror_symmetry",
                FieldSet::MIRROR_SYMMETRY,
                bound(&patch.mirror_symmetry),
            ),
            ("lw_ratio", FieldSet::LW_RATIO, bound(&patch.lw_ratio)),
            ("hw_ratio", FieldSet::HW_RATIO, bound(&patch.hw_ratio)),
            ("cw_ratio", FieldSet::CW_RATIO, bound(&patch.cw_ratio)),
            ("pw_ratio", FieldSet::PW_RATIO, bound(&patch.pw_ratio)),
            ("volume", FieldSet::VOLUME, bound(&patch.volume)),
        ];
        for (column, field, value) in fields {
            if let Some(value) = value {
                write_column(conn, entry_id, column, value)?;
                changed.insert(field);
            }
        }
        write_facet_split(conn, entry_id, &patch.facets_count)?;
        if let Some(title) = title {
            let rows = conn
                .execute(
                    "UPDATE diagram_entries SET title = ?1 WHERE id = ?2",
                    params![title, entry_id],
                )
                .with_context(|| format!("Failed to write the title of entry_id: {entry_id}"))?;
            if rows == 0 {
                return Err(anyhow::Error::new(EntryNotFound { entry_id }));
            }
            changed.insert(FieldSet::TITLE);
        }
        if !changed.is_empty() {
            conn.execute(
                "UPDATE diagram_entries SET hand_edits = hand_edits | ?1 WHERE id = ?2",
                params![changed.to_stored(), entry_id],
            )
            .with_context(|| format!("Failed to record the hand edits of entry_id: {entry_id}"))?;
            super::bump_entry_stamp(conn, entry_id)?;
        }
        Ok(changed)
    }
}
