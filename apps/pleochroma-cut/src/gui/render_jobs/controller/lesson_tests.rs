//! The lessons hear from the controller only of what took effect.

use super::{
    JobController, Running,
    ownership_tests::{external_edit, queue, row, start, vaults},
};
use crate::gui::messages::MessageKind;
use pleochroma_editor::guide::viewing_events::{
    RENDER_JOB_RESUMED, RENDER_QUEUE_PAUSED, RENDER_QUEUE_STARTED,
};
use pleochroma_render_jobs::state::JobCommand;
use pleochroma_vault::db::sqlite::{Database, RenderJobState};

const NOTHING: [&str; 0] = [];

fn told(controller: &JobController) -> Vec<&'static str> {
    controller.told.borrow().clone()
}

/// A paused job of the library of `db`.
fn paused(db: &Database, label: &str) -> i64 {
    let id = queue(db, label);
    db.set_render_job_state(id, RenderJobState::Paused, None, 2)
        .expect("pause the job");
    id
}

/// Makes a claimed job the running one of `controller`, with the queue off.
fn render_one(controller: &JobController, db: &Database) {
    let id = queue(db, "rendering");
    let (owner, _) = start(controller, id).expect("start").expect("owner");
    controller.state.borrow_mut().current = Some(Running {
        owner,
        activity_id: None,
        pausing: false,
        result_waits: false,
    });
}

#[test]
fn a_lesson_hears_only_of_a_command_that_took_effect() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (a, b) = vaults(dir.path());
    let id = paused(&b, "gem");
    a.refresh();

    // Another window changed the row: the command is refused.
    external_edit(&b, id, None, true);
    a.command(id, JobCommand::Resume);
    assert_eq!(told(&a), NOTHING);
    assert_eq!(
        *a.said.borrow(),
        [(
            "The render job could not be updated: The render job changed".to_owned(),
            MessageKind::Error
        )]
    );

    a.refresh();
    a.command(id, JobCommand::Resume);
    assert_eq!(told(&a), [RENDER_JOB_RESUMED]);
    assert_eq!(row(&b, id).meta.state, RenderJobState::Queued);

    // Queued already, unknown, and another command.
    a.command(id, JobCommand::Resume);
    assert_eq!(told(&a), [RENDER_JOB_RESUMED]);
    a.command(99_999, JobCommand::Resume);
    assert_eq!(told(&a), [RENDER_JOB_RESUMED]);
    a.command(id, JobCommand::Cancel);
    assert_eq!(told(&a), [RENDER_JOB_RESUMED]);

    let held = paused(&b, "held");
    a.refresh();
    let claim = b.claim_render_job(held).expect("claim").expect("owner");
    a.command(held, JobCommand::Resume);
    assert_eq!(told(&a), [RENDER_JOB_RESUMED]);
    drop(claim);

    let gone = paused(&b, "gone");
    a.refresh();
    b.delete_render_job(gone).expect("delete");
    a.command(gone, JobCommand::Resume);
    assert_eq!(told(&a), [RENDER_JOB_RESUMED]);
}

#[test]
fn the_queue_tells_of_a_start_and_a_pause_that_happened() {
    let fresh = || {
        let dir = tempfile::tempdir().expect("temp dir");
        let (a, b) = vaults(dir.path());
        (dir, a, b)
    };

    let (_dir, a, _b) = fresh();
    a.pause_queue();
    assert_eq!(told(&a), NOTHING, "nothing runs");

    let (_dir, a, _b) = fresh();
    a.state.borrow_mut().queue_running = true;
    a.pause_queue();
    assert_eq!(told(&a), [RENDER_QUEUE_PAUSED], "the queue runs");

    let (_dir, a, b) = fresh();
    render_one(&a, &b);
    a.pause_queue();
    assert_eq!(told(&a), [RENDER_QUEUE_PAUSED], "a job renders");

    let (_dir, a, _b) = fresh();
    a.start_queue();
    assert_eq!(told(&a), NOTHING, "nothing waits");

    let (_dir, a, b) = fresh();
    let id = queue(&b, "held");
    let _claim = b.claim_render_job(id).expect("claim").expect("owner");
    a.start_queue();
    assert_eq!(told(&a), NOTHING, "the job cannot start");
    assert!(!a.state.borrow().queue_running);

    let (_dir, a, b) = fresh();
    render_one(&a, &b);
    a.start_queue();
    assert_eq!(told(&a), [RENDER_QUEUE_STARTED], "a job renders already");
}
