//! Contracts of the CPU tracer entry points of `render_core`.

use super::*;
use crate::test_support::scene;

#[test]
#[ignore = "manual probe: reports whether this machine has a usable wgpu adapter"]
fn probe_gpu_adapter() {
    let backend = GpuBackend::acquire();
    match backend.adapter_label() {
        Some(label) => eprintln!("GPU ADAPTER FOUND: {label}"),
        None => eprintln!("NO GPU ADAPTER (declined)"),
    }
}

/// Fails if the worker's row tracer drops the failed field solves (no pixel is
/// reported).
#[test]
fn a_failed_solve_is_reported_by_the_row_tracer() {
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::{
            materials::GemMaterial,
            raytracer::{FieldSolveFailures, InjectedFieldSolveFailure, PixelSolveFailures},
        },
    };
    // A companion channel of a uniaxial stone; one bounce, so a hitting sample solves once.
    const FAILED: usize = 3;
    const SIZE: usize = 9;
    const SAMPLES: u32 = 2;
    let mut zircon = scene(9, 9);
    zircon.material = GemMaterial::by_name("Zircon").expect("built-in material");
    zircon.planes = StandardGemCuts::standard_round_brilliant();
    (zircon.yaw, zircon.pitch, zircon.distance) = (0.35, 0.28, 5.0);
    zircon.max_bounces = 1;
    let camera = scene_camera(&zircon).expect("the test scene's camera is valid");
    let hdr_map = crate::assets::resolved_hdr_map(&zircon);
    let environment =
        crate::assets::environment_for(&zircon, hdr_map.as_deref(), TrayRef::default(), &camera);
    prepared::with_unpooled_kit(&zircon, None, |kit| {
        let tracer = RowTracer::new(kit, kit.zones(), &camera, environment);
        let trace = || {
            let mut row = vec![Vec3::ZERO; SIZE];
            let report = tracer.trace_row(&mut row, SIZE / 2, SampleSpan::new(0, SAMPLES));
            (row, report)
        };
        let (clean, report) = trace();
        assert!(report.is_clean(), "control: no solve fails");

        let _injected = InjectedFieldSolveFailure::channel(FAILED);
        let (faulty, report) = trace();
        let centre = 4 * 9 + 4;
        let mut once_per_sample = FieldSolveFailures::NONE;
        once_per_sample.record(FAILED);
        once_per_sample.record(FAILED);
        assert_eq!(
            report.pixel(centre),
            Some(&PixelSolveFailures {
                samples: SAMPLES,
                channels: once_per_sample,
            })
        );
        assert!(report.pixel(4 * 9).is_none(), "a miss solves nothing");
        let lost_samples: u64 = report
            .pixels()
            .map(|(_, lost)| u64::from(lost.samples))
            .sum();
        assert_eq!(
            report.solve_count(),
            lost_samples,
            "one solve per lost sample"
        );
        for (x, (now, before)) in (0u32..).zip(faulty.iter().zip(&clean)) {
            if report.pixel(4 * 9 + x).is_none() {
                assert_eq!(
                    now.to_array().map(f32::to_bits),
                    before.to_array().map(f32::to_bits)
                );
            }
        }
    })
    .expect("the test scene's material must prepare");
}

/// Every number of a camera, as bits, so two cameras compare exactly.
fn camera_bits(camera: &Camera) -> Vec<u32> {
    [camera.origin, camera.forward, camera.right, camera.up]
        .iter()
        .flat_map(glam::Vec3::to_array)
        .chain([camera.fov_tan])
        .map(f32::to_bits)
        .collect()
}

