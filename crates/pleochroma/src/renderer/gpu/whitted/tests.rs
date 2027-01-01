use super::{WhittedGpuRenderer, env_cache::uploads_on_this_thread};
use crate::{
    geometry::{StandardGemCuts, tool::ToolPrimitive},
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, LightingModel, LightingPreset, build_plane_soa},
    },
    renderer::{
        env_map::EnvironmentMap,
        frame_scene::{FrameScene, SampleRange},
        gpu::{
            environment_check::STUDIO_ENV_ULP_BUDGET,
            event_wavefront::compare::{FrameDiff, compare_frames},
            test_support::require_gpu,
        },
        whitted::{WhittedPrep, whitted_pixels_interleaved_geom},
    },
};
use glam::Vec3;

/// The four taps from tap 0 every CPU reference frame of these tests traces.
const FOUR_TAPS: SampleRange = SampleRange::new(0, 4);

#[test]
fn whitted_cpu_gpu_frames_are_close_and_two_dispatches_are_identical() {
    let Some(context) = require_gpu() else {
        return;
    };
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let env = EnvironmentMap::uniform(8, 4, [0.7, 0.5, 0.3]);
    for material in [
        GemMaterial::diamond(),
        GemMaterial::new_custom("clear", 1.5, 0.0, 0.0, [0.0; 3]),
    ] {
        // The last case lights the map at a scene exposure: the GPU leaf scales it as the CPU
        // leaf does (`wt_hdr_at_exposure`, `hdr_rgb_at_exposure`).
        for (tools, exposure) in [
            (Vec::new(), 1.0),
            (
                vec![ToolPrimitive::ball(Vec3::new(0.0, 0.5, 0.0), 0.2)],
                1.0,
            ),
            (Vec::new(), 2.5),
        ] {
            let scene = FrameScene {
                camera: &camera,
                width: 24,
                height: 16,
                planes: &planes,
                facet_finishes: &[],
                material: &material,
                max_bounces: 64,
                environment: EnvironmentSource::hdr_at(&env, exposure),
            };
            let prep = WhittedPrep::new(
                &scene,
                Fluorescence::none(),
                crate::renderer::engine::RayOptions {
                    aa_taps: 4,
                    fire: true,
                },
            )
            .expect("prep");
            let uploaded = renderer.prepare(&scene, &tools, &prep).expect("upload");
            let gpu = renderer
                .trace_chunk(&uploaded, 0, 24 * 16, 0, 4)
                .expect("GPU frame");
            let again = renderer
                .trace_chunk(&uploaded, 0, 24 * 16, 0, 4)
                .expect("repeat frame");
            assert_eq!(gpu, again);
            let cpu = whitted_pixels_interleaved_geom(
                &scene,
                &tools,
                &build_plane_soa(&planes),
                &prep,
                0,
                1,
                FOUR_TAPS,
            );
            let difference = compare_frames(&cpu, &gpu, 4);
            assert!(difference.tol_passed(cpu.len()), "{difference:?}");
        }
    }
}

/// Pixels of the 384-pixel lit-tray frame allowed beyond the tolerance (facet-edge ties).
const LIT_TRAY_OUTLIERS: usize = 6;

