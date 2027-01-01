use super::{TOKEN_A, file, lone_row, single, still, still_kind, video};
use crate::gui::render_jobs::{
    controller::{BulkOutcome, apply_bulk_compute},
    rows::{self, FactsMap, JobFacts, queue_view},
};
use pleochroma_render_jobs::{ComputeChoice, RenderJobFile, codec, rows::RowFlag};
use pleochroma_vault::{
    db::sqlite::{Database, RenderJobKind, RenderJobState},
    model::render_job::NewRenderJob,
};

// ---- Row layout flags, facts and bulk compute -----------------------------------------------

const fn facts(compute: ComputeChoice, is_ray: bool) -> JobFacts {
    JobFacts { compute, is_ray }
}

#[test]
fn each_state_has_its_one_big_button_and_its_edit_flag() {
    let mut done = still(1, RenderJobState::Done);
    done.result_path = Some("/out/gem.png".to_string());
    let cases = [
        (still(1, RenderJobState::Queued), 1, true, false),
        (still(1, RenderJobState::Running), 1, false, true),
        (still(1, RenderJobState::Paused), 2, true, false),
        (still(1, RenderJobState::Failed), 2, true, false),
        (done, 3, true, false),
        (still(1, RenderJobState::Cancelled), 4, true, false),
    ];
    for (meta, primary, can_edit, show_cancel) in cases {
        let row = single(&meta, None);
        assert_eq!(row.primary_action, primary, "{:?}", meta.state);
        assert_eq!(row.has(RowFlag::CanEdit), can_edit, "{:?}", meta.state);
        assert_eq!(
            row.has(RowFlag::ShowCancel),
            show_cancel,
            "{:?}",
            meta.state
        );
        for flag in [
            RowFlag::HasMenu,
            RowFlag::CanDuplicate,
            RowFlag::CanCopy,
            RowFlag::CanLoadView,
        ] {
            assert!(row.has(flag), "{flag:?}");
        }
        assert_eq!(row.label_tooltip, "Job 1");
    }
    // A finished job with no result file has nothing to show.
    assert_eq!(
        single(&still(1, RenderJobState::Done), None).primary_action,
        0
    );
}

#[test]
fn the_compute_badge_and_the_kind_line_come_from_the_facts() {
    let queued = still(1, RenderJobState::Queued);
    assert_eq!(single(&queued, None).compute_label, "");
    let words = [
        (ComputeChoice::Local, "Local Only"),
        (ComputeChoice::Remote, "Remote Only"),
        (ComputeChoice::Both, "Local + Remote"),
    ];
    for (choice, label) in words {
        let row = lone_row(&queued, None, Some(facts(choice, false)));
        assert_eq!(row.compute_label, label);
        assert_eq!(row.kind_text, "Still Image");
        assert!(row.has(RowFlag::IsStill));
    }
    let ray = lone_row(&queued, None, Some(facts(ComputeChoice::Local, true)));
    assert!(ray.kind_text.contains("Ray-Traced"));
    let clip = lone_row(
        &video(2, RenderJobState::Paused, 3),
        None,
        Some(facts(ComputeChoice::Both, false)),
    );
    assert!(!clip.has(RowFlag::IsStill));
    assert_eq!(clip.kind_text, "Tilt Video");
}

#[test]
fn the_window_knows_whether_any_job_exists_and_pick_mode_ends_without_one() {
    assert!(!queue_view(&[], false, None, &FactsMap::new()).has_jobs());
    let one = [still(1, RenderJobState::Done)];
    assert!(queue_view(&one, false, None, &FactsMap::new()).has_jobs());
    assert!(rows::pick_mode_after_publish(true, true, true));
    assert!(!rows::pick_mode_after_publish(true, false, true));
    assert!(!rows::pick_mode_after_publish(true, true, false));
    assert!(!rows::pick_mode_after_publish(false, true, true));
}

