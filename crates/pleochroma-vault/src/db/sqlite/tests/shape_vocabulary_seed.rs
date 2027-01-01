//! The shape vocabulary seed writes only what is missing.

use super::{super::*, fixtures::temp_db_path};

/// A vocabulary that already holds every name is not written to, so opening it needs no write
/// lock: another process (or a read-only medium) cannot make the open fail. A deleted name is
/// seeded again, with its place in the list.
#[test]
fn shape_vocabulary_seed_writes_only_what_is_missing() {
    let path = temp_db_path("shape_vocab_missing_only");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create fresh db");

    let other = Connection::open(&path).unwrap();
    other.execute_batch("BEGIN IMMEDIATE;").unwrap();
    db.conn.busy_timeout(std::time::Duration::ZERO).unwrap();
    db.migrate_shape_vocabulary()
        .expect("a complete vocabulary needs no write lock");
    other.execute_batch("ROLLBACK;").unwrap();
    drop(other);

    db.conn
        .execute("DELETE FROM shape_vocabulary WHERE name = 'Oval'", [])
        .unwrap();
    db.migrate_shape_vocabulary()
        .expect("seed the missing name");
    let (count, order): (i64, i64) = db
        .conn
        .query_row(
            "SELECT COUNT(*), MAX(CASE WHEN name = 'Oval' THEN sort_order END)
             FROM shape_vocabulary",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        count,
        i64::try_from(DEFAULT_SHAPES.len()).expect("a short seed list")
    );
    let oval = DEFAULT_SHAPES
        .iter()
        .position(|shape| *shape == "Oval")
        .expect("Oval is a default shape");
    assert_eq!(order, i64::try_from(oval).unwrap());

    drop(db);
}

/// Opening a library that is already complete writes nothing, so it needs no write lock.
/// Another connection holds the write lock while the library is opened with the 5 s busy timeout
/// of [`Database::new`]: any step that begins a write transaction on every open (the design-file
/// side-table passes and the inclusion-effects text pass did) fails the open here.
#[test]
fn opening_a_complete_library_takes_no_write_lock() {
    let path = temp_db_path("open_complete_no_write_lock");
    drop(Database::new(Some(path.to_str().unwrap())).expect("create the library"));

    let holder = Connection::open(&path).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE;").unwrap();
    let reopened = Database::new(Some(path.to_str().unwrap()));
    holder.execute_batch("ROLLBACK;").unwrap();
    drop(holder);

    let db = reopened.expect("a complete library opens while another connection holds the lock");
    assert_eq!(db.get_total_count().unwrap(), 0);
    drop(db);
}
