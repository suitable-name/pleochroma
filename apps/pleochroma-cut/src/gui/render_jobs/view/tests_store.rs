//! Tests of the write of Update Job from This View: what the row may have been through since the
//! view was loaded, every ending of the write, and the content check after a new job list.

use super::{
    session::{HdrState, Loaded},
    tests_update::{still_job, video_job},
    update::{Stored, UpdateOutcome, store_update, stored_content},
};
use crate::gui::render_jobs::{
    controller::claim_job, convert, edit::load::load_from, job_summary::job_summary,
};
use pleochroma::optics::{materials::AbsorptionUnit, raytracer::LightingPreset};
use pleochroma_render_jobs::{
    ComputeChoice, RenderJobFile, codec, edit::EditRefusal, job::format_for,
};
use pleochroma_vault::{
    db::sqlite::{Database, ExpectedRow, RenderJobState, UpdatedJob},
    model::render_job::{NewRenderJob, RenderJobMeta},
};
use std::sync::Arc;
use tempfile::TempDir;

fn db() -> Database {
    Database::new(Some(":memory:")).expect("the vault opens")
}

/// A library file, and a second connection to it that can damage a row.
fn file_db() -> (TempDir, Database, rusqlite::Connection) {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("vault.sqlite");
    let db = Database::new(path.to_str()).expect("the vault opens");
    let other = rusqlite::Connection::open(&path).expect("a second connection");
    (dir, db, other)
}

pub(super) fn store(db: &Database, job: &RenderJobFile) -> i64 {
    let text = codec::to_text(job).expect("the job encodes");
    db.add_render_job(
        &NewRenderJob {
            kind: convert::vault_kind(job),
            label: &job.label,
            summary: "test",
            frames_total: job.frames_total(),
            output_path: &job.output,
            snapshot_version: job.format,
            snapshot: &text,
        },
        0,
    )
    .expect("the row is added")
}

pub(super) fn reload(db: &Database, id: i64) -> (RenderJobMeta, RenderJobFile) {
    let row = db.get_render_job(id).expect("reads").expect("exists");
    let job = codec::from_text(&row.snapshot).expect("decodes");
    (row.meta, job)
}

/// Puts the row in `state` with `frames` finished.
fn put(db: &Database, id: i64, state: &str, frames: u32) {
    let state = RenderJobState::parse(state).expect("a known state");
    db.set_render_job_state(id, state, None, 1).expect("state");
    db.set_render_job_progress(id, state, frames, 1)
        .expect("progress");
}

/// The job with another label, so that the update has something to write.
fn relabelled(job: &RenderJobFile) -> RenderJobFile {
    let mut new = job.clone();
    new.label = "Updated".to_string();
    new
}

/// The view of job `id` as Load Job View leaves it.
fn loaded_of(db: &Database, id: i64) -> Loaded {
    let (meta, job) = load_from(db, id).expect("loads");
    Loaded {
        id,
        generation: 1,
        revision: meta.revision,
        job: Arc::new(job),
        row_changed: false,
        hdr: HdrState::Studio,
        hdr_request: 0,
    }
}

/// Rewrites the text of row `id`, and its state when one is given; the progress stays.
fn rewrite(db: &Database, id: i64, text: String, version: u32, state: Option<RenderJobState>) {
    let row = db.get_render_job(id).expect("reads").expect("exists");
    let expected = ExpectedRow::from_meta(&row.meta);
    let updated = UpdatedJob {
        label: row.meta.label,
        summary: row.meta.summary,
        output_path: row.meta.output_path,
        frames_total: row.meta.frames_total,
        snapshot_version: version,
        snapshot: text,
        new_state: state,
        reset_progress: false,
    };
    assert!(
        db.update_render_job_at(id, &expected, &updated, 1)
            .expect("the rewrite")
    );
}

/// Takes row `id` to `state` the way the queue does.
fn move_to(db: &Database, id: i64, state: RenderJobState, frames: u32) {
    let row = db.get_render_job(id).expect("reads").expect("exists");
    rewrite(db, id, row.snapshot, row.snapshot_version, Some(state));
    db.set_render_job_progress(id, state, frames, 1)
        .expect("progress");
}

fn write(db: &Database, loaded: &Loaded, new: &RenderJobFile) -> UpdateOutcome {
    store_update(db, loaded, new).outcome
}

fn refused(sentence: &str) -> UpdateOutcome {
    UpdateOutcome::Refused(sentence.to_string())
}

/// A still that holds its zones in the file, so a side-table row beside it is stale and unread.
fn zoned_job() -> RenderJobFile {
    let mut job = still_job("out/a.png");
    job.zoning = Some(pleochroma::optics::materials::ametrine_zoning());
    // Zones need a material whose absorption is per millimeter.
    job.scene.material.absorption_unit = AbsorptionUnit::PerMm;
    job.format = format_for(&job);
    job
}

