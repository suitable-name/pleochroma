//! The figure model of a stored row: what a save stamps, and what every other writer of
//! `curves` leaves behind.

use super::*;
use crate::db::sqlite::tests::fixtures::{
    tilt_figure_models, upsert_tilt_curves_without_figure_model,
};

/// The stored curve bytes of `entry_id`'s row, whatever its figure model.
fn stored_bytes(db: &Database, entry_id: i64) -> Vec<u8> {
    db.conn
        .query_row(
            "SELECT curves FROM diagram_tilt_curves WHERE entry_id = ?1",
            params![entry_id],
            |row| row.get(0),
        )
        .unwrap()
}

/// A row of another figure model reads as no curves: `get_tilt_curves` gives `None` and
/// the in-place check gives `None` for a `NULL` stamp, the old model and a future number, and
/// the curves again after a save with the current model. Fails when a reader takes the bytes
/// whatever the stamp says.
#[test]
fn a_row_of_an_older_figure_model_reads_as_no_curves() {
    let (db, entry_id) = temp_db_with_one_entry();
    let curves = flat_curves(10.0);
    for stamp in [None, Some(1_i64), Some(3)] {
        save_current(&db, entry_id, &curves, 1);
        db.conn
            .execute(
                "UPDATE diagram_tilt_curves SET figure_model = ?2 WHERE entry_id = ?1",
                params![entry_id, stamp],
            )
            .unwrap();
        assert_eq!(db.get_tilt_curves(entry_id).unwrap(), None, "{stamp:?}");
        assert_eq!(
            db.tilt_curves_match(entry_id, &[windowing_at_most(20.0)])
                .unwrap(),
            None,
            "{stamp:?}"
        );
        assert_eq!(
            db.entry_ids_missing_tilt_curves_with(|_, _| FINGERPRINT.to_string())
                .unwrap(),
            vec![entry_id],
            "{stamp:?}"
        );
    }
    save_current(&db, entry_id, &curves, 2);
    assert_eq!(db.get_tilt_curves(entry_id).unwrap(), Some(curves));
    assert_eq!(
        db.entry_ids_missing_tilt_curves_with(|_, _| FINGERPRINT.to_string())
            .unwrap(),
        [] as [i64; 0]
    );
}

/// A saved row carries the figure model it was saved with, and its curves are the raw
/// bytes. The bytes are built here: 2,172 little-endian `f32`, each its own position, so a
/// changed order or length shows. Fails when the writer stamps nothing, or stamps a constant
/// instead of the model handed in.
#[test]
fn a_saved_row_keeps_its_figure_model() {
    let (db, entry_id) = temp_db_with_one_entry();
    let marked: Vec<u8> = (0..2172_u16)
        .flat_map(|position| f32::from(position).to_le_bytes())
        .collect();
    assert_eq!(marked.len(), 8688);
    let curves = TiltPerformanceCurves::from_bytes(&marked).unwrap();

    save_current(&db, entry_id, &curves, 1);
    assert_eq!(tilt_figure_models(&db.conn), [Some(2)]);
    assert_eq!(stored_bytes(&db, entry_id), marked);

    let revision = db.entry_updated_at(entry_id).unwrap();
    assert!(
        db.save_tilt_curves(entry_id, &curves, 2, FINGERPRINT, 1, revision)
            .unwrap()
    );
    assert_eq!(tilt_figure_models(&db.conn), [Some(1)]);
}

/// A program that does not know the column replaces the curves of a current row; the stamp
/// goes, also when its bytes are the ones already stored. A write that leaves `curves` alone
/// keeps it. Fails without the trigger.
#[test]
fn an_older_programs_upsert_leaves_no_stamp_on_the_row() {
    let (db, entry_id) = temp_db_with_one_entry();
    let revision = db.entry_updated_at(entry_id).unwrap();
    for older_bytes in [flat_curves(90.0).to_bytes(), flat_curves(10.0).to_bytes()] {
        save_current(&db, entry_id, &flat_curves(10.0), 1);
        assert_eq!(tilt_figure_models(&db.conn), [Some(2)]);

        upsert_tilt_curves_without_figure_model(
            &db.conn,
            entry_id,
            &older_bytes,
            FINGERPRINT,
            revision,
        );
        assert_eq!(tilt_figure_models(&db.conn), [None]);
        assert_eq!(stored_bytes(&db, entry_id), older_bytes);
    }

    save_current(&db, entry_id, &flat_curves(10.0), 1);
    db.conn
        .execute(
            "UPDATE diagram_tilt_curves SET generated_at = 9, params_fingerprint = 'x'",
            [],
        )
        .unwrap();
    assert_eq!(tilt_figure_models(&db.conn), [Some(2)]);
}

/// A write that loses its compare-and-swap stamps nothing: the row another writer left
/// keeps its bytes and stays without a stamp. Fails when the stamp does not depend on the
/// upsert having written.
#[test]
fn a_lost_write_does_not_stamp_another_writers_curves() {
    let (db, entry_id) = temp_db_with_one_entry();
    let read_before_sweep = db.entry_updated_at(entry_id).unwrap();
    let other = flat_curves(90.0).to_bytes();
    upsert_tilt_curves_without_figure_model(
        &db.conn,
        entry_id,
        &other,
        FINGERPRINT,
        read_before_sweep,
    );
    bump_revision(&db, entry_id);

    assert!(
        !db.save_tilt_curves(
            entry_id,
            &flat_curves(10.0),
            1,
            FINGERPRINT,
            TILT_FIGURE_MODEL,
            read_before_sweep,
        )
        .unwrap()
    );
    assert_eq!(tilt_figure_models(&db.conn), [None]);
    assert_eq!(stored_bytes(&db, entry_id), other);
}

/// When the stamp statement fails, the curves of the same save are undone too, alone and
/// inside a caller's transaction that goes on to commit. Fails when the two statements are
/// not one unit.
#[test]
fn a_failed_stamp_keeps_the_row_as_it_was() {
    let (db, entry_id) = temp_db_with_one_entry();
    save_current(&db, entry_id, &flat_curves(10.0), 1);
    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_stamp BEFORE UPDATE OF figure_model ON diagram_tilt_curves
             WHEN NEW.figure_model IS NOT NULL
             BEGIN SELECT RAISE(ABORT, 'no stamp'); END;",
        )
        .unwrap();
    let revision = db.entry_updated_at(entry_id).unwrap();
    let save = |db: &Database| {
        db.save_tilt_curves(
            entry_id,
            &flat_curves(90.0),
            2,
            FINGERPRINT,
            TILT_FIGURE_MODEL,
            revision,
        )
    };

    let error = save(&db).expect_err("the stamp is refused");
    assert!(error.to_string().contains("Failed to stamp"), "{error:#}");
    assert!(db.conn.is_autocommit(), "no transaction is left open");
    let committed: Result<()> = db.in_write_transaction(|db| {
        assert!(save(db).is_err());
        Ok(())
    });
    committed.unwrap();

    assert_eq!(stored_bytes(&db, entry_id), flat_curves(10.0).to_bytes());
    assert_eq!(tilt_figure_models(&db.conn), [Some(2)]);
}
