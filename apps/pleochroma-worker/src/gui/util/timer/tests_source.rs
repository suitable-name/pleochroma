//! A reply queued for the UI must still belong to the feed and coordinator that asked for it.

use super::{
    SnapshotReply, deliveries, register_page, request_refresh, show_page, shutdown_for_test,
    start_source,
};
use crate::{
    control::backend::{CoordinatorState, CoordinatorStatus},
    gui::app::ActiveBackend,
    test_support::gui::FakeBackend,
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, atomic::AtomicBool, mpsc},
    time::Duration,
};

/// Takes a real snapshot on the helper thread. Hold the queued reply here before running the
/// same landing code as the Slint event loop, so changing the source has no timing dependency.
fn queued(flight: &'static AtomicBool) -> SnapshotReply {
    let (post, queue) = mpsc::channel();
    assert!(request_refresh(flight, move |reply| {
        assert!(post.send(reply).is_ok(), "the test accepts the reply");
    }));
    queue
        .recv_timeout(Duration::from_secs(10))
        .expect("the snapshot is queued")
}

fn observe() -> Rc<RefCell<Vec<String>>> {
    let observed = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&observed);
    register_page("test", Rc::new(move |status| {
        received.borrow_mut().push(status.name.clone());
    }));
    show_page(Some("test"));
    observed
}

fn status(name: &str) -> CoordinatorStatus {
    CoordinatorStatus::minimal(name, "0", 45, CoordinatorState::Running)
}

#[test]
fn a_queued_status_cannot_cross_a_feed_restart_with_the_same_backend() {
    static FLIGHT: AtomicBool = AtomicBool::new(false);
    let backend = Arc::new(FakeBackend::new(CoordinatorState::Running));
    let active = ActiveBackend::new(backend.clone());
    backend.set_status(status("Original"));
    start_source(&active);
    let original = observe();
    queued(&FLIGHT).land();
    assert_eq!(original.borrow().as_slice(), ["Original"]);

    backend.set_status(status("Queued before restart"));
    let while_stopped = queued(&FLIGHT);
    let after_restart = queued(&FLIGHT);
    let before = deliveries();
    shutdown_for_test();
    while_stopped.land();
    assert_eq!(deliveries(), before);
    start_source(&active);
    let restarted = observe();
    after_restart.land();
    assert!(restarted.borrow().is_empty());
    assert_eq!(deliveries(), before);
    assert_eq!(original.borrow().as_slice(), ["Original"]);

    backend.set_status(status("After restart"));
    queued(&FLIGHT).land();
    assert_eq!(restarted.borrow().as_slice(), ["After restart"]);
    assert_eq!(deliveries(), before + 1);
    shutdown_for_test();
}

#[test]
fn a_queued_status_cannot_cross_a_source_replacement_or_coordinator_switch() {
    static FLIGHT: AtomicBool = AtomicBool::new(false);
    let backend = Arc::new(FakeBackend::new(CoordinatorState::Running));
    backend.set_status(status("Original"));
    let active = ActiveBackend::new(backend);
    start_source(&active);
    let observed = observe();

    let old_source = queued(&FLIGHT);
    start_source(&active);
    let before = deliveries();
    old_source.land();
    assert!(observed.borrow().is_empty());
    assert_eq!(deliveries(), before);
    queued(&FLIGHT).land();
    assert_eq!(observed.borrow().as_slice(), ["Original"]);

    let old_coordinator = queued(&FLIGHT);
    let replacement = Arc::new(FakeBackend::new(CoordinatorState::Running));
    replacement.set_status(status("Replacement"));
    active.set(replacement);
    old_coordinator.land();
    assert_eq!(observed.borrow().as_slice(), ["Original"]);
    assert_eq!(deliveries(), before + 1);
    queued(&FLIGHT).land();
    assert_eq!(observed.borrow().as_slice(), ["Original", "Replacement"]);
    assert_eq!(deliveries(), before + 2);
    shutdown_for_test();
}
