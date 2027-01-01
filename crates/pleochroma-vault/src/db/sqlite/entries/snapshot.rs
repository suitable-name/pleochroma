//! One design as a remote-serving caller sends it, read from ONE snapshot of the library.

use super::Database;
use crate::model::entry::FullDiagramMeta;
use anyhow::Result;
use tracing::debug;

/// What a remote-serving caller needs of one design, all read inside one read transaction.
#[derive(Debug, Clone)]
pub struct DesignSnapshot {
    /// The metadata record, without attachment bytes ([`Database::get_diagram_full_meta`]).
    pub meta: FullDiagramMeta,
    /// The revision stamp the record carries (`diagram_entries.updated_at`,
    /// [`Database::entry_updated_at`]); `None` for a row that predates the column.
    pub updated_at: Option<i64>,
    /// The persisted preview material name; `None` when there is none or it cannot be read.
    pub preview_material: Option<String>,
    /// `(concave tiers, concave facets)`; `(0, 0)` for a planar design or counts that cannot be
    /// read.
    pub concave_counts: (u32, u32),
}

impl Database {
    /// Reads the record of `entry_id`, its revision stamp, its preview material and its concave
    /// counts inside one deferred read transaction, so all four come from the same committed
    /// state of the library: a write that lands while they are read is seen by all of them or by
    /// none, and the stamp always belongs to the record it is returned with.
    ///
    /// Four separate reads can straddle a commit: the record, the preview material and the
    /// counts then come from different states, and the stamp may belong to none of them. `None`
    /// when no row has the id.
    ///
    /// A caller that is already inside a transaction reads inside that one. A preview material or
    /// a concave count that cannot be read degrades to `None` or `(0, 0)` (logged at debug), the
    /// way a remote listing tolerates them; the record and the stamp must read.
    ///
    /// # Errors
    ///
    /// Returns an error if the transaction cannot start, or the record or its stamp cannot be
    /// read.
    pub fn read_design_snapshot(&self, entry_id: i64) -> Result<Option<DesignSnapshot>> {
        self.read_design_snapshot_with(entry_id, || {})
    }

    /// [`Self::read_design_snapshot`], running `after_record` once the record is read and before
    /// the other reads: the place where a write of another connection can land, which a test
    /// injects to show the other reads still see the state the record came from.
    pub(crate) fn read_design_snapshot_with(
        &self,
        entry_id: i64,
        after_record: impl FnOnce(),
    ) -> Result<Option<DesignSnapshot>> {
        self.in_read_snapshot(|db| db.read_design_parts(entry_id, after_record))?
    }

