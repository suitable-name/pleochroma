//! What an import and a save do with the cached picture of a design they replace.

use super::*;

/// Stores a preview picture of `id`.
fn store_picture(fx: &Fixture, id: EntryId) {
    let database = fx.h().lock();
    let stamp = database.entry_updated_at(id).expect("the stamp reads");
    assert!(
        database
            .save_preview_images(id, Some(&[1]), None, 5, "fp", stamp)
            .expect("the picture is stored")
    );
    drop(database);
}

/// When the stored picture of `id` was made, or `None` without one.
fn picture_of(fx: &Fixture, id: EntryId) -> Option<i64> {
    fx.h()
        .lock()
        .get_preview_images(id)
        .expect("the picture reads")
        .generated_at
}

/// Import and save replace a design and drop its picture together, or do neither.
#[test]
fn a_replaced_design_drops_its_caches_in_one_step() {
    let fx = Fixture::new();
    let (native, edited) = edited_pair(1);
    assert_eq!(fx.h().import(vec![native.clone()]).added, 1);
    let id = fx.all()[0].id;
    store_picture(&fx, id);

    let path = fx.h().lock().path().expect("a file library").to_owned();
    let connection = rusqlite::Connection::open(path).expect("opens");
    connection
        .execute_batch(
            "CREATE TRIGGER refuse_drop BEFORE DELETE ON diagram_previews
             BEGIN SELECT RAISE(ABORT, 'drop refused'); END;",
        )
        .expect("the trigger is made");
    let report = fx.h().import(vec![edited.clone()]);
    assert_eq!(report.failed.len(), 1, "{report:?}");
    assert!(
        report.failed[0].1.starts_with("The design could not be stored"),
        "{report:?}"
    );
    assert_eq!(fx.h().load(id).expect("loads").bytes, native.bytes);
    assert_eq!(picture_of(&fx, id), Some(5));

    connection
        .execute_batch("DROP TRIGGER refuse_drop;")
        .expect("the trigger goes");
    assert_eq!(fx.h().import(vec![edited]).added, 1);
    assert_eq!(picture_of(&fx, id), None);

    store_picture(&fx, id);
    assert_eq!(
        fx.h().save(Some(id), &native.display_name, &native.bytes),
        Ok(id)
    );
    assert_eq!(picture_of(&fx, id), None);

    let fresh = fx
        .h()
        .save(None, "fresh.psdd", &native.bytes)
        .expect("inserts");
    assert_ne!(fresh, id);
    assert_eq!(fx.h().load(id).expect("loads").bytes, native.bytes);
}
