//! The geometry, live and batch entries refuse a wrong buffer before
//! they ask for the renderer lock. The cached entry is in `cached_length_tests.rs`.

use std::sync::atomic::{AtomicBool, Ordering};

use glam::Vec3;

use super::{
    super::{
        GpuAccumulate, GpuBackend, GpuBatchItem, GpuPass, GpuSceneRef, tests::acquire_or_skip,
    },
    brilliant,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, surface::SurfaceScene},
    },
    renderer::{adaptive::LiveTiles, frame_scene::SceneError},
};

/// What every buffer holds before a call, so a write by a refused call shows.
const SENTINEL: Vec3 = Vec3::new(1.5, -2.5, 3.5);

/// Pixels of the 4 x 4 frame.
const PIXELS: usize = 16;

/// The renderer locks `backend`'s requests have asked for so far.
fn attempts(backend: &GpuBackend) -> usize {
    backend.lock_attempts.load(Ordering::Relaxed)
}

/// Runs `call` over fresh buffers of `lens` entries and checks the refusal: the typed reason, no
/// renderer lock asked for, both buffers untouched and the backend healthy.
fn assert_refused(
    backend: &GpuBackend,
    what: &str,
    lens: [usize; 2],
    call: impl FnOnce(&mut [Vec3], &mut [Vec3]) -> GpuAccumulate,
) {
    let [mut first, mut second] = lens.map(|len| vec![SENTINEL; len]);
    let before = attempts(backend);
    assert_eq!(
        call(&mut first, &mut second),
        GpuAccumulate::Refused(SceneError::Buffer),
        "{what}"
    );
    assert_eq!(
        attempts(backend),
        before,
        "{what}: the renderer was asked for"
    );
    assert!(
        first.iter().chain(&second).all(|sum| *sum == SENTINEL),
        "{what}: a refused buffer was written"
    );
    let mutex = backend.renderer.as_ref().expect("a renderer");
    assert!(!mutex.is_poisoned(), "{what}: the renderer was poisoned");
    assert!(!backend.is_lost(), "{what}: the backend was marked lost");
}

/// The control of [`assert_refused`]: the same call with right lengths asks for the renderer and
/// renders.
fn assert_served(
    backend: &GpuBackend,
    what: &str,
    call: impl FnOnce(&mut [Vec3], &mut [Vec3]) -> GpuAccumulate,
) {
    let [mut first, mut second] = [PIXELS; 2].map(|len| vec![Vec3::ZERO; len]);
    let before = attempts(backend);
    assert_eq!(call(&mut first, &mut second), GpuAccumulate::Done, "{what}");
    assert!(
        attempts(backend) > before,
        "{what}: no renderer lock was seen"
    );
}

/// One pass of the whole 4 x 4 `scene`.
const fn pass<'a>(scene: &'a GpuSceneRef<'a>) -> GpuPass<'a> {
    GpuPass {
        scene,
        tools: &[],
        surface: &SurfaceScene::IDEAL,
        sample_offset: 0,
        spp: 1,
    }
}

/// Runs a batch of one picture per entry of `lens` and returns the outcomes; a refused picture's
/// buffer must still hold the sentinel.
fn batch<'s>(
    backend: &GpuBackend,
    scene: impl Fn() -> GpuSceneRef<'s>,
    lens: &[usize],
) -> Vec<(usize, GpuAccumulate)> {
    let mut outs: Vec<Vec<Vec3>> = lens.iter().map(|&len| vec![SENTINEL; len]).collect();
    let mut items: Vec<GpuBatchItem<'_>> = outs
        .iter_mut()
        .map(|out| GpuBatchItem {
            scene: scene(),
            tools: &[],
            surface: SurfaceScene::IDEAL,
            first_sample: 0,
            samples: 1,
            out: out.as_mut_slice(),
        })
        .collect();
    let mut outcomes = Vec::new();
    backend.try_accumulate_batch_cancellable(
        &mut items,
        &AtomicBool::new(false),
        &mut |index, outcome, _| outcomes.push((index, outcome)),
    );
    drop(items);
    for (out, &len) in outs.iter().zip(lens) {
        if len != PIXELS {
            assert!(out.iter().all(|sum| *sum == SENTINEL), "{len} entries");
        }
    }
    outcomes
}

/// Each buffer of each entry, one entry short and one long, is refused with the typed
/// `SceneError::Buffer` reason before the renderer lock; the same call with right lengths takes
/// the lock. A guard moved behind the lock raises the attempt count of its row.
#[test]
fn every_accumulate_entry_checks_the_length_before_the_lock() {
    let name = "every_accumulate_entry_checks_the_length_before_the_lock";
    let Some(backend) = acquire_or_skip(name) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let scene = brilliant(&camera, &planes, &material, 4);
    let never = AtomicBool::new(false);
    let live = LiveTiles::all(4, 4, 4);
    let geometry = |accum: &mut [Vec3], _: &mut [Vec3]| {
        backend.try_accumulate_geom_cancellable(&scene, &[], 0, 1, accum, &never)
    };
    let live_pass = |accum: &mut [Vec3], half_b: &mut [Vec3]| {
        backend.try_accumulate_geom_surface_live_cancellable(
            pass(&scene),
            &live,
            accum,
            half_b,
            &never,
            &mut crate::optics::raytracer::FrameSolveReport::default(),
        )
    };

    for wrong in [PIXELS - 1, PIXELS + 1] {
        assert_refused(&backend, "geometry entry", [wrong, PIXELS], geometry);
        assert_refused(&backend, "live entry, accum", [wrong, PIXELS], live_pass);
        assert_refused(&backend, "live entry, half B", [PIXELS, wrong], live_pass);
    }
    assert_served(&backend, "geometry entry", geometry);
    assert_served(&backend, "live entry", live_pass);

    // A batch reports a refused item through its preflight decline (a message), still through
    // `on_done` for every item; a batch of refused items alone never takes the renderer.
    let refused = GpuAccumulate::Declined(SceneError::Buffer.message());
    let each = || brilliant(&camera, &planes, &material, 4);
    let before = attempts(&backend);
    assert_eq!(
        batch(&backend, each, &[PIXELS - 1, PIXELS + 1]),
        vec![(0, refused), (1, refused)]
    );
    assert_eq!(
        attempts(&backend),
        before,
        "a refused batch asked for the renderer"
    );
    assert!(!backend.is_lost());
    assert_eq!(
        batch(&backend, each, &[PIXELS, PIXELS + 1]),
        vec![(0, GpuAccumulate::Done), (1, refused)],
        "the valid item of the batch still renders"
    );
    assert!(
        attempts(&backend) > before,
        "the valid item takes the renderer"
    );
}
