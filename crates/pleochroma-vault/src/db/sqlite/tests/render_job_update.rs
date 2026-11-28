//! `Database::update_render_job_at`: the guarded rewrite of an edited render job.
//!
//! Covers the guard on state, `frames_done` and `revision`, the columns a save writes and
//! keeps, the state and progress changes, the guarded runner writes and the refusals.

use super::{
    super::{
        Database,
        render_jobs::{ExpectedRow, RenderJobState, UpdatedJob},
    },
    fixtures::temp_db_path,
};
use crate::model::render_job::{NewRenderJob, RenderJob, RenderJobMeta};

pub(super) fn in_memory_db() -> Database {
    Database::new(Some(":memory:")).expect("create in-memory db")
}

pub(super) fn add(db: &Database, kind: &str) -> i64 {
    db.add_render_job(
        &NewRenderJob {
            kind,
            label: "Alpha",
            summary: "1920 x 1080 · 64 samples",
            frames_total: 4,
            output_path: "C:\\out\\a.png",
            snapshot_version: 8,
            snapshot: "{\"old\":true}",
        },
        1_000,
    )
    .unwrap()
}

pub(super) fn meta(db: &Database, id: i64) -> RenderJobMeta {
    db.get_render_job(id).unwrap().expect("job exists").meta
}

/// A seed for a row that has had no edit yet.
pub(super) fn expected(state: &str, frames_done: u32) -> ExpectedRow {
    ExpectedRow {
        state: state.to_string(),
        frames_done,
        revision: 0,
    }
}

/// The time of every edit these tests make, later than every stamp the setups use.
pub(super) const NOW: i64 = 5_000;

pub(super) fn edit() -> UpdatedJob {
    UpdatedJob {
        label: "Beta · ü".to_string(),
        summary: "3840 x 2160 · 128 samples".to_string(),
        output_path: "C:\\out\\b.png".to_string(),
        frames_total: 9,
        snapshot_version: 9,
        snapshot: "{\"new\":\"ü·×\"}".to_string(),
        new_state: None,
        reset_progress: false,
    }
}

#[test]
fn update_writes_the_edit_and_keeps_state_kind_and_progress() {
    let db = in_memory_db();
    let id = add(&db, "tilt_video");
    db.set_render_job_state(id, RenderJobState::Paused, Some("note"), 2_000)
        .unwrap();
    db.set_render_job_progress(id, RenderJobState::Paused, 3, 2_100)
        .unwrap();
    db.set_render_job_result(id, RenderJobState::Paused, Some("C:\\out\\x"), 2_200)
        .unwrap();

    assert!(
        db.update_render_job_at(id, &expected("paused", 3), &edit(), NOW)
            .unwrap()
    );

    let loaded = db.get_render_job(id).unwrap().unwrap();
    assert_eq!(loaded.snapshot_version, 9);
    assert_eq!(loaded.snapshot, "{\"new\":\"ü·×\"}");
    let m = loaded.meta;
    assert_eq!(m.label, "Beta · ü");
    assert_eq!(m.summary, "3840 x 2160 · 128 samples");
    assert_eq!(m.output_path, "C:\\out\\b.png");
    assert_eq!(m.frames_total, 9);
    assert_eq!(m.kind, "tilt_video", "the kind never changes");
    assert_eq!(m.state, "paused");
    assert_eq!(m.frames_done, 3);
    assert_eq!(m.error_text.as_deref(), Some("note"));
    assert_eq!(m.result_path.as_deref(), Some("C:\\out\\x"));
    assert_eq!((m.created_at, m.position), (1_000, 1));
    assert_eq!(m.updated_at, NOW, "updated_at moves to the caller's time");
}

#[test]
fn update_returns_false_and_writes_nothing_when_the_state_changed() {
    let db = in_memory_db();
    let id = add(&db, "still");
    let before = db.get_render_job(id).unwrap().unwrap();

    assert!(
        !db.update_render_job_at(id, &expected("paused", 0), &edit(), NOW)
            .unwrap()
    );
    assert_eq!(db.get_render_job(id).unwrap().unwrap(), before);
}

