use super::{
    BUSY_TIMEOUT, VaultChanged, VaultIdentity, VaultWriter, WRITER_GENERATION, check_table,
    check_vault, patience,
};
use crate::gui::window_thread;
use pleochroma_vault::{
    db::sqlite::Database,
    local::LOCAL_SOURCE_ID,
    model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry},
};
use rusqlite::Connection;
use std::{sync::mpsc::sync_channel, thread, time::Duration};

/// A library file in a folder of its own.
fn library() -> (tempfile::TempDir, Database) {
    let directory = tempfile::tempdir().expect("a temporary folder");
    let path = directory.path().join("wait.db");
    let db = Database::new(path.to_str()).expect("a library");
    (directory, db)
}

/// The wait of `conn` in milliseconds.
fn wait(conn: &Connection) -> i64 {
    conn.query_row("PRAGMA busy_timeout", [], |row| row.get(0))
        .unwrap()
}

/// A second connection that holds the write lock of the library of `db`.
fn other_writer(db: &Database) -> Connection {
    let other = Connection::open(db.path().expect("a file")).expect("a second connection");
    other.execute_batch("BEGIN IMMEDIATE;").expect("locks");
    other
}

#[test]
fn a_writer_waits_on_a_worker_and_never_on_the_window_thread() {
    assert_eq!(patience(true), Duration::ZERO);
    assert_eq!(patience(false), BUSY_TIMEOUT);

    let (_directory, db) = library();
    let (mut writer, db, first) = thread::spawn(move || {
        let mut writer = VaultWriter::bind(&db).unwrap();
        let bound = wait(&writer.connection);
        let written = writer.write(&db, |tx| Ok(wait(tx))).unwrap();
        (writer, db, (bound, written))
    })
    .join()
    .expect("the worker ends");
    assert_eq!(first, (5000, 5000));

    let second = thread::spawn(move || {
        window_thread::mark();
        let read = writer.read(&db, |conn| Ok(wait(conn))).unwrap();
        let written = writer.write(&db, |tx| Ok(wait(tx))).unwrap();
        let bound = wait(&VaultWriter::bind(&db).unwrap().connection);
        (read, written, bound)
    })
    .join()
    .expect("the window thread ends");
    assert_eq!(second, (0, 0, 0));
}

#[test]
fn a_replaced_library_is_told_from_an_unreadable_one() {
    const CHANGED: &str = "The library changed. Restart the program and try again";
    let (_directory_a, db_a) = library();
    let (_directory_b, db_b) = library();
    let mut writer = VaultWriter::bind(&db_a).unwrap();

    let read_other = writer.read(&db_b, |_| Ok(())).expect_err("another library");
    let on_write = writer.write(&db_b, |_| Ok(())).expect_err("another library");
    let failed = writer
        .read(&db_a, |_| -> anyhow::Result<()> { anyhow::bail!("boom") })
        .expect_err("the read fails");
    Connection::open(db_a.path().expect("a file"))
        .expect("a second connection")
        .execute_batch("PRAGMA user_version = 999;")
        .expect("raises the stamp");
    let stamped = writer.read(&db_a, |_| Ok(())).expect_err("another stamp");

    assert!(read_other.is::<VaultChanged>(), "{read_other:#}");
    assert!(on_write.is::<VaultChanged>(), "{on_write:#}");
    assert!(!failed.is::<VaultChanged>(), "{failed:#}");
    assert!(stamped.is::<VaultChanged>(), "{stamped:#}");
    assert_eq!(read_other.to_string(), CHANGED);
    assert_eq!(on_write.to_string(), CHANGED);
}

#[test]
fn library_refusals_speak_of_the_library() {
    const TABLE: &str = "CREATE TABLE notes (x)";
    const CANNOT: &str = "This version of the program cannot edit the library table notes";
    let conn = Connection::open_in_memory().expect("a connection");
    conn.execute_batch(&format!(
        "{TABLE};
         PRAGMA user_version = 7;
         CREATE TABLE library_writer (id INTEGER PRIMARY KEY, min_generation INTEGER);
         INSERT INTO library_writer VALUES (1, {WRITER_GENERATION});"
    ))
    .expect("the tables");
    let text = |result: anyhow::Result<()>| result.expect_err("refused").to_string();

    check_table(&conn, "notes", TABLE).expect("the table as expected");
    check_vault(&conn, 7).expect("the library as expected");
    assert_eq!(
        text(check_table(&conn, "nothing", TABLE)),
        "The library table nothing could not be checked"
    );
    assert_eq!(
        text(check_table(&conn, "notes", "CREATE TABLE notes (y)")),
        CANNOT
    );
    conn.execute_batch("CREATE TRIGGER t AFTER DELETE ON notes BEGIN SELECT 1; END;")
        .expect("a trigger");
    assert_eq!(text(check_table(&conn, "notes", TABLE)), CANNOT);
    assert_eq!(
        text(check_vault(&conn, 8)),
        "The library changed. Restart the program and try again"
    );
    conn.execute_batch("UPDATE library_writer SET min_generation = min_generation + 1;")
        .expect("another generation");
    assert_eq!(
        text(check_vault(&conn, 7)),
        "This version of the program cannot edit this library format"
    );
}

