use super::{SHADER_SOURCE, WhittedGpuRenderer};
use crate::{
    geometry::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, LightingPreset, build_plane_soa,
            environment::{
                ShadowTray, head_shadow_cosines,
                sample_studio_environment_with_rig_spec_power_shadow_tray,
            },
        },
        studio_rig::StudioRig,
    },
    renderer::{
        buffers::whitted::GpuWhittedParams,
        engine::RayOptions,
        env_map::EnvironmentMap,
        frame_scene::FrameScene,
        gpu::{
            compute,
            environment_check::{STUDIO_ENV_ABS_FLOOR, STUDIO_ENV_ULP_BUDGET},
            event_wavefront::compare::compare_frames,
            test_support::require_gpu,
            ulp::within_tolerance,
        },
        whitted::{
            WhittedPrep,
            env::WhittedGpuEnv,
            fresnel::{fresnel_unpolarised_f32, refract},
        },
    },
};
use glam::{Quat, Vec3};

/// ULP distance the GPU `exp` may have from `simd::exp_lane` (both results are positive, so
/// the bit patterns order like the values).
const EXP_ULP_BUDGET: u32 = 2;

#[test]
fn whitted_white_furnace_matches_the_analytic_background() {
    let Some(context) = require_gpu() else {
        return;
    };
    let mut renderer =
        pollster::block_on(WhittedGpuRenderer::from_context_async(context)).expect("pipeline");
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::new_custom("clear", 1.5, 0.0, 0.0, [0.0; 3]);
    let env = EnvironmentMap::uniform(8, 4, [1.0; 3]);
    let scene = FrameScene {
        camera: &camera,
        width: 24,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 64,
        environment: EnvironmentSource::hdr(&env),
    };
    let prep = WhittedPrep::new(
        &scene,
        Fluorescence::none(),
        crate::renderer::engine::RayOptions {
            aa_taps: 4,
            fire: false,
        },
    )
    .expect("prep");
    let expected = prep.rgb_to_xyz * Vec3::ONE;
    let uploaded = renderer.prepare(&scene, &[], &prep).expect("upload");
    for value in renderer
        .trace_chunk(&uploaded, 0, 24 * 16, 0, 4)
        .expect("frame")
    {
        assert!(
            ((value / 4.0 - expected) / expected).abs().max_element() < 0.002,
            "{value:?}"
        );
    }
}

/// 4096 sphere directions with an exp input, each followed by a refraction case.
fn probe_cases() -> Vec<[f32; 4]> {
    let mut cases = Vec::with_capacity(8192);
    for index in 0..4096 {
        let y = 1.0 - 2.0 * (index as f32 + 0.5) / 4096.0;
        let phi = index as f32 * 2.399_963_1;
        let radius = y.mul_add(-y, 1.0).sqrt();
        let dir = Vec3::new(radius * phi.cos(), y, radius * phi.sin());
        let exp_input = (index as f32).mul_add(97.0 / 4095.0, -87.0);
        cases.push([dir.x, dir.y, dir.z, exp_input]);
        cases.push([0.0, 0.0, 1.0, ((index % 22) as f32).mul_add(0.1, 0.4)]);
    }
    cases
}

