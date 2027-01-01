use super::{
    JobController, Running,
    desk::read_listing,
    ownership::{ClaimedRow, Look, RunOwner, claim_row, recover_abandoned, store_outcome},
    start::{Claimed, claim_start},
};
use crate::{
    bridge::{
        export_thread::{ExportParams, RemoteSelection, SceneSnapshot},
        render_thread::RenderContext,
    },
    gui::{
        messages::MessageKind,
        render_jobs::{
            convert::{self, StillJobInputs},
            rows::queue_view,
        },
    },
    settings::{SettingsFile, SettingsPersister},
};
use pleochroma::{
    color::ColorSpace,
    renderer::engine::{EngineSpec, RenderEngine},
};
use pleochroma_render_jobs::{
    ComputeChoice, FailureKind, JobOutcome, RenderJobFile, codec,
    job::DesignInfo,
    state::{APP_CLOSING_NOTE, INTERRUPTED_NOTE, JobCommand, StopReason},
};
use pleochroma_vault::{
    db::sqlite::{Database, ExpectedRow, RenderJobKind, RenderJobState, UpdatedJob},
    model::render_job::{NewRenderJob, RenderJob},
};
use slint::Weak;
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

pub(super) fn vaults(dir: &Path) -> (JobController, Database) {
    let path = dir.join("queue.sqlite");
    let path = path.to_str().expect("UTF-8 vault path");
    let first = Database::new(Some(path)).expect("first vault");
    let second = Database::new(Some(path)).expect("second vault");
    let settings = SettingsPersister::spawn(dir.join("settings.json"), SettingsFile::default());
    let controller = JobController::new(
        Weak::default(),
        Arc::new(Mutex::new(first)),
        Arc::new(Mutex::new(RenderContext::default())),
        Arc::new(settings),
    );
    (controller, second)
}

pub(super) fn job(label: &str) -> RenderJobFile {
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("scene");
    let mut job = convert::build_still_job(
        &StillJobInputs {
            scene: &scene,
            params: ExportParams {
                engine: EngineSpec::default(),
                width: 16,
                height: 16,
                samples_per_pixel: 1,
                max_bounces: 4,
            },
            color_space: ColorSpace::Srgb,
            remote: &RemoteSelection::local_only(),
            output: Path::new("gem.png"),
            label: label.to_string(),
            design: DesignInfo::default(),
            preset_label: String::new(),
            adaptive: None,
            path_cache: None,
        },
        1,
    )
    .expect("job");
    job.compute.target = ComputeChoice::Remote;
    job.format = pleochroma_render_jobs::format_for(&job);
    job
}

pub(super) fn insert(db: &Database, label: &str, snapshot: &str) -> i64 {
    db.add_render_job(
        &NewRenderJob {
            kind: RenderJobKind::Still,
            label,
            summary: "test",
            frames_total: 1,
            output_path: "gem.png",
            snapshot_version: 1,
            snapshot,
        },
        1,
    )
    .expect("add job")
}

pub(super) fn queue(db: &Database, label: &str) -> i64 {
    insert(db, label, &codec::to_text(&job(label)).expect("encode job"))
}

/// Claims job `id` of `controller`'s own library and marks it as running.
pub(super) fn start(
    controller: &JobController,
    id: i64,
) -> anyhow::Result<Option<(Arc<RunOwner>, RenderJobFile)>> {
    let db = controller.db.lock().expect("library");
    Ok(match claim_start(&db, &controller.db, id)? {
        Claimed::Started(started) => Some((started.owner, started.job)),
        Claimed::Held | Claimed::NotWaiting => None,
    })
}

pub(super) fn row(db: &Database, id: i64) -> RenderJob {
    db.get_render_job(id)
        .expect("read row")
        .expect("row exists")
}