#[test]
fn update_returns_false_when_frames_done_changed() {
    let db = in_memory_db();
    let id = add(&db, "tilt_video");
    db.set_render_job_progress(id, RenderJobState::Queued, 2, 1_500)
        .unwrap();
    let before = db.get_render_job(id).unwrap().unwrap();

    assert!(
        !db.update_render_job_at(id, &expected("queued", 1), &edit(), NOW)
            .unwrap()
    );
    assert_eq!(db.get_render_job(id).unwrap().unwrap(), before);
    assert!(
        db.update_render_job_at(id, &expected("queued", 2), &edit(), NOW)
            .unwrap()
    );
}

#[test]
fn update_of_a_missing_job_is_false() {
    let db = in_memory_db();
    assert!(
        !db.update_render_job_at(99_999, &expected("queued", 0), &edit(), NOW)
            .unwrap()
    );
}

#[test]
fn a_new_state_clears_the_error_and_sets_the_timestamps() {
    let db = in_memory_db();
    let id = add(&db, "still");
    db.set_render_job_state(id, RenderJobState::Failed, Some("boom"), 2_000)
        .unwrap();
    let job = UpdatedJob {
        new_state: Some(RenderJobState::Queued),
        ..edit()
    };

    assert!(
        db.update_render_job_at(id, &expected("failed", 0), &job, NOW)
            .unwrap()
    );
    let m = meta(&db, id);
    assert_eq!(m.state, "queued");
    assert_eq!((m.error_text, m.finished_at), (None, None));

    let done = UpdatedJob {
        new_state: Some(RenderJobState::Done),
        ..edit()
    };
    let seed = ExpectedRow::from_meta(&meta(&db, id));
    assert!(db.update_render_job_at(id, &seed, &done, NOW).unwrap());
    let m = meta(&db, id);
    assert_eq!(m.state, "done");
    assert!(m.finished_at.is_some());
}

#[test]
fn reset_progress_zeroes_the_frames_and_clears_result_and_start() {
    let db = in_memory_db();
    let id = add(&db, "tilt_video");
    db.set_render_job_state(id, RenderJobState::Running, None, 2_000)
        .unwrap();
    db.set_render_job_progress(id, RenderJobState::Running, 3, 2_100)
        .unwrap();
    db.set_render_job_state(id, RenderJobState::Paused, None, 2_200)
        .unwrap();
    db.set_render_job_result(id, RenderJobState::Paused, Some("C:\\out\\x"), 2_300)
        .unwrap();
    let job = UpdatedJob {
        reset_progress: true,
        ..edit()
    };

    assert!(
        db.update_render_job_at(id, &expected("paused", 3), &job, NOW)
            .unwrap()
    );
    let m = meta(&db, id);
    assert_eq!((m.state.as_str(), m.frames_done), ("paused", 0));
    assert_eq!((m.result_path, m.started_at), (None, None));
}

#[test]
fn a_done_job_restarts_through_new_state_and_reset_together() {
    let db = in_memory_db();
    let id = add(&db, "still");
    db.set_render_job_progress(id, RenderJobState::Queued, 1, 2_000)
        .unwrap();
    db.set_render_job_result(id, RenderJobState::Queued, Some("C:\\out\\a.png"), 2_100)
        .unwrap();
    db.set_render_job_state(id, RenderJobState::Done, None, 2_200)
        .unwrap();
    let job = UpdatedJob {
        new_state: Some(RenderJobState::Queued),
        reset_progress: true,
        ..edit()
    };

    assert!(
        db.update_render_job_at(id, &expected("done", 1), &job, NOW)
            .unwrap()
    );
    let m = meta(&db, id);
    assert_eq!((m.state.as_str(), m.frames_done), ("queued", 0));
    assert_eq!(
        (m.result_path, m.error_text, m.started_at, m.finished_at),
        (None, None, None, None)
    );
}

#[test]
fn an_empty_label_is_refused_before_the_update() {
    let db = in_memory_db();
    let id = add(&db, "still");
    let before = db.get_render_job(id).unwrap().unwrap();

    let no_label = UpdatedJob {
        label: String::new(),
        ..edit()
    };
    assert!(
        db.update_render_job_at(id, &expected("queued", 0), &no_label, NOW)
            .is_err()
    );
    assert_eq!(db.get_render_job(id).unwrap().unwrap(), before);
}