#[test]
fn the_writer_speaks_of_a_library() {
    const CHANGED: &str = "The library changed. Restart the program and try again";
    const PLANS: &str = "saved_rough_plans";
    const CANNOT: &str =
        "This version of the program cannot edit the library table saved_rough_plans";
    let text = |result: anyhow::Result<()>| result.expect_err("refused").to_string();

    let memory = Database::new(Some(":memory:")).expect("a library");
    let Err(unbound) = VaultWriter::bind(&memory) else {
        panic!("a library without a file is not bound");
    };
    assert_eq!(
        unbound.to_string(),
        "The library is a temporary one that is not stored in a file, so it cannot be edited"
    );

    let (_directory, db) = library();
    let (_directory_b, other_db) = library();
    let mut writer = VaultWriter::bind(&db).unwrap();
    assert_eq!(text(writer.write(&other_db, |_| Ok(()))), CHANGED);
    assert_eq!(text(writer.read(&other_db, |_| Ok(()))), CHANGED);

    let second = Connection::open(db.path().expect("a file")).expect("a second connection");
    assert!(
        text(check_table(&second, "nope", "x"))
            .starts_with("The library table nope could not be checked")
    );
    let right: String = second
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = ?1",
            [PLANS],
            |row| row.get(0),
        )
        .expect("the table of the plans");
    check_table(&second, PLANS, &right).expect("the table as expected");
    assert_eq!(
        text(check_table(
            &second,
            PLANS,
            "CREATE TABLE saved_rough_plans (x)"
        )),
        CANNOT
    );
    second
        .execute_batch(
            "CREATE TRIGGER t AFTER DELETE ON saved_rough_plans BEGIN SELECT 1; END;",
        )
        .expect("a trigger");
    assert_eq!(text(check_table(&second, PLANS, &right)), CANNOT);

    second
        .execute_batch("UPDATE library_writer SET min_generation = min_generation + 1;")
        .expect("another generation");
    assert_eq!(
        text(writer.write(&db, |_| Ok(()))),
        "This version of the program cannot edit this library format"
    );

    let (_directory_c, locked) = library();
    thread::spawn(move || {
        window_thread::mark();
        let mut writer = VaultWriter::bind(&locked).unwrap();
        let _other = other_writer(&locked);
        let error = writer
            .write(&locked, |_| Ok(()))
            .expect_err("another program writes");
        assert_eq!(
            error.to_string(),
            "The library could not be locked for editing"
        );
    })
    .join()
    .expect("the window thread ends");
}

#[test]
fn the_identity_of_a_library_is_the_same_from_both_ways() {
    let (_directory_a, a) = library();
    let (_directory_b, b) = library();
    let of_a = VaultIdentity::of(&a).expect("a file");
    assert_eq!(*of_a, *VaultWriter::bind(&a).unwrap().identity());
    assert_ne!(*of_a, *VaultIdentity::of(&b).expect("another file"));
    let memory = Database::new(Some(":memory:")).expect("a library");
    let error = VaultIdentity::of(&memory).expect_err("no file");
    assert_eq!(
        error.to_string(),
        "The library is a temporary one that is not stored in a file, so it cannot be edited"
    );
}

#[test]
fn an_edit_lands_when_the_other_writer_lets_go() {
    let (_directory, db) = library();
    let entry = FacetingDiagramEntry {
        title: "Old".to_owned(),
        url: "local://old.asc".to_owned(),
        design_id: String::new(),
    };
    let id = db
        .save_diagram_entry(&entry, LOCAL_SOURCE_ID)
        .expect("an entry");
    db.save_diagram_detail(&FacetingDiagramDetail::default(), id)
        .expect("a detail");
    // The first bind of a library writes its stamp, so it is written before the other writer
    // takes the lock. The program does so when the window opens its library.
    db.library_stamp().expect("a stamp");
    let other = other_writer(&db);
    let (bound, is_bound) = sync_channel(0);
    let worker = thread::spawn(move || {
        let mut writer = VaultWriter::bind(&db).unwrap();
        bound.send(()).expect("the test waits");
        let changed = writer.write(&db, |tx| {
            Ok(tx.execute(
                "UPDATE diagram_details SET shape = 'Oval' WHERE entry_id = ?1",
                [id],
            )?)
        });
        (changed.map_err(|error| format!("{error:#}")), db)
    });
    is_bound.recv().expect("the worker is bound");
    other.execute_batch("COMMIT;").expect("lets go");
    let (changed, db) = worker.join().expect("the worker ends");
    assert_eq!(changed, Ok(1));
    let shape: String = Connection::open(db.path().expect("a file"))
        .expect("a connection")
        .query_row(
            "SELECT shape FROM diagram_details WHERE entry_id = ?1",
            [id],
            |row| row.get(0),
        )
        .expect("the stored shape");
    assert_eq!(shape, "Oval");
}

#[test]
fn the_window_thread_is_refused_at_once() {
    let (_directory, db) = library();
    thread::spawn(move || {
        window_thread::mark();
        let mut writer = VaultWriter::bind(&db).unwrap();
        let other = other_writer(&db);
        let error = writer
            .write(&db, |_| Ok(()))
            .expect_err("another program writes");
        assert!(
            format!("{error:#}").contains("could not be locked for editing"),
            "{error:#}"
        );
        other.execute_batch("ROLLBACK;").expect("lets go");
        writer.write(&db, |_| Ok(())).expect("the same write");
    })
    .join()
    .expect("the window thread ends");
}