pub(super) fn external_edit(
    db: &Database,
    id: i64,
    state: Option<RenderJobState>,
    make_ray: bool,
) {
    let before = row(db, id);
    let mut job = codec::from_text(&before.snapshot).expect("decode job");
    if make_ray {
        job.engine.engine = RenderEngine::RayTraced;
        // A Ray-Traced job's sample count is its anti-aliasing tap count
        // (`RenderJobFile::validate`): the job holds one sample.
        job.engine.ray.aa_taps = 1;
        job.scene.engine = job.engine;
        job.format = pleochroma_render_jobs::format_for(&job);
    }
    job.label = "second window".to_string();
    let expected = ExpectedRow::from_meta(&before.meta);
    let updated = UpdatedJob {
        label: job.label.clone(),
        summary: before.meta.summary,
        output_path: before.meta.output_path,
        frames_total: before.meta.frames_total,
        snapshot_version: job.format,
        snapshot: codec::to_text(&job).expect("encode edited job"),
        new_state: state,
        reset_progress: false,
    };
    assert!(
        db.update_render_job_at(id, &expected, &updated, 7)
            .expect("edit row")
    );
}

pub(super) fn outcome() -> JobOutcome {
    JobOutcome::Done {
        result: "gem.png".into(),
        note: None,
    }
}

#[test]
fn start_uses_what_the_previous_claimant_left_and_only_one_window_can_execute() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let edited = queue(&b, "edited");
    let paused = queue(&b, "paused");
    let done = queue(&b, "done");
    a.refresh();
    for (id, state) in [
        (edited, None),
        (paused, Some(RenderJobState::Paused)),
        (done, Some(RenderJobState::Done)),
    ] {
        let hold = b.claim_render_job(id).expect("claim").expect("other owner");
        assert!(start(&a, id).expect("start while held").is_none());
        external_edit(&b, id, state, true);
        drop(hold);
    }
    assert!(start(&a, paused).expect("paused").is_none());
    assert!(start(&a, done).expect("done").is_none());
    let (run, fresh) = start(&a, edited)
        .expect("start edited")
        .expect("started");
    assert_eq!(fresh.label, "second window");
    assert!(fresh.engine.is_ray());
    assert_eq!(row(&b, edited).meta.state, RenderJobState::Running);
    assert!(
        b.claim_render_job(edited)
            .expect("try second owner")
            .is_none()
    );
    assert!(run.finish(&outcome()).expect("store outcome"));
    assert_eq!(row(&b, edited).meta.state, RenderJobState::Done);
    drop(run);
    assert!(
        b.claim_render_job(edited)
            .expect("released claim")
            .is_some()
    );
}

#[test]
fn start_rejects_an_edit_after_read_and_a_bad_snapshot_releases_the_claim() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let id = queue(&b, "queued");
    let library = a.db.lock().expect("library");
    let ClaimedRow::Acquired(claim, old_row) = claim_row(&library, id).expect("claim and read")
    else {
        panic!("job must be claimable");
    };
    // A legacy writer can change the revision without checking the claim.
    external_edit(&b, id, None, true);
    assert!(RunOwner::new(&library, Arc::clone(&a.db), claim, *old_row).is_err());
    drop(library);
    assert_eq!(row(&b, id).meta.state, RenderJobState::Queued);
    assert!(b.claim_render_job(id).expect("released claim").is_some());

    let invalid = insert(&b, "broken", "not a job");
    assert!(start(&a, invalid).is_err());
    let invalid_row = row(&b, invalid);
    assert_eq!(invalid_row.meta.state, RenderJobState::Failed);
    assert!(invalid_row.meta.error_text.is_some());
    assert!(
        b.claim_render_job(invalid)
            .expect("released claim")
            .is_some()
    );
}

