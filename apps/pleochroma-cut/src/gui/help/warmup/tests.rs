use super::{BuildState, ManualBuild, Warmup, landed, state, subscribe};
use std::{cell::Cell, cell::RefCell, rc::Rc, sync::mpsc, thread, time::Duration};

/// Long enough for a loaded machine, short enough that a hang fails the test.
const WAIT: Duration = Duration::from_secs(10);

/// A listener of `build` that notes what it is told.
fn listen(build: &mut ManualBuild) -> Rc<RefCell<Vec<BuildState>>> {
    let told = Rc::new(RefCell::new(Vec::new()));
    let notes = Rc::clone(&told);
    build
        .listeners
        .push(Rc::new(move |state| notes.borrow_mut().push(state)));
    told
}

/// Ends the build of `build` and tells its listeners, as `landed` does.
fn settle(build: &mut ManualBuild, succeeded: bool, state: BuildState) {
    for listener in build.settled(succeeded) {
        listener(state);
    }
}

#[test]
fn two_asks_share_one_build_and_both_are_told() {
    let mut build = ManualBuild::default();
    let submits = Cell::new(0);
    let submit = || {
        submits.set(submits.get() + 1);
        true
    };
    let first = listen(&mut build);
    let second = listen(&mut build);

    assert_eq!(build.asked(false, submit), BuildState::Building);
    assert_eq!(build.asked(false, submit), BuildState::Building);
    assert_eq!(submits.get(), 1);
    settle(&mut build, true, BuildState::Ready);
    assert_eq!(*first.borrow(), [BuildState::Ready]);
    assert_eq!(*second.borrow(), [BuildState::Ready]);
    assert_eq!(build.asked(true, submit), BuildState::Ready);
    assert_eq!(ManualBuild::default().asked(true, submit), BuildState::Ready);
    assert_eq!(submits.get(), 1);
}

#[test]
fn a_failed_build_is_told_to_both_and_asked_again_only_on_request() {
    let mut build = ManualBuild::default();
    let submits = Cell::new(0);
    let submit = || {
        submits.set(submits.get() + 1);
        true
    };
    let first = listen(&mut build);
    let second = listen(&mut build);

    assert_eq!(build.asked(false, || true), BuildState::Building);
    settle(&mut build, false, BuildState::Failed);
    assert_eq!(*first.borrow(), [BuildState::Failed]);
    assert_eq!(*second.borrow(), [BuildState::Failed]);
    assert_eq!(build.state, BuildState::Failed);
    assert_eq!(submits.get(), 0, "nothing starts by itself");
    assert_eq!(build.asked(false, submit), BuildState::Building);
    assert_eq!(submits.get(), 1);

    let mut refused = ManualBuild::default();
    assert_eq!(refused.asked(false, || false), BuildState::Failed);
    assert_eq!(refused.asked(false, || true), BuildState::Building);
}

#[test]
fn a_listener_may_ask_again_while_it_is_told() {
    let late = Rc::new(Cell::new(0));
    let counted = Rc::new(Cell::new(0));
    let added = Rc::clone(&late);
    subscribe(move |_| {
        let _ = state();
        let added = Rc::clone(&added);
        subscribe(move |_| added.set(added.get() + 1));
    });
    let count = Rc::clone(&counted);
    subscribe(move |_| count.set(count.get() + 1));

    landed(false);

    assert_eq!(counted.get(), 1);
    assert_eq!(late.get(), 0, "added during the call, so not called by it");
    crate::gui::window_local::release_all();
}

/// Creating the worker builds nothing (startup cost), a request builds on the worker and never
/// on the asking thread, and `done` follows the build.
#[test]
fn the_manual_is_built_on_the_worker_when_asked_and_not_before() {
    let (built_tx, built_rx) = mpsc::channel::<thread::ThreadId>();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let warmup = Warmup::spawn_with(
        move || {
            let _ = built_tx.send(thread::current().id());
        },
        move || {
            let _ = done_tx.send(());
        },
        || {},
    );
    assert_eq!(
        built_rx.recv_timeout(Duration::from_millis(100)),
        Err(mpsc::RecvTimeoutError::Timeout),
        "spawning builds nothing"
    );
    assert!(warmup.request());
    let builder = built_rx.recv_timeout(WAIT).expect("the build ran");
    assert_ne!(
        builder,
        thread::current().id(),
        "never on the asking thread"
    );
    done_rx.recv_timeout(WAIT).expect("done follows the build");
}

/// A build that panics reports through `failed` (so the window can show an error state), never
/// through `done`, and the worker still serves the next build.
#[test]
fn a_panicking_build_reports_failure_and_the_worker_survives() {
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let (failed_tx, failed_rx) = mpsc::channel::<()>();
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let warmup = Warmup::spawn_with(
        move || {
            assert!(
                calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) > 0,
                "the first build panics on purpose"
            );
        },
        move || {
            let _ = done_tx.send(());
        },
        move || {
            let _ = failed_tx.send(());
        },
    );
    assert!(warmup.request());
    failed_rx
        .recv_timeout(WAIT)
        .expect("the failure is reported");
    assert_eq!(
        done_rx.recv_timeout(Duration::from_millis(100)),
        Err(mpsc::RecvTimeoutError::Timeout),
        "a panicked build is not done"
    );
    assert!(warmup.request());
    done_rx.recv_timeout(WAIT).expect("the next build ran");
}

#[test]
fn a_refused_thread_is_asked_for_again_by_the_next_request() {
    let (built, builds_seen) = mpsc::channel();
    let (done, finish) = mpsc::channel();
    let warmup = Warmup::spawn_with(
        move || { let _ = built.send(()); },
        move || { let _ = done.send(()); },
        || {},
    );
    let fault = crate::harness_support::refuse_next_thread("help-manual");
    assert!(!warmup.request());
    assert!(fault.reached());
    assert_eq!(builds_seen.try_recv(), Err(mpsc::TryRecvError::Empty));
    assert!(warmup.request());
    assert_eq!(builds_seen.recv_timeout(WAIT), Ok(()));
    assert_eq!(finish.recv_timeout(WAIT), Ok(()));
}
