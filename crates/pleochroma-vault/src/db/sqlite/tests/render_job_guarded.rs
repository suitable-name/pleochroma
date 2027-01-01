//! The writes of the render queue that look at the rows they write over: the end of a run, a
//! frame count and the batches that delete, rewrite or add several jobs.

use super::{
    super::{
        Database,
        render_jobs::{ExpectedRow, RenderJobEnd, RenderJobKind, RenderJobState, UpdatedJob},
    },
    render_job_update::{NOW, add, edit, expected, in_memory_db, meta},
};
use crate::model::render_job::{NewRenderJob, RenderJob, RenderJobMeta};

/// A tilt video that has been running since 2 000 with two finished frames.
fn running(db: &Database) -> i64 {
    let id = add(db, RenderJobKind::TiltVideo);
    db.set_render_job_state(id, RenderJobState::Running, None, 2_000)
        .unwrap();
    db.set_render_job_progress(id, RenderJobState::Running, 2, 2_100)
        .unwrap();
    id
}

fn row(db: &Database, id: i64) -> Option<RenderJob> {
    db.get_render_job(id).unwrap()
}

const fn end(state: RenderJobState) -> RenderJobEnd<'static> {
    RenderJobEnd {
        state,
        frames_done: 4,
        error: None,
        result: None,
    }
}

#[test]
fn a_guarded_write_changes_only_the_row_it_was_read_from() {
    let db = in_memory_db();
    let id = running(&db);
    let before = row(&db, id);
    let seed = expected(RenderJobState::Running, 2);
    let done = RenderJobEnd {
        result: Some("x.mp4"),
        ..end(RenderJobState::Done)
    };
    let wrong_seeds = [
        (id, expected(RenderJobState::Paused, 2)),
        (id, expected(RenderJobState::Running, 1)),
        (
            id,
            ExpectedRow {
                revision: 1,
                ..seed.clone()
            },
        ),
        (99_999, seed.clone()),
    ];
    for (job, wrong) in wrong_seeds {
        assert!(!db.end_render_job_run(job, &wrong, &done, NOW).unwrap());
        assert!(!db.record_render_job_frame(job, &wrong, 3, NOW).unwrap());
        assert_eq!(row(&db, id), before, "{wrong:?}");
    }

    assert!(db.end_render_job_run(id, &seed, &done, NOW).unwrap());
    let m = meta(&db, id);
    assert_eq!(
        (m.state, m.frames_done, m.result_path.as_deref()),
        (RenderJobState::Done, 4, Some("x.mp4"))
    );
    assert_eq!(m.error_text, None);
    assert_eq!((m.finished_at, m.updated_at), (Some(NOW), NOW));
    assert_eq!((m.started_at, m.revision), (Some(2_000), 1));

    let framed = running(&db);
    assert!(db.record_render_job_frame(framed, &seed, 3, NOW).unwrap());
    let m = meta(&db, framed);
    assert_eq!(
        (m.state, m.frames_done, m.updated_at, m.revision),
        (RenderJobState::Running, 3, NOW, 0)
    );

    every_end_is_stamped_by_its_state(&db, &seed);
    an_exhausted_revision_is_refused(&db, &seed);
}

/// A paused run has no finish time; a failed and a cancelled one have it.
fn every_end_is_stamped_by_its_state(db: &Database, seed: &ExpectedRow) {
    for (state, error, finished) in [
        (RenderJobState::Paused, Some("note"), None),
        (RenderJobState::Failed, Some("boom"), Some(NOW)),
        (RenderJobState::Cancelled, None, Some(NOW)),
    ] {
        let id = running(db);
        let ending = RenderJobEnd { error, ..end(state) };
        assert!(db.end_render_job_run(id, seed, &ending, NOW).unwrap());
        let m = meta(db, id);
        assert_eq!(
            (m.state, m.error_text.as_deref(), m.finished_at),
            (state, error, finished)
        );
    }
}

/// Every write that would raise the revision refuses the last one there is, and writes nothing.
fn an_exhausted_revision_is_refused(db: &Database, seed: &ExpectedRow) {
    let last = running(db);
    let before = row(db, last);
    let exhausted = ExpectedRow {
        revision: u32::MAX,
        ..seed.clone()
    };
    let refusals = [
        db.end_render_job_run(last, &exhausted, &end(RenderJobState::Done), NOW)
            .map(drop),
        db.update_render_job_at(last, &exhausted, &edit(), NOW)
            .map(drop),
        db.update_render_jobs_at(&[(last, exhausted.clone(), edit())], NOW)
            .map(drop),
    ];
    for refusal in refusals {
        let text = format!("{:#}", refusal.expect_err("the revision is exhausted"));
        assert!(text.contains("The job revision is exhausted"), "{text}");
    }
    assert_eq!(row(db, last), before);
}

/// Three queued jobs, each with a zoning row.
fn three(db: &Database) -> [i64; 3] {
    [(); 3].map(|()| {
        let id = add(db, RenderJobKind::Still);
        db.save_render_job_zoning(id, 1, "{}").unwrap();
        id
    })
}