#[test]
fn live_foreign_owner_is_protected_and_a_genuinely_abandoned_run_is_recoverable() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (b, a) = vaults(dir.path());
    let id = queue(&a, "legacy worker");
    // Recovery touches running jobs only.
    let waiting = queue(&a, "waiting");
    let finished = queue(&a, "finished");
    a.set_render_job_state(finished, RenderJobState::Done, None, 2)
        .expect("mark done");
    let hold = a.claim_render_job(id).expect("claim").expect("first owner");
    a.set_render_job_state(id, RenderJobState::Running, None, 2)
        .expect("mark running");
    a.set_render_job_progress(id, RenderJobState::Running, 1, 3)
        .expect("record frame");
    b.refresh();
    b.command(id, JobCommand::Pause);
    b.command(id, JobCommand::Cancel);
    let recover = || recover_abandoned(&b.db.lock().expect("library"), Look::AtStart);
    assert_eq!(recover().expect("startup recovery"), 0);
    assert_eq!(row(&a, id).meta.state, RenderJobState::Running);

    // Losing the OS lock without ever persisting a terminal outcome is the state after a crash.
    drop(hold);
    assert_eq!(recover().expect("startup recovery"), 1);
    let recovered = row(&a, id).meta;
    assert_eq!(recovered.state, RenderJobState::Paused);
    assert_eq!(recovered.frames_done, 1);
    assert_eq!(recovered.error_text.as_deref(), Some(INTERRUPTED_NOTE));
    assert_eq!(recovered.started_at, Some(2));
    assert_eq!(row(&a, waiting).meta.state, RenderJobState::Queued);
    assert_eq!(row(&a, finished).meta.state, RenderJobState::Done);
    b.refresh();
    b.command(id, JobCommand::Resume);
    assert_eq!(row(&a, id).meta.state, RenderJobState::Queued);
    let (resumed, _) = start(&b, id).expect("start").expect("resumed");
    assert!(resumed.finish(&outcome()).expect("finish recovered job"));
}

#[test]
fn close_keeps_worker_claim_and_a_completed_publication_can_finish_after_close() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let id = queue(&b, "picture");
    let (worker, _) = start(&a, id).expect("start").expect("owner");
    assert!(worker.record_frame(1).expect("frame"));
    a.state.borrow_mut().current = Some(Running {
        owner: Arc::clone(&worker),
        activity_id: None,
        pausing: false,
        result_waits: false,
    });
    drop(a);
    let paused = row(&b, id).meta;
    assert_eq!(paused.state, RenderJobState::Paused);
    assert_eq!(paused.error_text.as_deref(), Some(APP_CLOSING_NOTE));
    assert_eq!(paused.frames_done, 1);
    assert!(b.claim_render_job(id).expect("still claimed").is_none());
    assert!(worker.finish(&outcome()).expect("finish publication"));
    let done = row(&b, id).meta;
    assert_eq!(done.state, RenderJobState::Done);
    assert_eq!(done.frames_done, 1);
    assert_eq!(done.result_path.as_deref(), Some("gem.png"));
    assert_eq!(done.error_text, None);
    drop(worker);
    assert!(b.claim_render_job(id).expect("claim released").is_some());
}

#[test]
fn changed_running_revision_refuses_old_frame_and_terminal_writes() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let frame = queue(&b, "frames");
    let terminal = queue(&b, "finish");
    let (frame_owner, _) = start(&a, frame).expect("start").expect("owner");
    let (terminal_owner, _) = start(&a, terminal).expect("start").expect("owner");
    external_edit(&b, frame, None, false);
    external_edit(&b, terminal, None, false);
    assert!(!frame_owner.record_frame(1).expect("refuse old frame"));
    assert!(
        !terminal_owner
            .finish(&outcome())
            .expect("refuse old outcome")
    );
    assert_eq!(row(&b, frame).meta.frames_done, 0);
    let retained = row(&b, terminal).meta;
    assert_eq!(retained.label, "second window");
    assert_eq!(retained.state, RenderJobState::Running);
    assert_eq!(retained.result_path, None);
}

