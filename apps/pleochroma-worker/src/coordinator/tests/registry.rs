//! Registry and advertisement unit tests: no TLS, connections are loopback
//! `TcpStream` pairs standing in for joined workers.

use crate::coordinator::{
    Capacity, LivenessConfig, Registry, WorkerInfo, viewer_render_capability,
};
use pleochroma_net::messages::{Backend, PayloadEncoding, RenderCapability};
use std::{
    net::{TcpListener, TcpStream},
    time::Duration,
};

fn capability(backend: Backend) -> RenderCapability {
    RenderCapability {
        backend,
        max_pixels: 1_000,
        min_cadence_ms: 100,
        hdr: false,
    }
}

/// Registers one fake worker with `backend`; returns its id and the far end of its
/// connection (kept alive by the caller).
fn register(registry: &Registry, backend: Backend) -> (u32, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let near = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (far, _) = listener.accept().unwrap();
    let worker_id = registry.allocate_id();
    registry.insert(
        WorkerInfo {
            worker_id,
            capability: capability(backend),
            peer: None,
            label: None,
            fingerprint: None,
            payload_encoding: PayloadEncoding::Raw,
            source_differs: false,
            batch_credits: 0,
        },
        Box::new(near),
        None,
    );
    (worker_id, far)
}

/// A self-reported nested-coordinator count is capped like every other figure before it
/// enters the sums every viewer is told.
#[test]
fn reported_coordinator_counts_are_capped_before_they_enter_a_sum() {
    let registry = Registry::new(LivenessConfig::default());
    let (_id, _far) = register(
        &registry,
        Backend::Coordinator {
            workers: u32::MAX,
            threads: u32::MAX,
            gpus: u32::MAX,
        },
    );
    let capacity = registry.capacity();
    assert_eq!(capacity.threads, 1024, "the thread count is capped");
    assert_eq!(capacity.gpus, 64, "the GPU count is capped");
}

/// A connection's line in the connection table goes the moment its registry entry does,
/// with no thread watching for it.
#[test]
fn the_connection_listing_goes_with_the_registry_entry() {
    let registry = Registry::new(LivenessConfig::default());
    let table = crate::control::table::ConnectionTable::silent();
    let (id, _far) = register(&registry, Backend::Cpu { threads: 1 });
    let tracked = table.register(
        "studio".to_string(),
        [7_u8; 32],
        pleochroma_net::messages::PeerRole::Worker,
        None,
        None,
    );
    registry.attach_listing(id, tracked);
    assert_eq!(table.len(), 1, "listed while joined");
    registry.remove(id, "test: the worker left");
    assert!(
        table.is_empty(),
        "unlisted at once, without waiting for a poll"
    );

    // An entry that is already gone does not keep a listing either.
    let late = table.register(
        "late".to_string(),
        [8_u8; 32],
        pleochroma_net::messages::PeerRole::Worker,
        None,
        None,
    );
    registry.attach_listing(id, late);
    assert!(table.is_empty());
}