#[test]
fn whitted_cpu_gpu_frames_agree_with_stone_shadow() {
    use crate::optics::raytracer::environment::tray_shadow::{
        TRAY_SHADOW_BANDS, TrayShadowKey, TrayShadowMap,
    };
    let Some(context) = require_gpu() else {
        return;
    };
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let factors: Vec<f32> = (0..16)
        .flat_map(|i| std::iter::repeat_n((i as f32).mul_add(0.04, 0.2), TRAY_SHADOW_BANDS))
        .collect();
    let rgb = (0..16)
        .map(|i| [(i as f32).mul_add(0.04, 0.2), 0.4, 0.7])
        .collect();
    let map = TrayShadowMap::from_parts(-1.0, [0.0, 0.0], 3.0, 4, factors, rgb, TrayShadowKey(7));
    let env = LightingPreset::LightTent
        .studio(1.0, 0.85, 0.95)
        .with_backdrop(0.81);
    let scene = FrameScene {
        camera: &camera,
        width: 24,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 64,
        environment: env.with_tray_shadow(Some(&map)),
    };
    let options = crate::renderer::engine::RayOptions {
        aa_taps: 4,
        fire: true,
    };
    let prep = WhittedPrep::new(&scene, Fluorescence::none(), options).expect("prep");
    let plane_soa = build_plane_soa(&planes);
    let cpu = whitted_pixels_interleaved_geom(&scene, &[], &plane_soa, &prep, 0, 1, FOUR_TAPS);
    let uploaded = renderer.prepare(&scene, &[], &prep).expect("upload");
    let gpu = renderer
        .trace_chunk(&uploaded, 0, 24 * 16, 0, 4)
        .expect("GPU frame");
    let unshadowed = FrameScene {
        environment: env,
        ..scene
    };
    let plain_prep =
        WhittedPrep::new(&unshadowed, Fluorescence::none(), options).expect("plain prep");
    let plain =
        whitted_pixels_interleaved_geom(&unshadowed, &[], &plane_soa, &plain_prep, 0, 1, FOUR_TAPS);
    // Purpose of the test: the shadow must reach the frame. It must move more pixels beyond the
    // rounding bound than the rounding tier allows, or a GPU frame without the shadow would pass.
    let reach = compare_frames(&cpu, &plain, 4).rounding_failing_pixels;
    assert!(
        reach > FrameDiff::allowed_rounding_outliers(cpu.len()),
        "the shadow moves only {reach} pixels beyond the rounding bound"
    );
    // The same scene without the shadow on the GPU (the lit-tray test's LightTent frame): its
    // differences are the chain's own ties.
    let plain_uploaded = renderer
        .prepare(&unshadowed, &[], &plain_prep)
        .expect("plain upload");
    let plain_gpu = renderer
        .trace_chunk(&plain_uploaded, 0, 24 * 16, 0, 4)
        .expect("plain GPU frame");
    let plain_difference = compare_frames(&plain, &plain_gpu, 4);
    // The lookup mirrors the CPU operation for operation and is linear in the tray, so only
    // rounding separates the frames. Near a critical angle a few ulp move the Fresnel weights
    // (`FrameDiff::ROUNDING_RELATIVE_BOUND`) and can tip a TIR-or-exit, facet-edge or cutoff
    // decision. The map exposes more of these ties than the uniform tray, because the two
    // leaves of a tie can land on different factors. The rounding tier bounds exactly this. A
    // GPU that drops or misplaces the shadow changes pixels by percent, not ulp, and fails it.
    let difference = compare_frames(&cpu, &gpu, 4);
    assert!(
        difference.rounding_passed(cpu.len()),
        "{difference:?}; without the shadow: {plain_difference:?}"
    );
}

/// A glossy tray under the stone: the GPU frame (floor escapes at the exits and at the primary
/// misses, reflected branches on the 4-slot stack) matches the CPU frame, and the reflection
/// really reaches the frame.
#[test]
fn whitted_cpu_gpu_frames_agree_over_a_glossy_tray() {
    use crate::optics::raytracer::environment::TrayMirror;
    let Some(context) = require_gpu() else {
        return;
    };
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let plane_soa = build_plane_soa(&planes);
    let options = crate::renderer::engine::RayOptions {
        aa_taps: 4,
        fire: true,
    };
    let env = LightingPreset::LightTent
        .studio(1.0, 0.85, 0.95)
        .with_backdrop(0.81);
    for reflectance in [0.04_f32, 0.6] {
        let mirror = TrayMirror::new(-1.0, reflectance).expect("a valid mirror");
        let scene = FrameScene {
            camera: &camera,
            width: 24,
            height: 16,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 64,
            environment: env.with_tray_mirror(Some(mirror)),
        };
        let prep = WhittedPrep::new(&scene, Fluorescence::none(), options).expect("prep");
        let cpu = whitted_pixels_interleaved_geom(&scene, &[], &plane_soa, &prep, 0, 1, FOUR_TAPS);
        let uploaded = renderer.prepare(&scene, &[], &prep).expect("upload");
        let gpu = renderer
            .trace_chunk(&uploaded, 0, 24 * 16, 0, 4)
            .expect("GPU frame");
        let matte = FrameScene {
            environment: env,
            ..scene
        };
        let matte_prep =
            WhittedPrep::new(&matte, Fluorescence::none(), options).expect("matte prep");
        let plain =
            whitted_pixels_interleaved_geom(&matte, &[], &plane_soa, &matte_prep, 0, 1, FOUR_TAPS);
        // Purpose of the test: the reflection reaches the frame. It must move more pixels
        // beyond the rounding bound than the rounding tier lets go, or a GPU frame without it
        // would pass.
        let reach = compare_frames(&cpu, &plain, 4).rounding_failing_pixels;
        assert!(
            reach > FrameDiff::allowed_rounding_outliers(cpu.len()),
            "R0 {reflectance}: the reflection moves only {reach} pixels beyond the rounding bound"
        );
        let difference = compare_frames(&cpu, &gpu, 4);
        assert!(
            difference.rounding_passed(cpu.len()),
            "R0 {reflectance}: {difference:?}"
        );
    }
}