#[test]
fn a_delayed_finish_cannot_tear_down_another_run() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let id = queue(&b, "picture");
    let (old, _) = start(&a, id).expect("start").expect("old run");
    assert!(old.finish(&outcome()).expect("finish old"));
    // A replacement controller can be using a different vault with the same numeric job id.
    let replacement = tempfile::tempdir().expect("second temp dir");
    let (a, b) = vaults(replacement.path());
    let other = queue(&b, "next");
    assert_eq!(other, id);
    let (current, _) = start(&a, other).expect("start").expect("current run");
    let mut state = a.state.borrow_mut();
    state.current = Some(Running {
        owner: Arc::clone(&current),
        activity_id: None,
        pausing: false,
        result_waits: false,
    });
    state.queue_running = true;
    state.stop_after_current = true;
    drop(state);
    a.on_finished(&old, &outcome(), Ok(true));
    assert!(a.state.borrow().stop_after_current);
    assert!(Arc::ptr_eq(
        &a.state
            .borrow()
            .current
            .as_ref()
            .expect("current run")
            .owner,
        &current
    ));
    current.request_stop(StopReason::Pause);
    assert!(
        current
            .finish(&JobOutcome::Stopped {
                frames_done: Some(0)
            })
            .expect("finish current")
    );
}

#[test]
fn two_controllers_sharing_an_in_memory_vault_respect_the_live_owner() {
    let dir = tempfile::tempdir().expect("temp dir");
    let shared = Arc::new(Mutex::new(
        Database::new(Some(":memory:")).expect("in-memory vault"),
    ));
    let context = Arc::new(Mutex::new(RenderContext::default()));
    let settings = Arc::new(SettingsPersister::spawn(
        dir.path().join("settings.json"),
        SettingsFile::default(),
    ));
    let a = JobController::new(
        Weak::default(),
        Arc::clone(&shared),
        Arc::clone(&context),
        Arc::clone(&settings),
    );
    let b = JobController::new(Weak::default(), shared, context, settings);
    let id = queue(&a.db.lock().expect("library"), "one job");
    let (active, _) = start(&a, id).expect("start").expect("first owner");
    assert!(start(&b, id).expect("try to start").is_none());
    assert_eq!(
        recover_abandoned(&b.db.lock().expect("library"), Look::AtStart).expect("recovery"),
        0
    );
    b.refresh();
    b.command(id, JobCommand::Cancel);
    let stored = || row(&b.db.lock().expect("library"), id).meta.state;
    assert_eq!(stored(), RenderJobState::Running);
    assert!(active.record_frame(1).expect("frame"));
    assert!(active.finish(&outcome()).expect("finish"));
    assert_eq!(stored(), RenderJobState::Done);
}

/// The error of a write while another process holds the library.
fn busy() -> anyhow::Result<bool> {
    let code = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY);
    Err(anyhow::Error::from(rusqlite::Error::SqliteFailure(code, None))
        .context("Failed to end render job 1"))
}

#[test]
fn an_outcome_waits_for_the_library_and_is_stored_then() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let id = queue(&b, "picture");
    let (owner, _) = start(&a, id).expect("start").expect("owner");
    let mut writes = 0;
    let mut waits = Vec::new();
    let wrote = store_outcome(
        || {
            writes += 1;
            if writes <= 20 {
                busy()
            } else {
                owner.finish(&outcome())
            }
        },
        |tries| {
            waits.push(tries);
            true
        },
    );
    assert!(wrote.expect("stored"));
    assert_eq!(waits, (1..=20).collect::<Vec<_>>());
    let after = row(&b, id).meta;
    assert_eq!(after.state, RenderJobState::Done);
    assert_eq!(after.result_path.as_deref(), Some("gem.png"));

    // Told to stop: one last try.
    let (mut writes, mut waits) = (0, 0);
    let stopped = store_outcome(
        || {
            writes += 1;
            busy()
        },
        |_| {
            waits += 1;
            false
        },
    );
    assert!(stopped.is_err());
    assert_eq!((writes, waits), (2, 1));

    let constraint = || {
        let code = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT);
        Err(anyhow::Error::from(rusqlite::Error::SqliteFailure(code, None)))
    };
    let answers: [(StoreWrite, Option<bool>); 3] =
        [(constraint, None), (|| Ok(false), Some(false)), (|| Ok(true), Some(true))];
    for (write, expected) in answers {
        let mut writes = 0;
        let answer = store_outcome(
            || {
                writes += 1;
                write()
            },
            |_| panic!("nothing to wait for"),
        );
        assert_eq!(answer.ok(), expected);
        assert_eq!(writes, 1);
    }
}