/// Compare the GPU probe output for one preset/shadow/tray against the CPU twins.
fn check_probe_results(
    cases: &[[f32; 4]],
    results: &[f32],
    rig: &StudioRig,
    preset: LightingPreset,
    head_shadow_deg: f32,
    tray: f32,
) {
    let shadow = head_shadow_cosines(head_shadow_deg);
    for index in 0..4096 {
        let dir = Vec3::new(
            cases[2 * index][0],
            cases[2 * index][1],
            cases[2 * index][2],
        );
        let x = cases[2 * index][3];
        let eta = cases[2 * index + 1][3];
        let result = &results[index * 8..index * 8 + 8];
        assert!((result[0] - fresnel_unpolarised_f32(x, eta)).abs() <= 1e-6);
        // Within 2 ULP of the CPU twin, not bitwise: WGSL cannot forbid a driver from
        // contracting the polynomial's multiply-adds.
        let (gpu_bits, cpu_bits) = (result[1].to_bits(), crate::simd::exp_lane(x).to_bits());
        assert!(
            gpu_bits.abs_diff(cpu_bits) <= EXP_ULP_BUDGET,
            "exp at {x}: GPU {gpu_bits} vs CPU {cpu_bits}"
        );
        let refracted = refract(dir, Vec3::Z, eta);
        assert_eq!(result[5] != 0.0, refracted.is_some());
        if let Some(expected) = refracted {
            assert!(
                (Vec3::new(result[2], result[3], result[4]) - expected)
                    .abs()
                    .max_element()
                    < 1e-6
            );
        }
        let g_at = |direction: Vec3| {
            sample_studio_environment_with_rig_spec_power_shadow_tray(
                direction,
                preset,
                0.9,
                rig,
                Vec3::Z,
                1.0,
                ShadowTray {
                    shadow,
                    tray,
                    sky_axis: glam::Vec3::Y,
                },
            )
        };
        let g = g_at(dir);
        // The studio function chains integer-power lobes (`powi` on the CPU, `wt_powi_u`'s
        // repeated multiplication on the GPU), which amplify a few ulp of `dot(d, light)` by the
        // exponent. The budget is
        // `STUDIO_ENV_ULP_BUDGET` with its absolute floor.
        assert!(
            within_tolerance(g, result[6], STUDIO_ENV_ULP_BUDGET, STUDIO_ENV_ABS_FLOOR),
            "{preset:?}, shadow {head_shadow_deg}, tray {tray}, direction {dir:?}: {g} vs {}",
            result[6]
        );
    }
}

