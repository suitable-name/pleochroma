//! The guards on a render job's writes: the revision of an edit, the state a runner's write
//! names, the `u32` write types and the state and kind enums.

use super::render_job_update::{NOW, add, edit, expected, in_memory_db, meta};
use crate::db::sqlite::{
    migrations::RENDER_JOBS_TABLE_SQL,
    render_jobs::{ExpectedRow, RenderJobKind, RenderJobState, UpdatedJob},
};

/// A save seeded before a state change is refused, though the revision still matches: the
/// state guard and the revision guard are separate.
#[test]
fn a_save_with_the_old_seed_is_refused_after_a_state_change() {
    let db = in_memory_db();
    let id = add(&db, RenderJobKind::Still);
    let seed = ExpectedRow::from_meta(&meta(&db, id));
    db.set_render_job_state(id, RenderJobState::Running, None, 5_000)
        .unwrap();

    assert!(!db.update_render_job_at(id, &seed, &edit(), NOW).unwrap());
    let m = meta(&db, id);
    assert_eq!((m.state.as_str(), m.label.as_str()), ("running", "Alpha"));
}

/// Two editors open on one row: the first save is written, the second is refused until its
/// editor is seeded again from the row.
#[test]
fn the_second_of_two_edits_seeded_from_one_row_is_refused() {
    let db = in_memory_db();
    let id = add(&db, RenderJobKind::Still);
    let seed = ExpectedRow::from_meta(&meta(&db, id));
    assert_eq!(seed.revision, 0, "a new row has had no edit");
    let first = UpdatedJob {
        label: "First".to_string(),
        ..edit()
    };
    let second = UpdatedJob {
        label: "Second".to_string(),
        ..edit()
    };

    assert!(db.update_render_job_at(id, &seed, &first, NOW).unwrap());
    assert!(
        !db.update_render_job_at(id, &seed, &second, NOW).unwrap(),
        "the row has moved on from the revision the second edit was seeded from"
    );
    let m = meta(&db, id);
    assert_eq!((m.label.as_str(), m.revision), ("First", 1));

    let reseeded = ExpectedRow::from_meta(&m);
    assert!(
        db.update_render_job_at(id, &reseeded, &second, NOW)
            .unwrap()
    );
    let m = meta(&db, id);
    assert_eq!((m.label.as_str(), m.revision), ("Second", 2));
}

/// Runner writes and state changes do not count as edits: an editor seeded before a progress
/// tick is told apart by `frames_done`, not by the revision.
#[test]
fn only_an_edit_advances_the_revision() {
    let db = in_memory_db();
    let id = add(&db, RenderJobKind::TiltVideo);
    db.set_render_job_state(id, RenderJobState::Running, None, 2_000)
        .unwrap();
    db.set_render_job_progress(id, RenderJobState::Running, 1, 2_100)
        .unwrap();
    db.set_render_job_result(id, RenderJobState::Running, Some("x"), 2_200)
        .unwrap();
    assert_eq!(meta(&db, id).revision, 0);

    // A refused edit does not advance it either.
    assert!(
        !db.update_render_job_at(id, &expected(RenderJobState::Paused, 0), &edit(), NOW)
            .unwrap()
    );
    assert_eq!(meta(&db, id).revision, 0);
}

/// The write types hold `u32`, the type the readers convert to, so the writer cannot store
/// what the reader refuses.
#[test]
fn the_write_types_hold_what_the_reader_accepts() {
    let db = in_memory_db();
    let id = add(&db, RenderJobKind::Still);
    let big = UpdatedJob {
        frames_total: u32::MAX,
        snapshot_version: u32::MAX,
        ..edit()
    };
    assert!(
        db.update_render_job_at(id, &expected(RenderJobState::Queued, 0), &big, 9_000)
            .unwrap()
    );
    let loaded = db.get_render_job(id).unwrap().unwrap();
    assert_eq!(
        (loaded.meta.frames_total, loaded.snapshot_version),
        (u32::MAX, u32::MAX)
    );
    assert_eq!(db.list_render_jobs().unwrap().len(), 1);
}

/// A stored count or snapshot version the readers cannot convert to `u32` is refused
/// on read; the list does not read the snapshot version.
#[test]
fn a_stored_negative_count_or_version_is_refused_on_read() {
    let db = in_memory_db();
    let id = add(&db, RenderJobKind::TiltVideo);
    for column in ["frames_done", "frames_total"] {
        db.conn
            .execute(
                &format!("UPDATE render_jobs SET {column} = -1 WHERE job_id = ?1"),
                [id],
            )
            .unwrap();
        assert!(db.get_render_job(id).is_err(), "get with {column} = -1");
        assert!(db.list_render_jobs().is_err(), "list with {column} = -1");
        db.conn
            .execute(
                &format!("UPDATE render_jobs SET {column} = 1 WHERE job_id = ?1"),
                [id],
            )
            .unwrap();
    }
    db.conn
        .execute(
            "UPDATE render_jobs SET snapshot_version = -1 WHERE job_id = ?1",
            [id],
        )
        .unwrap();
    assert!(db.get_render_job(id).is_err());
    assert_eq!(db.list_render_jobs().unwrap().len(), 1);
}

