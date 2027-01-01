//! A scan lists designs or says what it could not read, never both.

use super::{
    tests::{PREVIEW, entry, store_preview},
    *,
};
use crate::bridge::preview_render::{FingerprintMaterial, cache_fingerprint};
use pleochroma_vault::model::frosting::StoredTierFrosting;

/// The preview scan as these tests call it, with `unread` handed in.
fn scan_with(
    db: &Database,
    machine: Option<&FacetingMachine>,
    unread: Unread,
) -> Result<Vec<i64>, Unread> {
    outdated_ids_with_effects(
        db,
        StoredMaterials::empty(),
        unread,
        machine,
        |state, frosting, axis, _, _| {
            cache_fingerprint(
                PREVIEW,
                FingerprintMaterial::from_state(state)
                    .with_frosting(frosting)
                    .with_axis(axis),
            )
        },
        |db, key| db.entry_ids_missing_previews_with(key),
    )
}

/// A file-backed library with one design.
fn file_library() -> (tempfile::TempDir, std::path::PathBuf, Database, i64) {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().join("vault.sqlite");
    let db = Database::new(Some(path.to_str().expect("a UTF-8 path"))).expect("opens");
    let id = entry(&db, "scanned");
    (dir, path, db, id)
}

/// Replaces each of `tables` by one no listing can read, then runs `sql`.
fn damage(path: &std::path::Path, tables: &[&str], sql: &str) {
    let second = rusqlite::Connection::open(path).expect("a second connection opens");
    for table in tables {
        second
            .execute_batch(&format!(
                "DROP TABLE {table}; CREATE TABLE {table} (entry_id INTEGER);"
            ))
            .expect("the table is replaced");
    }
    second.execute_batch(sql).expect("the statement runs");
}

#[test]
fn a_scan_with_an_unreadable_side_table_lists_nothing_and_does_not_query() {
    let (_dir, path, db, id) = file_library();
    let rows = [StoredTierFrosting::whole(1)];
    db.set_diagram_frosting(id, &rows).expect("frosting stores");
    store_preview(
        &db,
        id,
        stored_frosting_hash(&db, id).expect("the frosting reads"),
    );
    let queries = std::cell::Cell::new(0);
    let run = || {
        outdated_ids_with_effects(
            &db,
            StoredMaterials::empty(),
            Unread::default(),
            None,
            |state, frosting, axis, _, _| {
                cache_fingerprint(
                    PREVIEW,
                    FingerprintMaterial::from_state(state)
                        .with_frosting(frosting)
                        .with_axis(axis),
                )
            },
            |db, key| {
                queries.set(queries.get() + 1);
                db.entry_ids_missing_previews_with(key)
            },
        )
    };
    assert_eq!(run(), Ok(Vec::new()));
    assert_eq!(queries.get(), 1);

    damage(&path, &["diagram_frosting"], "");
    queries.set(0);
    let line = run()
        .expect_err("the frosting cannot be read")
        .summary_line("previews");
    assert!(line.contains("the frosting could not be read"), "{line}");
    assert!(
        line.contains("could not read everything and listed nothing"),
        "{line}"
    );
    assert_eq!(queries.get(), 0);
}

#[test]
fn every_unreadable_table_is_named_in_one_line() {
    let machine = FacetingMachine::default();
    let line_of = |tables: &[&str], sql: &str, unread: Unread| {
        let (_dir, path, db, _) = file_library();
        damage(&path, tables, sql);
        scan_with(&db, Some(&machine), unread)
            .expect_err("the scan cannot read everything")
            .summary_line("previews")
    };
    for (table, expected) in [
        ("diagram_frosting", "the frosting could not be read"),
        ("diagram_preview_axes", "the crystal axes could not be read"),
        (
            "diagram_surface_finish",
            "the surface finishes could not be read",
        ),
        (
            "diagram_inclusion_effects",
            "the inclusion effects could not be read",
        ),
        ("diagram_previews", "the skipped designs could not be read"),
    ] {
        let line = line_of(&[table], "", Unread::default());
        assert!(line.contains(expected), "{table}: {line}");
    }
    let line = line_of(
        &[],
        "UPDATE diagram_entries SET material_override_hash = 'x'",
        Unread::default(),
    );
    assert!(
        line.contains("the material overrides could not be read"),
        "{line}"
    );
    let line = line_of(
        &["diagram_frosting", "diagram_preview_axes"],
        "",
        Unread::default(),
    );
    let frosting = line.find("the frosting could not be read");
    let axes = line.find("; the crystal axes could not be read");
    assert!(frosting.is_some() && frosting < axes, "{line}");
    let handed_in = "the custom materials could not be read: x";
    let line = line_of(&[], "", Unread::of(handed_in));
    assert!(line.contains(handed_in), "{line}");

    let (_dir, path, db, _) = file_library();
    damage(&path, &["diagram_surface_finish"], "");
    assert!(scan_with(&db, None, Unread::default()).is_ok());
}

#[test]
fn a_query_that_fails_is_a_reason_too() {
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    let unread = outdated_ids_with_effects(
        &db,
        StoredMaterials::empty(),
        Unread::default(),
        None,
        |_, _, _, _, _| String::new(),
        |_, _| Err(anyhow::anyhow!("disk I/O error")),
    )
    .expect_err("the query fails");
    assert_eq!(
        unread.summary_line("previews"),
        "The library scan for previews could not read everything and listed nothing: the \
         stored results could not be listed: disk I/O error."
    );
}

#[test]
fn a_library_that_cannot_be_opened_is_a_reason() {
    let gone = read_or_say(
        &ScanDb::Shared(std::sync::Weak::new()),
        |_| -> Result<Vec<i64>, Unread> { panic!("no database") },
    );
    assert_eq!(gone, Err(Unread::of("the library could not be read")));
    let db = std::sync::Arc::new(std::sync::Mutex::new(
        Database::new(Some(":memory:")).expect("in-memory database opens"),
    ));
    let there = read_or_say(&ScanDb::Shared(std::sync::Arc::downgrade(&db)), |_| {
        Ok(vec![3])
    });
    assert_eq!(there, Ok(vec![3]));
}
