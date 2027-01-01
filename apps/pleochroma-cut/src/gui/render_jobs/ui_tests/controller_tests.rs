//! Tests of the render queue controller's decisions: what a finished or stopped run turns the
//! job into, and which waiting job runs next.
//!
//! Beside `ui_tests.rs`, so that the parent file stays within 800 lines.

use super::{
    super::controller::{after_finish, next_job},
    still,
};
use pleochroma_render_jobs::{
    FailureKind, JobOutcome,
    state::{APP_CLOSING_NOTE, JobState, StopReason, StopRequest},
};
use pleochroma_vault::db::sqlite::RenderJobState;
use std::path::PathBuf;

fn done_outcome() -> JobOutcome {
    JobOutcome::Done {
        result: PathBuf::from("/out/a.png"),
        note: None,
    }
}

fn failed_outcome(frames_done: u32) -> JobOutcome {
    JobOutcome::Failed {
        kind: FailureKind::Render,
        message: "boom".to_string(),
        frames_done: Some(frames_done),
    }
}

#[test]
fn a_finished_run_is_done_and_the_queue_goes_on() {
    let plan = after_finish(&done_outcome(), StopRequest::default(), true, 181);
    assert_eq!(plan.new_state, JobState::Done);
    assert_eq!(plan.frames_done, Some(181));
    assert_eq!(
        plan.result_path,
        Some(PathBuf::from("/out/a.png").to_string_lossy().into_owned())
    );
    assert_eq!(plan.error_text, None);
    assert!(plan.queue_running);
}

#[test]
fn pause_queue_and_a_closing_app_stop_the_queue_after_any_ending() {
    for reason in [StopReason::PauseQueue, StopReason::AppClosing] {
        let stop = StopRequest::default().with(reason);
        let done = after_finish(&done_outcome(), stop, true, 1);
        assert_eq!(done.new_state, JobState::Done);
        assert!(!done.queue_running);

        let failed = after_finish(&failed_outcome(2), stop, true, 10);
        assert_eq!(failed.new_state, JobState::Failed);
        assert!(!failed.queue_running);
    }
}

#[test]
fn a_queue_that_was_not_running_starts_nothing_after_a_run() {
    let plan = after_finish(&done_outcome(), StopRequest::default(), false, 1);
    assert_eq!(plan.new_state, JobState::Done);
    assert!(!plan.queue_running);
}

#[test]
fn a_failed_run_keeps_its_message_and_frames() {
    let plan = after_finish(&failed_outcome(3), StopRequest::default(), true, 181);
    assert_eq!(plan.new_state, JobState::Failed);
    assert_eq!(plan.frames_done, Some(3));
    assert_eq!(plan.error_text.as_deref(), Some("boom"));
    assert_eq!(plan.result_path, None);
    assert!(plan.queue_running);
}

#[test]
fn a_stopped_run_follows_the_spec_table() {
    let stopped = JobOutcome::Stopped {
        frames_done: Some(36),
    };
    // (why it was stopped, new state, the queue goes on, the note left)
    let table = [
        (Some(StopReason::Pause), JobState::Paused, true, None),
        (Some(StopReason::PauseQueue), JobState::Paused, false, None),
        (Some(StopReason::Cancel), JobState::Cancelled, true, None),
        (
            Some(StopReason::AppClosing),
            JobState::Paused,
            false,
            Some(APP_CLOSING_NOTE),
        ),
        (None, JobState::Paused, true, None),
    ];
    for (stop, state, goes_on, note) in table {
        let asked = stop.map_or_else(StopRequest::default, |reason| {
            StopRequest::default().with(reason)
        });
        let plan = after_finish(&stopped, asked, true, 181);
        assert_eq!(plan.new_state, state, "{stop:?}");
        assert_eq!(plan.queue_running, goes_on, "{stop:?}");
        assert_eq!(plan.frames_done, Some(36), "{stop:?}");
        assert_eq!(plan.result_path, None, "{stop:?}");
        assert_eq!(plan.error_text.as_deref(), note, "{stop:?}");
    }
}

#[test]
fn the_next_job_is_the_first_waiting_one() {
    let metas = [
        still(1, RenderJobState::Done),
        still(3, RenderJobState::Paused),
        still(4, RenderJobState::Queued),
        still(5, RenderJobState::Queued),
    ];
    assert_eq!(next_job(&metas), Some(4));
    assert_eq!(next_job(&metas[..2]), None);
    assert_eq!(next_job(&[]), None);
    // A "Run Next" row (moved to the top) goes first.
    let moved = [metas[3].clone(), metas[2].clone()];
    assert_eq!(next_job(&moved), Some(5));
}