#[test]
fn whitted_physics_and_every_studio_rig_match_the_cpu_twins() {
    let Some(context) = require_gpu() else {
        return;
    };
    let source = format!(
        "{SHADER_SOURCE}\n{}",
        include_str!("../../shaders/whitted/probe.wgsl")
    );
    let pipeline = compute::create_compute_pipeline(
        &context.device,
        "Whitted physics probes",
        &source,
        "whitted_probe",
    );
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    let cases = probe_cases();
    let input = compute::upload(
        &context.device,
        "Whitted probe inputs",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let rig = StudioRig::new(0.7, 0.8);
    // 16 degrees is the default shadow; 0 (off) and 30 exercise the `wt.shadow` uniform.
    // `tray` is the backdrop tray radiance (`values.z`): 0 = As Lit, then a dim, a white-tray and
    // a Studio-rig-bright tray, so every arm's `tray > 0.0` branch is probed below, in and above
    // the horizon band (the directions cover the whole sphere).
    for (preset, head_shadow_deg, tray) in LightingPreset::ALL
        .into_iter()
        .filter(|preset| !preset.is_uv_lamp() && *preset != LightingPreset::Aset)
        .flat_map(|preset| {
            [0.0_f32, 16.0, 30.0].into_iter().flat_map(move |deg| {
                [0.0_f32, 0.05, 0.81, 3.2]
                    .into_iter()
                    .map(move |tray| (preset, deg, tray))
            })
        })
    {
        let scene = FrameScene {
            camera: &camera,
            width: 1,
            height: 1,
            planes: &[],
            facet_finishes: &[],
            material: &material,
            max_bounces: 12,
            environment: EnvironmentSource::Studio {
                preset,
                exposure: 0.9,
                light_yaw: 0.7,
                light_pitch: 0.8,
                backdrop: tray,
                surface_glare: 1.0,
                tray_shadow: None,
                head_shadow_deg,
                sky_axis: glam::Vec3::Y,
                tray_mirror: None,
            },
        };
        let prep = WhittedPrep::new(
            &scene,
            Fluorescence::none(),
            crate::renderer::engine::RayOptions::default(),
        )
        .expect("prep");
        let mut params = GpuWhittedParams::new(&scene, 0, &prep);
        params.range[1] = 4096;
        let uniform = compute::upload(
            &context.device,
            "Whitted probe params",
            &[params],
            wgpu::BufferUsages::UNIFORM,
        );
        let output = compute::zeroed_buffer::<f32>(
            &context.device,
            "Whitted probe output",
            4096 * 8,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let bindings = compute::bind_buffers(
            &context.device,
            "Whitted probe bindings",
            &pipeline,
            &[(1, &uniform), (2, &input), (6, &output)],
        );
        compute::dispatch_and_wait(
            &context.device,
            &context.queue,
            &pipeline,
            &bindings,
            (64, 1, 1),
        )
        .expect("the whitted probe dispatch finishes");
        let results = context
            .checked_readback::<f32>(&output, 4096 * 8, "whitted_probe")
            .expect("the whitted probe reads back");
        check_probe_results(&cases, &results, &rig, preset, head_shadow_deg, tray);
    }
}

/// Unit directions and observers about `axis`: 801 heights from -1 to 1 (both poles, every
/// transition of the two lightings between neighbors), the two edges of the horizon band, and
/// directions on both sides of the head shadow's cone about the observer.
fn leaf_cases(axis: Vec3) -> Vec<(Vec3, Vec3)> {
    let side = axis.any_orthonormal_vector();
    let other = axis.cross(side);
    let observer = (axis + side * 0.3).normalize();
    let heights = (0..=800_u16)
        .map(|k| f32::from(k) / 400.0 - 1.0)
        .chain([-0.0501, -0.0499, 0.0499, 0.0501]);
    let mut cases: Vec<(Vec3, Vec3)> = heights
        .enumerate()
        .map(|(k, h)| {
            let turn = k as f32 * 2.399_963_1;
            let around = side * turn.cos() + other * turn.sin();
            let radius = h.mul_add(-h, 1.0).max(0.0).sqrt();
            ((axis * h + around * radius).normalize(), observer)
        })
        .collect();
    let beside = observer.any_orthonormal_vector();
    for degrees in [13.0_f32, 14.0, 15.0, 16.0, 17.0, 18.0, 19.0] {
        let angle = degrees.to_radians();
        cases.push((observer * angle.cos() + beside * angle.sin(), observer));
    }
    cases
}

/// The pipeline of the leaf probe over the production source.
fn leaf_pipeline(context: &crate::renderer::gpu::context::GpuContext) -> wgpu::ComputePipeline {
    let source = format!(
        "{SHADER_SOURCE}\n{}",
        include_str!("../../shaders/whitted/probe.wgsl")
    );
    compute::create_compute_pipeline(
        &context.device,
        "Whitted leaf probe",
        &source,
        "whitted_leaf_probe",
    )
}

/// An HDR map and the constant test input have no axis: their leaves are the CPU's and
/// the constant whatever the uniform's axis holds.
#[test]
fn the_leaf_of_a_map_and_of_a_constant_ignores_the_sky_axis() {
    let Some(context) = require_gpu() else {
        return;
    };
    let pipeline = leaf_pipeline(&context);
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    let map = EnvironmentMap::uniform(4, 2, [0.3, 0.7, 1.2]);
    let scene = FrameScene {
        camera: &camera,
        width: 1,
        height: 1,
        planes: &[],
        facet_finishes: &[],
        material: &material,
        max_bounces: 1,
        environment: EnvironmentSource::hdr(&map),
    };
    let prep = WhittedPrep::new(&scene, Fluorescence::none(), RayOptions::default()).expect("prep");
    let cases = leaf_cases(Vec3::Y);
    let mut params = GpuWhittedParams::new(&scene, 0, &prep);
    params.sky_axis = [2.0 / 7.0, 3.0 / 7.0, 6.0 / 7.0, 0.0];
    let got = leaf_on_the_device(&context, &pipeline, &prep, params, &cases);
    let expected: Vec<Vec3> = cases
        .iter()
        .map(|&(d, observer)| prep.env.leaf(d, observer))
        .collect();
    assert!(largest_difference(&got, &expected) <= 2.0e-3);
    params.modes[1] = 3;
    params.env_rgb = [0.25, 0.5, 0.75, 0.0];
    let got = leaf_on_the_device(&context, &pipeline, &prep, params, &cases);
    assert!(got.iter().all(|&v| v == Vec3::new(0.25, 0.5, 0.75)));
}

/// The production `wt_leaf` of the scene of `params` at every case, on the device.
fn leaf_on_the_device(
    context: &crate::renderer::gpu::context::GpuContext,
    pipeline: &wgpu::ComputePipeline,
    prep: &WhittedPrep<'_>,
    mut params: GpuWhittedParams,
    cases: &[(Vec3, Vec3)],
) -> Vec<Vec3> {
    let count = u32::try_from(cases.len()).expect("a few hundred cases");
    params.range[1] = count;
    let input: Vec<[f32; 4]> = cases
        .iter()
        .flat_map(|(d, observer)| [d.extend(0.0).to_array(), observer.extend(0.0).to_array()])
        .collect();
    let (texels, dims): (Vec<[f32; 4]>, [u32; 4]) = match prep.env.gpu_data() {
        WhittedGpuEnv::Aset { table, .. } => (
            table.iter().map(|v| v.extend(0.0).to_array()).collect(),
            [1024, 1, 0, 0],
        ),
        WhittedGpuEnv::Hdr { map, .. } => (
            map.pixels()
                .iter()
                .map(|p| [p[0], p[1], p[2], 0.0])
                .collect(),
            [
                u32::try_from(map.width()).expect("a small map"),
                u32::try_from(map.height()).expect("a small map"),
                0,
                0,
            ],
        ),
        _ => (vec![[0.0; 4]], [1, 1, 0, 0]),
    };
    let uniform = compute::upload(
        &context.device,
        "leaf probe params",
        &[params],
        wgpu::BufferUsages::UNIFORM,
    );
    let inputs = compute::upload(
        &context.device,
        "leaf probe cases",
        &input,
        wgpu::BufferUsages::STORAGE,
    );
    let environment = compute::upload(
        &context.device,
        "leaf probe environment",
        &texels,
        wgpu::BufferUsages::STORAGE,
    );
    let dimensions = compute::upload(
        &context.device,
        "leaf probe dimensions",
        &[dims],
        wgpu::BufferUsages::UNIFORM,
    );
    let floats = cases.len() * 3;
    let output = compute::zeroed_buffer::<f32>(
        &context.device,
        "leaf probe output",
        floats,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let bindings = compute::bind_buffers(
        &context.device,
        "leaf probe bindings",
        pipeline,
        &[
            (1, &uniform),
            (2, &inputs),
            (3, &environment),
            (4, &dimensions),
            (6, &output),
        ],
    );
    compute::dispatch_and_wait(
        &context.device,
        &context.queue,
        pipeline,
        &bindings,
        (count.div_ceil(64), 1, 1),
    )
    .expect("the leaf probe dispatch finishes");
    let results = context
        .checked_readback::<f32>(&output, floats, "whitted_leaf_probe")
        .expect("the leaf probe reads back");
    results
        .as_chunks::<3>()
        .0
        .iter()
        .map(|rgb| Vec3::new(rgb[0], rgb[1], rgb[2]))
        .collect()
}

/// The largest difference of a channel between the two, over `max(1, expected)`.
fn largest_difference(got: &[Vec3], expected: &[Vec3]) -> f32 {
    got.iter()
        .zip(expected)
        .map(|(a, b)| ((*a - *b).abs() / b.abs().max(Vec3::ONE)).max_element())
        .fold(0.0, f32::max)
}

/// The Ray-Traced preparation of a leaf probe scene: no emission, default ray options.
fn leaf_prep<'a>(scene: &FrameScene<'a>) -> WhittedPrep<'a> {
    WhittedPrep::new(scene, Fluorescence::none(), RayOptions::default()).expect("prep")
}

/// The Ray-Traced unit's Grading tray and Contrast view about a sky axis.
///
/// The expectation does not use the axis code: each direction and observer is turned by the
/// rotation that takes the axis to `+Y`, and the CPU reads the sky over the table there
/// (`dir.y`, and the table interpolation for the Contrast view). Over `+Y`, an exact
/// permutation, `(2, 3, 6) / 7` and `-Y`, with the head on and off, lit paper and As Lit. For
/// the oblique axis, a shader that keeps `dir.y`, swaps the axis' lanes or projects twice
/// would read another value: each of the three is checked to differ by more than the limit.
#[test]
fn the_leaf_of_a_viewer_lighting_reads_the_sky_axis() {
    let Some(context) = require_gpu() else {
        return;
    };
    eprintln!("leaf probe on {}", context.adapter.get_info().name);
    let pipeline = leaf_pipeline(&context);
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    let oblique = Vec3::new(2.0 / 7.0, 3.0 / 7.0, 6.0 / 7.0);
    for axis in [Vec3::Y, Vec3::X, oblique, Vec3::NEG_Y] {
        let cases = leaf_cases(axis);
        for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
            for (head, paper) in [(16.0, 0.0), (0.0, 0.0), (16.0, 0.81), (0.0, 0.81)] {
                let upright = preset
                    .studio(0.9, 0.7, 0.8)
                    .with_head_shadow(head)
                    .with_backdrop(paper);
                let scene = |environment| FrameScene {
                    camera: &camera,
                    width: 1,
                    height: 1,
                    planes: &[],
                    facet_finishes: &[],
                    material: &material,
                    max_bounces: 1,
                    environment,
                };
                let turned = scene(upright.for_viewer(-axis));
                let prep = leaf_prep(&turned);
                let params = GpuWhittedParams::new(&turned, 0, &prep);
                let got = leaf_on_the_device(&context, &pipeline, &prep, params, &cases);
                let table_up = leaf_prep(&scene(upright));
                let read = |turn: &dyn Fn(Vec3) -> Vec3| -> Vec<Vec3> {
                    cases
                        .iter()
                        .map(|&(d, observer)| table_up.env.leaf(turn(d), turn(observer)))
                        .collect()
                };
                let to_up = Quat::from_rotation_arc(axis, Vec3::Y);
                let expected = read(&|v| to_up * v);
                let limit = 2.0e-3;
                let difference = largest_difference(&got, &expected);
                assert!(
                    difference <= limit,
                    "{preset:?} axis {axis} head {head} paper {paper}: {difference}"
                );
                if axis == oblique {
                    let swapped =
                        Quat::from_rotation_arc(Vec3::new(axis.y, axis.z, axis.x), Vec3::Y);
                    for (what, wrong) in [
                        ("dir.y", read(&|v| v)),
                        ("swapped lanes", read(&|v| swapped * v)),
                        ("two projections", read(&|v| to_up * (to_up * v))),
                    ] {
                        let seen = largest_difference(&wrong, &expected);
                        assert!(seen > 0.05, "{preset:?}: {what} would pass ({seen})");
                    }
                }
            }
        }
    }
}

