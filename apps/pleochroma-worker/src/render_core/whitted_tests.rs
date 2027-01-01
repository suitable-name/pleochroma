//! Worker contracts against the shared deterministic image tracer.
use super::*;
use crate::test_support::scene as sized_scene;
use pleochroma::{
    optics::raytracer::build_plane_soa,
    renderer::{
        engine::RenderEngine,
        frame_scene::{FrameScene, SampleRange},
        whitted::{WhittedPrep, whitted_pixels_interleaved_geom},
    },
};
fn ray_scene() -> SceneState {
    let mut scene = sized_scene(8, 8);
    scene.engine.engine = RenderEngine::RayTraced;
    scene.engine.ray.aa_taps = 4;
    scene.camera_roll = 0.37;
    scene
}
/// The shared tracer's own sums of the absolute taps `[first, first + count)` of `scene`.
fn shared_reference(scene: &SceneState, first: u32, count: u32) -> Vec<Vec3> {
    let camera = scene_camera(scene).expect("the test scene's camera is valid");
    let finishes = resolve_facet_finishes(scene);
    let frame = FrameScene {
        camera: &camera,
        width: scene.width,
        height: scene.height,
        planes: &scene.planes,
        facet_finishes: &finishes,
        material: &scene.material,
        max_bounces: scene.max_bounces,
        environment: crate::assets::environment_source(scene, None).for_viewer(camera.forward),
    };
    let prep = WhittedPrep::new(&frame, &scene.fluorescence, scene.engine.ray).unwrap();
    whitted_pixels_interleaved_geom(
        &frame,
        &scene.tools,
        &build_plane_soa(&scene.planes),
        &prep,
        0,
        1,
        SampleRange::new(first, count),
    )
}

/// Whether two images differ by more than the additive tolerance in some pixel.
fn distinguishable(a: &[Vec3], b: &[Vec3]) -> bool {
    a.iter()
        .zip(b)
        .any(|(a, b)| (*a - *b).abs().max_element() > 1e-3 * a.abs().max_element().max(1.0))
}

/// Fails when a worker traces other absolute taps than the range it was
/// given, at either thread count, even if the parts still add up to the whole frame.
#[test]
fn ray_worker_matches_the_shared_cpu_tracer_for_each_range_and_thread_count() {
    let scene = ray_scene();
    let ranges = [(0, 1), (1, 3), (0, 4)];
    let references = ranges.map(|(first, count)| shared_reference(&scene, first, count));
    let [head, tail, whole] = &references;
    // The fixture tells the split at tap 1 from the split at tap 2, whose sum is the same.
    assert!(distinguishable(head, &shared_reference(&scene, 0, 2)));
    assert!(distinguishable(tail, &shared_reference(&scene, 2, 2)));
    for threads in [1, 3] {
        let parts = ranges.map(|(first, count)| trace_samples(&scene, first, count, threads));
        for ((part, reference), range) in parts.iter().zip(&references).zip(ranges) {
            assert_eq!(part.len(), 64, "{range:?}, {threads} threads");
            assert!(part.iter().all(|v| v.is_finite()), "{range:?}");
            assert_eq!(part, reference, "{range:?}, {threads} threads");
        }
        for ((a, b), whole) in parts[0].iter().zip(&parts[1]).zip(whole) {
            assert!(
                (*a + *b - *whole).abs().max_element() <= 1e-6 * whole.abs().max_element().max(1.0)
            );
        }
    }
}
/// The CPU ray backend accumulates a complete pixel's taps directly in its caller's
/// destination, preserving the same rounding when that destination already holds a sum.
#[test]
fn the_ray_worker_adds_taps_without_an_intermediate_frame() {
    let scene = ray_scene();
    let expected = trace_samples(&scene, 0, 4, 1);
    let mut out = vec![Vec3::ONE; expected.len()];
    let (outcome, targets) = dispatch::dispatch_targets(|| {
        whitted::trace(
            &scene,
            TrayRef::default(),
            (0, 4),
            1,
            false,
            &AtomicBool::new(false),
            &mut out,
        )
    });
    assert!(outcome.is_done());
    assert_eq!(targets, [out.as_ptr() as usize]);
    assert_eq!(
        out,
        expected
            .into_iter()
            .map(|value| Vec3::ONE + value)
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_cancelled_ray_worker_leaves_the_buffer_all_zero() {
    let scene = ray_scene();
    let mut out = vec![Vec3::ONE; 64];
    assert_eq!(
        whitted::trace(
            &scene,
            TrayRef::default(),
            (0, 4),
            1,
            false,
            &AtomicBool::new(true),
            &mut out
        ),
        whitted::TraceOutcome::Cancelled
    );
    assert_eq!(out, vec![Vec3::ZERO; 64], "whatever the buffer held");
}

#[test]
fn invalid_ray_ranges_or_buffers_are_refused_and_leave_the_output_untouched() {
    let scene = ray_scene();
    for (first, count, len) in [(u32::MAX, 1, 64), (4, 1, 64), (0, 4, 63)] {
        let mut out = vec![Vec3::ONE; len];
        let outcome = whitted::trace(
            &scene,
            TrayRef::default(),
            (first, count),
            1,
            false,
            &AtomicBool::new(false),
            &mut out,
        );
        assert!(
            matches!(outcome, whitted::TraceOutcome::Refused(_)),
            "range ({first}, {count}) over {len} pixels: {outcome:?}"
        );
        assert_eq!(out, vec![Vec3::ONE; len]);
    }
}

/// The cancellable entry point tells a refusal from a cancellation, for a ray scene.
#[test]
fn the_cancellable_entry_tells_a_refused_ray_range_from_a_cancelled_one() {
    let scene = ray_scene();
    let gpu = GpuBackend::disabled();
    let refused = trace_samples_with_gpu_cancellable(
        &gpu,
        &scene,
        (3, 4),
        1,
        &AtomicBool::new(false),
        (TrayRef::default(), &mut FrameSolveReport::default()),
    );
    assert!(matches!(refused, Err(TraceStop::Refused(_))), "{refused:?}");
    let cancelled = trace_samples_with_gpu_cancellable(
        &gpu,
        &scene,
        (0, 4),
        1,
        &AtomicBool::new(true),
        (TrayRef::default(), &mut FrameSolveReport::default()),
    );
    assert_eq!(cancelled, Err(TraceStop::Cancelled));
    let done = trace_samples_with_gpu_cancellable(
        &gpu,
        &scene,
        (0, 4),
        1,
        &AtomicBool::new(false),
        (TrayRef::default(), &mut FrameSolveReport::default()),
    );
    assert!(done.is_ok(), "{done:?}");
}

/// The convenience entry points no longer return an all-zero frame for a request the
/// engine refuses; they say why.
#[test]
#[should_panic(expected = "AA taps")]
fn trace_samples_refuses_a_ray_range_beyond_the_taps_instead_of_returning_zeros() {
    let scene = ray_scene();
    let _ = trace_samples(&scene, 3, 4, 1);
}
