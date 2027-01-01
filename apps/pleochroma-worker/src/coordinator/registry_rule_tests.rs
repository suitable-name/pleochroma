//! Registry rules that need a controlled interleaving or an exact figure.

use super::{LivenessConfig, Registry, WorkerInfo};
use crate::blocks::thread_start::spawn_named;
use pleochroma_net::messages::{Backend, PayloadEncoding, RenderCapability};
use std::{
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

/// Registers a worker of `backend`; the far end of its connection must be kept alive.
fn register(registry: &Registry, worker_id: u32, backend: Backend) -> TcpStream {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback listener");
    let near = TcpStream::connect(listener.local_addr().expect("a bound address"))
        .expect("connect to the listener");
    let far = listener.accept().expect("accept the connection").0;
    registry.insert(
        WorkerInfo {
            worker_id,
            capability: RenderCapability {
                backend,
                max_pixels: 1_000,
                min_cadence_ms: 100,
                hdr: false,
            },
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
    far
}

/// Capacity notices arrive in the order of the changes, never an older value after a
/// newer one. The join is held between its table change and its notice; the removal must wait.
/// Fails when the notices are sent without the delivery lock (both then read `0` workers).
#[test]
fn capacity_notices_arrive_in_the_order_of_the_changes() {
    #[derive(Debug, PartialEq, Eq)]
    enum Step {
        JoinHeld,
        RemoveWaits,
        RemoveReturned,
    }

    let registry = Registry::new(LivenessConfig::default());
    let changes = registry.subscribe();
    let (step_tx, step_rx) = mpsc::channel::<Step>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let release_rx = Mutex::new(release_rx);
    let held_once = AtomicBool::new(false);
    let held_tx = Mutex::new(step_tx.clone());
    let waiting_tx = Mutex::new(step_tx.clone());
    registry.set_delivery_hooks(
        move || {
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
    let id = registry.allocate_id();
    let joining = Arc::clone(&registry);
    let joiner = spawn_named("test-capacity-join", move || {
        register(&joining, id, Backend::Cpu { threads: 1 })
    })
    .expect("the joiner starts");
    assert_eq!(step_rx.recv().expect("a step"), Step::JoinHeld);
    let leaving = Arc::clone(&registry);
    let remover = spawn_named("test-capacity-remove", move || {
        leaving.remove(id, "test: the computer left");
        let _ = step_tx.send(Step::RemoveReturned);
    })
    .expect("the remover starts");
    assert_eq!(step_rx.recv().expect("a step"), Step::RemoveWaits);

    release_tx.send(()).expect("the join is waiting");
    let _far = joiner.join().expect("the joiner ends");
    remover.join().expect("the remover ends");
    let seen: Vec<u32> = changes
        .try_iter()
        .map(|capacity| capacity.workers)
        .collect();
    assert_eq!(seen, [1, 0], "the join's notice before the leave's");
}

/// The self-reported counts of every backend kind are capped before they enter the
/// sums: a CPU worker's threads, a nested coordinator's threads and GPUs, and a GPU worker as
/// exactly one GPU. Fails when an arm of `Capacity::add` adds a reported figure as it is.
#[test]
fn the_reported_counts_of_every_backend_kind_are_capped() {
    let registry = Registry::new(LivenessConfig::default());
    let backends = [
        Backend::Cpu { threads: u32::MAX },
        Backend::Coordinator {
            workers: u32::MAX,
            threads: u32::MAX,
            gpus: u32::MAX,
        },
        Backend::Gpu {
            adapter: "rtx".to_string(),
        },
    ];
    let _far: Vec<TcpStream> = backends
        .into_iter()
        .map(|backend| register(&registry, registry.allocate_id(), backend))
        .collect();
    let capacity = registry.capacity();
    assert_eq!(capacity.threads, 2048, "1024 from each counted backend");
    assert_eq!(
        capacity.gpus, 65,
        "64 of the coordinator and the one GPU worker"
    );
}