/// The notices of two changes reach the observer in the order the changes were made.
///
/// The join is held after its table change by the registry's test seam. The same computer's
/// removal then starts on another thread and must WAIT for the join's notices (the seam's second
/// hook says so); if it returns first it overtook them. Only then is the join released, and the
/// join notice must be seen before the leave notice. No clock is read.
#[test]
fn join_and_leave_notices_arrive_in_the_order_of_the_changes() {
    use crate::{blocks::thread_start::spawn_named, coordinator::WorkerEvent};
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    };

    /// What the test hears from the registry and the remover, in order.
    #[derive(Debug, PartialEq, Eq)]
    enum Step {
        JoinHeld,
        RemoveWaits,
        RemoveReturned,
    }

    let registry = Registry::new(LivenessConfig::default());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    registry.set_observer(move |event| {
        sink.lock().expect("the sink").push(match event {
            WorkerEvent::Joined(_) => "joined",
            WorkerEvent::Left(_) => "left",
        });
    });
    let (step_tx, step_rx) = mpsc::channel::<Step>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let release_rx = Mutex::new(release_rx);
    let held_once = AtomicBool::new(false);
    let held_tx = Mutex::new(step_tx.clone());
    let waiting_tx = Mutex::new(step_tx.clone());
    registry.set_delivery_hooks(
        move || {
            // Only the join is held; the removal's own pass through here must not block.
            if !held_once.swap(true, Ordering::SeqCst) {
                held_tx
                    .lock()
                    .expect("the sender")
                    .send(Step::JoinHeld)
                    .expect("the test listens");
                release_rx
                    .lock()
                    .expect("one holder")
                    .recv()
                    .expect("the test releases the join");
            }
        },
        move || {
            waiting_tx
                .lock()
                .expect("the sender")
                .send(Step::RemoveWaits)
                .expect("the test listens");
        },
    );
    let joined_id = registry.allocate_id();
    let (near, far) = {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let near = TcpStream::connect(listener.local_addr().expect("addr")).expect("connect");
        (near, listener.accept().expect("accept").0)
    };
    let joining = Arc::clone(&registry);
    let joiner = spawn_named("test-join", move || {
        joining.insert(
            certified_worker(
                joined_id,
                "studio",
                crate::coordinator::test_fingerprint("studio"),
            ),
            Box::new(near),
            None,
        );
    })
    .expect("the joiner starts");
    assert_eq!(step_rx.recv().expect("a step"), Step::JoinHeld);

    let leaving = Arc::clone(&registry);
    let returned_tx = step_tx;
    let remover = spawn_named("test-remove-after-join", move || {
        leaving.remove(joined_id, "test: the computer left");
        let _ = returned_tx.send(Step::RemoveReturned);
    })
    .expect("the remover starts");
    assert_eq!(
        step_rx.recv().expect("a step"),
        Step::RemoveWaits,
        "the removal must wait for the join's notices, not overtake them"
    );

    release_tx.send(()).expect("the join is waiting");
    joiner.join().expect("the joiner ends");
    remover.join().expect("the remover ends");
    drop(far);
    assert_eq!(*seen.lock().expect("the sink"), ["joined", "left"]);
}

/// The same certified CPU worker for ordinary registrations and the held join.
fn certified_worker(worker_id: u32, label: &str, fingerprint: [u8; 32]) -> WorkerInfo {
    WorkerInfo {
        worker_id,
        capability: capability(Backend::Cpu { threads: 1 }),
        peer: None,
        label: Some(label.to_owned()),
        fingerprint: Some(fingerprint),
        payload_encoding: PayloadEncoding::Raw,
        source_differs: false,
        batch_credits: 0,
    }
}

/// Registers one fake worker with `label` and `fingerprint`; returns the far end.
fn register_certified(registry: &Registry, label: &str, fingerprint: [u8; 32]) -> (u32, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let near = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (far, _) = listener.accept().unwrap();
    let worker_id = registry.allocate_id();
    registry.insert(
        certified_worker(worker_id, label, fingerprint),
        Box::new(near),
        None,
    );
    (worker_id, far)
}

/// Two computers that carry the same label are two computers (each is reported as
/// joined), while the second connection of one certificate is not a new computer.
#[test]
fn two_computers_with_one_label_are_reported_apart() {
    let registry = Registry::new(LivenessConfig::default());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&seen);
    registry.set_observer(move |event| {
        if let crate::coordinator::WorkerEvent::Joined(info) = event {
            sink.lock().unwrap().push(info.fingerprint);
        }
    });
    let (_a, _far_a) = register_certified(&registry, "rig", [1; 32]);
    let (_b, _far_b) = register_certified(&registry, "rig", [2; 32]);
    let (_c, _far_c) = register_certified(&registry, "rig", [1; 32]);
    assert_eq!(
        *seen.lock().unwrap(),
        [Some([1; 32]), Some([2; 32])],
        "one report per certificate, in join order"
    );
}