/// A stone with a cavity over a glossy tray: leaves bound for the tray are pushed so the
/// cavity can catch them (`emit_outside`'s tools branch), and the GPU frame still matches the
/// CPU frame.
#[test]
fn whitted_cpu_gpu_frames_agree_over_a_glossy_tray_with_a_cavity() {
    use crate::optics::raytracer::environment::TrayMirror;
    let Some(context) = require_gpu() else {
        return;
    };
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let plane_soa = build_plane_soa(&planes);
    let options = crate::renderer::engine::RayOptions {
        aa_taps: 4,
        fire: true,
    };
    // A ball cut into the pavilion main facet at azimuth 0 (that facet is at y = -0.45 for
    // x = 0.5).
    let tools = [ToolPrimitive::ball(Vec3::new(0.5, -0.45, 0.0), 0.2)];
    let env = LightingPreset::LightTent
        .studio(1.0, 0.85, 0.95)
        .with_backdrop(0.81);
    let mirror = TrayMirror::new(-1.0, 0.6).expect("a valid mirror");
    let scene = FrameScene {
        camera: &camera,
        width: 24,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 64,
        environment: env.with_tray_mirror(Some(mirror)),
    };
    let prep = WhittedPrep::new(&scene, Fluorescence::none(), options).expect("prep");
    let cpu = whitted_pixels_interleaved_geom(&scene, &tools, &plane_soa, &prep, 0, 1, FOUR_TAPS);
    let uploaded = renderer.prepare(&scene, &tools, &prep).expect("upload");
    let gpu = renderer
        .trace_chunk(&uploaded, 0, 24 * 16, 0, 4)
        .expect("GPU frame");
    // Purpose of the test: the cavity and the reflection both reach the frame, or a GPU frame
    // without either would pass.
    let uncut = whitted_pixels_interleaved_geom(&scene, &[], &plane_soa, &prep, 0, 1, FOUR_TAPS);
    let cavity = compare_frames(&cpu, &uncut, 4).rounding_failing_pixels;
    assert!(
        cavity > FrameDiff::allowed_rounding_outliers(cpu.len()),
        "the cavity moves only {cavity} pixels beyond the rounding bound"
    );
    let matte = FrameScene {
        environment: env,
        ..scene
    };
    let matte_prep = WhittedPrep::new(&matte, Fluorescence::none(), options).expect("matte prep");
    let plain =
        whitted_pixels_interleaved_geom(&matte, &tools, &plane_soa, &matte_prep, 0, 1, FOUR_TAPS);
    let reach = compare_frames(&cpu, &plain, 4).rounding_failing_pixels;
    assert!(
        reach > FrameDiff::allowed_rounding_outliers(cpu.len()),
        "the reflection moves only {reach} pixels beyond the rounding bound"
    );
    // The same two effects on the device, device against device (no CPU tie between them): a GPU
    // frame without the cavity or without the reflection fails here, whatever the tie allowance
    // below lets through.
    let uncut_gpu = renderer
        .prepare(&scene, &[], &prep)
        .and_then(|uploaded| renderer.trace_chunk(&uploaded, 0, 24 * 16, 0, 4))
        .expect("uncut GPU frame");
    let plain_gpu = renderer
        .prepare(&matte, &tools, &matte_prep)
        .and_then(|uploaded| renderer.trace_chunk(&uploaded, 0, 24 * 16, 0, 4))
        .expect("matte GPU frame");
    let gpu_cavity = compare_frames(&gpu, &uncut_gpu, 4).rounding_failing_pixels;
    let gpu_reach = compare_frames(&gpu, &plain_gpu, 4).rounding_failing_pixels;
    assert!(
        gpu_cavity > FrameDiff::allowed_rounding_outliers(cpu.len())
            && gpu_reach > FrameDiff::allowed_rounding_outliers(cpu.len()),
        "on the GPU the cavity moves {gpu_cavity} and the reflection {gpu_reach} pixels beyond \
         the rounding bound"
    );
    let difference = compare_frames(&cpu, &gpu, 4);
    assert!(
        difference.non_finite_pixels == 0
            && difference.tol_failing_pixels <= CAVITY_MIRROR_TOL_FAILING
            && difference.rounding_failing_pixels <= CAVITY_MIRROR_TIES,
        "{difference:?}; the cavity moves {cavity} and the reflection {reach} pixels on the CPU"
    );
}