/// A write of an outcome, as `store_outcome` calls it.
type StoreWrite = fn() -> anyhow::Result<bool>;

#[test]
fn a_job_of_a_crashed_window_is_found_while_the_program_runs() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (b, a) = vaults(dir.path());
    let id = queue(&a, "crashed");
    let hold = a.claim_render_job(id).expect("claim").expect("first owner");
    a.set_render_job_state(id, RenderJobState::Running, None, 2)
        .expect("mark running");
    a.set_render_job_progress(id, RenderJobState::Running, 1, 3)
        .expect("record frame");
    b.refresh();
    b.look_for_abandoned();
    assert_eq!(row(&a, id).meta.state, RenderJobState::Running);

    drop(hold);
    b.look_for_abandoned();
    let found = row(&a, id).meta;
    assert_eq!(found.state, RenderJobState::Paused);
    assert_eq!(found.error_text.as_deref(), Some(INTERRUPTED_NOTE));
    assert_eq!(found.frames_done, 1);
    assert_eq!(b.metas.borrow()[0].state, RenderJobState::Paused);

    let own = queue(&a, "own");
    let _worker = run_as_current(&b, own);
    b.look_for_abandoned();
    assert_eq!(row(&a, own).meta.state, RenderJobState::Running);

    for look in [Look::WhileRunning, Look::AtStart] {
        let memory = Database::new(Some(":memory:")).expect("in-memory vault");
        let unheld = queue(&memory, "unheld");
        memory
            .set_render_job_state(unheld, RenderJobState::Running, None, 2)
            .expect("mark running");
        assert_eq!(recover_abandoned(&memory, look).expect("recovery"), 1);
        assert_eq!(row(&memory, unheld).meta.state, RenderJobState::Paused);
    }
}

#[test]
fn a_library_with_one_more_column_still_runs_its_jobs() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    rusqlite::Connection::open(b.path().expect("disk vault"))
        .expect("connection")
        .execute_batch("ALTER TABLE render_jobs ADD COLUMN extra TEXT")
        .expect("add a column");
    let id = queue(&b, "picture");
    let (owner, _) = start(&a, id).expect("start").expect("owner");
    assert!(owner.record_frame(1).expect("frame"));
    assert!(owner.finish(&outcome()).expect("finish"));
    let done = row(&b, id).meta;
    assert_eq!(done.state, RenderJobState::Done);
    assert_eq!(done.result_path.as_deref(), Some("gem.png"));
}

/// Makes job `id` the running one of `controller`, with the queue on.
fn run_as_current(controller: &JobController, id: i64) -> Arc<RunOwner> {
    let (worker, _) = start(controller, id).expect("start").expect("owner");
    let mut state = controller.state.borrow_mut();
    state.current = Some(Running {
        owner: Arc::clone(&worker),
        activity_id: None,
        pausing: false,
        result_waits: false,
    });
    state.queue_running = true;
    drop(state);
    controller.refresh();
    worker
}

const STOPPED: JobOutcome = JobOutcome::Stopped {
    frames_done: Some(0),
};

