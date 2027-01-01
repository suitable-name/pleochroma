//! The recovery of a lost or poisoned Ray-Traced backend, with the
//! backend's own clock held and the acquisitions counted at the real acquisition.

use super::{
    super::{DECLINE_WHITTED_NO_RENDERER, GpuAccumulate, WhittedGpuBackend, WhittedGpuError},
    prepared_of, whitted_backend_or_skip, with_scene,
};
use crate::renderer::{frame_scene::SampleRange, gpu_backend::recovery::COOL_DOWN};
use glam::Vec3;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

/// The shortest step of the held clock.
const TICK: Duration = Duration::from_nanos(1);

/// Loses `backend`'s device as a failed request does (the renderer is dropped, the cool-down
/// starts).
fn lose_the_device(backend: &WhittedGpuBackend) {
    let mut current = backend.renderer.lock().unwrap();
    backend.record_error(
        &mut current,
        &WhittedGpuError::DeviceLost("injected loss".to_owned()),
    );
}

/// Panics while holding the renderer lock, as a GPU call that unwinds does.
fn poison(backend: &WhittedGpuBackend) {
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = backend.renderer.lock().unwrap();
        panic!("simulate a GPU panic while owning the renderer");
    }));
    assert!(panic.is_err() && backend.is_poisoned());
}

/// Whether the replacement renders a frame.
fn serves(backend: &WhittedGpuBackend) -> bool {
    let prepared = prepared_of(backend, (8, 4));
    let mut accum = vec![Vec3::ZERO; 32];
    backend.try_accumulate_prepared_cancellable(&prepared, 0, 1, &mut accum, &|| false)
        == GpuAccumulate::Done
        && accum.iter().any(|pixel| *pixel != Vec3::ZERO)
}

/// Nothing is acquired up to the last tick of the cool-down, and exactly one renderer at
/// its end. The replacement is acquired outside the FIFO turn and without the renderer lock, and
/// a second request that arrives while that acquisition outlasts another cool-down acquires
/// nothing. A retry before the end, a second acquisition, or an acquisition under the lock or the
/// turn fails one of the counts.
#[test]
fn the_replacement_renderer_is_acquired_outside_the_turn_and_the_lock() {
    let Some(backend) = whitted_backend_or_skip() else {
        return;
    };
    backend.clock.advance(Duration::ZERO);
    lose_the_device(&backend);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    backend.seams.on_acquire(move |backend| {
        let free = backend.turnstile.is_idle() && backend.renderer.try_lock().is_ok();
        let raced = (backend.seams.acquisitions() == 1).then(|| {
            backend.clock.advance(COOL_DOWN * 2);
            std::thread::scope(|scope| {
                scope
                    .spawn(|| backend.try_recover())
                    .join()
                    .expect("the racing request")
            })
        });
        log.lock().unwrap().push((free, raced));
    });

    assert!(!backend.try_recover(), "at the loss");
    backend.clock.advance(COOL_DOWN.saturating_sub(TICK));
    assert!(!backend.try_recover(), "one tick before the end");
    assert_eq!(backend.seams.acquisitions(), 0);
    backend.clock.advance(TICK);
    assert!(backend.try_recover(), "at the end of the cool-down");
    assert_eq!(backend.seams.acquisitions(), 1);
    assert_eq!(
        *seen.lock().unwrap(),
        vec![(true, Some(false))],
        "(turn and lock free, the racing request's answer)"
    );

    assert!(!backend.is_lost() && backend.adapter_label().is_some());
    assert!(serves(&backend), "the replacement renders");
    assert!(backend.try_recover(), "a healthy backend is usable");
    assert_eq!(backend.seams.acquisitions(), 1);
}

/// A lost backend declines through the cool-down; after a failed acquisition the next one
/// waits a full cool-down from that attempt, not from the loss.
#[test]
fn a_lost_ray_traced_backend_recovers_after_the_cool_down() {
    let Some(backend) = whitted_backend_or_skip() else {
        return;
    };
    backend.clock.advance(Duration::ZERO);
    lose_the_device(&backend);
    assert!(backend.is_lost());
    assert!(backend.adapter_label().is_none());
    assert!(!backend.try_recover(), "inside the cool-down it declines");

    backend.seams.fail_next_acquire();
    backend.clock.advance(COOL_DOWN);
    assert!(!backend.try_recover(), "the injected failure fails it");
    assert_eq!(backend.seams.acquisitions(), 1);
    assert!(backend.is_lost());

    backend.clock.advance(COOL_DOWN.saturating_sub(TICK));
    assert!(!backend.try_recover(), "one tick before the retry is due");
    assert_eq!(backend.seams.acquisitions(), 1);
    backend.clock.advance(TICK);
    assert!(backend.try_recover(), "the retry re-acquires");
    assert_eq!(backend.seams.acquisitions(), 2);
    assert!(!backend.is_lost());
    assert!(serves(&backend), "the replacement renders");
}

/// A poisoned Ray-Traced backend is lost like a poisoned `GpuBackend`: it declines
/// through the cool-down, and the attempt after it replaces the renderer and serves again.
#[test]
fn a_poisoned_ray_traced_backend_replaces_its_renderer_after_the_cool_down() {
    let Some(backend) = whitted_backend_or_skip() else {
        return;
    };
    backend.clock.advance(Duration::ZERO);
    poison(&backend);
    assert!(backend.is_lost());
    assert!(
        !backend.try_recover(),
        "the cool-down starts when the poison is noticed"
    );
    backend.clock.advance(COOL_DOWN.saturating_sub(TICK));
    assert!(!backend.try_recover());
    assert!(
        backend.is_poisoned(),
        "inside the cool-down nothing changes"
    );
    assert_eq!(backend.seams.acquisitions(), 0);
    backend.clock.advance(TICK);
    assert!(backend.try_recover(), "after the cool-down it recovers");
    assert_eq!(backend.seams.acquisitions(), 1);
    assert!(!backend.is_poisoned());
    assert!(!backend.is_lost());
    assert!(backend.adapter_label().is_some());
    assert!(serves(&backend), "the replacement renders");
}

/// The one-shot entry recovers a poisoned backend like a lost one (and like `GpuBackend`):
/// it declines inside the cool-down, then replaces the renderer and serves the request.
#[test]
fn the_one_shot_entry_recovers_a_poisoned_backend_after_the_cool_down() {
    let Some(backend) = whitted_backend_or_skip() else {
        return;
    };
    backend.clock.advance(Duration::ZERO);
    poison(&backend);
    let mut accum = vec![Vec3::ZERO; 32];
    let run = |accum: &mut [Vec3]| {
        with_scene((8, 4), |scene, prep| {
            backend.try_accumulate_cancellable(
                scene,
                &[],
                prep,
                SampleRange::new(0, 1),
                accum,
                &|| false,
            )
        })
    };
    assert_eq!(
        run(&mut accum),
        GpuAccumulate::Declined(DECLINE_WHITTED_NO_RENDERER),
        "inside the cool-down"
    );
    assert!(accum.iter().all(|pixel| *pixel == Vec3::ZERO));
    assert_eq!(backend.seams.acquisitions(), 0);
    backend.clock.advance(COOL_DOWN);
    assert_eq!(run(&mut accum), GpuAccumulate::Done, "after the cool-down");
    assert_eq!(backend.seams.acquisitions(), 1);
    assert!(!backend.is_poisoned());
}