/// The runner's progress and result writes name the state it believes the job is in: after a
/// cancel they change nothing, and in the order the app writes them (state first) they land.
#[test]
fn a_progress_or_result_write_from_another_state_changes_nothing() {
    use RenderJobState::{Cancelled, Done, Running};
    let db = in_memory_db();
    let id = add(&db, RenderJobKind::TiltVideo);
    db.set_render_job_state(id, Running, None, 2_000).unwrap();
    assert_eq!(
        db.set_render_job_progress(id, Running, 2, 2_100).unwrap(),
        1
    );
    db.set_render_job_state(id, Cancelled, None, 2_200).unwrap();

    assert_eq!(
        db.set_render_job_progress(id, Running, 3, 2_300).unwrap(),
        0,
        "a frame tick after the cancel"
    );
    assert_eq!(
        db.set_render_job_result(id, Running, Some("C:\\out\\x"), 2_300)
            .unwrap(),
        0,
        "a result after the cancel"
    );
    let m = meta(&db, id);
    assert_eq!(
        (m.frames_done, m.result_path, m.updated_at, m.state.as_str()),
        (2, None, 2_200, "cancelled")
    );

    // The runner's final write: the state first, then progress and result in that state.
    db.set_render_job_state(id, Running, None, 3_000).unwrap();
    assert_eq!(
        db.set_render_job_state(id, Done, None, 3_100).unwrap(),
        1
    );
    assert_eq!(db.set_render_job_progress(id, Done, 4, 3_100).unwrap(), 1);
    assert_eq!(
        db.set_render_job_result(id, Done, Some("C:\\out\\x"), 3_100)
            .unwrap(),
        1
    );
    let m = meta(&db, id);
    assert_eq!(
        (m.frames_done, m.result_path.as_deref(), m.state.as_str()),
        (4, Some("C:\\out\\x"), "done")
    );
}

/// The words of the `CHECK (<column> IN (...))` list of `RENDER_JOBS_TABLE_SQL`.
fn check_words(column: &str) -> Vec<String> {
    let sql = RENDER_JOBS_TABLE_SQL;
    let open = format!("CHECK ({column} IN (");
    let start = sql.find(&open).expect("the CHECK list") + open.len();
    let list = &sql[start..start + sql[start..].find("))").expect("end of the list")];
    list.split(',')
        .map(|word| word.trim().trim_matches('\'').to_owned())
        .collect()
}

/// The two `CHECK` lists of the table text are exactly the words of the enums, in order.
#[test]
fn the_create_table_text_names_exactly_the_enum_words() {
    let states: Vec<String> = RenderJobState::ALL
        .iter()
        .map(|state| state.as_str().to_owned())
        .collect();
    assert_eq!(check_words("state"), states);
    let kinds: Vec<String> = RenderJobKind::ALL
        .iter()
        .map(|kind| kind.as_str().to_owned())
        .collect();
    assert_eq!(check_words("kind"), kinds);
}

/// A stored word no enum knows is refused when the row is read: `get_render_job` and
/// `list_render_jobs` fail naming the word instead of handing the caller a bare text.
#[test]
fn a_stored_unknown_state_or_kind_word_is_refused_on_read() {
    for (column, word) in [("state", "bogus"), ("kind", "movie")] {
        let db = in_memory_db();
        let id = add(&db, RenderJobKind::Still);
        db.conn
            .execute_batch("PRAGMA ignore_check_constraints = ON;")
            .unwrap();
        db.conn
            .execute(
                &format!("UPDATE render_jobs SET {column} = ?1 WHERE job_id = ?2"),
                rusqlite::params![word, id],
            )
            .unwrap();
        let get = db.get_render_job(id).unwrap_err();
        assert!(format!("{get:#}").contains(word), "{get:#}");
        let list = db.list_render_jobs().unwrap_err();
        assert!(format!("{list:#}").contains(word), "{list:#}");
    }
}

/// A job round-trips its typed kind and state, for every kind and every state.
#[test]
fn a_job_round_trips_its_typed_kind_and_state() {
    let db = in_memory_db();
    for kind in RenderJobKind::ALL {
        let id = add(&db, kind);
        assert_eq!(meta(&db, id).kind, kind);
        for state in RenderJobState::ALL {
            db.set_render_job_state(id, state, None, 2_000).unwrap();
            let m = meta(&db, id);
            assert_eq!((m.kind, m.state), (kind, state));
        }
    }
}

/// The enums parse the words they print and no other, and the table accepts each state.
#[test]
fn the_state_and_kind_enums_parse_their_own_words() {
    for state in RenderJobState::ALL {
        assert_eq!(RenderJobState::parse(state.as_str()), Some(state));
    }
    for kind in RenderJobKind::ALL {
        assert_eq!(RenderJobKind::parse(kind.as_str()), Some(kind));
    }
    assert_eq!(RenderJobState::parse("Queued"), None);
    assert_eq!(RenderJobState::parse("bogus"), None);
    assert_eq!(RenderJobKind::parse("movie"), None);

    // The CHECK constraint of the table accepts every state of the enum.
    let db = in_memory_db();
    let id = add(&db, RenderJobKind::Still);
    for state in RenderJobState::ALL {
        db.set_render_job_state(id, state, None, 2_000)
            .unwrap_or_else(|error| panic!("the table refused '{}': {error}", state.as_str()));
        assert_eq!(meta(&db, id).state, state);
    }
}