/// A still stored with both tray options under the Grading tray, serialized directly because the
/// writer refuses such a job.
fn stored_under_the_tray(db: &Database) -> i64 {
    let mut stored = still_job("tray.png");
    stored.scene.lighting_preset = LightingPreset::IsoHemisphere;
    stored.scene.backdrop = 0.9;
    stored.scene.stone_shadow = true;
    stored.scene.tray_reflection = 0.04;
    stored.format = 4;
    let text = serde_json::to_string(&stored).expect("the job is JSON");
    db.add_render_job(
        &NewRenderJob {
            kind: convert::vault_kind(&stored),
            label: &stored.label,
            summary: "test",
            frames_total: 1,
            output_path: &stored.output,
            snapshot_version: stored.format,
            snapshot: &text,
        },
        0,
    )
    .expect("the row is added")
}

#[test]
fn a_job_paused_after_its_view_was_loaded_takes_the_update() {
    use RenderJobState::{Cancelled, Done, Failed, Paused, Queued, Running};
    struct Case {
        state: RenderJobState,
        frames: u32,
        requeued: bool,
        after: RenderJobState,
    }
    let case = |state, frames, requeued, after| Case {
        state,
        frames,
        requeued,
        after,
    };
    for Case {
        state,
        frames,
        requeued,
        after,
    } in [
        case(Paused, 3, false, Paused),
        case(Done, 4, true, Queued),
        case(Failed, 2, true, Queued),
        case(Cancelled, 1, true, Queued),
        case(Queued, 0, false, Queued),
    ] {
        let db = db();
        let id = store(&db, &video_job("out/clip"));
        move_to(&db, id, Running, 3);
        let loaded = loaded_of(&db, id);
        move_to(&db, id, state, frames);
        assert_eq!(reload(&db, id).0.revision, loaded.revision + 1);

        let outcome = write(&db, &loaded, &relabelled(&loaded.job));
        assert_eq!(outcome, UpdateOutcome::Saved { requeued }, "{state:?}");
        let (meta, job) = reload(&db, id);
        assert_eq!((meta.state, meta.frames_done), (after, 0), "{state:?}");
        assert_eq!(job.label, "Updated");
    }
}

#[test]
fn a_row_that_changed_in_the_meantime_is_not_written() {
    let mut other = still_job("out/a.png");
    other.label = "Other".to_string();
    let mut retargeted = still_job("out/a.png");
    retargeted.compute.target = ComputeChoice::Both;
    retargeted.format = format_for(&retargeted);
    for changed in [other, retargeted] {
        let db = db();
        let id = store(&db, &still_job("out/a.png"));
        let loaded = loaded_of(&db, id);
        let text = codec::to_text(&changed).expect("the job encodes");
        rewrite(&db, id, text, changed.format, None);
        let outcome = write(&db, &loaded, &relabelled(&loaded.job));
        assert_eq!(outcome, UpdateOutcome::RowChanged);
        assert_eq!(reload(&db, id).1, changed);
    }

    let db = db();
    let id = store(&db, &still_job("out/a.png"));
    let loaded = loaded_of(&db, id);
    db.delete_render_job(id).expect("deletes");
    let outcome = write(&db, &loaded, &relabelled(&loaded.job));
    assert_eq!(outcome, UpdateOutcome::RowChanged);

    let (_dir, db, second) = file_db();
    let id = store(&db, &still_job("out/a.png"));
    second
        .execute(
            "UPDATE render_jobs SET revision = 4294967295 WHERE job_id = ?1",
            [id],
        )
        .expect("the revision is set");
    let loaded = loaded_of(&db, id);
    let outcome = write(&db, &loaded, &relabelled(&loaded.job));
    assert_eq!(outcome, refused("The job revision is exhausted."));
}

#[test]
fn a_running_job_is_refused_and_nothing_is_written() {
    let db = db();
    let id = store(&db, &still_job("out/a.png"));
    let loaded = loaded_of(&db, id);
    move_to(&db, id, RenderJobState::Running, 0);
    let outcome = write(&db, &loaded, &relabelled(&loaded.job));
    assert_eq!(outcome, refused(EditRefusal::RUNNING_SENTENCE));
    assert_eq!(reload(&db, id).1.label, "Test");
}

#[test]
fn a_row_without_its_old_tray_options_is_the_same_job() {
    let db = db();
    let id = stored_under_the_tray(&db);
    let loaded = loaded_of(&db, id);
    let text = codec::to_text(&loaded.job).expect("the job encodes");
    let paused = Some(RenderJobState::Paused);
    rewrite(&db, id, text, loaded.job.format, paused);
    let outcome = write(&db, &loaded, &relabelled(&loaded.job));
    assert_eq!(outcome, UpdateOutcome::Saved { requeued: false });
}

