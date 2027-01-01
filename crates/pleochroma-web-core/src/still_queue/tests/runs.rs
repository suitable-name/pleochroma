//! A run from start to delivery: the queue switches, the attempts, the interrupted run and the
//! commits that fail.

use pleochroma_render_jobs::{
    rows::UNCONFIRMED_DOWNLOAD,
    run::{FailureKind, JobOutcome},
    state::{BEING_CANCELLED, JobCommand, StopReason, StopRequest},
};

use super::*;
use crate::still_queue::plan::{EditChange, StillValues};

fn finish(id: i64, attempt: u32, outcome: JobOutcome) -> Command {
    Command::Finish {
        id,
        attempt,
        outcome,
    }
}

fn done() -> JobOutcome {
    JobOutcome::Done {
        result: std::path::PathBuf::from("gem.png"),
        note: None,
    }
}

const STOPPED: JobOutcome = JobOutcome::Stopped {
    frames_done: Some(0),
};

#[test]
fn a_run_ends_done_then_delivered_and_the_queue_goes_on() {
    let mut page = Page::three();
    let (id, attempt) = page.render_next();
    assert_eq!((id, attempt), (1, 1));
    assert_eq!(
        page.queue.plan(Command::BeginNext, NOW),
        Err(Refusal::AlreadyRunning)
    );
    let commit = page.run(finish(id, attempt, done()));
    assert_eq!(commit.delivering, Some((1, 1)));
    assert!(page.queue.is_running());
    assert_eq!(page.meta(1).state, "done");
    let view = page.queue.view(None, false);
    assert_eq!(view.list.rows[0].progress_text, "Downloaded: gem.png");
    page.run(Command::DeliveryConfirmed { id, attempt });
    assert_eq!(
        page.queue
            .plan(Command::DeliveryConfirmed { id, attempt }, NOW),
        Err(Refusal::NotThisRun)
    );
    assert_eq!(page.run(Command::BeginNext).started, Some((2, 1)));
}

#[test]
fn a_result_of_another_attempt_is_refused() {
    let mut page = Page::three();
    let (id, first) = page.render_next();
    page.run(Command::Row(id, JobCommand::Pause));
    page.run(finish(id, first, STOPPED));
    page.run(Command::Row(id, JobCommand::Resume));
    let (again, second) = page.render_next();
    assert_eq!((again, second), (1, 2));
    let before = page.jobs.clone();
    assert_eq!(
        page.queue.plan(finish(id, first, done()), NOW),
        Err(Refusal::NotThisRun)
    );
    assert_eq!(page.jobs, before);
    page.run(finish(id, second, done()));
    assert_eq!(
        page.queue
            .plan(Command::DeliveryConfirmed { id, attempt: first }, NOW),
        Err(Refusal::NotThisRun)
    );
}

#[test]
fn pausing_a_row_lets_the_queue_go_on_and_pause_queue_does_not() {
    let mut page = Page::three();
    let (id, attempt) = page.render_next();
    let commit = page.run(Command::Row(id, JobCommand::Pause));
    let pause = StopRequest::default().with(StopReason::Pause);
    assert_eq!(commit.stop, Some((1, pause)));
    assert!(commit.writes_nothing());
    assert_eq!(
        page.queue.plan(Command::StartQueue, NOW),
        Err(Refusal::StillStopping)
    );
    page.run(finish(id, attempt, STOPPED));
    assert_eq!(page.meta(1).state, "paused");
    assert!(page.queue.is_running());

    let (id, attempt) = page.run(Command::BeginNext).started.expect("job 2");
    let commit = page.run(Command::PauseQueue);
    let pause_queue = StopRequest::default().with(StopReason::PauseQueue);
    assert_eq!(commit.stop, Some((2, pause_queue)));
    page.run(finish(id, attempt, STOPPED));
    assert_eq!(page.states(), ["paused", "paused", "queued"]);
    assert!(!page.queue.is_running());
    assert_eq!(
        page.queue.plan(Command::BeginNext, NOW),
        Err(Refusal::QueueNotRunning)
    );
}

/// Three jobs, the first one rendering and cancelled.
fn cancelled_while_rendering() -> Page {
    let mut page = Page::three();
    page.render_next();
    page.run(Command::Row(1, JobCommand::Cancel));
    page
}