/// A computer that comes back with the same certificate is the same computer: while any of its
/// connections is registered neither its extra connections nor their removal is reported, the
/// last removal is reported as left once, and a later connection of it is reported as joined
/// again.
///
/// Fails when a second connection of one fingerprint is reported as a new computer, when a
/// removal is reported while another connection of it remains, or when the rejoin is silent.
#[test]
fn a_computer_that_rejoins_with_the_same_certificate_is_reported_each_time_it_comes_and_goes() {
    use crate::coordinator::WorkerEvent;
    use std::sync::{Arc, Mutex};

    let registry = Registry::new(LivenessConfig::default());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    registry.set_observer(move |event| {
        sink.lock().unwrap().push(match event {
            WorkerEvent::Joined(info) => ("joined", info.fingerprint),
            WorkerEvent::Left(info) => ("left", info.fingerprint),
        });
    });
    let fingerprint = Some([7; 32]);
    let (first, _far_first) = register_certified(&registry, "rig", [7; 32]);
    let (second, _far_second) = register_certified(&registry, "rig", [7; 32]);
    registry.remove(first, "test: the first connection ended");
    assert_eq!(
        *seen.lock().unwrap(),
        [("joined", fingerprint)],
        "one connection of the computer is left: it has not gone"
    );
    registry.remove(second, "test: the last connection ended");
    let (_third, _far_third) = register_certified(&registry, "rig", [7; 32]);
    assert_eq!(
        *seen.lock().unwrap(),
        [
            ("joined", fingerprint),
            ("left", fingerprint),
            ("joined", fingerprint)
        ],
        "gone once, back once"
    );
    assert_eq!(registry.capacity().workers, 1);
}

/// A connection a job holds when its worker is removed is not resurrected by the job giving it
/// back: the registry stays without it and a job's later checkout finds nothing.
///
/// Fails when `check_in` re-creates an entry for a removed worker.
#[test]
fn a_connection_given_back_after_its_worker_was_removed_stays_gone() {
    let registry = Registry::new(LivenessConfig::default());
    let (id, _far) = register(&registry, Backend::Cpu { threads: 2 });
    let held = Registry::checkout(&registry, |_| true).unwrap();
    registry.remove(id, "test: the worker was dropped while a job held it");
    assert_eq!(registry.capacity().workers, 0);
    drop(held);
    assert_eq!(
        registry.capacity().workers,
        0,
        "giving it back adds nothing"
    );
    assert_eq!(registry.workers(), [] as [(WorkerInfo, bool); 0]);
    assert!(Registry::checkout(&registry, |_| true).is_none());
}

/// A connection a job holds is `Busy`, one that waits is `Idle`; `workers()` keeps
/// answering "idle" only for the second.
#[test]
fn a_slot_is_busy_only_while_a_job_holds_it() {
    use crate::coordinator::SlotState;
    let registry = Registry::new(LivenessConfig::default());
    let (_id, _far) = register(&registry, Backend::Cpu { threads: 1 });
    assert_eq!(registry.slots()[0].1, SlotState::Idle);
    let held = Registry::checkout(&registry, |_| true).unwrap();
    assert_eq!(registry.slots()[0].1, SlotState::Busy);
    assert!(!registry.workers()[0].1, "not idle while held");
    drop(held);
    assert_eq!(registry.slots()[0].1, SlotState::Idle);
}

/// A connection that is being pinged is `Checking`; once the ping has been out longer
/// than the liveness timing allows (`ping_interval` plus one `tick` without traffic) it is
/// `NotAnswering`. The clock is injected, so no test sleeps.
#[test]
fn a_ping_that_stays_unanswered_turns_checking_into_not_answering() {
    use crate::coordinator::SlotState;
    use std::time::Instant;
    let config = LivenessConfig::default();
    let registry = Registry::new(config);
    let (_id, _far) = register(&registry, Backend::Cpu { threads: 1 });
    let start = Instant::now();

    let due = registry.take_due_pings(start + config.ping_interval);
    assert_eq!(due.len(), 1, "the idle connection is due for a ping");
    assert_eq!(
        registry.slots_at(start + config.ping_interval)[0].1,
        SlotState::Checking,
        "a ping just sent is only a check"
    );
    assert_eq!(
        registry.slots_at(start + config.answer_overdue_after() + Duration::from_secs(1))[0].1,
        SlotState::NotAnswering,
        "an overdue ping is not answering"
    );
    assert!(!registry.workers()[0].1, "neither state is idle");
}