/// Queues `job` in `db` in `state` with `frames_done` finished frames.
fn queue_row(db: &Database, job: &RenderJobFile, state: RenderJobState, frames_done: u32) -> i64 {
    let text = codec::to_text(job).expect("the job encodes");
    let id = db
        .add_render_job(
            &NewRenderJob {
                kind: RenderJobKind::Still,
                label: &job.label,
                summary: "A summary",
                frames_total: 1,
                output_path: &job.output,
                snapshot_version: job.format,
                snapshot: &text,
            },
            1,
        )
        .expect("the job is added");
    db.set_render_job_state(id, state, None, 2).expect("state");
    db.set_render_job_progress(id, state, frames_done, 2)
        .expect("progress");
    id
}

fn plain_job(label: &str) -> RenderJobFile {
    let mut job = file(TOKEN_A, label, "/out/gem.png", None, still_kind());
    job.format = pleochroma_render_jobs::format_for(&job);
    job
}

fn compute_of(db: &Database, id: i64) -> ComputeChoice {
    let row = db.get_render_job(id).expect("reads").expect("exists");
    codec::from_text(&row.snapshot)
        .expect("decodes")
        .compute
        .target
}

/// Makes the write of job `id` fail in the library of `file`.
fn refuse_updates_of(file: &std::path::Path, id: i64) -> rusqlite::Connection {
    let other = rusqlite::Connection::open(file).expect("connection");
    other
        .execute_batch(&format!(
            "CREATE TRIGGER refuse BEFORE UPDATE ON render_jobs WHEN NEW.job_id = {id} \
             BEGIN SELECT RAISE(ABORT, 'refused'); END;"
        ))
        .expect("trigger");
    other
}

#[test]
fn the_compute_menu_writes_a_group_in_one_transaction() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("queue.sqlite");
    let db = Database::new(file.to_str()).expect("vault");
    let ids: Vec<i64> = ["a", "b", "c"]
        .into_iter()
        .map(|label| queue_row(&db, &plain_job(label), RenderJobState::Queued, 0))
        .collect();
    let trigger = refuse_updates_of(&file, ids[1]);
    let rows = db.list_render_jobs().expect("lists");
    let refused = apply_bulk_compute(&db, &rows, ComputeChoice::Both, None);
    assert_eq!(refused.refused, 3);
    assert_eq!(refused.written, [] as [i64; 0]);
    assert!(ids.iter().all(|&id| compute_of(&db, id) == ComputeChoice::Local));

    trigger.execute_batch("DROP TRIGGER refuse").expect("drop");
    let written = apply_bulk_compute(&db, &rows, ComputeChoice::Both, None);
    assert_eq!(written.written, ids);
    let rows = db.list_render_jobs().expect("lists");
    let again = apply_bulk_compute(&db, &rows, ComputeChoice::Both, None);
    assert_eq!(again.already, 3);

    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("queue.sqlite");
    let db = Database::new(file.to_str()).expect("vault");
    let ids: Vec<i64> = (0..70)
        .map(|_| queue_row(&db, &plain_job("many"), RenderJobState::Queued, 0))
        .collect();
    let _trigger = refuse_updates_of(&file, ids[65]);
    let rows = db.list_render_jobs().expect("lists");
    let outcome = apply_bulk_compute(&db, &rows, ComputeChoice::Both, None);
    assert_eq!(outcome.written, ids[..64]);
    assert_eq!(outcome.refused, 6);
}

