//! The blob-columns-last rebuild, driven through `migrate_blob_columns_last` itself: the check
//! that refuses to commit a rebuild that lost child rows must be called by the rebuild, not only
//! be right when called by a test.

use super::super::*;
use crate::model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry};

/// A library with one design that has one angle row and one attached file, and whose
/// `diagram_details` is put back in the old column order (`diagram_image_data` second), so that
/// `migrate_blob_columns_last` has a rebuild to do. The old table keeps its integer primary key,
/// which the children reference; its other columns are plain.
fn library_with_blob_first_details() -> Database {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Rebuilt".to_string(),
                url: "local://rebuilt.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("save entry");
    db.save_diagram_detail(
        &FacetingDiagramDetail {
            diagram_image_data: Some(vec![1, 2, 3]),
            angle_settings_table: vec![crate::model::angle::AngleSetting {
                facet: "P1".to_string(),
                angle: "41".to_string(),
                index: "0".to_string(),
                ..Default::default()
            }],
            attached_files: vec![crate::model::file::AttachedFile {
                name: "rebuilt.asc".to_string(),
                url: String::new(),
                content: vec![4, 5, 6],
            }],
            ..FacetingDiagramDetail::default()
        },
        entry_id,
    )
    .expect("save detail");

    let names = Database::column_names(&db.conn, "diagram_details").expect("the columns");
    let mut order: Vec<String> = names
        .into_iter()
        .filter(|name| name != "diagram_image_data")
        .collect();
    order.insert(1, "diagram_image_data".to_string());
    let list = order.join(", ");
    let definitions = order
        .iter()
        .map(|name| {
            if name == "id" {
                "id INTEGER PRIMARY KEY".to_string()
            } else {
                name.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    db.conn
        .execute_batch(&format!(
            "PRAGMA foreign_keys = OFF;
             CREATE TABLE details_blob_first ({definitions});
             INSERT INTO details_blob_first ({list}) SELECT {list} FROM diagram_details;
             DROP TABLE diagram_details;
             ALTER TABLE details_blob_first RENAME TO diagram_details;
             PRAGMA foreign_keys = ON;"
        ))
        .expect("put the blob first");
    assert!(
        position_of_image(&db) < 2,
        "the setup has the blob in front of the other columns"
    );
    db
}

/// The physical position of `diagram_image_data` in `diagram_details`.
fn position_of_image(db: &Database) -> usize {
    Database::column_names(&db.conn, "diagram_details")
        .expect("the columns")
        .iter()
        .position(|name| name == "diagram_image_data")
        .expect("the column exists")
}

/// The numbers of rows in the three tables the rebuild must not change, read by name from the
/// main database.
fn rows(db: &Database) -> (i64, i64, i64) {
    db.conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM main.diagram_details),
                    (SELECT COUNT(*) FROM main.angle_settings),
                    (SELECT COUNT(*) FROM main.attached_files)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("count the rows")
}

/// `migrate_blob_columns_last` compares the child row counts taken before and after the
/// rebuild and refuses to commit when they differ. The control rebuilds the same setup and
/// commits. In the second library a temporary view shadows `angle_settings` and shows its rows
/// only while the image column is still in front, so the count taken after the rebuild is lower
/// than the one before, as it would be after a rebuild that lost the rows: the migration must fail,
/// leave the old table and every row in place, and switch the foreign keys back on. Removing the
/// call of `require_same_child_row_counts` makes the second half fail.
#[test]
fn the_rebuild_is_refused_when_the_child_row_counts_change_during_it() {
    let control = library_with_blob_first_details();
    control
        .migrate_blob_columns_last()
        .expect("the setup rebuilds without the shadow");
    assert_eq!(
        position_of_image(&control),
        Database::column_names(&control.conn, "diagram_details")
            .unwrap()
            .len()
            - 1,
        "the control rebuild put the image column last"
    );
    assert_eq!(rows(&control), (1, 1, 1));

    let db = library_with_blob_first_details();
    // SQLite re-parses every index of the schema after each rename and refuses
    // an index whose table name now resolves to the shadowing view ("views may not be
    // indexed"), before the child-count check is reached. The two indexes of `angle_settings`
    // go first, so that the shadow changes only the count, as this test means it to.
    db.conn
        .execute_batch(
            "DROP INDEX main.idx_angle_settings_detail_id;
             DROP INDEX main.idx_angle_settings_detail_notes;",
        )
        .expect("drop the indexes of the shadowed table");
    db.conn
        .execute_batch(
            "CREATE TEMP VIEW angle_settings AS
                 SELECT * FROM main.angle_settings
                 WHERE (SELECT cid FROM pragma_table_info('diagram_details')
                        WHERE name = 'diagram_image_data') < 10;",
        )
        .expect("shadow the angle table");
    let error = db
        .migrate_blob_columns_last()
        .expect_err("a rebuild whose child counts changed must not commit");
    assert!(
        error.to_string().contains("child row counts"),
        "the refusal is the child-count check: {error:#}"
    );
    assert!(
        position_of_image(&db) < 2,
        "the old table is still in place after the refusal"
    );
    assert_eq!(rows(&db), (1, 1, 1), "every row survived the rollback");
    let enforced: i64 = db
        .conn
        .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
        .unwrap();
    assert_eq!(enforced, 1, "foreign keys are enforced again");
}