/// Pixels of the 384-pixel cavity-over-mirror frame allowed beyond the rounding bound. The
/// cavity's rim, seen directly in the mirror, is a tie that the CPU and the GPU can settle
/// differently.
///
/// The ball's interval uses the same expressions on both sides (`ball_interval`,
/// `ct_ball_interval`), but a GPU driver fuses the dot products into FMAs and the CPU does not.
/// So a ray grazing the rim can enter on one side and miss on the other. The rounding tier's own
/// `max(4, 2 %)` allowance is 7, far below this count.
const CAVITY_MIRROR_TIES: usize = 16;

/// Pixels of the same frame allowed beyond the golden tolerance. Every path that meets the ball
/// carries rounding, so many pixels sit just outside that tolerance. The rounding tier's own
/// 20 % allowance alone would be 76.
const CAVITY_MIRROR_TOL_FAILING: usize = 128;

/// The stone shadow and the glossy tray together: the paper part of every escape reads the
/// shadow map, and the GPU frame matches the CPU frame.
#[test]
fn whitted_cpu_gpu_frames_agree_with_stone_shadow_and_a_glossy_tray() {
    use crate::optics::raytracer::environment::{
        TrayMirror,
        tray_shadow::{TRAY_SHADOW_BANDS, TrayShadowKey, TrayShadowMap},
    };
    let Some(context) = require_gpu() else {
        return;
    };
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let plane_soa = build_plane_soa(&planes);
    let factors: Vec<f32> = (0..16)
        .flat_map(|i| std::iter::repeat_n((i as f32).mul_add(0.04, 0.2), TRAY_SHADOW_BANDS))
        .collect();
    let rgb = (0..16)
        .map(|i| [(i as f32).mul_add(0.04, 0.2), 0.4, 0.7])
        .collect();
    let map = TrayShadowMap::from_parts(-1.0, [0.0, 0.0], 3.0, 4, factors, rgb, TrayShadowKey(7));
    let options = crate::renderer::engine::RayOptions {
        aa_taps: 4,
        fire: true,
    };
    let env = LightingPreset::LightTent
        .studio(1.0, 0.85, 0.95)
        .with_backdrop(0.81);
    let mirror = TrayMirror::new(-1.0, 0.6).expect("a valid mirror");
    let scene = FrameScene {
        camera: &camera,
        width: 24,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 64,
        environment: env
            .with_tray_shadow(Some(&map))
            .with_tray_mirror(Some(mirror)),
    };
    let prep = WhittedPrep::new(&scene, Fluorescence::none(), options).expect("prep");
    let cpu = whitted_pixels_interleaved_geom(&scene, &[], &plane_soa, &prep, 0, 1, FOUR_TAPS);
    let uploaded = renderer.prepare(&scene, &[], &prep).expect("upload");
    let gpu = renderer
        .trace_chunk(&uploaded, 0, 24 * 16, 0, 4)
        .expect("GPU frame");
    // Purpose of the test: both the shadow and the reflection reach the frame.
    let mirror_only = FrameScene {
        environment: env.with_tray_mirror(Some(mirror)),
        ..scene
    };
    let mirror_prep =
        WhittedPrep::new(&mirror_only, Fluorescence::none(), options).expect("mirror prep");
    let unshadowed = whitted_pixels_interleaved_geom(
        &mirror_only,
        &[],
        &plane_soa,
        &mirror_prep,
        0,
        1,
        FOUR_TAPS,
    );
    let shadow_reach = compare_frames(&cpu, &unshadowed, 4).rounding_failing_pixels;
    assert!(
        shadow_reach > FrameDiff::allowed_rounding_outliers(cpu.len()),
        "the shadow moves only {shadow_reach} pixels beyond the rounding bound"
    );
    let shadow_only = FrameScene {
        environment: env.with_tray_shadow(Some(&map)),
        ..scene
    };
    let shadow_prep =
        WhittedPrep::new(&shadow_only, Fluorescence::none(), options).expect("shadow prep");
    let unmirrored = whitted_pixels_interleaved_geom(
        &shadow_only,
        &[],
        &plane_soa,
        &shadow_prep,
        0,
        1,
        FOUR_TAPS,
    );
    let mirror_reach = compare_frames(&cpu, &unmirrored, 4).rounding_failing_pixels;
    assert!(
        mirror_reach > FrameDiff::allowed_rounding_outliers(cpu.len()),
        "the reflection moves only {mirror_reach} pixels beyond the rounding bound"
    );
    let difference = compare_frames(&cpu, &gpu, 4);
    assert!(difference.rounding_passed(cpu.len()), "{difference:?}");
}

