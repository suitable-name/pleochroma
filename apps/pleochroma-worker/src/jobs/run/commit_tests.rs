//! The executor and an ending that cannot be saved: it is retried while work is queued and
//! when the executor stops.

use super::*;
use crate::{
    jobs::Limits,
    test_support::{TempDir, scene},
};
use pleochroma_net::messages::{JobSubmit, WireColorSpace};
use std::{
    cell::{Cell, RefCell},
    fs,
    path::PathBuf,
};

fn submit(store: &JobStore, token: u8) -> JobId {
    let request = JobSubmit {
        client_token: [token; 16],
        label: format!("Job {token}"),
        scene: scene(16, 16),
        samples: 8,
        color_space: WireColorSpace::Srgb,
    };
    store.submit("alice", &request, unix_now()).unwrap().job_id
}

fn state_path(dir: &TempDir, id: &JobId) -> PathBuf {
    dir.join(format!("{}.state.json", job_id_hex(id)))
}

/// Puts a folder where the state file of `id` goes, so its replacement fails.
fn block(dir: &TempDir, id: &JobId) {
    let path = state_path(dir, id);
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
}

/// With a second job waiting, the failed ending of the first is saved
/// between jobs and each is rendered once. Fails when the retry waits for an idle pass, which
/// leaves the first unsaved while the second is taken.
#[test]
fn an_unsaved_ending_is_retried_before_the_next_job_is_taken() {
    let dir = TempDir::new("run-commit-queued");
    let store = JobStore::open(dir.path(), Limits::default(), unix_now()).unwrap();
    submit(&store, 1);
    submit(&store, 2);
    let stop = AtomicBool::new(false);
    // The jobs in the order they were rendered.
    let rendered = RefCell::new(Vec::<JobId>::new());
    let unblocked = Cell::new(false);
    let observed = |id: &JobId| {
        // The end of the first render: its ending could not be saved. Unblock it now.
        let ended_first = rendered.borrow().as_slice() == [*id];
        if ended_first && !unblocked.replace(true) {
            assert_eq!(store.status("alice", id).unwrap().phase, JobPhase::Running);
            fs::remove_dir(state_path(&dir, id)).unwrap();
        }
    };
    run_with(&store, &stop, &observed, &|| true, &|id, _, _| {
        rendered.borrow_mut().push(*id);
        let first = rendered.borrow()[0];
        if first == *id {
            block(&dir, id);
        } else {
            assert_eq!(store.status("alice", &first).unwrap().phase, JobPhase::Done);
            stop.store(true, Ordering::Release);
        }
        Outcome::Done(vec![1, 2, 3], String::new())
    });
    let rendered = rendered.into_inner();
    assert_eq!(rendered.len(), 2);
    assert_ne!(rendered[0], rendered[1]);
    for id in rendered {
        assert_eq!(store.status("alice", &id).unwrap().phase, JobPhase::Done);
    }
}

/// An executor told to stop saves the pending ending before it returns, so
/// a restart finds the job done. Fails when only an idle pass retries.
#[test]
fn a_stopping_executor_saves_the_pending_ending() {
    let dir = TempDir::new("run-commit-shutdown");
    let store = JobStore::open(dir.path(), Limits::default(), unix_now()).unwrap();
    let id = submit(&store, 1);
    let stop = AtomicBool::new(false);
    let unblocked = Cell::new(false);
    let observed = |_: &JobId| {
        if stop.load(Ordering::Acquire) && !unblocked.replace(true) {
            fs::remove_dir(state_path(&dir, &id)).unwrap();
        }
    };
    run_with(&store, &stop, &observed, &|| true, &|id, _, _| {
        block(&dir, id);
        stop.store(true, Ordering::Release);
        Outcome::Done(vec![1, 2, 3], String::new())
    });
    drop(store);
    let again = JobStore::open(dir.path(), Limits::default(), unix_now()).unwrap();
    assert_eq!(again.result("alice", &id).unwrap().1, [1, 2, 3]);
}