/// A bulk change of the compute target writes a video with stale overlay curves back with
/// its curves and their stamp unchanged. Fails when it is refused or stamped as current.
#[test]
fn bulk_compute_keeps_stale_curves_and_their_stamp() {
    use pleochroma_render_jobs::job::{MetricCurvesData, OverlayMetric, OverlaySelection};
    let db = Database::new(Some(":memory:")).expect("vault");
    let mut job = file(TOKEN_A, "v", "/out/frames", None, super::video_kind());
    let pleochroma_render_jobs::JobKind::TiltVideo(video) = &mut job.kind else {
        panic!("a video");
    };
    video.overlay = OverlaySelection::default().with(OverlayMetric::Brilliance, true);
    let flat = vec![0.5_f32; 181];
    video.set_curves(
        vec![MetricCurvesData {
            brilliance: flat.clone(),
            windowing: flat.clone(),
            extinction: flat,
        }],
        1,
    );
    job.format = pleochroma_render_jobs::format_for(&job);
    let id = queue_row(&db, &job, RenderJobState::Queued, 0);

    let before = db.list_render_jobs().expect("lists");
    let outcome = apply_bulk_compute(&db, &before, ComputeChoice::Both, None);
    assert_eq!(outcome.written, [id]);
    let row = db.get_render_job(id).expect("reads").expect("exists");
    let stored = codec::from_text(&row.snapshot).expect("decodes");
    assert_eq!(stored.compute.target, ComputeChoice::Both);
    assert_eq!(stored.kind, job.kind);
}

/// Bulk compute stores the choice in waiting, paused and failed jobs (a Ray-Traced one too),
/// skips the running one, and never changes a state or a frame count.
#[test]
fn bulk_compute_skips_and_counts_and_changes_no_state() {
    let db = Database::new(Some(":memory:")).expect("vault");
    let queued = queue_row(&db, &plain_job("a"), RenderJobState::Queued, 0);
    let failed = queue_row(&db, &plain_job("b"), RenderJobState::Failed, 0);
    let paused = queue_row(&db, &plain_job("c"), RenderJobState::Paused, 0);
    let done = queue_row(&db, &plain_job("d"), RenderJobState::Done, 1);
    let running = queue_row(&db, &plain_job("e"), RenderJobState::Running, 0);
    let mut ray_job = plain_job("f");
    ray_job.engine = pleochroma::renderer::engine::EngineSpec {
        engine: pleochroma::renderer::engine::RenderEngine::RayTraced,
        ray: pleochroma::renderer::engine::RayOptions::default(),
    };
    ray_job.scene.engine = ray_job.engine;
    ray_job.format = pleochroma_render_jobs::format_for(&ray_job);
    let ray = queue_row(&db, &ray_job, RenderJobState::Queued, 0);

    let before = db.list_render_jobs().expect("lists");
    // The paused job is the one the controller says renders now (a stale row): it is skipped.
    let outcome = apply_bulk_compute(&db, &before, ComputeChoice::Both, Some(paused));
    assert_eq!(
        outcome,
        BulkOutcome {
            written: vec![queued, failed, ray],
            already: 0,
            had_started: 1,
            held: 0,
            conflicts: 0,
            refused: 0,
            first_refusal: None,
            switched_off: Vec::new(),
        }
    );
    // A Ray-Traced job takes a remote choice like any other (the rule that kept it local is
    // gone).
    for id in [queued, failed, ray] {
        assert_eq!(compute_of(&db, id), ComputeChoice::Both);
    }
    for id in [paused, done, running] {
        assert_eq!(compute_of(&db, id), ComputeChoice::Local);
    }

    // No state, frame count, label or position moved.
    let after = db.list_render_jobs().expect("lists");
    for (old, new) in before.iter().zip(&after) {
        assert_eq!(
            (&old.state, old.frames_done, &old.label, old.position),
            (&new.state, new.frames_done, &new.label, new.position)
        );
    }

    // Asking again: the three stored jobs already have it, the paused one is written now.
    let again = apply_bulk_compute(&db, &after, ComputeChoice::Both, None);
    assert_eq!(again.written, [paused]);
    assert_eq!(again.already, 3);

    // Local Only is written for all four waiting, paused and failed jobs, the Ray-Traced one
    // included.
    // The listing is read again: the paused row was rewritten just above, and a write against
    // the old listing is a conflict (the rows carry their expected state).
    let current = db.list_render_jobs().expect("lists");
    let local = apply_bulk_compute(&db, &current, ComputeChoice::Local, None);
    assert_eq!(local.written.len(), 4);
    assert_eq!(local.already, 0);
    assert_eq!(compute_of(&db, queued), ComputeChoice::Local);
    assert_eq!(compute_of(&db, ray), ComputeChoice::Local);
}