/// Under a lit backdrop tray the GPU frame (primary misses included, which take the same
/// lookup as every window) matches the CPU frame for a lit model, a Studio rig and ASET.
#[test]
fn whitted_cpu_gpu_frames_agree_over_a_lit_tray() {
    let Some(context) = require_gpu() else {
        return;
    };
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let plane_soa = build_plane_soa(&planes);
    let options = crate::renderer::engine::RayOptions {
        aa_taps: 4,
        fire: true,
    };
    // CPU twin frame for a given camera and tray albedo (the GPU frame is only ever taken
    // at `camera` / 0.81).
    let cpu_frame = |preset: LightingPreset, camera: &Camera, tray: f32| {
        let scene = FrameScene {
            camera,
            width: 24,
            height: 16,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 64,
            environment: preset.studio(1.0, 0.85, 0.95).with_backdrop(tray),
        };
        let prep = WhittedPrep::new(&scene, Fluorescence::none(), options).expect("prep");
        whitted_pixels_interleaved_geom(&scene, &[], &plane_soa, &prep, 0, 1, FOUR_TAPS)
    };
    for preset in [
        LightingPreset::IsoHemisphere,
        LightingPreset::LightTent,
        LightingPreset::Daylight,
        LightingPreset::Aset,
    ] {
        let scene = FrameScene {
            camera: &camera,
            width: 24,
            height: 16,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 64,
            environment: preset.studio(1.0, 0.85, 0.95).with_backdrop(0.81),
        };
        let prep = WhittedPrep::new(&scene, Fluorescence::none(), options).expect("prep");
        let uploaded = renderer.prepare(&scene, &[], &prep).expect("upload");
        let gpu = renderer
            .trace_chunk(&uploaded, 0, 24 * 16, 0, 4)
            .expect("GPU frame");
        let cpu = cpu_frame(preset, &camera, 0.81);

        // Purpose of the test: the tray must actually reach pixels in this scene.
        let untrayed = cpu_frame(preset, &camera, 0.0);
        assert!(
            cpu.iter().zip(&untrayed).any(|(a, b)| a != b),
            "{preset:?}: the 0.81 tray changes no CPU pixel relative to tray 0"
        );

        // The frame comparator (`compare.rs`) allows max(2, 0.1 %) outlier pixels, which
        // absorbs facet-edge ties. IsoHemisphere and LightTent use the per-pixel rule below
        // with the fixed `LIT_TRAY_OUTLIERS` instead: edge ties scale with the stone's edges,
        // not with the frame's area.
        //
        // ASET joins the Studio branch although it is not a Studio-model rig. The GPU looks up
        // the CPU-built 1024-row ASET elevation table with its own f32 index arithmetic. At
        // ASET's steep smoothstep zone edges a few ulp of d.y shift the value by up to about
        // 1e-3 relative. The mismatch also occurs at tray 0, so the tray is not the cause.
        if preset.model() != LightingModel::Studio && preset != LightingPreset::Aset {
            let difference = compare_frames(&cpu, &gpu, 4);
            assert!(
                difference.non_finite_pixels == 0
                    && difference.tol_failing_pixels <= LIT_TRAY_OUTLIERS,
                "{preset:?}: {difference:?}"
            );
            continue;
        }

        // Studio-model rigs: CPU and GPU light functions agree pointwise within
        // `STUDIO_ENV_ULP_BUDGET` (see `environment_check/studio_env.rs`), about 9.8e-4
        // relative. The per-pixel tolerance is, per channel,
        // `STUDIO_ENV_ULP_BUDGET * f32::EPSILON * max(|cpu|, |gpu|) + 4e-6`, with the outlier
        // allowance `FrameDiff::allowed_tol_failing` (`compare.rs`). The remaining failures are
        // facet-edge ties at the critical angle, which that allowance absorbs.
        let budget = STUDIO_ENV_ULP_BUDGET as f32 * f32::EPSILON;
        let failing = cpu
            .iter()
            .zip(&gpu)
            .filter(|(c, g)| {
                !c.is_finite()
                    || !g.is_finite()
                    || (0..3).any(|k| {
                        let scaled = budget * c[k].abs().max(g[k].abs());
                        (c[k] - g[k]).abs() > scaled + 4e-6
                    })
            })
            .count();
        assert!(
            failing <= FrameDiff::allowed_tol_failing(cpu.len()),
            "{preset:?}: {failing} of {} pixels beyond the {STUDIO_ENV_ULP_BUDGET}-ULP \
             per-channel tolerance (allowed {})",
            cpu.len(),
            FrameDiff::allowed_tol_failing(cpu.len())
        );
        // Edge ties move energy between neighbouring pixels but not out of the frame.
        let mean = |frame: &[Vec3]| {
            frame
                .iter()
                .map(|p| f64::from(p.element_sum()))
                .sum::<f64>()
                / frame.len() as f64
        };
        let (cpu_mean, gpu_mean) = (mean(&cpu), mean(&gpu));
        assert!(
            (cpu_mean - gpu_mean).abs() <= 1e-3 * cpu_mean.abs().max(gpu_mean.abs()),
            "{preset:?}: frame means differ, CPU {cpu_mean} vs GPU {gpu_mean}"
        );
    }
}