/// Asserts an ending that wrote nothing.
fn assert_unwritten(stored: &Stored, outcome: &UpdateOutcome) {
    assert_eq!(&stored.outcome, outcome);
    assert_eq!(stored.notice, None);
    assert_eq!(stored.revision, None);
}

#[test]
fn an_update_is_one_read_and_one_write_of_its_row() {
    let library = db();
    let id = store(&library, &zoned_job());
    library
        .save_render_job_zoning(id, 1, "{}")
        .expect("a stale row");
    let loaded = loaded_of(&library, id);
    let saved = store_update(&library, &loaded, &relabelled(&loaded.job));
    assert_eq!(saved.outcome, UpdateOutcome::Saved { requeued: false });
    assert_eq!(saved.notice, None);
    assert_eq!(saved.revision, Some(loaded.revision + 1));
    assert_eq!(saved.revision, Some(reload(&library, id).0.revision));
    assert_eq!(library.load_render_job_zoning(id).expect("reads"), None);

    let loaded = loaded_of(&library, id);
    let unchanged = store_update(&library, &loaded, &loaded.job);
    assert_unwritten(&unchanged, &UpdateOutcome::Unchanged);
    assert_eq!(reload(&library, id).0.revision, loaded.revision);

    let mut new = relabelled(&loaded.job);
    new.label = "Again".to_string();
    let claim = claim_job(&library, id).expect("claims").expect("free");
    let held = store_update(&library, &loaded, &new);
    assert_unwritten(&held, &refused(EditRefusal::RUNNING_SENTENCE));
    drop(claim);

    let mut other = still_job("out/a.png");
    other.label = "Other".to_string();
    let text = codec::to_text(&other).expect("the job encodes");
    rewrite(&library, id, text, other.format, None);
    let changed = store_update(&library, &loaded, &new);
    assert_unwritten(&changed, &UpdateOutcome::RowChanged);

    move_to(&library, id, RenderJobState::Running, 0);
    let running = store_update(&library, &loaded, &new);
    assert_unwritten(&running, &refused(EditRefusal::RUNNING_SENTENCE));

    library.delete_render_job(id).expect("deletes");
    let gone = store_update(&library, &loaded, &new);
    assert_unwritten(&gone, &UpdateOutcome::RowChanged);

    let (_dir, library, second) = file_db();
    let id = store(&library, &still_job("out/a.png"));
    let loaded = loaded_of(&library, id);
    second
        .execute(
            "UPDATE render_jobs SET snapshot = 'not a job' WHERE job_id = ?1",
            [id],
        )
        .expect("the text is replaced");
    let unreadable = store_update(&library, &loaded, &relabelled(&loaded.job));
    assert_unwritten(
        &unreadable,
        &refused("This is not a Pleochroma render job file."),
    );
    second
        .execute(
            "UPDATE render_jobs SET snapshot_version = -1 WHERE job_id = ?1",
            [id],
        )
        .expect("the version is damaged");
    let failed = store_update(&library, &loaded, &relabelled(&loaded.job));
    assert!(
        matches!(&failed.outcome, UpdateOutcome::Refused(text) if text.starts_with("The job could not be read: ")),
        "{:?}",
        failed.outcome
    );
    assert_eq!(failed.notice, None);
    assert_eq!(failed.revision, None);
}

/// An update from the view of a job stored with both tray options under the Grading tray says so
/// only when it writes, and only once.
#[test]
fn an_update_of_a_stored_grading_job_says_it_once_after_the_write() {
    let db = db();
    let id = stored_under_the_tray(&db);

    let loaded = loaded_of(&db, id);
    let new = relabelled(&loaded.job);
    let claim = claim_job(&db, id).expect("claims").expect("free");
    let held = store_update(&db, &loaded, &new);
    assert_unwritten(&held, &refused(EditRefusal::RUNNING_SENTENCE));
    drop(claim);

    let loaded = loaded_of(&db, id);
    let saved = store_update(&db, &loaded, &new);
    assert_eq!(saved.outcome, UpdateOutcome::Saved { requeued: false });
    assert_eq!(
        saved.notice,
        Some(format!(
            "Stone Shadow and Tray Reflection were switched off in job {id}: the Grading tray \
             does not take them."
        ))
    );

    let loaded = loaded_of(&db, id);
    let mut next = new;
    next.label = "Again".to_string();
    let again = store_update(&db, &loaded, &next);
    assert_eq!(again.outcome, UpdateOutcome::Saved { requeued: false });
    assert_eq!(again.notice, None);
}