#[test]
fn cancel_then_pause_queue_or_close_leaves_the_job_cancelled() {
    let first = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(first.path());
    let id = queue(&b, "picture");
    let worker = run_as_current(&a, id);
    a.command(id, JobCommand::Cancel);
    a.pause_queue();
    assert!(worker.finish(&STOPPED).expect("finish"));
    assert_eq!(row(&b, id).meta.state, RenderJobState::Cancelled);
    assert!(!a.state.borrow().queue_running);

    let second = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(second.path());
    let id = queue(&b, "picture");
    let worker = run_as_current(&a, id);
    a.command(id, JobCommand::Cancel);
    drop(a);
    let closed = row(&b, id).meta;
    assert_eq!(closed.state, RenderJobState::Cancelled);
    assert_eq!(closed.error_text, None);
    assert!(worker.finish(&outcome()).expect("finish publication"));
    assert_eq!(row(&b, id).meta.state, RenderJobState::Done);

    let third = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(third.path());
    let id = queue(&b, "picture");
    let _worker = run_as_current(&a, id);
    drop(a);
    let paused = row(&b, id).meta;
    assert_eq!(paused.state, RenderJobState::Paused);
    assert_eq!(paused.error_text.as_deref(), Some(APP_CLOSING_NOTE));
}

#[test]
fn the_close_question_and_the_row_agree_on_a_cancelled_job() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (controller, reader) = vaults(dir.path());
    let paused = "A render job is running. It stops now and waits in the queue as Paused; a tilt video keeps its finished frames.";
    let cancelled = "A render job is being cancelled. Closing now ends it; a tilt video keeps its finished frames.";
    assert_eq!(controller.risk_text(), None);
    controller.state.borrow_mut().starting = true;
    assert_eq!(controller.risk_text(), Some(paused));
    controller.state.borrow_mut().starting = false;

    for (stop, closed_state, words) in [
        (None, RenderJobState::Paused, paused),
        (Some(StopReason::PauseQueue), RenderJobState::Paused, paused),
        (Some(StopReason::Cancel), RenderJobState::Cancelled, cancelled),
    ] {
        let id = queue(&reader, "picture");
        let worker = run_as_current(&controller, id);
        assert!(worker.record_frame(1).expect("record a completed frame"));
        if let Some(reason) = stop {
            worker.request_stop(reason);
        }

        assert_eq!(controller.risk_text(), Some(words));
        worker.store_closing_state();
        let closed = row(&reader, id).meta;
        assert_eq!(closed.state, closed_state);
        assert_eq!(closed.frames_done, 1);
        assert_eq!(
            closed.error_text.as_deref(),
            (closed_state == RenderJobState::Paused).then_some(APP_CLOSING_NOTE)
        );
        controller.state.borrow_mut().current = None;
    }
}

#[test]
fn a_pause_after_cancel_says_why_it_does_nothing() {
    let first = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(first.path());
    let id = queue(&b, "picture");
    let worker = run_as_current(&a, id);
    a.command(id, JobCommand::Cancel);
    a.command(id, JobCommand::Pause);
    assert_eq!(
        *a.said.borrow(),
        [(
            "This job is being cancelled. Use Restart to render it again.".to_owned(),
            MessageKind::Info
        )]
    );
    assert!(worker.stop_request().cancels());

    let second = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(second.path());
    let id = queue(&b, "picture");
    let worker = run_as_current(&a, id);
    a.command(id, JobCommand::Pause);
    a.command(id, JobCommand::Cancel);
    assert_eq!(*a.said.borrow(), [] as [(String, MessageKind); 0]);
    assert!(worker.stop_request().cancels());
}