#[test]
fn cancel_then_pause_queue_is_cancelled_in_the_browser() {
    let mut page = cancelled_while_rendering();
    page.run(Command::PauseQueue);
    page.run(finish(1, 1, STOPPED));
    assert_eq!(page.meta(1).state, "cancelled");
    assert!(!page.queue.is_running());

    let page = cancelled_while_rendering();
    assert_eq!(
        page.queue.plan(Command::Row(1, JobCommand::Pause), NOW),
        Err(Refusal::Command(BEING_CANCELLED))
    );

    // The request of job 1 is not taken over by job 2.
    let mut page = cancelled_while_rendering();
    page.run(finish(1, 1, STOPPED));
    let (id, attempt) = page.run(Command::BeginNext).started.expect("job 2");
    page.run(Command::PauseQueue);
    page.run(finish(id, attempt, STOPPED));
    assert_eq!(page.meta(2).state, "paused");

    // A queue built again from the stores keeps what was asked.
    let page = cancelled_while_rendering();
    let mut again = StillQueue::load(page.stored(), false).0;
    again.apply(&Commit {
        stop: page.queue.stop_requested(),
        ..Commit::default()
    });
    assert!(
        again
            .stop_requested()
            .is_some_and(|(id, asked)| id == 1 && asked.cancels())
    );
}

#[test]
fn cancel_and_stop_after_current() {
    let mut page = Page::three();
    let (id, attempt) = page.render_next();
    page.run(Command::Row(id, JobCommand::Cancel));
    page.run(finish(id, attempt, STOPPED));
    assert_eq!(page.meta(1).state, "cancelled");

    let (id, attempt) = page.run(Command::BeginNext).started.expect("job 2");
    page.run(Command::StopAfterCurrent(true));
    assert!(page.queue.stop_after_current());
    page.run(finish(
        id,
        attempt,
        JobOutcome::Failed {
            kind: FailureKind::Render,
            message: "boom".to_string(),
            frames_done: Some(0),
        },
    ));
    assert_eq!(page.meta(2).state, "failed");
    assert_eq!(page.meta(2).error_text.as_deref(), Some("boom"));
    assert!(!page.queue.is_running() && !page.queue.stop_after_current());

    // An edited failed job goes back in the queue without a question.
    page.run(Command::Edit {
        id: 2,
        scene_revision: 0,
        change: Box::new(EditChange::Values {
            current: Box::new(scene()),
            values: Box::new(StillValues {
                width: Some(96),
                ..StillValues::default()
            }),
            confirmed: false,
        }),
    });
    assert_eq!(page.meta(2).state, "queued");
    assert_eq!(page.meta(2).error_text, None);
}

#[test]
fn the_queue_stops_when_nothing_waits() {
    let mut page = Page::default();
    page.add();
    let (id, attempt) = page.render_next();
    page.run(finish(id, attempt, done()));
    assert!(!page.queue.is_running());
    assert_eq!(
        page.queue.plan(Command::StartQueue, NOW),
        Err(Refusal::NoWaitingJobs)
    );
}

#[test]
fn a_run_interrupted_by_a_reload_reads_paused_once() {
    let mut page = Page::three();
    page.render_next();
    page.reload(false);
    assert_eq!(page.states(), ["paused", "queued", "queued"]);
    assert_eq!(
        page.meta(1).error_text.as_deref(),
        Some("The app closed while this job was running.")
    );
    assert!(!page.queue.is_running());
    let stored = StillMeta::decode(&page.jobs[&1]).expect("reads");
    assert_eq!(stored.state, "paused");
}

/// A finished job whose hand-over was never confirmed says so after a reload, and
/// nothing is handed over by itself.
#[test]
fn an_unconfirmed_download_is_said_after_a_reload() {
    let mut page = Page::three();
    let (id, attempt) = page.render_next();
    page.run(finish(id, attempt, done()));
    page.reload(false);
    assert_eq!(page.queue.delivering(), None);
    let view = page.queue.view(None, false);
    assert_eq!(view.list.rows[0].progress_text, UNCONFIRMED_DOWNLOAD);
    page.run(Command::Row(1, JobCommand::Restart));
    assert_eq!(page.meta(1).state, "queued");
}

#[test]
fn a_failed_hand_over_fails_the_job() {
    let mut page = Page::three();
    let (id, attempt) = page.render_next();
    page.run(finish(id, attempt, done()));
    page.run(Command::DeliveryFailed {
        id,
        attempt,
        reason: "The download failed.".to_string(),
    });
    assert_eq!(page.meta(1).state, "failed");
    assert_eq!(
        page.meta(1).error_text.as_deref(),
        Some("The download failed.")
    );
}

/// A run whose end cannot be stored is never announced: the queue stops and the row
/// reads as a reload would show it, and the next command still commits.
#[test]
fn a_terminal_commit_that_fails_stops_the_queue() {
    let mut page = Page::three();
    let (id, attempt) = page.render_next();
    let commit = page
        .queue
        .plan(finish(id, attempt, done()), NOW)
        .expect("finishes");
    page.queue.commit_failed(&commit, "The storage is full.");
    assert_eq!(page.meta(1).state, "paused");
    assert_eq!(
        page.meta(1).error_text.as_deref(),
        Some("The storage is full.")
    );
    assert!(!page.queue.is_running());
    assert_eq!(page.queue.delivering(), None);
    page.run(Command::Row(1, JobCommand::Resume));
    assert_eq!(page.meta(1).state, "queued");
}