#[test]
fn checkout_lends_each_connection_once_and_drop_returns_it() {
    let registry = Registry::new(LivenessConfig::default());
    let (cpu, _far_cpu) = register(&registry, Backend::Cpu { threads: 8 });
    let (gpu, _far_gpu) = register(
        &registry,
        Backend::Gpu {
            adapter: "test".to_string(),
        },
    );

    let first = Registry::checkout(&registry, |_| true).unwrap();
    assert_eq!(first.info().worker_id, cpu, "lowest id first");
    let second = Registry::checkout(&registry, |_| true).unwrap();
    assert_eq!(second.info().worker_id, gpu);
    assert!(
        Registry::checkout(&registry, |_| true).is_none(),
        "both busy"
    );
    assert_eq!(registry.capacity().workers, 2, "busy workers still count");

    drop(first);
    let again = Registry::checkout(&registry, |w| {
        matches!(w.capability.backend, Backend::Cpu { .. })
    })
    .unwrap();
    assert_eq!(again.info().worker_id, cpu);
    assert!(
        Registry::checkout(&registry, |w| matches!(
            w.capability.backend,
            Backend::Gpu { .. }
        ))
        .is_none(),
        "the GPU worker is still checked out"
    );
    drop(second);
    drop(again);
    assert!(registry.workers().iter().all(|(_, idle)| *idle));
}

/// The lifetime counter of checkouts grows with every successful one and with no refused one
/// (the late-worker tests use it to prove no lane was ever lent).
#[test]
fn the_checkout_counter_counts_successful_checkouts_only() {
    let registry = Registry::new(LivenessConfig::default());
    assert_eq!(registry.checkouts(), 0);
    assert!(Registry::checkout(&registry, |_| true).is_none());
    assert_eq!(registry.checkouts(), 0, "nobody to lend");
    let (_id, _far) = register(&registry, Backend::Cpu { threads: 2 });
    let lent = Registry::checkout(&registry, |_| true).unwrap();
    assert!(Registry::checkout(&registry, |_| true).is_none());
    assert_eq!(registry.checkouts(), 1, "the refused one is not counted");
    drop(lent);
    let _again = Registry::checkout(&registry, |_| true).unwrap();
    assert_eq!(registry.checkouts(), 2);
}

/// The count of open late-lane feeds follows the guards: one per open feed, back to 0 when the
/// last is dropped.
#[test]
fn the_late_feed_count_follows_its_guards() {
    let registry = Registry::new(LivenessConfig::default());
    assert_eq!(registry.late_feeds(), 0);
    let first = registry.open_late_feed();
    let second = registry.open_late_feed();
    assert_eq!(registry.late_feeds(), 2);
    drop(first);
    assert_eq!(registry.late_feeds(), 1);
    drop(second);
    assert_eq!(registry.late_feeds(), 0);
}