/// `update_render_job_at` takes the time of the edit from the caller, so the stamp is exact.
#[test]
fn update_render_job_at_stamps_the_callers_time() {
    let db = in_memory_db();
    let id = add(&db, "still");
    let running = UpdatedJob {
        new_state: Some(RenderJobState::Running),
        ..edit()
    };
    assert!(
        db.update_render_job_at(id, &expected("queued", 0), &running, 7_000)
            .unwrap()
    );
    let m = meta(&db, id);
    assert_eq!(
        (m.state.as_str(), m.updated_at, m.started_at, m.finished_at),
        ("running", 7_000, Some(7_000), None)
    );

    let done = UpdatedJob {
        new_state: Some(RenderJobState::Done),
        ..edit()
    };
    let seed = ExpectedRow::from_meta(&m);
    assert!(db.update_render_job_at(id, &seed, &done, 8_000).unwrap());
    let m = meta(&db, id);
    assert_eq!(
        (m.state.as_str(), m.updated_at, m.finished_at),
        ("done", 8_000, Some(8_000))
    );
}

/// A job's zoning goes with the job, in the same transaction.
#[test]
fn deleting_jobs_deletes_their_zoning_rows() {
    let db = in_memory_db();
    let kept = add(&db, "still");
    let deleted = add(&db, "still");
    let finished = add(&db, "still");
    let failed = add(&db, "still");
    db.set_render_job_state(finished, RenderJobState::Done, None, 2_000)
        .unwrap();
    db.set_render_job_state(failed, RenderJobState::Failed, Some("x"), 2_000)
        .unwrap();
    for id in [kept, deleted, finished, failed] {
        db.save_render_job_zoning(id, 1, "{}").unwrap();
    }

    assert_eq!(db.delete_render_job(deleted).unwrap(), 1);
    assert_eq!(db.load_render_job_zoning(deleted).unwrap(), None);
    assert_eq!(db.delete_finished_render_jobs().unwrap(), 1);
    assert_eq!(db.load_render_job_zoning(finished).unwrap(), None);
    assert!(db.load_render_job_zoning(kept).unwrap().is_some());
    assert!(db.load_render_job_zoning(failed).unwrap().is_some());
}

/// Two windows on one library: a running job the first holds stays running when the second
/// starts, and is paused once the first lets go of it.
#[test]
fn a_running_job_another_window_holds_is_not_paused() {
    let path = temp_db_path("render_job_claim");
    let open = || Database::new(Some(path.to_str().unwrap())).expect("opens");
    let (a, b) = (open(), open());
    let job = add(&a, "still");
    let claim = a.claim_render_job(job).unwrap().expect("A claims the job");
    a.set_render_job_state(job, RenderJobState::Running, None, 2_000)
        .unwrap();

    assert!(
        b.claim_render_job(job).unwrap().is_none(),
        "B cannot take a job A holds"
    );
    assert_eq!(b.interrupt_running_render_jobs("closed", 3_000).unwrap(), 0);
    assert_eq!(meta(&a, job).state, "running");

    drop(claim);
    assert_eq!(b.interrupt_running_render_jobs("closed", 4_000).unwrap(), 1);
    let m = meta(&b, job);
    assert_eq!(
        (m.state.as_str(), m.error_text.as_deref(), m.updated_at),
        ("paused", Some("closed"), 4_000)
    );
    drop((a, b));
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(path.with_extension("sqlite-shm"));
}

/// A lock file a crashed window left behind holds nothing: its job is paused and the file goes.
#[test]
fn a_claim_file_left_by_a_crash_is_taken_over_and_removed() {
    let path = temp_db_path("render_job_claim_left");
    let db = Database::new(Some(path.to_str().unwrap())).expect("opens");
    let job = add(&db, "still");
    db.set_render_job_state(job, RenderJobState::Running, None, 2_000)
        .unwrap();
    let lock = std::path::PathBuf::from(format!("{}.job-{job}.lock", path.display()));
    std::fs::write(&lock, b"").expect("a left-over lock file");

    assert_eq!(
        db.interrupt_running_render_jobs("closed", 3_000).unwrap(),
        1
    );
    assert_eq!(meta(&db, job).state, "paused");
    assert!(!lock.exists(), "the claim file goes with the claim");

    let claim = db.claim_render_job(job).unwrap().expect("claimed");
    assert!(lock.exists(), "a held claim has its file");
    drop(claim);
    assert!(!lock.exists());
    drop(db);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(path.with_extension("sqlite-shm"));
}

