use super::super::{
    Database,
    tests::fixtures::{TempDbPath, temp_db_path},
};
use crate::{
    local::{StampVerdict, format_source_stamp, parse_source_stamp},
    model::{
        design_key::catalogue_design_uuid, detail::FacetingDiagramDetail,
        entry::FacetingDiagramEntry,
    },
};
use pleochroma_formats::native::design::is_uuid;

/// A temp path for one test database: the one temp-database guard of the vault tests
/// (`tests::fixtures`), which removes the database with its siblings when dropped
/// (`temporary_databases_have_one_owner`).
struct TempDb(TempDbPath);

impl TempDb {
    fn new(name: &str) -> Self {
        Self(temp_db_path(&format!("catalogue_identity_{name}")))
    }

    fn text(&self) -> &str {
        self.0.to_str().expect("a UTF-8 temp path")
    }
}

/// A new library gets a UUID identity, and every later open of the
/// same file answers the same one (the migration never replaces it).
#[test]
fn a_library_gets_one_stable_catalogue_identity() {
    let file = TempDb::new("stable");
    let first = {
        let db = Database::new(Some(file.text())).expect("create");
        db.catalogue_id()
            .expect("read")
            .expect("a fresh library has an identity")
    };
    assert!(is_uuid(&first), "{first}");
    let db = Database::new(Some(file.text())).expect("reopen");
    assert_eq!(db.catalogue_id().unwrap().as_deref(), Some(first.as_str()));
    drop(db);
    let other = TempDb::new("other");
    let second = Database::new(Some(other.text()))
        .unwrap()
        .catalogue_id()
        .unwrap();
    assert_ne!(second.as_deref(), Some(first.as_str()));
}

fn save_row(db: &Database, url: &str) -> i64 {
    let entry = FacetingDiagramEntry {
        title: "Round".to_owned(),
        url: url.to_owned(),
        design_id: String::new(),
    };
    db.save_design(&entry, &FacetingDiagramDetail::default(), "local-import")
        .expect("saves")
}

/// The stamp of a row carries this catalogue's identity and the row's
/// design identity, survives the footnote round trip, and is verified by the same catalogue;
/// another catalogue's stamp for the same row number is a mismatch, and a row that is gone
/// verifies as nothing.
#[test]
fn a_row_stamp_round_trips_and_only_its_own_catalogue_verifies_it() {
    let ours = TempDb::new("stamp_ours");
    let theirs = TempDb::new("stamp_theirs");
    let db = Database::new(Some(ours.text())).unwrap();
    let elsewhere = Database::new(Some(theirs.text())).unwrap();
    let id = save_row(&db, "local://round.asc");
    let other_id = save_row(&elsewhere, "local://other.asc");
    assert_eq!(id, other_id, "the same row number means different designs");

    let stamp = db.source_stamp_for_entry(id).unwrap();
    assert_eq!(stamp.catalogue_id, db.catalogue_id().unwrap());
    assert_eq!(
        stamp.design_uuid,
        Some(catalogue_design_uuid("local://round.asc"))
    );
    let read_back = parse_source_stamp(&format_source_stamp(&stamp)).expect("parses");
    assert_eq!(read_back, stamp);
    assert_eq!(
        db.verify_source_stamp(&read_back).unwrap(),
        Some(StampVerdict::Verified)
    );
    assert_eq!(
        elsewhere.verify_source_stamp(&read_back).unwrap(),
        Some(StampVerdict::Mismatch)
    );
    let gone = db.source_stamp_for_entry(id + 100).unwrap();
    assert_eq!(gone.catalogue_id, None);
    assert_eq!(db.verify_source_stamp(&gone).unwrap(), None);
}

/// An old footnote (entry id only) of an existing row verifies as
/// unverified, never as a match.
#[test]
fn an_old_entry_id_only_stamp_is_unverified() {
    let file = TempDb::new("stamp_old");
    let db = Database::new(Some(file.text())).unwrap();
    let id = save_row(&db, "local://round.asc");
    let old = parse_source_stamp(&[crate::local::format_source_entry_footnote(id)]).unwrap();
    assert_eq!(
        db.verify_source_stamp(&old).unwrap(),
        Some(StampVerdict::Unverified)
    );
}

/// Whether a "derived from" link was proved is stored with the link.
/// A file without the column (an old one, opened read-only) reads every link as unverified, the
/// migration adds the column with every old link still unverified, a proved link reads as
/// verified, and a later plain `set_derived_from_entry_id` makes it unverified again.
#[test]
fn a_derived_from_link_keeps_whether_a_stamp_proved_it() {
    let file = TempDb::new("proof_flag");
    let (source, derived) = {
        let db = Database::new(Some(file.text())).expect("create");
        let source = save_row(&db, "local://source.asc");
        let derived = save_row(&db, "local://derived.asc");
        db.set_derived_from_entry_id(derived, Some(source)).unwrap();
        (source, derived)
    };
    {
        let conn = rusqlite::Connection::open(file.text()).unwrap();
        crate::db::sqlite::register_sql_functions(&conn).unwrap();
        conn.execute_batch("ALTER TABLE diagram_entries DROP COLUMN derived_from_verified;")
            .unwrap();
    }
    let read_only = Database::open_read_only(file.text()).expect("read-only open");
    assert!(!read_only.derived_from_is_verified(derived).unwrap());
    assert!(read_only.get_derived_from_title(derived).unwrap().is_some());
    drop(read_only);

    let db = Database::new(Some(file.text())).expect("open migrates");
    assert!(
        !db.derived_from_is_verified(derived).unwrap(),
        "an old link is unverified"
    );
    db.set_verified_derived_from_entry_id(derived, source)
        .unwrap();
    assert!(db.derived_from_is_verified(derived).unwrap());
    assert_eq!(
        db.get_derived_from_title(derived)
            .unwrap()
            .map(|(id, _)| id),
        Some(source)
    );
    db.set_derived_from_entry_id(derived, Some(source)).unwrap();
    assert!(
        !db.derived_from_is_verified(derived).unwrap(),
        "a plain link is unverified"
    );
    assert!(
        !db.derived_from_is_verified(source).unwrap(),
        "no link is not verified"
    );
}

/// An old database (no `library_meta`) gains the identity on open,
/// while a read-only open of it runs no migration and answers `None`.
#[test]
fn an_old_database_gains_the_identity_on_open_and_a_read_only_open_answers_none() {
    let file = TempDb::new("old");
    drop(Database::new(Some(file.text())).expect("create"));
    {
        let conn = rusqlite::Connection::open(file.text()).unwrap();
        conn.execute_batch("DROP TABLE library_meta;").unwrap();
    }
    let read_only = Database::open_read_only(file.text()).expect("read-only open");
    assert_eq!(read_only.catalogue_id().unwrap(), None);
    drop(read_only);
    let db = Database::new(Some(file.text())).expect("open migrates");
    let id = db.catalogue_id().unwrap().expect("the migration made one");
    assert!(is_uuid(&id), "{id}");
    drop(db);
    let read_only = Database::open_read_only(file.text()).expect("read-only open");
    assert_eq!(read_only.catalogue_id().unwrap(), Some(id));
}
