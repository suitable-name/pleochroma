//! Test scenes and jobs shared by the tests of this crate.

use super::{
    BACKDROP_MODEL_TRAY, CURVE_POINTS, ComputeChoice, DesignInfo, HdrSource, JobColorSpace,
    JobCompute, JobKind, MetricCurvesData, OverlayMetric, OverlaySelection, RenderJobFile,
    StillJob, TILT_CURVES_FIGURE_MODEL, TiltVideoJob, TransferChoice, format_for,
};
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::{AbsorptionUnit, GemMaterial},
        raytracer::LightingPreset,
    },
    renderer::accel::RenderAccel,
};
use pleochroma_net::{
    SceneState,
    scene::{HdrEnvironment, SceneEnvironment},
};

pub const TOKEN: &str = "9f2c4a7d1e0b48c3a65d2f71c8e4b903";

pub fn scene() -> SceneState {
    SceneState {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width: 64,
        height: 48,
        yaw: 0.4,
        camera_roll: 0.0,
        stone_shadow: false,
        tray_reflection: 0.0,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        estimator: pleochroma::optics::raytracer::Estimator::Branching,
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
        environment: SceneEnvironment::Studio,
        surface_glare: 1.0,
        tools: Vec::new(),
        fluorescence: pleochroma::optics::fluorescence::Fluorescence::default(),
        head_shadow_deg: 22.0,
        frosted_planes: Vec::new(),
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
        camera_pan: [0.0, 0.0],
        stone_pose: [0.0, 0.0, 0.0],
    }
}

pub fn hdr_scene() -> (SceneState, HdrSource) {
    let mut scene = scene();
    let hash = [7_u8; 32];
    scene.environment = SceneEnvironment::Hdr(HdrEnvironment {
        content_hash: hash,
        width: 64,
        height: 32,
    });
    let source = HdrSource {
        path: "assets/studio.hdr".to_string(),
        sha256_hex: pleochroma_net::messages::hash_hex(&hash),
    };
    (scene, source)
}

pub fn still_job() -> RenderJobFile {
    RenderJobFile {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        optical_diagnostics: None,
        zoning: None,
        format: 1,
        token: TOKEN.to_string(),
        label: "Round · Current view · 64×48".to_string(),
        created_at: 1_791_302_580,
        design: DesignInfo {
            title: "Round".to_string(),
            designer: "J. Doe".to_string(),
            shape: "Round".to_string(),
            ri: "2.42".to_string(),
            material: "Diamond".to_string(),
        },
        scene: scene(),
        scene_backdrop_model: BACKDROP_MODEL_TRAY,
        hdr: None,
        compute: JobCompute {
            target: ComputeChoice::Both,
            transfer: TransferChoice::FullData,
            contribute_local: false,
        },
        output: "renders/gem.png".to_string(),
        kind: JobKind::Still(StillJob {
            samples_per_pixel: 64,
            color_space: JobColorSpace::Srgb,
            preset_label: String::new(),
            accel: RenderAccel::default(),
        }),
    }
}

/// The sentence `validate` refuses `job` with.
pub fn message(job: &RenderJobFile) -> String {
    job.validate().unwrap_err().to_string()
}

pub fn video_mut(job: &mut RenderJobFile) -> &mut TiltVideoJob {
    match &mut job.kind {
        JobKind::TiltVideo(video) => video,
        JobKind::Still(_) => unreachable!("the test job is a video"),
    }
}

pub fn still_mut(job: &mut RenderJobFile) -> &mut StillJob {
    match &mut job.kind {
        JobKind::Still(still) => still,
        JobKind::TiltVideo(_) => unreachable!("the test job is a still"),
    }
}

/// The JSON value a job is written as, so a test reads the key it means instead of searching
/// the text.
pub fn written(job: &RenderJobFile) -> serde_json::Value {
    let text = crate::codec::to_text(job).expect("the job is written");
    serde_json::from_str(&text).expect("the written text is JSON")
}

pub fn curves() -> MetricCurvesData {
    let curve = |scale: f32| {
        (0..CURVE_POINTS)
            .map(|index| (index as f32).mul_add(scale, 0.1))
            .collect::<Vec<f32>>()
    };
    MetricCurvesData {
        brilliance: curve(0.01),
        windowing: curve(0.02),
        extinction: curve(0.003),
    }
}

/// A still lit by an HDR map the job turns: 0.7 radians, following the camera (format 6).
pub fn turned_hdr_still_job() -> RenderJobFile {
    let (scene, source) = hdr_scene();
    let mut job = still_job();
    job.scene = scene;
    job.hdr = Some(source);
    job.scene.hdr_orientation = pleochroma::renderer::env_map::HdrOrientation {
        yaw: 0.7,
        follows_camera: true,
    };
    job.format = format_for(&job);
    job
}

/// A still whose camera puts the stone off-centre (format 7).
pub fn panned_still_job() -> RenderJobFile {
    let mut job = still_job();
    job.scene.camera_pan = [0.25, -0.4];
    job.format = format_for(&job);
    job
}

/// A still whose stone stands in a pose on the tray (format 8).
pub fn posed_still_job() -> RenderJobFile {
    let mut job = still_job();
    job.scene.stone_pose = [90.0, 30.0, 0.0];
    job.format = format_for(&job);
    job
}

/// A still whose stone carries the Ametrine color zones (format 5).
pub fn zoned_still_job() -> RenderJobFile {
    let mut job = still_job();
    job.scene.material = GemMaterial::diamond();
    job.zoning = Some(pleochroma::optics::materials::ametrine_zoning());
    job.scene.material.absorption_unit = AbsorptionUnit::PerMm;
    job.format = format_for(&job);
    job
}

/// A Ray-Traced still whose stone carries the Ametrine color zones (format 10).
pub fn ray_zoned_still_job() -> RenderJobFile {
    let mut job = zoned_still_job();
    job.engine.engine = pleochroma::renderer::engine::RenderEngine::RayTraced;
    job.scene.engine = job.engine;
    let taps = u32::from(job.engine.ray.aa_taps);
    still_mut(&mut job).samples_per_pixel = taps;
    job.format = format_for(&job);
    job
}

pub fn video_job() -> RenderJobFile {
    let (scene, source) = hdr_scene();
    RenderJobFile {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        scene,
        hdr: Some(source),
        output: "frames".to_string(),
        kind: JobKind::TiltVideo(TiltVideoJob {
            axis_index: 2,
            more_axes: Vec::new(),
            start_deg: -90.0,
            end_deg: 90.0,
            step_deg: 1.0,
            total_frames: 181,
            fps: 30,
            samples_per_pixel: 8,
            color_space: JobColorSpace::DisplayP3,
            overlay: OverlaySelection::default()
                .with(OverlayMetric::Brilliance, true)
                .with(OverlayMetric::Angle, true),
            curves: Some(curves()),
            more_curves: Vec::new(),
            curves_model: TILT_CURVES_FIGURE_MODEL,
            keep_frames: true,
            video_name: "Round tilt".to_string(),
            accel: RenderAccel::default(),
            keep_path_cache: false,
        }),
        ..still_job()
    }
}
