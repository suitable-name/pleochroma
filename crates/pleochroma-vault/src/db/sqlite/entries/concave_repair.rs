//! The one-time repair of designs that are stored without the concave tiers of their design file.
//!
//! The tool rows of a concave tier are worded by the app, which owns the geometry, so the caller
//! hands that step in and this module stores its answer. The design itself does not change: no
//! `updated_at` moves and no cache is touched.

use super::Database;
use crate::model::{detail::FacetingDiagramDetail, file::AttachedFile};
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use tracing::{info, warn};

/// The name of this repair in `library_repairs`.
const REPAIR_NAME: &str = "concave_tiers_of_design_files";

/// Reads the concave tiers of a detail's design file into its angle table and counts.
pub type ConcaveRows<'a> = &'a dyn Fn(&mut FacetingDiagramDetail) -> Result<(), String>;

/// `(entry_id, detail_id)` of the designs without concave tiers whose stored design file
/// mentions them (a false positive costs one parse), by ascending entry.
fn candidates(conn: &Connection) -> Result<Vec<(i64, i64)>> {
    let mut stmt = conn
        .prepare(
            "SELECT dd.entry_id, dd.id FROM diagram_details dd
             WHERE COALESCE(dd.concave_tiers, 0) = 0
               AND EXISTS (SELECT 1 FROM attached_files af
                           WHERE af.detail_id = dd.id
                             AND lower(af.name) LIKE '%.psdd'
                             AND instr(CAST(af.content AS TEXT), 'concave_tiers') > 0)
             ORDER BY dd.entry_id",
        )
        .context("Failed to prepare the concave repair query")?;
    stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .context("Failed to run the concave repair query")?
        .collect::<rusqlite::Result<_>>()
        .context("Failed to read the concave repair query")
}

enum DesignFiles {
    Read(Vec<AttachedFile>),
    Damaged(rusqlite::Error),
}

/// Reads attachments in order. A query failure aborts the repair; a value that does not
/// decode is damage confined to this design.
fn design_files(conn: &Connection, detail_id: i64) -> Result<DesignFiles> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT name, url, CAST(content AS BLOB) FROM attached_files
             WHERE detail_id = ?1 AND lower(name) LIKE '%.psdd' ORDER BY id",
        )
        .context("Failed to prepare the design file query")?;
    let mut rows = stmt
        .query(params![detail_id])
        .context("Failed to run the design file query")?;
    let mut files = Vec::new();
    while let Some(row) = rows
        .next()
        .with_context(|| format!("Failed to read the design files of detail {detail_id}"))?
    {
        match read_design_file(row) {
            Ok(file) => files.push(file),
            Err(error) => return Ok(DesignFiles::Damaged(error)),
        }
    }
    Ok(DesignFiles::Read(files))
}

fn read_design_file(row: &rusqlite::Row<'_>) -> rusqlite::Result<AttachedFile> {
    Ok(AttachedFile {
        name: row.get(0)?,
        url: row.get(1)?,
        content: row.get(2)?,
    })
}