/// A scene field's name paired with the edit that changes that field.
type FieldChange = (&'static str, fn(&mut SceneState));

/// The one camera constructor every tracer uses reads all of a scene's pose (yaw, pitch,
/// distance, roll, pan) at the app's field of view, and each of them changes the camera. A tracer
/// that built its camera by hand and missed a field would render another picture than the others.
#[test]
fn scene_camera_carries_yaw_pitch_distance_roll_and_pan() {
    let mut posed = scene(8, 8);
    posed.yaw = 0.9;
    posed.pitch = -0.3;
    posed.distance = 3.1;
    posed.camera_roll = 0.37;
    posed.camera_pan = [0.25, -0.125];

    let by_hand = Camera::new(0.9, -0.3, 3.1, DEFAULT_FOV_DEG)
        .expect("a fixed pose is a valid camera")
        .with_roll(0.37)
        .with_pan([0.25, -0.125]);
    assert_eq!(
        camera_bits(&scene_camera(&posed).expect("the posed scene has a camera")),
        camera_bits(&by_hand)
    );

    let changes: [FieldChange; 5] = [
        ("yaw", |s| s.yaw += 0.1),
        ("pitch", |s| s.pitch += 0.1),
        ("distance", |s| s.distance += 0.5),
        ("roll", |s| s.camera_roll += 0.1),
        ("pan", |s| s.camera_pan[0] += 0.1),
    ];
    for (field, change) in changes {
        let mut other = posed.clone();
        change(&mut other);
        assert_ne!(
            camera_bits(&scene_camera(&other).expect("the other scene has a camera")),
            camera_bits(&scene_camera(&posed).expect("the posed scene has a camera")),
            "the camera ignores the scene's {field}"
        );
    }
}

/// A scene whose camera distance is zero makes no camera: `scene_camera` says why, and the
/// render entry that uses it refuses the request with the camera text, touching no pixel and
/// not panicking.
#[test]
fn a_scene_with_a_zero_camera_distance_is_refused_not_traced() {
    let mut broken = scene(8, 8);
    broken.distance = 0.0;
    assert_eq!(
        scene_camera(&broken).err(),
        Some(CameraError::Distance(0.0))
    );

    let mut buffer = vec![Vec3::ZERO; 64];
    let outcome = trace_samples_with_gpu_into(
        &GpuBackend::disabled(),
        &broken,
        (0, 4),
        1,
        &AtomicBool::new(false),
        &mut buffer,
        (TrayRef::default(), &mut FrameSolveReport::default()),
    );
    match outcome {
        TraceOutcome::Refused(reason) => {
            assert!(
                reason.contains("camera is not valid"),
                "the refusal names the camera: {reason}"
            );
        }
        TraceOutcome::Done | TraceOutcome::Cancelled => {
            panic!("a scene with no camera was traced or cancelled")
        }
    }
    assert!(
        buffer.iter().all(|v| *v == Vec3::ZERO),
        "nothing was traced"
    );
}

/// A scene whose material the preparation refuses (a scattering asymmetry outside (-1, 1)).
fn scene_with_a_degenerate_material() -> SceneState {
    let mut broken = scene(8, 8);
    broken.material = broken.material.clone().with_scattering(0.5, f32::NAN);
    broken
}

/// A degenerate material is refused with the typed
/// preparation error by both kit builders and the render entry, never panics, and traces nothing.
#[test]
fn a_scene_with_a_degenerate_material_is_refused_with_the_typed_error() {
    let broken = scene_with_a_degenerate_material();
    let expected = pleochroma::optics::raytracer::transport::PreparedMaterialError::Material(
        pleochroma::optics::materials::MaterialProblem::ScatteringAsymmetry,
    );

    let pooled = prepared::with_cpu_kit(&broken, TrayRef::default(), 1, None, |_| ());
    assert_eq!(pooled.err(), Some(prepared::KitError::Material(expected)));
    assert_eq!(
        prepared::with_unpooled_kit(&broken, None, |_| ()).err(),
        Some(expected)
    );

    let mut buffer = vec![Vec3::ZERO; 64];
    let outcome = trace_samples_with_gpu_into(
        &GpuBackend::disabled(),
        &broken,
        (0, 4),
        1,
        &AtomicBool::new(false),
        &mut buffer,
        (TrayRef::default(), &mut FrameSolveReport::default()),
    );
    match outcome {
        TraceOutcome::Refused(reason) => assert!(
            reason.contains("material cannot be prepared"),
            "the refusal names the material: {reason}"
        ),
        TraceOutcome::Done | TraceOutcome::Cancelled => {
            panic!("a scene with a degenerate material was traced or cancelled")
        }
    }
    assert!(
        buffer.iter().all(|v| *v == Vec3::ZERO),
        "nothing was traced"
    );
}

#[test]
fn returns_a_buffer_sized_to_the_scene() {
    let scene = scene(8, 8);
    let buf = trace_samples(&scene, 0, 4, 1);
    assert_eq!(buf.len(), 64);
}

#[test]
fn zero_samples_returns_an_all_zero_buffer_of_the_right_size() {
    let scene = scene(8, 8);
    let buf = trace_samples(&scene, 0, 0, 1);
    assert_eq!(buf.len(), 64);
    assert!(buf.iter().all(|v| *v == Vec3::ZERO));
}

/// A pass cancelled in the permit wait reports no tracing time, so a wait never reads
/// as CPU time; a pass that ran reports a finished outcome.
#[test]
fn a_cancelled_permit_wait_reports_no_tracing_time() {
    let scene = scene(8, 8);
    let camera = scene_camera(&scene).expect("the test scene's camera is valid");
    let hdr_map = crate::assets::resolved_hdr_map(&scene);
    let environment =
        crate::assets::environment_for(&scene, hdr_map.as_deref(), TrayRef::default(), &camera);
    let never = AtomicBool::new(false);
    let held = hold_cpu_threads(usize::MAX, &never).expect("the pool is not cancelled");
    let cancel = AtomicBool::new(true);
    let mut buffer = vec![Vec3::ZERO; 64];
    let waited = trace_into_timed(
        &scene,
        SampleSpan::new(0, 1),
        1,
        &camera,
        environment,
        &mut buffer,
        &cancel,
    );
    assert_eq!(
        waited,
        Traced {
            done: false,
            tracing: Duration::ZERO,
        }
    );
    assert!(
        buffer.iter().all(|v| *v == Vec3::ZERO),
        "nothing was traced"
    );
    drop(held);
    let ran = trace_into_timed(
        &scene,
        SampleSpan::new(0, 1),
        1,
        &camera,
        environment,
        &mut buffer,
        &never,
    );
    assert!(ran.done);
}

/// A pass cancelled between rows (the permits are free, `cancel` is up when the threads claim
/// their first row) leaves the whole buffer zero, also what it held before: no caller can blend a
/// partial picture by mistake. Fails if the cancelled pass leaves the buffer as it found it.
#[test]
fn a_cancelled_pass_leaves_the_buffer_all_zero() {
    let scene = scene(8, 8);
    let camera = scene_camera(&scene).expect("the test scene's camera is valid");
    let hdr_map = crate::assets::resolved_hdr_map(&scene);
    let environment =
        crate::assets::environment_for(&scene, hdr_map.as_deref(), TrayRef::default(), &camera);
    let cancel = AtomicBool::new(true);
    let mut buffer = vec![Vec3::ONE; 64];
    assert!(!trace_into(
        &scene,
        SampleSpan::new(0, 2),
        2,
        &camera,
        environment,
        &mut buffer,
        &cancel,
    ));
    assert!(
        buffer.iter().all(|pixel| *pixel == Vec3::ZERO),
        "the cancelled pass left rows in the buffer"
    );
}

/// The one request a GPU backend takes: built by `gpu_scene_ref` for every path, it carries the
/// scene's size, bounces, estimator, planes, the given extent and the pieces handed in, and the
/// prepared trace's own request is the same value.
#[test]
fn the_gpu_request_is_built_in_one_place_and_carries_the_scene() {
    use pleochroma::renderer::gpu_backend::InteriorExtent;
    let mut busy = scene(12, 10);
    busy.max_bounces = 5;
    busy.tools = vec![pleochroma::geometry::tool::ToolPrimitive::ball(
        Vec3::ZERO,
        0.1,
    )];
    busy.estimator = pleochroma::optics::raytracer::Estimator::ExitCollection;
    let camera = scene_camera(&busy).expect("the scene's camera is valid");
    let environment = crate::assets::environment_for(&busy, None, TrayRef::default(), &camera);
    let finishes = resolve_facet_finishes(&busy);
    let material = busy.traced_material();
    let built = prepared::gpu_scene_ref(
        &busy,
        &camera,
        environment,
        (&finishes, &material),
        Some(InteriorExtent::measure(&busy.planes)),
    );
    assert_eq!((built.width, built.height), (12, 10));
    assert_eq!(built.max_bounces, 5);
    assert_eq!(built.estimator, Some(busy.estimator));
    assert!(std::ptr::eq(built.planes, busy.planes.as_slice()));
    assert!(std::ptr::eq(built.facet_finishes, finishes.as_slice()));
    assert!(built.interior_extent.is_some());

    let prep = PreparedTrace::new(&busy);
    let from_prep = prep.gpu_scene(&camera, environment);
    assert_eq!((from_prep.width, from_prep.height), (12, 10));
    assert_eq!(from_prep.max_bounces, built.max_bounces);
    assert_eq!(from_prep.estimator, built.estimator);
    assert!(std::ptr::eq(from_prep.planes, built.planes));
    assert_eq!(
        from_prep.facet_finishes.len(),
        built.facet_finishes.len(),
        "the same resolved finishes"
    );
    assert!(from_prep.interior_extent.is_none());
}

/// No path builds a GPU request or a camera from a pose by hand again: the live pass, the cached
/// live pass, the preview stream and the display denoiser's guide pass go through
/// `gpu_scene_ref` and `camera_from_pose`.
#[test]
fn no_path_builds_a_gpu_request_or_a_camera_by_hand() {
    let by_hand = [
        ("live.rs", include_str!("live.rs")),
        ("live_cache.rs", include_str!("live_cache.rs")),
        (
            "serve/connection/batch/stream_impl.rs",
            include_str!("../serve/connection/batch/stream_impl.rs"),
        ),
        (
            "hybrid/tests/measure.rs",
            include_str!("hybrid/tests/measure.rs"),
        ),
    ];
    for (name, source) in by_hand {
        assert!(
            !source.contains("GpuSceneRef {"),
            "{name} builds a GpuSceneRef by hand"
        );
    }
    let display = include_str!("../stream_emit/emitter/display.rs");
    let production = display.split("#[cfg(test)]").next().unwrap_or(display);
    assert!(
        !production.contains("Camera::new("),
        "the display denoiser builds its camera by hand"
    );
}

/// Both CPU tracers take the absolute sample index from one helper, which wraps at
/// the end of `u32` and never stalls on the last index.
#[test]
fn the_absolute_sample_index_is_one_wrapping_sum() {
    assert_eq!(absolute_sample(10, 5), 15);
    assert_eq!(absolute_sample(u32::MAX, 1), 0);
    assert_eq!(absolute_sample(u32::MAX - 1, 3), 1);
    assert_ne!(
        absolute_sample(u32::MAX, 1),
        absolute_sample(u32::MAX, 2),
        "two different offsets never collapse onto one sample"
    );
}

#[test]
fn single_and_multi_threaded_traces_agree() {
    let scene = scene(8, 8);
    let single = trace_samples(&scene, 0, 4, 1);
    let multi = trace_samples(&scene, 0, 4, 4);
    for (a, b) in single.iter().zip(multi.iter()) {
        // Thread count only changes chunking, never which (pixel, sample) pairs
        // are traced -- must be bit-exact.
        assert_eq!(a, b);
    }
}

#[test]
fn splitting_a_sample_range_across_two_calls_sums_to_the_same_result_as_one_call() {
    // The additivity property this crate exists to preserve. Relative tolerance,
    // not bit-exact: float addition isn't associative, so a different grouping can
    // differ in the last bit or two of an f32 even when correct.
    let scene = scene(8, 8);
    let whole = trace_samples(&scene, 0, 8, 2);
    let first_half = trace_samples(&scene, 0, 4, 2);
    let second_half = trace_samples(&scene, 4, 4, 2);

    for i in 0..whole.len() {
        let split_sum = first_half[i] + second_half[i];
        let diff = (whole[i] - split_sum).abs();
        let scale = whole[i].abs().max(split_sum.abs()).max(Vec3::splat(1e-6));
        let rel = diff / scale;
        assert!(
            rel.max_element() < 1e-3,
            "pixel {i}: whole={:?} split_sum={:?} rel={:?}",
            whole[i],
            split_sum,
            rel
        );
    }
}
