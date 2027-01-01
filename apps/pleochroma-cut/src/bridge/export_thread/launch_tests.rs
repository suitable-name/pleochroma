//! The export worker's launch: a refused thread is an error the caller can report.

use super::*;
use std::sync::atomic::AtomicUsize;

/// A refused worker thread is a launch error with a useful message
/// and the worker body never runs. The old `thread::spawn` panicked the UI instead.
#[test]
fn a_refused_worker_thread_is_a_launch_error_and_the_body_never_runs() {
    let ran = Arc::new(AtomicUsize::new(0));
    let ran_body = ran.clone();
    let body: WorkerBody = Box::new(move || {
        ran_body.fetch_add(1, Ordering::Relaxed);
    });
    let refuse = |_body: WorkerBody| -> std::io::Result<()> {
        Err(std::io::Error::other("resource temporarily unavailable"))
    };
    let err = launch_worker(refuse, body).expect_err("the spawner refused");
    assert!(err.message().contains("could not be created"), "{err}");
    assert!(err.message().contains("resource temporarily unavailable"));
    assert_eq!(ran.load(Ordering::Relaxed), 0);
}

/// An accepted worker runs its body exactly once, and the real
/// spawner starts a thread.
#[test]
fn an_accepted_worker_runs_its_body_once_on_the_os_spawner() {
    let (tx, rx) = std::sync::mpsc::channel();
    let body: WorkerBody = Box::new(move || {
        let _ = tx.send(1_u8);
    });
    launch_worker(os_thread_spawner, body).expect("a thread can be created");
    assert_eq!(rx.recv().expect("the body ran"), 1);
    assert!(rx.recv().is_err(), "the body ran only once");
}
