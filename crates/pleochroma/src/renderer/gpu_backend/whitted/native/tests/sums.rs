//! The frame sums the backend keeps between calls.
//!
//! The bound is the frame just served. `Vec::with_capacity` promises at least what is asked for
//! and an allocator may grant a little more, so the capacity is held below twice the need, the
//! size a doubling growth or a kept larger frame would reach.

use super::{
    super::{DECLINE_WHITTED_CHUNK, GpuAccumulate, WhittedGpuBackend, WhittedGpuPrepared},
    prepared_of, whitted_backend_or_skip, with_prepared,
};
use glam::Vec3;

/// The kept buffer as (address, length, capacity).
fn kept(backend: &WhittedGpuBackend) -> (*const Vec3, usize, usize) {
    let sums = backend.sums.lock().unwrap();
    (sums.as_ptr(), sums.len(), sums.capacity())
}

/// Renders one tap of `prepared` (of `pixels` pixels) and checks the kept buffer against it.
fn render_and_check(backend: &WhittedGpuBackend, prepared: &WhittedGpuPrepared, pixels: usize) {
    let mut accum = vec![Vec3::ZERO; pixels];
    assert_eq!(
        backend.try_accumulate_prepared_cancellable(prepared, 0, 1, &mut accum, &|| false),
        GpuAccumulate::Done
    );
    assert!(accum.iter().any(|pixel| *pixel != Vec3::ZERO));
    let (_, len, capacity) = kept(backend);
    assert_eq!(len, pixels);
    assert!(
        capacity >= pixels && capacity < 2 * pixels,
        "a buffer of {capacity} entries was kept for a frame of {pixels}"
    );
}

/// The frame sums are kept between calls: the second call reuses the first one's
/// allocation (same pointer and capacity) instead of allocating a frame again, and a call that
/// declines keeps the buffer too.
#[test]
fn the_frame_sums_are_reused_between_calls() {
    with_prepared(|backend, prepared, pixels| {
        let mut accum = vec![Vec3::ZERO; pixels];
        render_and_check(backend, prepared, pixels);
        let first = kept(backend);
        render_and_check(backend, prepared, pixels);
        assert_eq!(kept(backend), first, "the second call reallocated the sums");
        backend.seams.inject_chunk_len(0);
        assert_eq!(
            backend.try_accumulate_prepared_cancellable(prepared, 0, 1, &mut accum, &|| false),
            GpuAccumulate::Declined(DECLINE_WHITTED_CHUNK)
        );
        assert_eq!(kept(backend), first, "a declined call dropped the sums");
    });
}

/// A huge kept buffer is replaced by the next frame, so one huge frame does not pin its
/// memory for the backend's lifetime.
#[test]
fn the_kept_frame_sums_are_capped_at_the_current_frame() {
    with_prepared(|backend, prepared, pixels| {
        *backend.sums.lock().unwrap() = Vec::with_capacity(pixels * 1000);
        render_and_check(backend, prepared, pixels);
    });
}

/// From 1000 pixels to 2 and back, and between near sizes, the kept buffer follows each
/// frame, and a repeated size reuses it. Keeping the larger frame's buffer, or twice the need,
/// fails the bound.
#[test]
fn the_kept_frame_sums_follow_every_change_of_frame_size() {
    let Some(backend) = whitted_backend_or_skip() else {
        return;
    };
    let frames = [(40, 25), (2, 1), (3, 1)]
        .map(|size: (u32, u32)| (prepared_of(&backend, size), (size.0 * size.1) as usize));
    let [large, two, three] = &frames;
    for (prepared, pixels) in [large, two, large, two, three, two] {
        render_and_check(&backend, prepared, *pixels);
    }
    let before = kept(&backend);
    render_and_check(&backend, &two.0, two.1);
    assert_eq!(kept(&backend), before, "the same size reuses the buffer");
}