/// A library without a file grants every claim.
#[test]
fn a_database_without_a_file_grants_every_claim() {
    let db = in_memory_db();
    let job = add(&db, "still");
    let first = db.claim_render_job(job).unwrap();
    let second = db.claim_render_job(job).unwrap();
    assert!(first.is_some() && second.is_some());
    db.set_render_job_state(job, RenderJobState::Running, None, 2_000)
        .unwrap();
    assert_eq!(
        db.interrupt_running_render_jobs("closed", 3_000).unwrap(),
        1
    );
}

fn still<'a>(label: &'a str, snapshot: &'a str) -> NewRenderJob<'a> {
    NewRenderJob {
        kind: "still",
        label,
        summary: "1920 x 1080 · 1024 samples",
        frames_total: 1,
        output_path: "C:\\out\\a.png",
        snapshot_version: 1,
        snapshot,
    }
}

fn ids(db: &Database) -> Vec<i64> {
    db.list_render_jobs()
        .unwrap()
        .iter()
        .map(|job| job.job_id)
        .collect()
}

#[test]
fn add_get_and_list_round_trip_every_column() {
    let db = in_memory_db();
    let first = db.add_render_job(&still("Alpha", "{}"), 1_000).unwrap();
    let snapshot = "{\"a\":\"ü·×\"}";
    let video = db
        .add_render_job(
            &NewRenderJob {
                kind: "tilt_video",
                label: "Bärion · tilt video",
                summary: "181 frames",
                frames_total: 181,
                output_path: "C:\\out\\frames",
                snapshot_version: 3,
                snapshot,
            },
            2_000,
        )
        .unwrap();

    let loaded = db.get_render_job(video).unwrap().expect("job exists");
    assert_eq!(
        loaded,
        RenderJob {
            meta: RenderJobMeta {
                job_id: video,
                position: 2,
                kind: "tilt_video".to_string(),
                label: "Bärion · tilt video".to_string(),
                summary: "181 frames".to_string(),
                state: "queued".to_string(),
                frames_done: 0,
                frames_total: 181,
                output_path: "C:\\out\\frames".to_string(),
                result_path: None,
                error_text: None,
                created_at: 2_000,
                updated_at: 2_000,
                started_at: None,
                finished_at: None,
                revision: 0,
            },
            snapshot_version: 3,
            snapshot: snapshot.to_string(),
        }
    );
    assert_eq!(db.get_render_job(99_999).unwrap(), None);
    assert_eq!(ids(&db), vec![first, video]);
    assert_eq!(db.list_render_jobs().unwrap()[0].position, 1);
}

#[test]
fn state_changes_set_and_clear_the_timestamps() {
    let db = in_memory_db();
    let job = db.add_render_job(&still("Alpha", "{}"), 1_000).unwrap();

    assert_eq!(
        db.set_render_job_state(job, RenderJobState::Running, None, 3_000)
            .unwrap(),
        1
    );
    let m = meta(&db, job);
    assert_eq!(
        (m.state.as_str(), m.started_at, m.finished_at, m.updated_at),
        ("running", Some(3_000), None, 3_000)
    );
    db.set_render_job_state(job, RenderJobState::Done, None, 4_000)
        .unwrap();
    let m = meta(&db, job);
    assert_eq!(
        (m.state.as_str(), m.started_at, m.finished_at),
        ("done", Some(3_000), Some(4_000))
    );
    db.set_render_job_state(job, RenderJobState::Paused, Some("note"), 5_000)
        .unwrap();
    let m = meta(&db, job);
    assert_eq!(
        (m.state.as_str(), m.finished_at, m.error_text.as_deref()),
        ("paused", None, Some("note"))
    );
    db.set_render_job_state(job, RenderJobState::Failed, Some("boom"), 5_500)
        .unwrap();
    assert_eq!(meta(&db, job).finished_at, Some(5_500));
}

