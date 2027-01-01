//! The doubles themselves: task order, timers, a held reply, a crash, refusals and two
//! threads that do not see each other.

use std::{cell::RefCell, rc::Rc};

use futures_channel::oneshot;

use super::{clock, tasks, workers};
use crate::{
    host::port::{Timer, WorkerHandle},
    protocol::{FromWorker, PROTOCOL_VERSION, ToWorker, WorkerRole},
};

type Log<T> = Rc<RefCell<Vec<T>>>;

/// A Worker whose replies and errors are written down.
fn logged_worker() -> (WorkerHandle, Log<FromWorker>, Log<String>) {
    let messages = Log::<FromWorker>::default();
    let errors = Log::<String>::default();
    let message_log = Rc::clone(&messages);
    let error_log = Rc::clone(&errors);
    let handle = WorkerHandle::spawn(
        move |message| message_log.borrow_mut().push(message),
        move |error| error_log.borrow_mut().push(error),
    )
    .expect("a Worker is spawned");
    (handle, messages, errors)
}

fn only_worker() -> workers::WorkerId {
    let alive = workers::alive();
    let [view] = alive[..] else {
        panic!("expected one Worker, got {alive:?}");
    };
    view.id
}

const fn solve_init() -> ToWorker {
    ToWorker::Init {
        protocol_version: PROTOCOL_VERSION,
        role: WorkerRole::Solve,
        worker_index: 0,
    }
}

/// Spawned tasks run only when asked, in spawn order; a woken one goes on.
#[test]
fn tasks_run_in_spawn_order_and_resume_when_woken() {
    let log = Log::<&str>::default();
    let (wake, woken) = oneshot::channel::<()>();
    let first = Rc::clone(&log);
    tasks::spawn_local(async move {
        first.borrow_mut().push("a starts");
        let _ = woken.await;
        first.borrow_mut().push("a ends");
    });
    let second = Rc::clone(&log);
    tasks::spawn_local(async move { second.borrow_mut().push("b") });
    assert_eq!(*log.borrow(), [] as [&str; 0], "nothing runs inside spawn");

    assert_eq!(tasks::run_until_stalled(), 2);
    assert_eq!(*log.borrow(), ["a starts", "b"]);

    wake.send(()).expect("the first task still waits");
    assert_eq!(tasks::run_until_stalled(), 1);
    assert_eq!(*log.borrow(), ["a starts", "b", "a ends"]);
}

/// Displayed dates and times are in UTC, so a test reads the same ones on every machine.
#[test]
fn wall_seconds_are_utc() {
    assert_eq!(clock::wall_seconds(5), 5);
}

/// Timers fire at their own times in due order, and a dropped one fires no more.
#[test]
fn timers_fire_in_due_order_until_dropped() {
    let log = Log::<(&str, f64)>::default();
    let noting = |name: &'static str| {
        let log = Rc::clone(&log);
        move || log.borrow_mut().push((name, clock::now_ms()))
    };
    let _late = Timer::once(30, noting("late")).expect("armed");
    let _early = Timer::once(10, noting("early")).expect("armed");
    let repeating = Timer::every(12, noting("repeating")).expect("armed");

    clock::advance(30);
    let fired = [
        ("early", 10.0),
        ("repeating", 12.0),
        ("repeating", 24.0),
        ("late", 30.0),
    ];
    assert_eq!(*log.borrow(), fired);

    drop(repeating);
    clock::advance(100);
    assert_eq!(*log.borrow(), fired);
    assert_eq!(clock::now_ms(), 130.0);
    assert_eq!(clock::epoch_ms(), 1_735_689_600_130.0);
}

