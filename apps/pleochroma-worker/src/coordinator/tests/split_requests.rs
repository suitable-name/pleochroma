//! A chunk longer than one request may carry is cut into requests by the joined-worker lane and
//! merged again. A viewer cannot ask for such a range (the job refuses more than
//! `MAX_SAMPLES_PER_REQUEST` samples), so the test drives the lane itself against a real joined
//! worker, which refuses a request above that limit.

use super::{
    fixtures::{bundles, coordinator},
    support::{close, spawn_observed},
};
use crate::{
    coordinator::{JobLanes, JoinedWorkerLane, LaneNeed, LaneTimeouts, Registry},
    render_core::trace_samples,
    test_support::{WAIT, scene, server::wait_for, trace::observed::Event},
    validate::MAX_SAMPLES_PER_REQUEST,
};
use glam::Vec3;
use pleochroma_dispatch::{CancelToken, SampleRange, WorkerLane};
use std::sync::{Arc, mpsc};

/// A single 65k-sample f32 reduction rounds differently from the worker's
/// adaptive passes. Replay those exact groupings on the local CPU, independently
/// checking the absolute sample ranges and the two request boundaries first.
fn reference(image: &pleochroma_net::SceneState, events: &mpsc::Receiver<Event>) -> Vec<Vec3> {
    let mut observed = events.try_iter().peekable();
    let mut total = vec![Vec3::ZERO; 4];
    for (first, count) in [(0, MAX_SAMPLES_PER_REQUEST), (MAX_SAMPLES_PER_REQUEST, 8)] {
        let Some(Event::Request(start, length)) = observed.next() else {
            panic!("missing request at sample {first}");
        };
        assert_eq!((start, length), (first, count));
        let mut next = first;
        let mut part = [Vec3::ZERO; 4];
        while matches!(observed.peek(), Some(Event::Pass(..))) {
            let Some(Event::Pass(offset, size)) = observed.next() else {
                unreachable!()
            };
            assert_eq!(offset, next, "no gaps or repeated samples");
            assert!(size > 0 && size <= first + count - next);
            let pixels = trace_samples(image, offset, size, 2);
            assert_eq!(pixels.len(), part.len());
            for (sum, pixel) in part.iter_mut().zip(pixels) {
                *sum += pixel;
            }
            next += size;
        }
        assert_eq!(next, first + count);
        for (sum, pixel) in total.iter_mut().zip(part) {
            *sum += pixel;
        }
    }
    assert!(observed.next().is_none(), "unexpected extra request");
    total
}

/// A range of `MAX_SAMPLES_PER_REQUEST + 8` samples on one real joined worker: the lane sends two
/// requests (the limit, then the 8 samples that remain), the worker accepts both, and the lane
/// returns every sample once, summed to what a single machine traces.
///
/// Fails when the lane sends the range whole (the worker refuses it and nothing is done), drops
/// the tail after the first request, or adds a part twice (the sample count or the sum differs).
#[test]
fn a_request_above_max_samples_per_request_is_split_and_merged() {
    let handle = coordinator("split-requests");
    let (_, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    let (tx, observed) = mpsc::channel();
    spawn_observed(&handle, &worker_bundle, true, Some(tx));
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let image = scene(2, 2);
    let samples = MAX_SAMPLES_PER_REQUEST + 8;
    let worker = Registry::checkout(&registry, |_| true).expect("the joined worker is idle");
    let job = Arc::new(JobLanes::new(
        LaneNeed::pixels(4),
        None,
        LaneTimeouts::default(),
    ));
    let lane = JoinedWorkerLane::new(worker, Arc::clone(&registry), job);
    let range = SampleRange::new(0, samples).expect("the range fits u32");

    let result = lane.render_chunk(&image, range, &CancelToken::new());

    assert_eq!(result.error, None, "the split chunk has no error");
    assert_eq!(result.done, samples, "every sample once");
    let expected = reference(&image, &observed);
    assert!(
        close(&result.sum, &expected),
        "merged {:?}, grouped single-machine sum {expected:?}",
        result.sum
    );
}