/// A run that did not look at its frames leaves the row's count; a count the run knows
/// replaces it.
#[test]
fn a_run_that_ends_before_it_looks_keeps_the_rows_frames() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let video = |label: &str| {
        let id = b
            .add_render_job(
                &NewRenderJob {
                    kind: RenderJobKind::TiltVideo,
                    label,
                    summary: "test",
                    frames_total: 181,
                    output_path: "frames",
                    snapshot_version: 1,
                    snapshot: &codec::to_text(&job(label)).expect("encode job"),
                },
                1,
            )
            .expect("add job");
        b.set_render_job_progress(id, RenderJobState::Queued, 40, 1)
            .expect("record the frames");
        id
    };
    let failed = |frames_done| JobOutcome::Failed {
        kind: FailureKind::Output,
        message: "no drive".to_owned(),
        frames_done,
    };
    let cases = [
        ("unknown failure", None, failed(None), RenderJobState::Failed, 40),
        (
            "unknown stop",
            Some(41),
            JobOutcome::Stopped { frames_done: None },
            RenderJobState::Paused,
            41,
        ),
        ("none left", None, failed(Some(0)), RenderJobState::Failed, 0),
        ("done", None, outcome(), RenderJobState::Done, 181),
    ];
    for (label, recorded, end, state, frames) in cases {
        let id = video(label);
        let (run, _) = start(&a, id).expect("start").expect("owner");
        if let Some(count) = recorded {
            assert!(run.record_frame(count).expect("frame"), "{label}");
        }
        assert!(run.finish(&end).expect("store outcome"), "{label}");
        let stored = row(&b, id).meta;
        assert_eq!(stored.state, state, "{label}");
        assert_eq!(stored.frames_done, frames, "{label}");
    }
}

#[test]
fn finished_jobs_are_deleted_in_groups_of_claims() {
    assert_eq!(super::CLAIMS_AT_ONCE, 64);
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let snapshot = codec::to_text(&job("many")).expect("encode job");
    let done: Vec<i64> = (0..70).map(|_| insert(&b, "many", &snapshot)).collect();
    for &id in &done {
        b.set_render_job_state(id, RenderJobState::Done, None, 2)
            .expect("mark done");
    }
    let queued = insert(&b, "waiting", &snapshot);
    a.refresh();
    let held = b.claim_render_job(done[2]).expect("claim").expect("owner");
    external_edit(&b, done[4], None, false);

    a.clear_finished();

    let left: Vec<i64> = b
        .list_render_jobs()
        .expect("list")
        .iter()
        .map(|meta| meta.job_id)
        .collect();
    assert_eq!(left, [done[2], done[4], queued]);
    drop(held);
    let locks = std::fs::read_dir(dir.path())
        .expect("folder")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".job-"))
        .count();
    assert_eq!(locks, 0);
}

#[test]
fn bulk_compute_uses_displayed_revisions_and_refreshes_engine_and_compute_labels() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let started = queue(&b, "about to start");
    let changed = queue(&b, "about to edit");
    let unchanged = queue(&b, "selected");
    a.refresh();
    let running = b.claim_render_job(started).expect("claim").expect("owner");
    external_edit(&b, started, Some(RenderJobState::Running), false);
    external_edit(&b, changed, None, true);
    let added = queue(&b, "added later");

    // A snapshot read against older displayed metadata cannot fill the facts cache.
    let displayed: std::collections::HashMap<i64, u32> = a
        .metas
        .borrow()
        .iter()
        .map(|meta| (meta.job_id, meta.revision))
        .collect();
    a.facts.borrow_mut().forget(changed);
    let known = a.facts.borrow().known();
    let listing = read_listing(&a.db.lock().expect("library"), &known).expect("listing");
    a.facts.borrow_mut().take(&displayed, listing.facts);
    assert!(!a.facts.borrow().map().contains_key(&changed));

    a.set_waiting_compute(0);
    for id in [started, changed, added] {
        assert_eq!(
            codec::from_text(&row(&b, id).snapshot)
                .expect("job")
                .compute
                .target,
            ComputeChoice::Remote
        );
    }
    assert_eq!(row(&b, started).meta.state, RenderJobState::Running);
    assert_eq!(
        codec::from_text(&row(&b, unchanged).snapshot)
            .expect("job")
            .compute
            .target,
        ComputeChoice::Local
    );
    let edited = row(&b, changed);
    let facts = a.facts.borrow();
    let listed = std::slice::from_ref(&edited.meta);
    let view = queue_view(listed, false, None, facts.map()).rows.remove(0);
    assert_eq!(view.compute_label, "Remote Only");
    assert!(view.kind_text.contains("Ray-Traced"));
    drop(running);
}