#[test]
fn discard_unregisters_and_notifies_subscribers() {
    let registry = Registry::new(LivenessConfig::default());
    let changes = registry.subscribe();
    let (_cpu, _far) = register(&registry, Backend::Cpu { threads: 4 });
    let (_gpu, _far_gpu) = register(
        &registry,
        Backend::Gpu {
            adapter: "test".to_string(),
        },
    );
    assert_eq!(
        changes
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .workers,
        1
    );
    assert_eq!(
        changes.recv_timeout(Duration::from_secs(1)).unwrap(),
        Capacity {
            workers: 2,
            threads: 4,
            gpus: 1,
            max_pixels: 1_000,
            hdr_workers: 0,
        }
    );

    let handle = Registry::checkout(&registry, |w| {
        matches!(w.capability.backend, Backend::Gpu { .. })
    })
    .unwrap();
    handle.discard("test: stream broke");
    assert_eq!(
        changes.recv_timeout(Duration::from_secs(1)).unwrap(),
        Capacity {
            workers: 1,
            threads: 4,
            gpus: 0,
            max_pixels: 1_000,
            hdr_workers: 0,
        }
    );
    assert_eq!(registry.workers().len(), 1);
}

#[test]
fn the_viewer_sees_the_own_lane_alone_or_merged_with_the_workers() {
    let own_cpu = capability(Backend::Cpu { threads: 16 });
    let own_rtx = capability(Backend::Gpu {
        adapter: "rtx".to_string(),
    });
    let none = Capacity::default();
    let two = Capacity {
        workers: 2,
        threads: 12,
        gpus: 1,
        max_pixels: 2_000,
        hdr_workers: 0,
    };

    assert_eq!(viewer_render_capability(None, None, false), None);
    assert_eq!(viewer_render_capability(None, Some(none), false), None);
    assert_eq!(
        viewer_render_capability(Some(&own_cpu), Some(none), false),
        Some(own_cpu.clone())
    );
    assert_eq!(
        viewer_render_capability(Some(&own_rtx), None, false),
        Some(own_rtx.clone())
    );

    let bare = viewer_render_capability(None, Some(two), false).unwrap();
    assert_eq!(
        bare.backend,
        Backend::Coordinator {
            workers: 2,
            threads: 12,
            gpus: 1
        }
    );
    assert_eq!(bare.max_pixels, 2_000);
    // With no own lane the cadence floor is this build's, not the workers' reported ones.
    assert_eq!(
        bare.min_cadence_ms,
        crate::stream_emit::MIN_CADENCE_FLOOR_MS
    );

    let with_own = viewer_render_capability(Some(&own_cpu), Some(two), false).unwrap();
    assert_eq!(
        with_own.backend,
        Backend::Coordinator {
            workers: 2,
            threads: 28,
            gpus: 1
        }
    );
    let with_gpu = viewer_render_capability(Some(&own_rtx), Some(two), false).unwrap();
    assert_eq!(
        with_gpu.backend,
        Backend::Coordinator {
            workers: 2,
            threads: 12,
            gpus: 2
        }
    );
}

/// `hdr` is advertised only for a coordinator that holds an asset cache and has a lane that
/// renders HDR: an HDR worker, or an own lane with `hdr`.
#[test]
fn the_viewer_sees_hdr_only_with_an_asset_cache_and_an_hdr_lane() {
    let hdr_lane = RenderCapability {
        hdr: true,
        ..capability(Backend::Cpu { threads: 4 })
    };
    let plain_lane = capability(Backend::Cpu { threads: 4 });
    let hdr_workers = Capacity {
        workers: 1,
        threads: 2,
        gpus: 0,
        max_pixels: 1_000,
        hdr_workers: 1,
    };
    let plain_workers = Capacity {
        hdr_workers: 0,
        ..hdr_workers
    };
    let hdr = |own: Option<&RenderCapability>, workers: Option<Capacity>, holds_assets: bool| {
        viewer_render_capability(own, workers, holds_assets).is_some_and(|c| c.hdr)
    };

    assert!(hdr(None, Some(hdr_workers), true), "an HDR worker");
    assert!(!hdr(None, Some(plain_workers), true), "workers without HDR");
    assert!(
        !hdr(None, Some(hdr_workers), false),
        "no asset cache: the map cannot be held"
    );
    assert!(hdr(Some(&hdr_lane), None, true), "an own lane with HDR");
    assert!(!hdr(Some(&plain_lane), None, true), "an own lane without");
    assert!(!hdr(Some(&hdr_lane), None, false), "no asset cache");
}