/// A Worker loses what was posted before it loaded, and a held reply reaches the page only
/// when delivered.
#[test]
fn a_held_reply_waits_for_its_delivery() {
    let (worker, messages, errors) = logged_worker();
    let id = only_worker();
    worker.post(&solve_init()).expect("posted");
    assert_eq!(workers::inbox(id), [solve_init()]);

    let loaded = FromWorker::Loaded {
        protocol_version: PROTOCOL_VERSION,
    };
    assert!(workers::run_next(id));
    assert_eq!(*messages.borrow(), std::slice::from_ref(&loaded));
    assert_eq!(workers::inbox(id), [] as [ToWorker; 0]);

    worker.post(&solve_init()).expect("posted");
    let held = workers::compute_next(id).expect("the Init is handled");
    let ready = FromWorker::Ready {
        role: WorkerRole::Solve,
        worker_index: 0,
    };
    assert_eq!(held.message(), Some(ready.clone()));
    assert_eq!(*messages.borrow(), std::slice::from_ref(&loaded));
    held.deliver();
    assert_eq!(*messages.borrow(), [loaded, ready]);
    assert_eq!(workers::alive()[0].role, Some(WorkerRole::Solve));
    assert!(!workers::run_next(id), "nothing is left to handle");
    assert_eq!(*errors.borrow(), [] as [String; 0]);
}

/// The cancel URL ahead of a job is no answer to hold back: the job behind it is.
#[test]
fn a_held_reply_is_the_jobs_and_not_its_cancel_urls() {
    let (worker, _messages, errors) = logged_worker();
    let id = only_worker();
    assert!(workers::run_next(id), "the Worker loads");
    let watch = ToWorker::WatchCancel {
        job_id: 7,
        url: "blob:x".into(),
    };
    worker.post(&watch).expect("posted");
    worker.post(&solve_init()).expect("posted");

    let held = workers::compute_next(id).expect("the Init is handled");
    assert_eq!(
        held.message(),
        Some(FromWorker::Ready {
            role: WorkerRole::Solve,
            worker_index: 0,
        })
    );
    assert_eq!(workers::inbox(id), [] as [ToWorker; 0]);

    worker.post(&watch).expect("posted");
    assert!(
        workers::compute_next(id).is_none(),
        "a cancel URL alone has no answer"
    );
    assert_eq!(*errors.borrow(), [] as [String; 0]);
}

/// A crash, a refused post and a refused spawn read as the browser words them.
#[test]
fn a_crash_and_refusals_reach_the_page_with_the_browsers_texts() {
    let (worker, _messages, errors) = logged_worker();
    let id = only_worker();

    workers::refuse_posts(id, Some("full"));
    assert_eq!(
        worker.post(&ToWorker::ClearHdr),
        Err("posting to a worker: full".to_owned())
    );
    workers::refuse_posts(id, None);
    assert_eq!(worker.post(&ToWorker::ClearHdr), Ok(()));

    workers::crash(id, "boom");
    assert_eq!(
        *errors.borrow(),
        ["worker failed: boom (./pleochroma-web-compute_loader.js:0)"]
    );
    assert!(!workers::run_next(id), "a crashed Worker handles nothing");

    worker.terminate();
    assert_eq!(workers::alive(), [] as [workers::WorkerView; 0]);
    assert_eq!(workers::terminated(), [id]);

    workers::refuse_spawns(Some("blocked"));
    assert_eq!(
        WorkerHandle::spawn(|_| {}, |_| {}).err(),
        Some(
            "could not start a worker from ./pleochroma-web-compute_loader.js: blocked".to_owned()
        )
    );
    assert_eq!(workers::spawned(), 1);
}

/// One thread's Workers, tasks and clock are not another's.
#[test]
fn two_threads_do_not_see_each_other() {
    let (_worker, _messages, _errors) = logged_worker();
    clock::advance(5);
    tasks::spawn_local(async {});

    let other = std::thread::spawn(|| {
        let seen = (
            workers::alive().len(),
            workers::spawned(),
            clock::now_ms(),
            tasks::run_until_stalled(),
        );
        clock::advance(1000);
        seen
    })
    .join()
    .expect("the other thread ran");

    assert_eq!(other, (0, 0, 0.0, 0));
    assert_eq!(clock::now_ms(), 5.0);
    assert_eq!(workers::alive().len(), 1);
    assert_eq!(tasks::run_until_stalled(), 1);
}