/// A second camera of a stone-shadow scene reuses the shadow buffer the first one uploaded, and
/// its frame equals the frame of a renderer that never saw the first camera.
#[test]
fn a_second_camera_of_a_stone_shadow_scene_reuses_the_shadow_upload() {
    use crate::optics::raytracer::environment::tray_shadow::{
        TRAY_SHADOW_BANDS, TrayShadowKey, TrayShadowMap,
    };
    let Some(context) = require_gpu() else {
        return;
    };
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let factors: Vec<f32> = (0..16)
        .flat_map(|i| std::iter::repeat_n((i as f32).mul_add(0.04, 0.2), TRAY_SHADOW_BANDS))
        .collect();
    let rgb = (0..16)
        .map(|i| [(i as f32).mul_add(0.04, 0.2), 0.4, 0.7])
        .collect();
    let map = TrayShadowMap::from_parts(-1.0, [0.0, 0.0], 3.0, 4, factors, rgb, TrayShadowKey(11));
    let env = LightingPreset::LightTent
        .studio(1.0, 0.85, 0.95)
        .with_backdrop(0.81);
    let options = crate::renderer::engine::RayOptions {
        aa_taps: 2,
        fire: true,
    };
    let frame = |camera: &Camera, renderer: &mut WhittedGpuRenderer| -> Vec<Vec3> {
        let scene = FrameScene {
            camera,
            width: 24,
            height: 16,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 16,
            environment: env.with_tray_shadow(Some(&map)),
        };
        let prep = WhittedPrep::new(&scene, Fluorescence::none(), options).expect("prep");
        let uploaded = renderer.prepare(&scene, &[], &prep).expect("upload");
        renderer
            .trace_chunk(&uploaded, 0, 24 * 16, 0, 2)
            .expect("GPU frame")
    };
    let camera_a = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let camera_b = Camera::new(0.9, 0.35, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let before = uploads_on_this_thread();
    let _ = frame(&camera_a, &mut renderer);
    let second = frame(&camera_b, &mut renderer);
    assert_eq!(
        uploads_on_this_thread() - before,
        1,
        "the second camera uploaded the shadow again"
    );

    let Some(fresh_context) = require_gpu() else {
        return;
    };
    let mut fresh = pollster::block_on(WhittedGpuRenderer::from_context_async(fresh_context))
        .expect("compile Ray-Traced");
    let want = frame(&camera_b, &mut fresh);
    let same = second
        .iter()
        .zip(&want)
        .all(|(a, b)| a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits));
    assert!(same, "the cached shadow changed the frame");
}

