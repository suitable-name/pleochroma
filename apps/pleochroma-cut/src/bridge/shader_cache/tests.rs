//! Tests of what the job hands to the viewport: the warmed backends, and that no viewport is
//! left waiting.

use super::*;
use std::time::Duration;

/// A refused build thread is an error, and the end of the job then lets every viewport go on.
#[test]
fn a_refused_shader_cache_thread_leaves_nothing_pending_once_finished() {
    let handoff: &'static Handoff = Box::leak(Box::new(Handoff::default()));
    handoff.update(|state| {
        state.ray_pending = true;
        state.path_pending = true;
    });
    let fault = crate::harness_support::refuse_next_thread("shader-cache");
    let refused = spawn_build(handoff, Plan::from_context(&RenderContext::default()));
    assert!(refused.is_err());
    assert!(fault.reached());
    drop(Finish(handoff));
    let state = handoff.lock();
    assert!(!state.ray_pending && !state.path_pending);
    drop(state);
}

#[test]
fn a_warmed_ray_backend_is_taken_once() {
    let handoff = Handoff::default();
    handoff.update(|state| state.ray = Some(WhittedGpuBackend::disabled()));
    let take = || handoff.after(|state| state.ray_pending, |state| state.ray.take());
    assert!(take().is_some());
    assert!(take().is_none(), "the viewport owns it now");
}

#[test]
fn the_viewport_waits_while_the_job_acquires_the_device() {
    let handoff = Arc::new(Handoff::default());
    handoff.update(|state| state.path_pending = true);
    let waiter = {
        let handoff = Arc::clone(&handoff);
        std::thread::spawn(move || {
            handoff
                .after(|state| state.path_pending, |state| state.path.clone())
                .is_some()
        })
    };
    std::thread::sleep(Duration::from_millis(50));
    assert!(
        !waiter.is_finished(),
        "it waits while the device is pending"
    );
    handoff.update(|state| {
        state.path_pending = false;
        state.path = Some(Arc::new(GpuBackend::disabled()));
    });
    assert!(waiter.join().expect("the waiting thread"));
}

#[test]
fn a_job_that_ends_early_releases_every_waiter() {
    let handoff = Handoff::default();
    handoff.update(|state| {
        state.progress.running = true;
        state.ray_pending = true;
        state.path_pending = true;
    });
    drop(Finish(&handoff));
    let (ray, path, running) = {
        let state = handoff.lock();
        (
            state.ray_pending,
            state.path_pending,
            state.progress.running,
        )
    };
    assert!(!ray && !path && !running);
    assert!(
        handoff
            .after(|state| state.path_pending, |state| state.path.clone())
            .is_none()
    );
}