#[test]
fn progress_result_and_reset() {
    let db = in_memory_db();
    let job = db.add_render_job(&still("Alpha", "{}"), 1_000).unwrap();
    db.set_render_job_state(job, RenderJobState::Failed, Some("boom"), 2_000)
        .unwrap();

    assert_eq!(
        db.set_render_job_progress(job, RenderJobState::Failed, 1, 6_000)
            .unwrap(),
        1
    );
    assert_eq!(
        db.set_render_job_result(job, RenderJobState::Failed, Some("C:\\out\\a.png"), 6_100)
            .unwrap(),
        1
    );
    let m = meta(&db, job);
    assert_eq!(
        (m.frames_done, m.result_path.as_deref(), m.updated_at),
        (1, Some("C:\\out\\a.png"), 6_100)
    );
    db.set_render_job_result(job, RenderJobState::Failed, None, 6_200)
        .unwrap();
    assert_eq!(meta(&db, job).result_path, None);

    // Reset clears all four fields and keeps the identity columns.
    db.set_render_job_result(job, RenderJobState::Failed, Some("x.png"), 6_300)
        .unwrap();
    assert_eq!(db.reset_render_job(job, 7_000).unwrap(), 1);
    let m = meta(&db, job);
    assert_eq!(m.state, "queued");
    assert_eq!(m.frames_done, 0);
    assert_eq!(
        (m.error_text, m.result_path, m.started_at, m.finished_at),
        (None, None, None, None)
    );
    assert_eq!(
        (m.updated_at, m.created_at, m.label.as_str()),
        (7_000, 1_000, "Alpha")
    );
}

#[test]
fn reorder_delete_and_clear_finished() {
    let db = in_memory_db();
    let first = db.add_render_job(&still("Alpha", "{}"), 1).unwrap();
    let second = db.add_render_job(&still("Beta", "{}"), 1).unwrap();

    db.reorder_render_jobs(&[second, first]).unwrap();
    let positions: Vec<(i64, i64)> = db
        .list_render_jobs()
        .unwrap()
        .iter()
        .map(|job| (job.job_id, job.position))
        .collect();
    assert_eq!(positions, vec![(second, 1), (first, 2)]);
    assert_eq!(
        db.render_job_output_paths().unwrap(),
        vec!["C:\\out\\a.png".to_string(); 2]
    );

    // A job added after a reorder goes last, and can be deleted.
    let third = db.add_render_job(&still("Gamma", "{}"), 8_000).unwrap();
    assert_eq!(meta(&db, third).position, 3);
    assert_eq!(db.delete_render_job(third).unwrap(), 1);
    assert_eq!(db.get_render_job(third).unwrap(), None);

    // Clearing finished jobs removes only done and cancelled ones.
    let done = db.add_render_job(&still("Done", "{}"), 9_000).unwrap();
    let cancelled = db.add_render_job(&still("Cancelled", "{}"), 9_000).unwrap();
    let failed = db.add_render_job(&still("Failed", "{}"), 9_000).unwrap();
    db.set_render_job_state(done, RenderJobState::Done, None, 9_100)
        .unwrap();
    db.set_render_job_state(cancelled, RenderJobState::Cancelled, None, 9_100)
        .unwrap();
    db.set_render_job_state(failed, RenderJobState::Failed, Some("x"), 9_100)
        .unwrap();
    assert_eq!(db.delete_finished_render_jobs().unwrap(), 2);
    assert_eq!(ids(&db), vec![second, first, failed]);
}

/// A reorder that fails on one job moves none: the jobs keep the positions they had.
#[test]
fn a_refused_reorder_leaves_every_position_as_it_was() {
    let db = in_memory_db();
    let first = db.add_render_job(&still("Alpha", "{}"), 1).unwrap();
    let second = db.add_render_job(&still("Beta", "{}"), 1).unwrap();
    db.conn
        .execute_batch(&format!(
            "CREATE TRIGGER refuse_move BEFORE UPDATE OF position ON render_jobs
             WHEN NEW.job_id = {first} BEGIN SELECT RAISE(ABORT, 'refused'); END;"
        ))
        .unwrap();

    assert!(db.reorder_render_jobs(&[second, first]).is_err());
    let positions: Vec<(i64, i64)> = db
        .list_render_jobs()
        .unwrap()
        .iter()
        .map(|job| (job.job_id, job.position))
        .collect();
    assert_eq!(positions, vec![(first, 1), (second, 2)]);
}