/// An escaping leaf under the weight cutoff resolves against the
/// environment with or without tools.
///
/// `RayOptions` carries no cutoff and the CPU chain reads the constant `CUTOFF`, so the CPU
/// frame cannot be traced at a high cutoff; the twin is held device against device. A tool far
/// from the stone changes no ray, so the frame with it must equal the frame without it at a
/// cutoff of 0.2 (set through the uploaded params), where most escaping leaves are under the
/// cutoff. A shader that pushes and drops those leaves for a stone with tools darkens the frame.
#[test]
fn cpu_gpu_frames_agree_for_a_cavity_stone_at_a_high_cutoff() {
    let Some(context) = require_gpu() else {
        return;
    };
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let options = crate::renderer::engine::RayOptions {
        aa_taps: 1,
        fire: false,
    };
    let far = [ToolPrimitive::ball(Vec3::new(40.0, 40.0, 40.0), 0.1)];
    let scene = FrameScene {
        camera: &camera,
        width: 24,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 64,
        environment: LightingPreset::LightTent
            .studio(1.0, 0.85, 0.95)
            .with_backdrop(0.81),
    };
    let prep = WhittedPrep::new(&scene, Fluorescence::none(), options).expect("prep");
    let mut frames = Vec::new();
    for tools in [&far[..], &[][..]] {
        let mut uploaded = renderer.prepare(&scene, tools, &prep).expect("upload");
        uploaded.params.values[1] = 0.2;
        frames.push(
            renderer
                .trace_chunk(&uploaded, 0, 24 * 16, 0, 1)
                .expect("GPU frame"),
        );
    }
    let difference = compare_frames(&frames[1], &frames[0], 1);
    assert!(
        difference.rounding_passed(frames[0].len()),
        "a far tool changed the frame at a high cutoff: {difference:?}"
    );
}

/// A glossy tray at the smallest depth caps: the 4-slot stack and the depth cut of the shader
/// agree with the CPU chain when almost no reflected branch is allowed to continue.
#[test]
fn whitted_cpu_gpu_frames_agree_over_a_glossy_tray_at_the_smallest_depth_caps() {
    use crate::optics::raytracer::environment::TrayMirror;
    let Some(context) = require_gpu() else {
        return;
    };
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let plane_soa = build_plane_soa(&planes);
    let options = crate::renderer::engine::RayOptions {
        aa_taps: 4,
        fire: true,
    };
    let env = LightingPreset::LightTent
        .studio(1.0, 0.85, 0.95)
        .with_backdrop(0.81);
    let mirror = TrayMirror::new(-1.0, 0.6).expect("a valid mirror");
    // `max_bounces` is the depth cap of the chain (`WhittedPrep::max_depth`).
    for max_bounces in [1_u32, 2] {
        let scene = FrameScene {
            camera: &camera,
            width: 24,
            height: 16,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces,
            environment: env.with_tray_mirror(Some(mirror)),
        };
        let prep = WhittedPrep::new(&scene, Fluorescence::none(), options).expect("prep");
        let cpu = whitted_pixels_interleaved_geom(&scene, &[], &plane_soa, &prep, 0, 1, FOUR_TAPS);
        let uploaded = renderer.prepare(&scene, &[], &prep).expect("upload");
        let gpu = renderer
            .trace_chunk(&uploaded, 0, 24 * 16, 0, 4)
            .expect("GPU frame");
        let difference = compare_frames(&cpu, &gpu, 4);
        assert!(
            difference.rounding_passed(cpu.len()),
            "depth cap {max_bounces}: {difference:?}"
        );
    }
}

mod depth_cap;
mod sky_axis;
mod tray_scope;
mod watchdog;