#[test]
fn large_raster_coordinates_and_public_prep_counts_match_cpu() {
    let Some(context) = require_gpu() else {
        return;
    };
    let mut renderer =
        pollster::block_on(WhittedGpuRenderer::from_context_async(context)).expect("pipeline");
    let camera = Camera::new(0.0, 0.0, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    let env = EnvironmentMap::from_rgb(
        4,
        1,
        vec![
            [0.1, 0.2, 0.3],
            [0.8, 0.2, 0.1],
            [0.3, 0.7, 0.4],
            [0.2, 0.4, 0.9],
        ],
    )
    .expect("directional map");
    let scene = FrameScene {
        camera: &camera,
        width: (1 << 24) + 1,
        height: 1,
        planes: &[],
        facet_finishes: &[],
        material: &material,
        max_bounces: 1,
        environment: EnvironmentSource::hdr(&env),
    };
    let soa = build_plane_soa(&[]);
    let mut prep = WhittedPrep::new(
        &scene,
        Fluorescence::none(),
        crate::renderer::engine::RayOptions::default(),
    )
    .expect("prep");
    // Prep is public. GPU upload must follow the CPU's defensive count handling.
    prep.chain_count = u8::MAX;
    for (taps, tap) in [(0, 0), (u8::MAX, 15)] {
        prep.taps = taps;
        let uploaded = renderer.prepare(&scene, &[], &prep).expect("upload");
        let actual = renderer
            .trace_chunk(&uploaded, scene.width - 1, 1, tap, 1)
            .expect("pixel")[0];
        let expected = crate::renderer::whitted::whitted_tap_xyz(
            &scene,
            crate::geometry::tool::PreparedTools::none(),
            &soa,
            &prep,
            scene.width - 1,
            tap,
            None,
        );
        let difference = compare_frames(&[expected], &[actual], 1);
        assert_eq!(difference.non_finite_pixels, 0, "{difference:?}");
        assert_eq!(difference.tol_failing_pixels, 0, "{difference:?}");
    }
}

#[test]
fn limits_admit_needs_four_storage_and_seven_total_bindings() {
    use super::limits_admit;
    let with = |storage, total| wgpu::Limits {
        max_storage_buffers_per_shader_stage: storage,
        max_buffers_and_acceleration_structures_per_shader_stage: total,
        ..wgpu::Limits::default()
    };
    assert!(!limits_admit(&with(4, 6)));
    assert!(!limits_admit(&with(3, 7)));
    assert!(limits_admit(&with(4, 7)));
    assert!(limits_admit(&with(8, 16)));
}

#[test]
fn a_readback_with_a_nan_or_an_infinity_is_refused_as_non_finite() {
    use super::{WhittedGpuError, check_finite};
    assert!(check_finite(&[1.0, 0.0, -2.5]).is_ok());
    assert!(matches!(
        check_finite(&[1.0, f32::NAN, 0.0]),
        Err(WhittedGpuError::NonFinite(_))
    ));
    assert!(matches!(
        check_finite(&[f32::INFINITY]),
        Err(WhittedGpuError::NonFinite(_))
    ));
}

/// With nothing recorded, a submission the queue did not
/// start is a lost device for the Ray renderer, with the error's text, and any other wait error
/// keeps its own text; after a recorded refusal it is that refusal, not a lost device.
#[test]
fn a_submission_that_did_not_start_is_a_lost_whitted_device() {
    use super::{WhittedGpuError, whitted_error};
    use crate::renderer::gpu::context::FailureTracker;
    let classify = |recorded: Option<&str>, error: compute::ComputeWaitError| {
        let tracker = FailureTracker::default();
        if let Some(text) = recorded {
            tracker.record_test(text.to_owned());
        }
        whitted_error(tracker.classify_failed_operation(&error.to_string()))
    };
    match classify(None, compute::ComputeWaitError::NotSubmitted) {
        WhittedGpuError::DeviceLost(text) => {
            assert_eq!(text, "the GPU did not accept the submission");
        }
        other => panic!("expected DeviceLost, got {other:?}"),
    }
    match classify(None, compute::ComputeWaitError::MapTimeout) {
        WhittedGpuError::DeviceLost(text) => {
            assert_eq!(text, compute::ComputeWaitError::MapTimeout.to_string());
            assert_ne!(text, "the GPU did not accept the submission");
        }
        other => panic!("expected DeviceLost, got {other:?}"),
    }
    let refused = Some("request rejected: slot refused");
    match classify(refused, compute::ComputeWaitError::MapTimeout) {
        WhittedGpuError::Declined(text) => assert_eq!(text, "slot refused"),
        other => panic!("expected Declined, got {other:?}"),
    }
}

/// The browser's dispatch slot (`web_dispatch`) renders the bits the native dispatch renders.
#[test]
fn the_browser_dispatch_slot_matches_the_native_dispatch() {
    use super::web_dispatch::WebSlot;
    let Some(context) = require_gpu() else {
        return;
    };
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let scene = FrameScene {
        camera: &camera,
        width: 24,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 8,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let options = crate::renderer::engine::RayOptions {
        aa_taps: 2,
        fire: true,
    };
    let prep = WhittedPrep::new(&scene, Fluorescence::none(), options).expect("prep");
    let uploaded = renderer.prepare(&scene, &[], &prep).expect("upload");
    let pixels = 24 * 16_u32;
    let native = renderer
        .trace_chunk(&uploaded, 0, pixels, 0, 2)
        .expect("native GPU frame");

    let mut slot = WebSlot::new(&renderer.ctx.device);
    slot.bind(&renderer, &uploaded);
    let mut params = uploaded.params;
    params.range = [0, pixels, 0, 2];
    slot.submit(&renderer, &params, pixels)
        .expect("the browser slot's submission starts");
    let staging = slot.staging();
    let rx = compute::begin_map_read(staging);
    compute::wait_for_all_submissions(&renderer.ctx.device, compute::GPU_WAIT_TIMEOUT)
        .expect("the device finishes the slot's work");
    rx.recv_timeout(compute::GPU_WAIT_TIMEOUT)
        .expect("the map callback fires")
        .expect("the staging buffer maps");
    let web: Vec<f32> = {
        let data = staging
            .slice(..u64::from(pixels) * 12)
            .get_mapped_range()
            .expect("the mapped range reads");
        bytemuck::cast_slice::<u8, f32>(&data).to_vec()
    };
    staging.unmap();
    let native_floats: Vec<f32> = native.iter().flat_map(glam::Vec3::to_array).collect();
    assert_eq!(web.len(), native_floats.len());
    let same = web
        .iter()
        .zip(&native_floats)
        .all(|(a, b)| a.to_bits() == b.to_bits());
    assert!(same, "the browser slot differs from the native dispatch");
}
