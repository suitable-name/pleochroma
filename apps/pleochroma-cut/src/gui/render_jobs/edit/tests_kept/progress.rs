//! A save and a job that started, stopped or rendered further while the dialog was open.

use super::super::{
    fixtures::{self, Sweep},
    save::{SaveOutcome, loses_unseen_work, save_row},
    tests_save::{db, label_edit, put, reload, still_job, store},
};
use pleochroma_render_jobs::{
    ComputeChoice, codec,
    edit::{EditRefusal, JobEdit, Requeue},
};
use pleochroma_vault::db::sqlite::{Database, ExpectedRow, RenderJobState, UpdatedJob};

/// Rewrites the row of job `id` as the queue does, with `snapshot` as its job text when given.
fn rewrite(db: &Database, id: i64, snapshot: Option<String>, new_state: Option<RenderJobState>) {
    let row = db.get_render_job(id).expect("reads").expect("exists");
    let now = ExpectedRow::from_meta(&row.meta);
    let updated = UpdatedJob {
        label: row.meta.label,
        summary: row.meta.summary,
        output_path: row.meta.output_path,
        frames_total: row.meta.frames_total,
        snapshot_version: row.snapshot_version,
        snapshot: snapshot.unwrap_or(row.snapshot),
        new_state,
        reset_progress: false,
    };
    assert!(
        db.update_render_job_at(id, &now, &updated, 1)
            .expect("rewrites")
    );
}

#[test]
fn a_job_that_was_started_and_paused_takes_the_edit() {
    for (state, frames) in [
        (RenderJobState::Paused, 2),
        (RenderJobState::Done, 3),
        (RenderJobState::Failed, 1),
        (RenderJobState::Cancelled, 1),
        (RenderJobState::Queued, 0),
        (RenderJobState::Running, 1),
    ] {
        let db = db();
        let id = store(&db, &fixtures::video(Sweep::default()));
        let (meta, job) = reload(&db, id);
        let shown = ExpectedRow::from_meta(&meta);
        rewrite(&db, id, None, Some(state));
        db.set_render_job_progress(id, state, frames, 1)
            .expect("progress");
        let (before, _) = reload(&db, id);
        assert!(before.revision > shown.revision, "{state:?}");

        let (outcome, _) = save_row(
            &db,
            id,
            &shown,
            &job,
            &label_edit(),
            Requeue::NotAsked,
            false,
        );
        let (after, stored) = reload(&db, id);
        if state == RenderJobState::Running {
            let refused = SaveOutcome::Refused(EditRefusal::Running.to_string());
            assert_eq!(outcome, refused);
            assert_eq!(stored.label, job.label);
        } else {
            assert_eq!(outcome, SaveOutcome::Saved, "{state:?}");
            assert_eq!(stored.label, "New label", "{state:?}");
            assert_eq!(
                (after.state, after.frames_done),
                (before.state, before.frames_done),
                "{state:?}"
            );
        }
    }
}

#[test]
fn another_content_is_not_overwritten() {
    let job = still_job("out/a.png");
    let mut labelled = job.clone();
    labelled.label = "Other".to_owned();
    let mut computed = job.clone();
    computed.compute.target = ComputeChoice::Both;
    let others = [
        Some(codec::to_text(&labelled).expect("encodes")),
        Some(codec::to_text(&computed).expect("encodes")),
        Some("not a job".to_owned()),
        None,
    ];
    for other in others {
        let db = db();
        let id = store(&db, &job);
        let (meta, seeded) = reload(&db, id);
        let shown = ExpectedRow::from_meta(&meta);
        match &other {
            Some(text) => rewrite(&db, id, Some(text.clone()), None),
            None => {
                db.delete_render_job(id).expect("deletes");
            }
        }

        let (outcome, notice) = save_row(
            &db,
            id,
            &shown,
            &seeded,
            &label_edit(),
            Requeue::NotAsked,
            false,
        );

        assert_eq!(outcome, SaveOutcome::RowChanged, "{other:?}");
        assert_eq!(notice, None);
        let kept = db.get_render_job(id).expect("reads").map(|row| row.snapshot);
        assert_eq!(kept, other);
    }
}

/// A row in `state` with `frames_done` finished frames.
const fn row(state: RenderJobState, frames_done: u32) -> ExpectedRow {
    ExpectedRow {
        state,
        frames_done,
        revision: 0,
    }
}

#[test]
fn frames_the_dialog_has_not_shown_are_not_thrown_away_unseen() {
    use RenderJobState::{Cancelled, Done, Paused, Queued};
    let cases = [
        (row(Queued, 0), row(Paused, 2), true),
        (row(Queued, 0), row(Paused, 0), true),
        (row(Paused, 2), row(Queued, 2), true),
        (row(Queued, 0), row(Done, 1), true),
        (row(Done, 3), row(Done, 3), true),
        (row(Cancelled, 3), row(Done, 3), true),
        (row(Queued, 0), row(Paused, 2), false),
    ];
    let lost = cases.map(|(shown, now, resets)| loses_unseen_work(&shown, &now, resets));
    assert_eq!(lost, [true, false, false, true, false, true, false]);

    let db = db();
    let id = store(&db, &fixtures::video(Sweep::default()));
    let (meta, job) = reload(&db, id);
    let shown = ExpectedRow::from_meta(&meta);
    put(&db, id, "paused", 2);
    let sized = JobEdit {
        size: Some((640, 480)),
        ..JobEdit::default()
    };
    let press = |shown: &ExpectedRow| {
        save_row(&db, id, shown, &job, &sized, Requeue::NotAsked, false).0
    };

    let outcome = press(&shown);
    let SaveOutcome::Progressed(now) = outcome else {
        panic!("not progressed: {outcome:?}");
    };
    let (unwritten, stored) = reload(&db, id);
    assert_eq!(now, ExpectedRow::from_meta(&unwritten));
    assert_eq!((now.state, now.frames_done), (Paused, 2));
    assert_eq!(stored, job, "nothing is written");

    assert_eq!(press(&now), SaveOutcome::Saved);
    let (after, stored) = reload(&db, id);
    assert_eq!(after.frames_done, 0);
    assert_eq!((stored.scene.width, stored.scene.height), (640, 480));
}
