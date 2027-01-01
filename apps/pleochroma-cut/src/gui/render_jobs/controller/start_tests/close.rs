//! A persisted claim reaches a live controller or is retired before it is released.

use super::{
    AskedBy, Claimed, JobController, claim_next, claim_start, external_edit, queue, row, vaults,
};
use crate::{
    gui::{
        render_jobs::controller::{
            install,
            sink::run_update,
            start::{publish_claim, start_render_worker},
        },
        window_local::release_all,
    },
    harness_support::view_workers::ViewWorkers,
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_render_jobs::{JobOutcome, state::APP_CLOSING_NOTE};
use pleochroma_vault::db::sqlite::{Database, RenderJobState};
use std::{
    rc::Rc,
    sync::{
        Arc, mpsc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

const WAIT: Duration = Duration::from_secs(10);

#[test]
fn closing_keeps_the_live_render_registered_until_its_final_write_and_exit() {
    on_ui_thread(|| {
        let dir = tempfile::tempdir().expect("vault folder");
        let (controller, reader) = vaults(dir.path());
        let database = Arc::downgrade(&controller.db);
        let id = queue(&reader, "active");
        controller.start_queue();
        let owner = super::current_of(&controller);
        let queued_update = run_update(&owner, |_, _| panic!("the closed run was updated"));
        let (entered, observed) = mpsc::channel();
        let (release, proceed) = mpsc::channel();
        let workers = ViewWorkers::begin();
        let started = start_render_worker(controller.ui.clone(), owner, move |cancel, _| {
            entered.send(()).expect("announce live render work");
            proceed.recv_timeout(WAIT).expect("finish the active render");
            assert!(cancel.load(Ordering::Relaxed), "window close requested the real stop");
            JobOutcome::Stopped { frames_done: None }
        });
        workers.end();
        started.expect("start the render worker");
        observed.recv_timeout(WAIT).expect("the render is active");
        assert_eq!(workers.pending(), ["render-job"]);
        assert!(controller.db.try_lock().is_ok(), "rendering holds no vault lock");

        drop(controller);

        assert!(database.upgrade().is_some(), "the active worker still owns its writer");
        assert_eq!(workers.pending(), ["render-job"]);
        assert!(reader.claim_render_job(id).expect("look for the claim").is_none());
        let checkpoint = row(&reader, id).meta;
        assert_eq!(checkpoint.state, RenderJobState::Paused);
        release.send(()).expect("let the render finish");
        assert!(workers.drained_within(WAIT), "the registered worker must really exit");
        assert!(workers.take_panicked().is_empty());
        assert_eq!(row(&reader, id).meta.revision, checkpoint.revision + 1);
        assert!(database.upgrade().is_none(), "queued updates cannot keep the writer");
        assert_paused(&reader, id);
        queued_update();
    });
}

#[test]
fn queued_render_updates_require_the_current_run_even_for_the_same_job_number() {
    on_ui_thread(|| {
        let old_dir = tempfile::tempdir().expect("first vault folder");
        let new_dir = tempfile::tempdir().expect("second vault folder");
        let (old, old_reader) = vaults(old_dir.path());
        let (new, new_reader) = vaults(new_dir.path());
        assert_eq!(queue(&old_reader, "old"), queue(&new_reader, "new"));
        old.start_queue();
        new.start_queue();
        let old_owner = super::current_of(&old);
        let new_owner = super::current_of(&new);
        let new = Rc::new(new);
        install(Rc::clone(&new));
        let deliveries = Arc::new(AtomicUsize::new(0));
        let update = |owner| {
            let deliveries = Arc::clone(&deliveries);
            run_update(owner, move |_, _| {
                deliveries.fetch_add(1, Ordering::Relaxed);
            })
        };

        update(&new_owner)();
        update(&old_owner)();
        new.close_running();
        update(&new_owner)();
        assert_eq!(deliveries.load(Ordering::Relaxed), 1);
        release_all();
    });
}

fn assert_paused(reader: &Database, id: i64) {
    let saved = row(reader, id).meta;
    assert_eq!(saved.state, RenderJobState::Paused);
    assert_eq!(saved.error_text.as_deref(), Some(APP_CLOSING_NOTE));
    assert!(reader.claim_render_job(id).expect("look for the claim").is_some());
}

#[test]
fn closing_retires_the_undelivered_claim_without_letting_its_reply_keep_the_vault() {
    let dir = tempfile::tempdir().expect("vault folder");
    let (controller, reader) = vaults(dir.path());
    let id = queue(&reader, "waiting");
    let database = Arc::downgrade(&controller.db);
    let handoff = Arc::clone(&controller.pending_claim);
    let answer = {
        let db = controller.db.lock().expect("vault");
        claim_next(&db, &controller.db, &handoff)
    };
    assert!(handoff.has_waiting());
    assert_eq!(row(&reader, id).meta.state, RenderJobState::Running);
    assert!(reader.claim_render_job(id).expect("look for the claim").is_none());

    controller.close_running();
    controller.land_claim(&handoff, Ok(super::NextStart::default()), AskedBy::StartButton);
    assert!(handoff.has_waiting(), "a closing controller cannot accept a delivery");
    assert!(controller.state.borrow().current.is_none());
    // Another real claim can also be queued behind the close; neither it nor its reply may
    // cause a new Running row after shutdown has been requested.
    let queued = queue(&reader, "next");
    let late_answer = {
        let db = controller.db.lock().expect("vault");
        claim_next(&db, &controller.db, &handoff)
    };
    drop(controller);
    assert!(database.upgrade().is_none(), "a pending reply must not keep the database");
    assert!(answer.started.is_none() && late_answer.started.is_none());
    assert_paused(&reader, id);
    assert_eq!(row(&reader, queued).meta.state, RenderJobState::Queued);
}

fn close_before_publication(
    controller: JobController,
    id: i64,
    after_claimed: impl FnOnce(),
) {
    let library = Arc::clone(&controller.db);
    let handoff = Arc::clone(&controller.pending_claim);
    let (claimed, observed) = mpsc::channel();
    let (publish, released) = mpsc::channel();
    std::thread::scope(|scope| {
        let worker = scope.spawn(move || {
            let db = library.lock().expect("vault");
            let Claimed::Started(started) = claim_start(&db, &library, id).expect("mark running")
            else {
                panic!("the worker could not claim the job");
            };
            claimed.send(()).expect("announce the persisted claim");
            released.recv_timeout(WAIT).expect("the owner has closed");
            publish_claim(&db, &handoff, started);
        });
        observed.recv_timeout(WAIT).expect("the claim was persisted before closing");
        after_claimed();
        drop(controller);
        publish.send(()).expect("allow the late handoff");
        worker.join().expect("the late vault write ends");
    });
}

#[test]
fn a_claim_published_after_the_controller_drops_retires_on_the_vault_worker() {
    let dir = tempfile::tempdir().expect("vault folder");
    let (controller, reader) = vaults(dir.path());
    let id = queue(&reader, "late claim");
    close_before_publication(controller, id, || {
        assert_eq!(row(&reader, id).meta.state, RenderJobState::Running);
    });
    assert_paused(&reader, id);
}

#[test]
fn late_retirement_leaves_a_concurrent_revision_of_the_row_intact() {
    let dir = tempfile::tempdir().expect("vault folder");
    let (controller, reader) = vaults(dir.path());
    let id = queue(&reader, "legacy writer");
    let mut revision = None;
    close_before_publication(controller, id, || {
        // A legacy writer can update the row without taking the file claim.
        external_edit(&reader, id, None, false);
        revision = Some(row(&reader, id));
    });
    let updated = revision.expect("the legacy writer ran");
    let saved = row(&reader, id);
    assert_eq!(saved.meta.label, "second window");
    assert_eq!(saved.meta.revision, updated.meta.revision);
    assert_eq!(saved.meta.state, updated.meta.state);
    assert_eq!(saved.meta.error_text, updated.meta.error_text);
    assert_eq!(saved.snapshot, updated.snapshot);
    assert!(reader.claim_render_job(id).expect("look for the claim").is_some());
}

#[test]
fn the_live_controller_accepts_the_claim_from_its_own_vault_reply() {
    let dir = tempfile::tempdir().expect("vault folder");
    let (controller, reader) = vaults(dir.path());
    let id = queue(&reader, "live window");

    controller.start_queue();

    let state = controller.state.borrow();
    assert!(!state.starting && state.queue_running);
    assert_eq!(state.current.as_ref().map(|run| run.owner.id), Some(id));
    assert!(!controller.pending_claim.has_waiting());
    assert_eq!(row(&reader, id).meta.state, RenderJobState::Running);
    drop(state);
    drop(controller);
    assert_paused(&reader, id);
}

#[test]
fn a_reply_for_an_old_controller_cannot_start_a_job_in_its_replacement() {
    let dir = tempfile::tempdir().expect("vault folder");
    let (original, reader) = vaults(dir.path());
    let (replacement, _) = vaults(dir.path());
    let id = queue(&reader, "previous window");
    let delivery = Arc::clone(&original.pending_claim);
    let answer = {
        let db = original.db.lock().expect("vault");
        claim_next(&db, &original.db, &delivery)
    };
    {
        let mut state = replacement.state.borrow_mut();
        state.starting = true;
        state.queue_running = true;
    }
    replacement.land_claim(&delivery, Ok(answer), AskedBy::StartButton);
    let state = replacement.state.borrow();
    assert!(state.starting && state.queue_running && state.current.is_none());
    assert!(replacement.said.borrow().is_empty());
    assert!(delivery.has_waiting());
    assert_eq!(row(&reader, id).meta.state, RenderJobState::Running);
    drop(original);
    assert_paused(&reader, id);
}
