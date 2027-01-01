//! Smoke and equivalence tests of the hybrid CPU+GPU export path.

use super::{
    worker::{
        Accumulation, AccumulationOutcome, LocalShareEnd, ShareCarry, render_accumulation,
        render_local_share,
    },
    *,
};
use crate::bridge::render_thread::RenderContext;
use glam::Vec3;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, DEFAULT_FOV_DEG, LightingPreset},
    },
    renderer::gpu_backend::GpuBackend,
};
use std::sync::{Mutex, atomic::AtomicU32};

/// Renders through `run_export` with both engines allowed and checks for a non-empty file.
/// This frame is large enough to request an adapter, with too few samples to calibrate a split.
/// Without an adapter the CPU still completes the export.
#[test]
fn export_completes_via_hybrid_or_cpu_path() {
    let scene = SceneSnapshot {
        camera_roll: 0.0,
        camera_pan: [0.0, 0.0],
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        optical_diagnostics: None,
        yaw: 0.6,
        pitch: -0.4,
        distance: 3.0,
        light_yaw: 0.85,
        light_pitch: 0.95,
        material: GemMaterial::by_name("Zircon").expect("built-in material"),
        lighting_preset: LightingPreset::RingLights,
        max_bounces: 4,
        exposure: 1.0,
        backdrop: 0.0,
        active_planes: StandardGemCuts::standard_round_brilliant(),
        tools: Vec::new(),
        fluorescence: std::sync::Arc::default(),
        facet_finishes: Vec::new(),
        env_map: None,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        stone_pose: pleochroma::render_setup::StonePose::IDENTITY,
        surface_glare: 1.0,
        head_shadow_deg: 16.0,
        tray: TrayOptions::NONE,
    };
    let params = ExportParams {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width: 64,
        height: 64,
        samples_per_pixel: 2,
        max_bounces: 4,
    };
    let folder = tempfile::tempdir().expect("a temporary folder");
    let out = folder.path().join("smoke.png");
    let cancel = AtomicBool::new(false);
    let outcome = run_export(
        StillExport {
            scene: &scene,
            params,
            color_space: ColorSpace::Srgb,
            output_path: &out,
            remote: &RemoteSelection::local_only(),
            local_compute: LocalComputeTarget::CpuGpu,
        },
        &cancel,
        |_frac| {},
    );
    match outcome {
        ExportOutcome::Completed(path) => {
            let len = std::fs::metadata(&path).map_or(0, |m| m.len());
            assert!(len > 0, "export wrote an empty file");
        }
        ExportOutcome::Cancelled => panic!("export reported cancelled without a cancel"),
        ExportOutcome::Failed(failure) => panic!("export failed: {}", failure.message),
    }
}

// ---- `worker::render_local_share` ------------------------------------------------

