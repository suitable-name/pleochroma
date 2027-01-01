use super::{super::generation::adopt_ready_denoise, super::generation::denoise_pass_needed, *};
use crate::bridge::{frame_cache::guide_pass::GuideCache, sample_cursor::LiveEpoch};
use pleochroma::geometry::cuts::StandardGemCuts;
use std::sync::mpsc;

fn picture(n: u64) -> PictureId {
    let planes = StandardGemCuts::standard_round_brilliant();
    PictureId {
        key: GuideCache::key_for(6, 5, 0.60, 0.45, 2.4, &planes),
        scene_generation: n,
    }
}

fn job(hold: Option<mpsc::Receiver<()>>) -> DenoiseGenerationJob {
    sample_job(vec![Vec3::splat(0.5); 30].into(), hold)
}

/// A pass for `picture(n)` whose answer arrives on the receiver as `n`; a pass that is dropped
/// unanswered closes the channel.
fn start(
    worker: &DenoiseWorker,
    n: u64,
    job: DenoiseGenerationJob,
) -> (PendingDenoiseGeneration, mpsc::Receiver<u64>) {
    let (tx, rx) = mpsc::channel();
    let pending = worker
        .start(picture(n), job, move || {
            let _ = tx.send(n);
        })
        .expect("the worker starts");
    (pending, rx)
}

fn slot(pending: &PendingDenoiseGeneration) -> Option<Vec<u8>> {
    let held = pending.result.lock().expect("not poisoned");
    held.as_ref().map(|pixels| pixels.as_bytes().to_vec())
}

fn kept_capacity(worker: &DenoiseWorker) -> usize {
    worker
        .buffers
        .0
        .lock()
        .expect("not poisoned")
        .averaged
        .capacity()
}

#[test]
fn a_new_picture_ends_the_pass_of_the_old_one() {
    let epoch = LiveEpoch::new(6, 5, 32).for_scene(1);
    let worker = DenoiseWorker::new();
    let (release, hold) = mpsc::channel::<()>();
    let (first, ready1) = start(&worker, 1, sample_job(epoch.copy_of_sums().0, Some(hold)));
    let (second, ready2) = start(&worker, 2, sample_job(epoch.copy_of_sums().0, None));
    let (third, ready3) = start(&worker, 3, sample_job(epoch.copy_of_sums().0, None));
    drop(release);

    assert_eq!(ready3.recv(), Ok(3));
    assert_eq!(epoch.copy_count().read().0, 0);
    assert!(ready1.recv().is_err());
    assert!(ready2.recv().is_err());
    assert_eq!(slot(&first), None);
    assert_eq!(slot(&second), None);
    assert_eq!(slot(&third).map(|bytes| bytes.len()), Some(120));
}

#[test]
fn a_cancelled_pass_stores_nothing_and_asks_for_no_redraw() {
    // One held pass.
    let worker = DenoiseWorker::new();
    let (release, gate) = mpsc::channel::<()>();
    let (held, ready) = start(&worker, 1, job(Some(gate)));
    worker.cancel();
    drop(release);
    assert!(ready.recv().is_err());
    assert_eq!(slot(&held), None);
    let (_pending, ready) = start(&worker, 2, job(None));
    assert_eq!(ready.recv(), Ok(2));

    // A held pass and a waiting one.
    let (release, gate) = mpsc::channel::<()>();
    let (held, ready_held) = start(&worker, 3, job(Some(gate)));
    let (waiting, ready_waiting) = start(&worker, 4, job(None));
    worker.cancel();
    drop(release);
    assert!(ready_held.recv().is_err());
    assert!(ready_waiting.recv().is_err());
    assert_eq!(slot(&held), None);
    assert_eq!(slot(&waiting), None);
    let (_pending, ready) = start(&worker, 5, job(None));
    assert_eq!(ready.recv(), Ok(5));

    // Nothing to cancel.
    let idle = DenoiseWorker::new();
    idle.cancel();
    let (_pending, ready) = start(&idle, 6, job(None));
    assert_eq!(ready.recv(), Ok(6));
}

#[test]
fn a_refused_denoise_thread_is_an_error_and_the_next_one_starts() {
    let worker = DenoiseWorker::new();
    let fault = crate::harness_support::refuse_next_thread("remote-denoise");
    let refused = worker.start(picture(1), job(None), || panic!("a refused pass is never ready"));
    assert!(refused.is_err());
    assert!(fault.reached());
    let (_pending, ready) = start(&worker, 2, job(None));
    assert_eq!(ready.recv(), Ok(2));
}

/// The redraw that `on_ready` asks for adopts the result, so it is stored by then.
#[test]
fn a_finished_denoise_pass_requests_a_redraw_after_its_result_is_stored() {
    let worker = DenoiseWorker::new();
    let (pending, ready) = start(&worker, 1, job(None));
    assert_eq!(ready.recv(), Ok(1));
    let adopted = adopt_ready_denoise(&pending.picture, Some(&pending))
        .expect("the result is stored before the redraw is requested");
    assert_eq!(adopted.samples, 4);
    assert_eq!(adopted.pixels.as_bytes().len(), 120);
}

#[test]
fn a_pass_that_panics_leaves_the_worker_usable() {
    let worker = DenoiseWorker::new();
    let (entered_tx, entered) = mpsc::channel::<()>();
    let first = worker
        .start(picture(1), job(None), move || {
            let _ = entered_tx.send(());
            panic!("wanted");
        })
        .expect("the worker starts");
    entered.recv().expect("the first pass got to its end");

    let (_second, ready) = start(&worker, 2, job(None));
    assert_eq!(ready.recv(), Ok(2));
    assert!(!denoise_pass_needed(None, Some(&first), &first.picture, 4));
}

#[test]
fn the_buffers_live_only_between_two_passes_of_one_picture() {
    let worker = DenoiseWorker::new();
    let last_job = || {
        let mut job = job(None);
        job.last = true;
        job
    };

    let (_pending, ready) = start(&worker, 1, job(None));
    assert_eq!(ready.recv(), Ok(1));
    assert!(kept_capacity(&worker) >= 30);

    let (_pending, ready) = start(&worker, 1, last_job());
    assert_eq!(ready.recv(), Ok(1));
    assert_eq!(kept_capacity(&worker), 0);

    let (_pending, ready) = start(&worker, 1, job(None));
    assert_eq!(ready.recv(), Ok(1));
    worker.cancel();
    assert_eq!(kept_capacity(&worker), 0);

    let (release, hold) = mpsc::channel::<()>();
    let (_held, ready_held) = start(&worker, 2, job(Some(hold)));
    worker.cancel();
    drop(release);
    assert!(ready_held.recv().is_err());
    let (_pending, ready) = start(&worker, 3, last_job());
    assert_eq!(ready.recv(), Ok(3));
    assert_eq!(kept_capacity(&worker), 0);

    let kept = KeptBuffers::default();
    let used = || PassBuffers {
        averaged: Vec::with_capacity(30),
        ..PassBuffers::default()
    };
    kept.put_back(used(), &AtomicBool::new(true), false);
    assert_eq!(kept.take().averaged.capacity(), 0);
    kept.put_back(used(), &AtomicBool::new(false), false);
    assert!(kept.take().averaged.capacity() >= 30);
}