fn seeds(db: &Database, ids: [i64; 3]) -> Vec<(i64, ExpectedRow)> {
    ids.iter()
        .map(|&id| (id, ExpectedRow::from_meta(&meta(db, id))))
        .collect()
}

fn edits(rows: &[(i64, ExpectedRow)]) -> Vec<(i64, ExpectedRow, UpdatedJob)> {
    rows.iter()
        .map(|(id, seed)| (*id, seed.clone(), edit()))
        .collect()
}

/// The listing and the zoning of every job of `ids`.
fn stored(db: &Database, ids: [i64; 3]) -> (Vec<RenderJobMeta>, Vec<Option<(u32, String)>>) {
    (
        db.list_render_jobs().unwrap(),
        ids.iter()
            .map(|&id| db.load_render_job_zoning(id).unwrap())
            .collect(),
    )
}

#[test]
fn a_batch_is_written_whole_or_not_at_all() {
    let db = in_memory_db();
    let ids = three(&db);
    let [first, second, third] = ids;
    let mut rows = seeds(&db, ids);
    rows[1].1.frames_done = 9;
    assert_eq!(db.delete_render_jobs_at(&rows).unwrap(), [first, third]);
    assert!(row(&db, second).is_some());
    assert!(db.load_render_job_zoning(second).unwrap().is_some());
    for gone in [first, third] {
        assert_eq!(row(&db, gone), None);
        assert_eq!(db.load_render_job_zoning(gone).unwrap(), None);
    }

    let db = in_memory_db();
    let ids = three(&db);
    let mut rows = seeds(&db, ids);
    rows[1].1.frames_done = 9;
    assert_eq!(
        db.update_render_jobs_at(&edits(&rows), NOW).unwrap(),
        [true, false, true]
    );
    assert_eq!(ids.map(|id| meta(&db, id).revision), [1, 0, 1]);

    let db = in_memory_db();
    let ids = three(&db);
    let second = ids[1];
    db.conn
        .execute_batch(&format!(
            "CREATE TRIGGER refuse_delete BEFORE DELETE ON render_jobs
             WHEN OLD.job_id = {second} BEGIN SELECT RAISE(ABORT, 'refused'); END;
             CREATE TRIGGER refuse_update BEFORE UPDATE ON render_jobs
             WHEN OLD.job_id = {second} BEGIN SELECT RAISE(ABORT, 'refused'); END;"
        ))
        .unwrap();
    let before = stored(&db, ids);
    let rows = seeds(&db, ids);
    assert!(db.delete_render_jobs_at(&rows).is_err());
    assert!(db.update_render_jobs_at(&edits(&rows), NOW).is_err());
    assert_eq!(stored(&db, ids), before);

    let db = in_memory_db();
    let ids = three(&db);
    let before = stored(&db, ids);
    let mut jobs = edits(&seeds(&db, ids));
    jobs[1].2.label.clear();
    assert!(db.update_render_jobs_at(&jobs, NOW).is_err());
    assert_eq!(stored(&db, ids), before);

    assert_eq!(db.delete_render_jobs_at(&[]).unwrap(), [] as [i64; 0]);
    assert_eq!(
        db.update_render_jobs_at(&[], NOW).unwrap(),
        [] as [bool; 0]
    );
}

fn new_job<'a>(label: &'a str, output_path: &'a str) -> NewRenderJob<'a> {
    NewRenderJob {
        kind: RenderJobKind::Still,
        label,
        summary: "",
        frames_total: 1,
        output_path,
        snapshot_version: 1,
        snapshot: "{}",
    }
}

#[test]
fn new_jobs_are_added_together_while_their_names_are_free() {
    let db = in_memory_db();
    let first = add(&db, RenderJobKind::Still);
    let count = |db: &Database| db.list_render_jobs().unwrap().len();

    let mut seen = Vec::new();
    let added = db
        .add_render_jobs(
            &[new_job("b", "b.png"), new_job("c", "c.png")],
            |queued| {
                seen = queued.to_vec();
                true
            },
            NOW,
        )
        .unwrap();
    assert_eq!(added, Some(vec![first + 1, first + 2]));
    assert_eq!(seen, ["C:\\out\\a.png"]);
    assert_eq!(
        (
            meta(&db, first + 1).position,
            meta(&db, first + 2).position
        ),
        (2, 3)
    );

    assert_eq!(
        db.add_render_jobs(&[new_job("d", "d.png")], |_| false, NOW)
            .unwrap(),
        None
    );
    assert_eq!(count(&db), 3);

    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON render_jobs
             WHEN (SELECT COUNT(*) FROM render_jobs) = 4
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    let two = [new_job("e", "e.png"), new_job("f", "f.png")];
    assert!(db.add_render_jobs(&two, |_| true, NOW).is_err());
    assert_eq!(count(&db), 3);

    let unnamed = [new_job("g", "g.png"), new_job("", "h.png")];
    assert!(db.add_render_jobs(&unnamed, |_| true, NOW).is_err());
    assert_eq!(count(&db), 3);

    assert_eq!(
        db.add_render_jobs(&[], |_| true, NOW).unwrap(),
        Some(Vec::new())
    );
}
