//! Every Ray-Traced accumulate entry refuses a wrong buffer before it
//! asks for the renderer lock.

use super::{
    super::{GpuAccumulate, WhittedGpuBackend},
    whitted_backend_or_skip, with_prepared, with_scene,
};
use crate::renderer::frame_scene::{SampleRange, SceneError};
use glam::Vec3;
use std::cell::Cell;

/// What a refused buffer holds before the call, so a write shows.
const SENTINEL: Vec3 = Vec3::new(1.5, -2.5, 3.5);

/// Checks the state after a refusal: no lock was asked for, the buffer is untouched and the
/// backend healthy.
fn assert_untouched(backend: &WhittedGpuBackend, before: usize, accum: &[Vec3], what: &str) {
    assert_eq!(
        backend.seams.lock_attempts(),
        before,
        "{what}: the renderer was asked for"
    );
    assert!(
        accum.iter().all(|pixel| *pixel == SENTINEL),
        "{what}: a refused buffer was written"
    );
    assert!(!backend.is_poisoned() && !backend.is_lost(), "{what}");
}

/// The three prepared entries check the buffer length against the frame they were
/// prepared for before anything else: a short and a long buffer are refused with the typed
/// `SceneError::Buffer` reason without one lock attempt or filter call, and the call with the
/// right length takes the lock. A guard moved behind the lock raises the attempt count.
#[test]
fn the_prepared_entry_refuses_a_wrong_accumulator_length() {
    with_prepared(|backend, prepared, pixels| {
        let refused = GpuAccumulate::Refused(SceneError::Buffer);
        let filtered = Cell::new(false);
        for wrong in [1, pixels - 1, pixels + 1] {
            let mut accum = vec![SENTINEL; wrong];
            let before = backend.seams.lock_attempts();
            assert_eq!(
                backend.try_accumulate_prepared_cancellable(prepared, 0, 1, &mut accum, &|| false),
                refused,
                "a buffer of {wrong} entries"
            );
            assert_untouched(backend, before, &accum, "prepared");
            assert_eq!(
                backend.try_accumulate_prepared_filtered(
                    prepared,
                    0,
                    1,
                    &mut accum,
                    &|| false,
                    |_| filtered.set(true),
                ),
                refused,
                "a buffer of {wrong} entries"
            );
            assert_untouched(backend, before, &accum, "filtered");
            assert_eq!(
                backend.try_accumulate_prepared_observed(prepared, 0, 1, &mut accum, &|| false),
                (refused, 0),
                "a buffer of {wrong} entries"
            );
            assert_untouched(backend, before, &accum, "observed");
        }
        assert!(!filtered.get(), "a refusal never calls the filter");

        let mut accum = vec![Vec3::ZERO; pixels];
        let before = backend.seams.lock_attempts();
        assert_eq!(
            backend.try_accumulate_prepared_cancellable(prepared, 0, 1, &mut accum, &|| false),
            GpuAccumulate::Done
        );
        assert!(backend.seams.lock_attempts() > before);
    });
}

/// The one-shot entry refuses a short and a long buffer with the typed
/// `SceneError::Buffer` reason before it prepares, so without one lock attempt; the right length
/// takes the lock and renders.
#[test]
fn the_one_shot_entry_refuses_a_wrong_accumulator_length() {
    let Some(backend) = whitted_backend_or_skip() else {
        return;
    };
    with_scene((8, 4), |scene, prep| {
        let run = |accum: &mut [Vec3]| {
            backend.try_accumulate_cancellable(
                scene,
                &[],
                prep,
                SampleRange::new(0, 1),
                accum,
                &|| false,
            )
        };
        for wrong in [31, 33] {
            let mut accum = vec![SENTINEL; wrong];
            let before = backend.seams.lock_attempts();
            assert_eq!(
                run(&mut accum),
                GpuAccumulate::Refused(SceneError::Buffer),
                "a buffer of {wrong} entries"
            );
            assert_untouched(&backend, before, &accum, "one-shot");
        }
        let mut accum = vec![Vec3::ZERO; 32];
        let before = backend.seams.lock_attempts();
        assert_eq!(run(&mut accum), GpuAccumulate::Done);
        assert!(backend.seams.lock_attempts() > before);
    });
}
