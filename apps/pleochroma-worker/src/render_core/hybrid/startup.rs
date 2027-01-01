//! The start-up calibration of `serve` and `join`: one probe over a representative scene,
//! before any request needs its decision.

use super::{HYBRID_MIN_SPP, HybridInput, calibrate_cached, job_key};
use crate::{assets::TrayRef, cli::ComputeMode, render_core::SampleSpan};
use glam::Vec3;
use pleochroma::{optics::raytracer::Estimator, renderer::gpu_backend::GpuBackend};
use pleochroma_net::SceneState;
use std::sync::atomic::AtomicBool;

/// Pre-warms [`calibrate_cached`]'s cache for `gpu`, `scene`, `threads` and `compute_mode`
/// before any request needs it. `serve` and `join` call it at start-up with a representative
/// scene.
///
/// The probe's contribution goes to a throwaway buffer, and cancellation is never requested.
/// Run it at a quiet moment, not mid-request.
///
/// If the resource profile is already cached this does nothing. Otherwise it runs the same
/// 3-sample probe that a first [`calibrate_cached`] call would.
pub fn calibrate_now(
    gpu: &GpuBackend,
    scene: &SceneState,
    threads: usize,
    compute_mode: ComputeMode,
) {
    let key = job_key(gpu, scene, threads, compute_mode);
    let pixel_count = scene.width as usize * scene.height as usize;
    let mut throwaway = vec![Vec3::ZERO; pixel_count];
    let never_cancel = AtomicBool::new(false);
    let _ = calibrate_cached(
        key,
        gpu,
        HybridInput {
            scene,
            range: SampleSpan::new(0, HYBRID_MIN_SPP),
            threads,
            cancel: &never_cancel,
            // The start-up probe scene has no Stone Shadow and no Tray Reflection.
            tray: TrayRef::default(),
            prepared: None,
            rows: None,
        },
        &mut throwaway,
    );
}

/// The scene for [`calibrate_now`]'s start-up probe, shared by `serve` and `join`.
///
/// A real, traceable scene, so the probe measures genuine per-dispatch overhead and not just
/// call overhead, at a typical interactive/live-view resolution. Its resolution and its
/// estimator (`Estimator::APP_DEFAULT`) select the calibration key ([`job_key`] buckets the
/// resolution to the power of two at or below it), so the start-up calibration seeds the key
/// the apps' scenes hit; the material, geometry and lighting are arbitrary.
#[must_use]
pub fn probe_scene() -> SceneState {
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::{materials::GemMaterial, raytracer::LightingPreset},
    };
    SceneState {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width: 512,
        height: 512,
        yaw: 0.4,
        camera_roll: 0.0,
        stone_shadow: false,
        tray_reflection: 0.0,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        estimator: Estimator::APP_DEFAULT,
        pitch: 0.3,
        distance: 3.0,
        light_yaw: 0.85,
        light_pitch: 0.95,
        exposure: 1.0,
        max_bounces: 4,
        lighting_preset: LightingPreset::Daylight,
        material: GemMaterial::diamond(),
        planes: StandardGemCuts::standard_round_brilliant(),
        girdle_frosted: false,
        backdrop: 0.0,
        environment: pleochroma_net::scene::SceneEnvironment::Studio,
        surface_glare: 1.0,
        tools: Vec::new(),
        fluorescence: pleochroma::optics::fluorescence::Fluorescence::default(),
        head_shadow_deg: 16.0,
        frosted_planes: Vec::new(),
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
        camera_pan: [0.0, 0.0],
        stone_pose: [0.0, 0.0, 0.0],
    }
}