#[test]
fn a_missing_id_changes_nothing_and_bad_words_are_refused() {
    let db = in_memory_db();

    assert_eq!(
        db.set_render_job_state(99_999, RenderJobState::Paused, None, 1)
            .unwrap(),
        0
    );
    assert_eq!(
        db.set_render_job_progress(99_999, RenderJobState::Queued, 1, 1)
            .unwrap(),
        0
    );
    assert_eq!(
        db.set_render_job_result(99_999, RenderJobState::Queued, None, 1)
            .unwrap(),
        0
    );
    assert_eq!(db.reset_render_job(99_999, 1).unwrap(), 0);
    assert_eq!(db.delete_render_job(99_999).unwrap(), 0);
    db.reorder_render_jobs(&[99_999]).unwrap();

    // Bad words are refused before the statement, and by the CHECK constraint.
    let movie = NewRenderJob {
        kind: "movie",
        ..still("Bad kind", "{}")
    };
    assert!(db.add_render_job(&movie, 1).is_err());
    assert!(db.add_render_job(&still("", "{}"), 1).is_err());
    let raw = db.conn.execute(
        "INSERT INTO render_jobs (position, kind, label, state, frames_total, output_path,
             created_at, updated_at, snapshot_version, snapshot)
         VALUES (99, 'still', 'raw', 'bogus', 1, 'p', 1, 1, 1, '{}')",
        [],
    );
    assert!(raw.is_err(), "the CHECK constraint must reject a bad state");
}

#[test]
fn the_table_is_created_again_and_keeps_the_library_stamp() {
    const COLUMNS: [&str; 18] = [
        "job_id",
        "position",
        "kind",
        "label",
        "summary",
        "state",
        "frames_done",
        "frames_total",
        "output_path",
        "result_path",
        "error_text",
        "created_at",
        "updated_at",
        "started_at",
        "finished_at",
        "revision",
        "snapshot_version",
        "snapshot",
    ];
    let index_count = |db: &Database| -> i64 {
        db.conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'index' AND name = 'idx_render_jobs_position'",
                [],
                |row| row.get(0),
            )
            .unwrap()
    };

    let path = temp_db_path("render_jobs_migration");
    let db = Database::new(Some(path.to_str().unwrap())).unwrap();
    for column in COLUMNS {
        assert!(
            Database::column_exists(&db.conn, "render_jobs", column).unwrap(),
            "render_jobs.{column} missing"
        );
    }
    assert_eq!(index_count(&db), 1);

    let stamp = db.library_stamp().unwrap();
    db.conn.execute_batch("DROP TABLE render_jobs;").unwrap();
    assert!(!Database::column_exists(&db.conn, "render_jobs", "job_id").unwrap());
    db.migrate_render_jobs_table().unwrap();
    db.migrate_render_jobs_table().unwrap();
    for column in COLUMNS {
        assert!(Database::column_exists(&db.conn, "render_jobs", column).unwrap());
    }
    assert_eq!(index_count(&db), 1);
    db.add_render_job(&still("After", "{}"), 1).unwrap();
    assert_eq!(db.library_stamp().unwrap(), stamp);

    drop(db);
    let reopened = Database::new(Some(path.to_str().unwrap())).unwrap();
    assert_eq!(reopened.library_stamp().unwrap(), stamp);
    assert_eq!(reopened.list_render_jobs().unwrap().len(), 1);
    drop(reopened);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(path.with_extension("sqlite-shm"));
}

#[test]
fn interrupting_pauses_the_running_jobs_and_keeps_the_rest() {
    let db = in_memory_db();
    let running = db.add_render_job(&still("Running", "{}"), 100).unwrap();
    let queued = db.add_render_job(&still("Queued", "{}"), 100).unwrap();
    let done = db.add_render_job(&still("Done", "{}"), 100).unwrap();
    db.set_render_job_state(running, RenderJobState::Running, None, 200)
        .unwrap();
    db.set_render_job_state(done, RenderJobState::Done, None, 200)
        .unwrap();

    let note = "The app closed while this job was running.";
    assert_eq!(db.interrupt_running_render_jobs(note, 300).unwrap(), 1);

    let m = meta(&db, running);
    assert_eq!(m.state, "paused");
    assert_eq!(m.error_text.as_deref(), Some(note));
    assert_eq!((m.finished_at, m.updated_at), (None, 300));
    assert_eq!(m.started_at, Some(200), "the start time is kept");
    let m = meta(&db, queued);
    assert_eq!(
        (m.state.as_str(), m.error_text, m.updated_at),
        ("queued", None, 100)
    );
    let m = meta(&db, done);
    assert_eq!((m.state.as_str(), m.finished_at), ("done", Some(200)));

    assert_eq!(db.interrupt_running_render_jobs("again", 400).unwrap(), 0);
}
