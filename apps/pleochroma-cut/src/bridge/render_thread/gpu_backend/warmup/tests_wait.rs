//! Waiting for a preparation: the end of the helper and a cancel wake the viewport.

use super::{Needs, tests::Scene};
use crate::bridge::render_thread::{
    context::wake::LoopWake,
    gpu_backend::ViewportGpu,
    handover::{HandoverSender, handover},
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::Receiver,
    },
    thread,
    time::{Duration, Instant},
};

/// Only a guard against a hung test; no assertion depends on how long anything takes.
const HANG: Duration = Duration::from_secs(120);

type Sender = HandoverSender<(Needs, Arc<GpuBackend>)>;

/// A viewport with a preparation in flight that the test ends itself.
struct Waiting {
    viewport: ViewportGpu,
    sender: Sender,
    wake: Arc<LoopWake>,
    parks: Receiver<Option<Instant>>,
}

fn waiting() -> Waiting {
    let wake: Arc<LoopWake> = Arc::default();
    let parks = wake.probe_parks();
    let mut viewport =
        ViewportGpu::from_backend(GpuBackend::disabled(), true, Arc::clone(&wake));
    let (sender, task) = handover(Arc::clone(&wake));
    viewport.warmup.task = Some(task);
    Waiting {
        viewport,
        sender,
        wake,
        parks,
    }
}

/// Waits on a thread of its own, runs `end` once it is parked and returns the answer.
fn wait_and(
    viewport: &mut ViewportGpu,
    scene: &Scene,
    cancel: &AtomicBool,
    parks: &Receiver<Option<Instant>>,
    end: impl FnOnce(),
) -> bool {
    thread::scope(|scope| {
        let waiter = scope.spawn(|| viewport.wait_preparation(&scene.frame(), cancel));
        parks.recv_timeout(HANG).expect("the wait parks");
        end();
        waiter.join().expect("the wait ends")
    })
}

#[test]
fn a_waiting_viewport_is_woken_by_the_end_of_the_preparation() {
    let scene = Scene::new();
    let Waiting {
        mut viewport,
        sender,
        parks,
        ..
    } = waiting();
    let needs = Needs::of(&scene.frame());
    let ready = wait_and(
        &mut viewport,
        &scene,
        &AtomicBool::new(false),
        &parks,
        || sender.send((needs, Arc::new(GpuBackend::disabled()))),
    );
    assert!(ready);
    assert!(parks.try_recv().is_err(), "parked once");
    assert!(viewport.warmup.task.is_none());
}

#[test]
fn a_cancel_wakes_a_waiting_viewport() {
    let scene = Scene::new();
    let Waiting {
        mut viewport,
        sender,
        wake,
        parks,
    } = waiting();
    let cancel = AtomicBool::new(false);
    let ready = wait_and(&mut viewport, &scene, &cancel, &parks, || {
        cancel.store(true, Ordering::Release);
        wake.notify();
    });
    assert!(!ready);
    assert!(parks.try_recv().is_err(), "parked once");
    assert!(viewport.warmup.task.is_some());

    // Raised before the call.
    assert!(!viewport.wait_preparation(&scene.frame(), &cancel));
    assert!(parks.try_recv().is_err(), "no park");
    drop(sender);
}

#[test]
fn a_lost_helper_gives_the_card_up_and_ends_the_wait() {
    let scene = Scene::new();
    let Waiting {
        mut viewport,
        sender,
        parks,
        ..
    } = waiting();
    let ready = wait_and(
        &mut viewport,
        &scene,
        &AtomicBool::new(false),
        &parks,
        || drop(sender),
    );
    assert!(ready);
    assert!(viewport.card.retired);
    assert_eq!(
        viewport.status_message(),
        Some("CPU fallback (GPU render thread panicked)")
    );
    assert!(viewport.warmup.task.is_none());
}