#[test]
fn the_stored_content_is_compared_not_the_revision() {
    let library = db();
    let id = store(&library, &still_job("out/a.png"));
    let loaded = loaded_of(&library, id);
    assert_eq!(
        stored_content(&library, &loaded),
        Ok(Some((loaded.revision, true)))
    );

    move_to(&library, id, RenderJobState::Running, 0);
    move_to(&library, id, RenderJobState::Paused, 0);
    assert_eq!(
        stored_content(&library, &loaded),
        Ok(Some((loaded.revision + 2, true)))
    );

    let mut other = still_job("out/a.png");
    other.label = "Other".to_string();
    let text = codec::to_text(&other).expect("the job encodes");
    rewrite(&library, id, text, other.format, None);
    assert!(matches!(
        stored_content(&library, &loaded),
        Ok(Some((_, false)))
    ));

    library.delete_render_job(id).expect("deletes");
    assert_eq!(stored_content(&library, &loaded), Ok(None));

    let (_dir, library, second) = file_db();
    let id = store(&library, &still_job("out/a.png"));
    let loaded = loaded_of(&library, id);
    second
        .execute(
            "UPDATE render_jobs SET snapshot = 'not a job' WHERE job_id = ?1",
            [id],
        )
        .expect("the text is replaced");
    assert_eq!(
        stored_content(&library, &loaded),
        Err("This is not a Pleochroma render job file.".to_string())
    );
}

#[test]
fn a_done_job_goes_back_in_the_queue_from_frame_zero_with_its_token() {
    let db = db();
    let old = still_job("out/a.png");
    let id = store(&db, &old);
    put(&db, id, "done", 1);
    let loaded = loaded_of(&db, id);
    let outcome = write(&db, &loaded, &relabelled(&old));
    assert_eq!(outcome, UpdateOutcome::Saved { requeued: true });
    let (after, job) = reload(&db, id);
    assert_eq!((after.state.as_str(), after.frames_done), ("queued", 0));
    assert_eq!(job.label, "Updated");
    assert_eq!(after.label, "Updated");
    assert_eq!(job.token, old.token);
    assert_eq!(job.output, old.output);
}

#[test]
fn a_paused_job_keeps_its_state_and_starts_from_frame_zero() {
    let db = db();
    let old = still_job("out/a.png");
    let id = store(&db, &old);
    put(&db, id, "paused", 1);
    let loaded = loaded_of(&db, id);
    let outcome = write(&db, &loaded, &relabelled(&old));
    assert_eq!(outcome, UpdateOutcome::Saved { requeued: false });
    let (after, _) = reload(&db, id);
    assert_eq!((after.state.as_str(), after.frames_done), ("paused", 0));
}

#[test]
fn a_failed_job_goes_back_in_the_queue_from_frame_zero() {
    let db = db();
    let old = still_job("out/a.png");
    let id = store(&db, &old);
    put(&db, id, "failed", 0);
    let loaded = loaded_of(&db, id);
    let outcome = write(&db, &loaded, &relabelled(&old));
    assert_eq!(outcome, UpdateOutcome::Saved { requeued: true });
    assert_eq!(reload(&db, id).0.state, RenderJobState::Queued);
}

/// The vault's guarded update keeps the zone side-table row of a job, so the app clears it after
/// a saved update (the job file holds the zones). Fails if that call is removed from the write.
#[test]
fn a_saved_update_leaves_no_stale_side_table_zones() {
    let db = db();
    let old = zoned_job();
    let id = store(&db, &old);
    put(&db, id, "paused", 0);
    let loaded = loaded_of(&db, id);
    db.save_render_job_zoning(id, 1, "{}").expect("a stale row");
    let outcome = write(&db, &loaded, &relabelled(&old));
    assert_eq!(outcome, UpdateOutcome::Saved { requeued: false });
    assert_eq!(db.load_render_job_zoning(id).expect("reads"), None);
}

/// An updated row has the line of the file it stores.
#[test]
fn an_updated_row_has_the_line_of_its_file() {
    let db = db();
    let id = store(&db, &still_job("out/a.png"));
    let loaded = loaded_of(&db, id);
    let mut new = (*loaded.job).clone();
    new.scene.max_bounces = 9;
    let outcome = write(&db, &loaded, &new);
    assert_eq!(outcome, UpdateOutcome::Saved { requeued: false });
    let (meta, stored) = reload(&db, id);
    assert_eq!(meta.summary, job_summary(&stored));
    assert!(meta.summary.contains(" 9 bounces "), "{}", meta.summary);
}

#[test]
fn a_view_that_matches_the_job_writes_nothing() {
    let db = db();
    let old = still_job("out/a.png");
    let id = store(&db, &old);
    put(&db, id, "done", 1);
    let loaded = loaded_of(&db, id);
    let outcome = write(&db, &loaded, &old);
    assert_eq!(outcome, UpdateOutcome::Unchanged);
    let (after, _) = reload(&db, id);
    assert_eq!((after.state.as_str(), after.frames_done), ("done", 1));
}