/// The tail sum of `render_local_share`, added to a plain `render_batch` trace of the head
/// `[0, first)`, must match one `render_accumulation` over the whole range within a relative
/// tolerance. The two sides sum the same samples in a different order, and float addition is
/// not associative. CPU only (`GpuBackend::disabled()`).
#[test]
fn a_local_share_plus_its_complement_matches_render_accumulation() {
    let scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let (width, height, spp) = (6u32, 6u32, 12u32);
    let (cam_yaw, cam_pitch) = (0.3f32, 0.2f32);
    let params = ExportParams {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width,
        height,
        samples_per_pixel: spp,
        max_bounces: scene.max_bounces,
    };
    let gpu = GpuBackend::disabled();

    // The reference: the whole range traced by `render_accumulation` (local CPU only).
    let mut carry = AccumulationCarry::default();
    let cancel = AtomicBool::new(false);
    let whole = match render_accumulation(
        RenderSetup {
            scene: &scene,
            pose: (cam_yaw, cam_pitch),
            params,
            gpu: &gpu,
            local_compute: LocalComputeTarget::Cpu,
        },
        ComputeTarget::LocalOnly,
        None,
        &mut carry,
        &cancel,
        |_| {},
    ) {
        AccumulationOutcome::Completed(Accumulation { accum, .. }) => accum,
        AccumulationOutcome::Cancelled | AccumulationOutcome::Failed(_) => {
            panic!("expected a completed accumulation")
        }
    };

    // The same samples, split into a head `[0, first)` traced with `render_batch` and a tail
    // `[first, spp)` traced with `render_local_share`, as `final_picture` splits a contribution.
    let viewer = 5u32;
    let first = spp - viewer;
    let camera = Camera::new(cam_yaw, cam_pitch, scene.distance, DEFAULT_FOV_DEG)
        .expect("the test pose is a valid camera")
        .with_roll(scene.camera_roll)
        .with_pan(scene.camera_pan);
    let mut combined = vec![Vec3::ZERO; (width * height) as usize];
    batch::render_batch(width, height, first, 0, &camera, &scene, &mut combined)
        .expect("the test material prepares");

    let mut hybrid_frac: Option<f64> = None;
    let mut ray_gpu = None;
    let mut without_share = 0;
    let stop = AtomicBool::new(false);
    let done = AtomicU32::new(0);
    let tail = render_local_share(
        RenderSetup {
            scene: &scene,
            pose: (cam_yaw, cam_pitch),
            params,
            gpu: &gpu,
            local_compute: LocalComputeTarget::Cpu,
        },
        first,
        viewer,
        &mut ShareCarry {
            hybrid_frac: &mut hybrid_frac,
            ray_gpu: &mut ray_gpu,
            without_share: &mut without_share,
        },
        &stop,
        &done,
        &mut false,
    );
    let LocalShareEnd::Done(tail) = tail else {
        panic!("the share is complete")
    };
    assert_eq!(
        done.load(Ordering::Relaxed),
        viewer,
        "must finish the whole tail"
    );

    for (dst, src) in combined.iter_mut().zip(&tail) {
        *dst += *src;
    }

    for (whole_px, combined_px) in whole.iter().zip(&combined) {
        let scale = whole_px.length().max(combined_px.length()).max(1e-6);
        let relative_error = (*whole_px - *combined_px).length() / scale;
        assert!(
            relative_error < 1e-3,
            "{whole_px:?} vs {combined_px:?} (relative error {relative_error})"
        );
    }
}

/// Fails when the count of a finished share is not its whole range.
#[test]
fn a_share_counts_its_calibration() {
    let scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let params = ExportParams {
        engine: scene.engine,
        width: 6,
        height: 6,
        samples_per_pixel: 12,
        max_bounces: scene.max_bounces,
    };
    let gpu = GpuBackend::disabled();
    let sum_of = |local_compute| {
        let mut hybrid_frac: Option<f64> = None;
        let mut ray_gpu = None;
        let mut without_share = 0;
        let done = AtomicU32::new(0);
        let end = render_local_share(
            RenderSetup {
                scene: &scene,
                pose: (0.3, 0.2),
                params,
                gpu: &gpu,
                local_compute,
            },
            4,
            8,
            &mut ShareCarry {
                hybrid_frac: &mut hybrid_frac,
                ray_gpu: &mut ray_gpu,
                without_share: &mut without_share,
            },
            &AtomicBool::new(false),
            &done,
            &mut false,
        );
        let LocalShareEnd::Done(sum) = end else {
            panic!("the share is complete")
        };
        assert_eq!(done.load(Ordering::Relaxed), 8, "{local_compute:?}");
        sum
    };
    let both = sum_of(LocalComputeTarget::CpuGpu);
    let cpu = sum_of(LocalComputeTarget::Cpu);
    for (a, b) in both.iter().zip(&cpu) {
        let scale = a.length().max(b.length()).max(1e-6);
        assert!((*a - *b).length() / scale < 1e-3, "{a:?} vs {b:?}");
    }
}

/// The end of a share of 8 samples of a 4 x 4 picture of `scene` on the CPU, with `stopped` as
/// the stop flag, and the samples it counted.
fn small_share(scene: &SceneSnapshot, stopped: bool) -> (LocalShareEnd, u32) {
    let params = ExportParams {
        engine: scene.engine,
        width: 4,
        height: 4,
        samples_per_pixel: 8,
        max_bounces: scene.max_bounces,
    };
    let gpu = GpuBackend::disabled();
    let mut hybrid_frac: Option<f64> = None;
    let mut ray_gpu = None;
    let mut without_share = 0;
    let stop = AtomicBool::new(stopped);
    let done = AtomicU32::new(0);
    let end = render_local_share(
        RenderSetup {
            scene,
            pose: (0.3, 0.2),
            params,
            gpu: &gpu,
            local_compute: LocalComputeTarget::Cpu,
        },
        0,
        8,
        &mut ShareCarry {
            hybrid_frac: &mut hybrid_frac,
            ray_gpu: &mut ray_gpu,
            without_share: &mut without_share,
        },
        &stop,
        &done,
        &mut false,
    );
    (end, done.load(Ordering::Relaxed))
}