impl Database {
    /// Gives each design that was stored without the concave tiers of its design file its tool
    /// rows and counts, once per library. Returns the entries it changed.
    ///
    /// The repair is recorded in `library_repairs` in the same transaction as its work, and a
    /// later call returns before it takes the write lock or reads a file. A design that
    /// `rows_of` refuses, or with a damaged angle or attachment row, is logged and left as it is.
    ///
    /// # Errors
    ///
    /// Returns an error if the transaction cannot start or commit, or a read or write fails.
    /// Nothing is changed or recorded then.
    pub fn repair_concave_rows(&self, rows_of: ConcaveRows<'_>) -> Result<Vec<i64>> {
        if Self::repair_done(&self.conn, REPAIR_NAME)? {
            return Ok(Vec::new());
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the concave repair")?;
        // Read again under the lock: another process may have repaired the library meanwhile.
        if Self::repair_done(&tx, REPAIR_NAME)? {
            return Ok(Vec::new());
        }
        let mut changed = Vec::new();
        for (entry_id, detail_id) in candidates(&tx)? {
            if Self::add_concave_rows(&tx, entry_id, detail_id, rows_of)? {
                changed.push(entry_id);
            }
        }
        Self::mark_repair_done(&tx, REPAIR_NAME)?;
        tx.commit()
            .context("Failed to commit the concave repair")?;
        if !changed.is_empty() {
            info!(
                "{} designs now list the concave tiers of their design file",
                changed.len()
            );
        }
        Ok(changed)
    }

    /// Stores the tool rows and counts `rows_of` reads for `detail_id`; whether anything was
    /// written.
    fn add_concave_rows(
        conn: &Connection,
        entry_id: i64,
        detail_id: i64,
        rows_of: ConcaveRows<'_>,
    ) -> Result<bool> {
        let (angle_settings_table, damaged) =
            Self::read_angle_settings(conn, entry_id, detail_id)?;
        if !damaged.is_empty() {
            warn!("entry {entry_id}: the angle table has a damaged row and stays as it is");
            return Ok(false);
        }
        let attached_files = match design_files(conn, detail_id)? {
            DesignFiles::Read(files) => files,
            DesignFiles::Damaged(error) => {
                warn!("entry {entry_id}: a design attachment is damaged and stays as it is: {error}");
                return Ok(false);
            }
        };
        let mut detail = FacetingDiagramDetail {
            angle_settings_table,
            attached_files,
            ..FacetingDiagramDetail::default()
        };
        if let Err(error) = rows_of(&mut detail) {
            warn!("entry {entry_id}: {error}");
            return Ok(false);
        }
        if detail.concave_tiers == 0 {
            return Ok(false);
        }
        conn.execute(
            "DELETE FROM angle_settings WHERE detail_id = ?1 AND tool IS NOT NULL",
            params![detail_id],
        )
        .with_context(|| format!("Failed to delete the tool rows of detail {detail_id}"))?;
        detail.angle_settings_table.retain(|row| row.tool.is_some());
        Self::save_angle_settings(conn, detail_id, &detail.angle_settings_table)?;
        conn.execute(
            "UPDATE diagram_details SET concave_tiers = ?1, concave_facets = ?2 WHERE id = ?3",
            params![detail.concave_tiers, detail.concave_facets, detail_id],
        )
        .with_context(|| format!("Failed to count the concave tiers of detail {detail_id}"))?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::{Database, REPAIR_NAME, candidates};
    use crate::{
        db::sqlite::tests::fixtures::temp_db_path,
        model::{
            angle::AngleSetting, detail::FacetingDiagramDetail, entry::FacetingDiagramEntry,
            file::AttachedFile,
        },
    };
    use std::cell::RefCell;

    fn row(order_index: u32, facet: &str, tool: Option<&str>) -> AngleSetting {
        AngleSetting {
            order_index,
            facet: facet.to_owned(),
            angle: "41".to_owned(),
            index: "0".to_owned(),
            tool: tool.map(str::to_owned),
            ..AngleSetting::default()
        }
    }

    /// Stores a design with two flat rows, `concave_tiers` tiers and the design file `file`.
    fn store(db: &Database, name: &str, concave_tiers: u32, file: Option<&str>) -> i64 {
        let entry = FacetingDiagramEntry {
            title: name.to_owned(),
            url: format!("local://{name}.asc"),
            design_id: String::new(),
        };
        let detail = FacetingDiagramDetail {
            angle_settings_table: vec![row(0, "P1", None), row(1, "C1", None)],
            attached_files: file
                .map(|text| AttachedFile {
                    name: "ring.psdd".to_owned(),
                    url: String::new(),
                    content: text.as_bytes().to_vec(),
                })
                .into_iter()
                .collect(),
            concave_tiers,
            ..FacetingDiagramDetail::default()
        };
        db.save_design(&entry, &detail, "local-import")
            .expect("saves")
    }

    fn unmark(db: &Database) {
        Database::mark_repair_done(&db.conn, "another_repair").expect("the table");
        db.conn
            .execute(
                "DELETE FROM library_repairs WHERE name = ?1",
                [REPAIR_NAME],
            )
            .expect("unmarks");
    }

    /// Two tool rows and their counts, as the app's rule answers for a concave design file.
    fn grooves(detail: &mut FacetingDiagramDetail) {
        detail
            .angle_settings_table
            .push(row(2, "Groove", Some("CYL")));
        detail
            .angle_settings_table
            .push(row(3, "Scoop", Some("CYL")));
        detail.concave_tiers = 2;
        detail.concave_facets = 12;
    }

    fn table(db: &Database, id: i64) -> Vec<(String, Option<String>)> {
        db.get_diagram_full(id)
            .expect("reads")
            .expect("exists")
            .angle_settings
            .into_iter()
            .map(|row| (row.facet, row.tool))
            .collect()
    }

    #[test]
    fn a_design_stored_without_its_concave_tiers_gets_them_once() {
        let path = temp_db_path("concave_repair_once");
        let text = path.to_str().expect("UTF-8");
        let db = Database::new(Some(text)).expect("db");
        unmark(&db);
        let id = store(&db, "ring", 0, Some("[[concave_tiers]]\n"));
        let stamp = db.entry_updated_at(id).expect("stamp");
        assert!(
            db.save_preview_images(id, Some(&[1]), None, 5, "fp", stamp)
                .expect("picture")
        );
        let picture = db.get_preview_images(id).expect("picture");
        let calls = RefCell::new(0_u32);
        let rows_of = |detail: &mut FacetingDiagramDetail| -> Result<(), String> {
            *calls.borrow_mut() += 1;
            grooves(detail);
            Ok(())
        };

        assert_eq!(db.repair_concave_rows(&rows_of).expect("repairs"), [id]);
        assert_eq!(
            db.repair_concave_rows(&rows_of).expect("second"),
            [] as [i64; 0]
        );
        let second = Database::new(Some(text)).expect("second handle");
        assert_eq!(
            second.repair_concave_rows(&rows_of).expect("third"),
            [] as [i64; 0]
        );

        assert_eq!(*calls.borrow(), 1);
        let facets: Vec<String> = table(&db, id).into_iter().map(|(facet, _)| facet).collect();
        assert_eq!(facets, ["P1", "C1", "Groove", "Scoop"]);
        assert_eq!(db.entry_concave_tiers(id).expect("count"), 2);
        assert_eq!(db.entry_updated_at(id).expect("stamp"), stamp);
        assert_eq!(db.get_preview_images(id).expect("picture"), picture);
        assert!(Database::repair_done(&db.conn, REPAIR_NAME).expect("marker"));
    }

    #[test]
    fn a_repair_leaves_every_other_design_alone() {
        let path = temp_db_path("concave_repair_others");
        let db = Database::new(path.to_str()).expect("db");
        unmark(&db);
        let good = store(&db, "good", 0, Some("concave_tiers good"));
        let others = [
            store(&db, "bare", 0, None),
            store(&db, "flat", 0, Some("a flat design")),
            store(&db, "counted", 3, Some("concave_tiers counted")),
            store(&db, "none", 0, Some("concave_tiers none")),
            store(&db, "broken", 0, Some("concave_tiers broken")),
        ];
        let before: Vec<_> = others.iter().map(|&id| table(&db, id)).collect();
        let seen = RefCell::new(Vec::new());
        let rows_of = |detail: &mut FacetingDiagramDetail| -> Result<(), String> {
            let text = String::from_utf8_lossy(&detail.attached_files[0].content).into_owned();
            seen.borrow_mut().push(text.clone());
            if text.ends_with("broken") {
                return Err("the design file does not parse".into());
            }
            if text.ends_with("good") {
                grooves(detail);
            }
            Ok(())
        };

        assert_eq!(db.repair_concave_rows(&rows_of).expect("repairs"), [good]);

        assert_eq!(
            *seen.borrow(),
            [
                "concave_tiers good",
                "concave_tiers none",
                "concave_tiers broken"
            ]
        );
        let after: Vec<_> = others.iter().map(|&id| table(&db, id)).collect();
        assert_eq!(after, before);
        assert!(Database::repair_done(&db.conn, REPAIR_NAME).expect("marker"));
    }

    #[test]
    fn a_repair_whose_statement_fails_changes_and_records_nothing() {
        let path = temp_db_path("concave_repair_refused");
        let db = Database::new(path.to_str()).expect("db");
        unmark(&db);
        let id = store(&db, "ring", 0, Some("concave_tiers"));
        let before = table(&db, id);
        db.conn
            .execute_batch(
                "CREATE TRIGGER refuse_rows BEFORE INSERT ON angle_settings
                 BEGIN SELECT RAISE(ABORT, 'refused'); END",
            )
            .expect("trigger");

        let answer = db.repair_concave_rows(&|detail| {
            grooves(detail);
            Ok(())
        });

        assert!(answer.is_err());
        assert_eq!(table(&db, id), before);
        assert_eq!(db.entry_concave_tiers(id).expect("count"), 0);
        assert!(!Database::repair_done(&db.conn, REPAIR_NAME).expect("marker"));
    }

    #[test]
    fn a_damaged_attachment_does_not_stop_the_repair_of_other_designs() {
        for damage in [
            "UPDATE attached_files SET url = x'ff' WHERE detail_id = ?1",
            // Leave the suffix intact so this invalid text still meets the candidate query.
            "UPDATE attached_files SET name = CAST(x'ff2e70736464' AS TEXT) WHERE detail_id = ?1",
        ] {
            let db = Database::new(Some(":memory:")).expect("db");
            unmark(&db);
            let broken = store(&db, "bad", 0, Some("concave_tiers bad"));
            let good = store(&db, "good", 0, Some("concave_tiers good"));
            let before = table(&db, broken);
            let list = candidates(&db.conn).expect("both designs are candidates");
            let [(bad_id, detail_id), (good_id, _)] = list.as_slice() else {
                panic!("expected two candidates: {list:?}");
            };
            assert_eq!((*bad_id, *good_id), (broken, good));
            assert_eq!(db.conn.execute(damage, [*detail_id]).expect("damage"), 1);
            assert_eq!(candidates(&db.conn).expect("still two candidates"), list);
            let attachment = || -> (String, String, String) {
                db.conn
                    .query_row(
                        "SELECT hex(name), hex(url), hex(content) FROM attached_files WHERE detail_id = ?1",
                        [*detail_id],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .expect("raw attachment bytes")
            };
            let damaged_attachment = attachment();

            let calls = RefCell::new(Vec::new());
            let rows_of = |detail: &mut FacetingDiagramDetail| {
                calls.borrow_mut().push(detail.attached_files[0].content.clone());
                grooves(detail);
                Ok(())
            };
            assert_eq!(db.repair_concave_rows(&rows_of).expect("repairs"), [good]);
            assert_eq!(*calls.borrow(), [b"concave_tiers good".to_vec()]);
            assert_eq!(db.entry_concave_tiers(broken).expect("count"), 0);
            let (rows, damaged) =
                Database::read_angle_settings(&db.conn, broken, *detail_id).unwrap();
            assert_eq!(damaged, [] as [crate::model::damaged::DamagedRow; 0]);
            let held: Vec<_> = rows.into_iter().map(|row| (row.facet, row.tool)).collect();
            assert_eq!(held, before);
            assert_eq!(attachment(), damaged_attachment);
            assert_eq!(db.entry_concave_tiers(good).expect("count"), 2);
            let names: Vec<_> = table(&db, good).into_iter().map(|(facet, _)| facet).collect();
            assert_eq!(names, ["P1", "C1", "Groove", "Scoop"]);
            assert!(Database::repair_done(&db.conn, REPAIR_NAME).expect("marker"));
            assert_eq!(
                db.repair_concave_rows(&rows_of).expect("second run"),
                [] as [i64; 0]
            );
            assert_eq!(calls.borrow().len(), 1);
        }
    }

    #[test]
    fn a_missing_attachment_table_stops_the_repair_without_a_marker() {
        let db = Database::new(Some(":memory:")).expect("db");
        unmark(&db);
        let id = store(&db, "good", 0, Some("concave_tiers good"));
        db.conn
            .execute_batch("DROP TABLE attached_files;")
            .expect("remove attachments table");
        let answer = db.repair_concave_rows(&|_| panic!("missing schema stops the repair"));
        assert!(answer.is_err());
        assert_eq!(db.entry_concave_tiers(id).expect("count"), 0);
        assert!(!Database::repair_done(&db.conn, REPAIR_NAME).expect("marker"));
    }

    #[test]
    fn a_design_with_a_damaged_angle_row_is_left_as_it_is() {
        let path = temp_db_path("concave_repair_damaged");
        let db = Database::new(path.to_str()).expect("db");
        unmark(&db);
        let id = store(&db, "ring", 0, Some("concave_tiers"));
        db.conn
            .execute(
                "UPDATE angle_settings SET angle = x'00ff' WHERE order_idx = 1",
                [],
            )
            .expect("damages a row");
        let calls = RefCell::new(0_u32);

        let changed = db
            .repair_concave_rows(&|detail| {
                *calls.borrow_mut() += 1;
                grooves(detail);
                Ok(())
            })
            .expect("repairs");

        assert_eq!(changed, [] as [i64; 0]);
        assert_eq!(*calls.borrow(), 0);
        assert_eq!(db.entry_concave_tiers(id).expect("count"), 0);
    }
}