    /// The reads of [`Self::read_design_snapshot`], in the transaction its caller holds.
    fn read_design_parts(
        &self,
        entry_id: i64,
        after_record: impl FnOnce(),
    ) -> Result<Option<DesignSnapshot>> {
        let Some(meta) = self.get_diagram_full_meta(entry_id)? else {
            return Ok(None);
        };
        after_record();
        let updated_at = self.entry_updated_at(entry_id)?;
        let preview_material = self.get_preview_material(entry_id).unwrap_or_else(|e| {
            debug!("no readable preview material for entry {entry_id}: {e:#}");
            None
        });
        let concave_counts = self.entry_concave_counts(entry_id).unwrap_or_else(|e| {
            debug!("no readable concave counts for entry {entry_id}: {e:#}");
            (0, 0)
        });
        Ok(Some(DesignSnapshot {
            meta,
            updated_at,
            preview_material,
            concave_counts,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        db::sqlite::tests::fixtures::temp_db_path,
        model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry},
    };

    fn entry(title: &str) -> FacetingDiagramEntry {
        FacetingDiagramEntry {
            title: title.to_string(),
            url: "local://snapshot.asc".to_string(),
            design_id: String::new(),
        }
    }

    /// A write that commits after the record was read does not reach the stamp: the stamp is the
    /// one the record carries, so a token made of it is never newer than the content
    /// Read as separate statements the stamp would be the new one, and the client
    /// would keep the old content under the new token for good.
    #[test]
    fn a_write_between_the_record_and_the_stamp_is_seen_by_neither() {
        let path = temp_db_path("design_snapshot_race");
        let path_str = path.to_str().unwrap();
        let writer = Database::new(Some(path_str)).expect("create");
        let id = writer
            .save_design(
                &entry("Before"),
                &FacetingDiagramDetail::default(),
                "local-import",
            )
            .expect("first save");
        let stamp_before = writer.entry_updated_at(id).unwrap();

        let reader = Database::open_read_only(path_str).expect("read-only");
        let snapshot = reader
            .read_design_snapshot_with(id, || {
                writer
                    .save_design(
                        &entry("After"),
                        &FacetingDiagramDetail::default(),
                        "local-import",
                    )
                    .expect("a write between the reads");
            })
            .expect("snapshot")
            .expect("the design exists");

        assert_eq!(snapshot.meta.title, "Before");
        assert_eq!(snapshot.updated_at, stamp_before, "the stamp of the record");
        assert!(writer.entry_updated_at(id).unwrap() > stamp_before);
        assert!(reader.conn.is_autocommit(), "the read transaction is over");
        // The next read sees the new state, record and stamp together.
        let next = reader.read_design_snapshot(id).unwrap().unwrap();
        assert_eq!(next.meta.title, "After");
        assert_eq!(next.updated_at, writer.entry_updated_at(id).unwrap());

        drop(reader);
        drop(writer);
    }

    /// The preview material and the concave counts belong to the same snapshot as the
    /// record: a write that commits after the record was read reaches neither. Fails when
    /// either is read outside the transaction.
    #[test]
    fn a_write_between_the_reads_reaches_neither_material_nor_concave_counts() {
        let path = temp_db_path("design_snapshot_parts");
        let path_str = path.to_str().unwrap();
        let writer = Database::new(Some(path_str)).expect("create");
        let detail = |tiers, facets| FacetingDiagramDetail {
            concave_tiers: tiers,
            concave_facets: facets,
            ..Default::default()
        };
        let write = |title: &str, tiers, facets, material: &str| {
            let id = writer
                .save_design(&entry(title), &detail(tiers, facets), "local-import")
                .expect("save");
            writer
                .set_preview_material(
                    id,
                    material,
                    None,
                    crate::model::preview::PreviewMaterialSource::DesignFile,
                )
                .expect("material");
            id
        };
        let id = write("Before", 1, 4, "Quartz");

        let reader = Database::open_read_only(path_str).expect("read-only");
        let snapshot = reader
            .read_design_snapshot_with(id, || {
                write("After", 2, 8, "Ruby");
            })
            .expect("snapshot")
            .expect("the design exists");

        assert_eq!(snapshot.preview_material.as_deref(), Some("Quartz"));
        assert_eq!(snapshot.concave_counts, (1, 4));
        let next = reader.read_design_snapshot(id).unwrap().unwrap();
        assert_eq!(next.preview_material.as_deref(), Some("Ruby"));
        assert_eq!(next.concave_counts, (2, 8));
    }

    /// A revision stamp that cannot be read is an error, never a token made of nothing.
    #[test]
    fn a_design_whose_stamp_cannot_be_read_is_an_error_not_a_token() {
        let db = Database::new(Some(":memory:")).expect("create");
        let id = db
            .save_design(
                &entry("Stamped"),
                &FacetingDiagramDetail::default(),
                "local-import",
            )
            .expect("save");
        assert!(db.read_design_snapshot(id).expect("readable").is_some());
        db.conn
            .execute_batch("UPDATE diagram_entries SET updated_at = x'C328'")
            .unwrap();

        assert!(db.read_design_snapshot(id).is_err());
        assert!(db.conn.is_autocommit(), "the read transaction is over");
    }

    /// An unknown id is `None` and leaves no transaction open.
    #[test]
    fn a_snapshot_of_an_unknown_design_is_none_and_ends_its_transaction() {
        let db = Database::new(Some(":memory:")).expect("create");
        assert!(db.read_design_snapshot(77).unwrap().is_none());
        assert!(db.conn.is_autocommit());
    }

    /// A caller that holds a transaction gets the snapshot of that one, and the call leaves its
    /// transaction open.
    #[test]
    fn a_snapshot_inside_a_callers_transaction_reads_that_transaction() {
        let db = Database::new(Some(":memory:")).expect("create");
        let id = db
            .save_design(
                &entry("Held"),
                &FacetingDiagramDetail::default(),
                "local-import",
            )
            .expect("save");
        db.conn.execute_batch("BEGIN DEFERRED").unwrap();
        let snapshot = db.read_design_snapshot(id).unwrap().unwrap();
        assert_eq!(snapshot.meta.title, "Held");
        assert!(
            !db.conn.is_autocommit(),
            "the caller's transaction is still open"
        );
        db.conn.execute_batch("ROLLBACK").unwrap();
    }
}