/// A refused context is the share's failure with its sentence, and no failure when the share
/// was stopped.
#[test]
fn a_share_that_cannot_start_ends_with_its_reason() {
    let mut scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    scene.distance = f32::NAN;
    let reason = "The render's camera is not valid: camera distance must be finite and \
                  positive, got NaN";
    assert_eq!(
        small_share(&scene, false),
        (LocalShareEnd::Failed(reason.to_owned()), 0)
    );
    assert_eq!(small_share(&scene, true), (LocalShareEnd::Stopped, 0));
}

/// A `stop` raised before the first batch must end the render as `Stopped`, never with a
/// partial sum. `run_final_image_request` raises `stop` when the remote finishes first, so a
/// cut-short local render must never count as a finished contribution.
#[test]
fn a_stopped_local_share_ends_as_stopped() {
    let mut scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    assert_eq!(small_share(&scene, true), (LocalShareEnd::Stopped, 0));
    scene.engine.engine = pleochroma::renderer::engine::RenderEngine::RayTraced;
    scene.engine.ray.aa_taps = 8;
    assert_eq!(small_share(&scene, true), (LocalShareEnd::Stopped, 0));
}

/// A carried split under the limit runs concurrent batches: the GPU thread beside the CPU tracer.
/// Calibration on a fast GPU settles on the GPU alone, so this test is the only one that reaches
/// that branch on such a machine.
///
/// The render must count every sample and produce a finite, lit image. The returned share must be
/// `None` (the GPU declined), below 0.7, or exactly `1.0`. `PLEOCHROMA_REQUIRE_GPU=1` makes a GPU
/// decline a failure, so the GPU run is the one with that variable set; without an adapter no
/// split runs and the CPU traces every sample. A 8x8 frame (48x48 would be too slow for the routine suite) keeps the
/// 160 samples that give the batches of 4.
#[test]
fn a_carried_split_runs_concurrent_batches_and_settles_on_a_valid_share() {
    let scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    // 160 samples: batches of 4, so a share of 0.5 gives each engine 2 samples per batch.
    let (width, height, spp) = (8u32, 8u32, 160u32);
    let params = ExportParams {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width,
        height,
        samples_per_pixel: spp,
        max_bounces: scene.max_bounces,
    };
    let gpu = GpuBackend::acquire();
    let mut hybrid_frac = Some(0.5);
    let mut ray_gpu = None;
    let mut without_share = 0;
    let stop = AtomicBool::new(false);
    let done = AtomicU32::new(0);
    let sum = render_local_share(
        RenderSetup {
            scene: &scene,
            pose: (0.3, 0.2),
            params,
            gpu: &gpu,
            local_compute: LocalComputeTarget::CpuGpu,
        },
        0,
        spp,
        &mut ShareCarry {
            hybrid_frac: &mut hybrid_frac,
            ray_gpu: &mut ray_gpu,
            without_share: &mut without_share,
        },
        &stop,
        &done,
        &mut false,
    );
    let LocalShareEnd::Done(sum) = sum else {
        panic!("the share is complete")
    };

    assert_eq!(done.load(Ordering::Relaxed), spp, "every sample is counted");
    assert_eq!(sum.len(), (width * height) as usize);
    assert!(sum.iter().all(|px| px.is_finite()), "a non-finite pixel");
    assert!(sum.iter().any(|px| px.length() > 0.0), "a black image");
    assert!(
        hybrid_frac.is_none_or(|frac| frac < 0.7 || frac == 1.0),
        "the share must be under the limit or exactly 1.0, got {hybrid_frac:?}"
    );
    if crate::bridge::gpu_test_support::gpu_required() {
        assert!(
            hybrid_frac.is_some(),
            "PLEOCHROMA_REQUIRE_GPU=1 but the GPU declined the render (no adapter, or the app was \
             built without the gpu feature)"
        );
    }
}
