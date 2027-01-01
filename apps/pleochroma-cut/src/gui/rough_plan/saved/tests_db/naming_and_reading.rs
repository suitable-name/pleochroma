//! Names stay unique on import and rename, and a plan is read while another program writes.

use super::{TestVault, library, load_saved, store_plan_text};
use crate::gui::rough_plan::saved::{
    fixtures::{plain_block, sample_layout, write},
    format::parse_and_validate_plan,
    open::prepare_open,
    read_library,
    save::{prepare_save, snapshot, write_plan},
    store::{self, RenameRefusal},
    tests_replace::fresh_session,
    transfer::{export_text, import_text},
};
use rusqlite::Connection;

/// The stored name of plan `id` and the name inside its payload agree.
fn stored_name(db: &TestVault, id: i64) -> String {
    let stored = load_saved(db, id).expect("stored");
    let inside = parse_and_validate_plan(&stored.payload)
        .expect("a plan")
        .name;
    assert_eq!(inside, stored.name);
    stored.name
}

#[test]
fn a_second_plan_of_a_name_is_imported_with_a_number() {
    let db = library();
    let text = write(&plain_block(), &[sample_layout()]);
    let nameless = text.replacen("name = \"Test plan\"", "name = \"  \"", 1);
    assert_ne!(nameless, text);
    let rows = [
        (&text, "Test plan"),
        (&text, "Test plan (2)"),
        (&text, "Test plan (3)"),
        (&nameless, "Imported rough plan"),
        (&nameless, "Imported rough plan (2)"),
    ];
    for (file, expected) in rows {
        let opened = import_text(&db, "a.psrd", file).expect("imported");
        assert_eq!(opened.name, expected);
        assert_eq!(stored_name(&db, opened.plan_id), expected);
    }
    assert_eq!(store::list_saved(&db).expect("listed").len(), 5);
}

#[test]
fn a_rename_to_a_taken_name_is_refused_and_names_a_free_one() {
    let db = library();
    let text = write(&plain_block(), &[]);
    let a = store_plan_text(&db, "A", &text);
    let b = store_plan_text(&db, "B", &text);
    let rows = || {
        (
            load_saved(&db, a).expect("A"),
            load_saved(&db, b).expect("B"),
        )
    };
    let before = rows();

    assert_eq!(
        store::rename_saved(&db, b, "A"),
        Err(RenameRefusal::Taken(
            "Another saved plan is called \"A\". Type another name, for example \"A (2)\".".into()
        ))
    );
    assert_eq!(rows(), before);
    assert_eq!(store::rename_saved(&db, b, "B"), Ok(()));
    let before = rows();
    assert_eq!(
        store::rename_saved(&db, 99, "C"),
        Err(RenameRefusal::Gone(
            "Saved rough plan #99 no longer exists.".into()
        ))
    );
    let long = store::rename_saved(&db, b, &"é".repeat(201)).expect_err("too long");
    assert!(
        matches!(&long, RenameRefusal::Failed(text) if text.contains("longer than 200")),
        "{long:?}"
    );
    store_plan_text(&db, "A (2)", &text);
    let taken = store::rename_saved(&db, b, "A").expect_err("taken");
    assert!(
        matches!(taken, RenameRefusal::Taken(_))
            && taken.sentence().ends_with("for example \"A (3)\"."),
        "{taken:?}"
    );
    assert_eq!(rows(), before);
}

/// A second connection to the library file of `db`.
fn second_connection(db: &TestVault) -> Connection {
    Connection::open(db.path()).expect("a second connection")
}

#[test]
fn a_plan_opens_and_exports_while_another_program_writes() {
    crate::gui::window_thread::mark();
    let db = library();
    let taken = snapshot(&fresh_session(), false).expect("snapshot");
    let id = write_plan(&db, "Aqua", &taken).expect("saved");
    let exported = export_text(&db, id).expect("exported");
    let other = second_connection(&db);
    other.execute_batch("BEGIN IMMEDIATE").expect("locks");

    prepare_open(&db, id).expect("opens");
    assert_eq!(export_text(&db, id), Ok(exported));
    let prepared = prepare_save(&db, "New", &taken).expect("prepared");
    let error = prepared.commit(&db).err().expect("the commit needs the lock");
    assert!(error.contains("could not be locked for editing"), "{error}");

    other.execute_batch("ROLLBACK").expect("lets go");
    prepare_save(&db, "New", &taken)
        .expect("prepared")
        .commit(&db)
        .expect("saved");
}

#[test]
fn a_read_of_the_library_sees_one_state() {
    let db = library();
    store_plan_text(&db, "A", &write(&plain_block(), &[]));
    let other = second_connection(&db);
    let count = |library: &pleochroma_vault::db::sqlite::Database| {
        library
            .list_saved_rough_plans()
            .map(|plans| plans.len())
            .map_err(|error| error.to_string())
    };

    assert_eq!(read_library(&db, count), Ok(1));
    assert_eq!(
        read_library::<()>(&db, |_| Err("no".into())),
        Err("no".to_string())
    );
    let counts = read_library(&db, |library| {
        let first = count(library)?;
        other
            .execute(
                "INSERT INTO saved_rough_plans
                 (name, created_at, updated_at, payload_version, summary, payload)
                 VALUES ('B', 1, 1, 1, 's', 'x')",
                [],
            )
            .map_err(|error| error.to_string())?;
        Ok((first, count(library)?))
    });
    assert_eq!(counts, Ok((1, 1)));
    assert_eq!(read_library(&db, count), Ok(2));
}

#[test]
fn a_plan_that_is_gone_is_told_by_open_and_export() {
    let db = library();
    assert_eq!(
        prepare_open(&db, 7).err(),
        Some("The saved plan was removed".to_string())
    );
    assert_eq!(
        export_text(&db, 7),
        Err("Saved rough plan #7 is gone".to_string())
    );
}
