//! Opt-in desktop capture at the live loop's display boundary, without a window or library.

mod process;
mod reference;

use super::{
    super::{
        RenderContext, context::PlanesOwner,
        display_thread::{Delivery, DisplayHandle, HeldDisplay},
    },
    state::PassRecord,
    test_support::{HANG, OwnedStepped, context, start_owned},
};
use crate::settings::model::{Backdrop, LiveComputeTarget, LocalComputeTarget};
use glam::Vec3;
use pleochroma::{
    geometry::{GpuFacetPlane, cuts::StandardGemCuts},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, DEFAULT_FOV_DEG, LightingPreset, camera::FACE_UP_PITCH, metered_exposure},
    },
    render_setup::encode_preview_png,
    renderer::{
        engine::{EngineSpec, RayOptions, RenderEngine},
        env_map::EnvironmentMap,
        gpu::GpuContext,
    },
};
use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    io::Write as _,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc::channel},
};

const SIDE: u32 = 96;
const PATH_SAMPLES: u32 = 16;
const RAY_ABSOLUTE_TAPS: u8 = 4;
const BOUNCES: u32 = 8;
const DISTANCE: f32 = 5.0;
const EXPOSURE_COMPENSATION: f32 = 1.0;
const SURFACE_GLARE: f32 = 1.0;
const DESKTOP_FOV: f32 = 42.0;
const H2_FOV: f32 = 18.0;
const LIGHT_YAW: f32 = 0.85;
const LIGHT_PITCH: f32 = 0.95;
const HEAD_SHADOW: f32 = 16.0;
const HDR_YAW: f32 = 0.23;
const HDR_SIZE: (usize, usize) = (16, 8);

#[derive(Clone, Copy)]
struct Pose {
    name: &'static str,
    yaw: f32,
    tilt: f32,
}

impl Pose {
    const fn pitch(self) -> f32 {
        FACE_UP_PITCH - self.tilt.to_radians()
    }

    fn camera(self, fov: f32) -> Camera {
        Camera::new(self.yaw, self.pitch(), DISTANCE, fov).expect("a fixed orbit camera")
    }

    // Independent of the renderer's camera basis and viewer-light transformation.
    fn viewer_axis(self) -> Vec3 {
        let (sin_pitch, cos_pitch) = self.pitch().sin_cos();
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        Vec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw)
    }
}

const WARM: Pose = Pose { name: "warm", yaw: 0.12, tilt: 23.0 };
const TOP: Pose = Pose { name: "table-up", yaw: 0.0, tilt: 0.0 };
const TILTED: Pose = Pose { name: "tilt-40", yaw: 0.0, tilt: 40.0 };
const TURNED_AGAIN: Pose = Pose { name: "second-orbit", yaw: 0.35, tilt: 55.0 };

#[derive(Clone, Copy)]
enum Light {
    Grading,
    Contrast,
    Tent,
    Hdr,
}

impl Light {
    const fn name(self) -> &'static str {
        match self {
            Self::Grading => "grading",
            Self::Contrast => "contrast",
            Self::Tent => "light-tent",
            Self::Hdr => "hdr-fixed",
        }
    }

    const fn preset(self) -> LightingPreset {
        match self {
            Self::Grading | Self::Hdr => LightingPreset::IsoHemisphere,
            Self::Contrast => LightingPreset::Aset,
            Self::Tent => LightingPreset::LightTent,
        }
    }

    const fn viewer_relative(self) -> bool {
        matches!(self, Self::Grading | Self::Contrast)
    }

    fn axis(self, pose: Pose) -> Vec3 {
        if self.viewer_relative() { pose.viewer_axis() } else { Vec3::Y }
    }

    fn effective_exposure(self) -> f32 {
        if matches!(self, Self::Hdr) {
            EXPOSURE_COMPENSATION
        } else {
            metered_exposure(EXPOSURE_COMPENSATION, self.preset(), LIGHT_YAW, LIGHT_PITCH)
        }
    }
}

const LIGHTS: [Light; 4] = [Light::Grading, Light::Contrast, Light::Tent, Light::Hdr];

struct Stone {
    planes: Arc<Vec<GpuFacetPlane>>,
    material: GemMaterial,
    map: Arc<EnvironmentMap>,
}

impl Stone {
    fn new() -> Self {
        // The renderer's tilt fixture with a single side slice on a round brilliant.
        let mut planes = StandardGemCuts::standard_round_brilliant();
        planes.push(
            GpuFacetPlane::try_new(Vec3::new(0.8, 0.6, 0.0), -0.75)
                .expect("the side slice has a finite unit normal and offset"),
        );
        let (width, height) = HDR_SIZE;
        let pixels = (0..width * height)
            .map(|pixel| {
                let (x, y) = (pixel % width, pixel / width);
                if (2..5).contains(&x) && (1..4).contains(&y) {
                    [4.0, 0.65, 0.14]
                } else if (10..14).contains(&x) && (3..7).contains(&y) {
                    [0.2, 0.48, 1.8]
                } else {
                    [0.10, 0.12, 0.18]
                }
            })
            .collect();
        Self {
            planes: Arc::new(planes),
            material: GemMaterial::new_custom("tilt fixture glass", 1.76, 0.0, 0.0, [0.0; 3]),
            map: Arc::new(EnvironmentMap::from_rgb(width, height, pixels).expect("finite HDR fixture")),
        }
    }
}

#[derive(Clone, Copy)]
struct Route {
    name: &'static str,
    target: LocalComputeTarget,
}

const ROUTES: [Route; 2] = [
    Route { name: "cpu", target: LocalComputeTarget::Cpu },
    Route { name: "gpu", target: LocalComputeTarget::Gpu },
];

struct CaptureAdapter {
    name: String,
    backend: String,
    kind: String,
    driver: String,
    driver_info: String,
    vendor_id: u32,
    device_id: u32,
}

impl CaptureAdapter {
    fn acquire() -> Result<Self, String> {
        let context = GpuContext::acquire().map_err(|why| format!("physical GPU required: {why}"))?;
        let info = context.adapter.get_info();
        drop(context);
        // Use the exposed adapter information without adding a direct wgpu dependency.
        let kind = format!("{:?}", info.device_type);
        if info.name.trim().is_empty() || !physical_adapter_kind(&kind) {
            return Err(format!("physical GPU required, got {kind} {:?}", info.name));
        }
        Ok(Self {
            name: info.name,
            backend: format!("{:?}", info.backend),
            kind,
            driver: info.driver,
            driver_info: info.driver_info,
            vendor_id: info.vendor,
            device_id: info.device,
        })
    }

    fn label(&self, engine: RenderEngine) -> String {
        // Match gpu/frame/renderer.rs and gpu/whitted/pipeline.rs exactly. A label for the
        // other engine or backend cannot certify this pass.
        let qualifier = if engine == RenderEngine::RayTraced { "; Ray-Traced" } else { "" };
        format!("{} ({}{qualifier})", self.name, self.backend)
    }

    fn receipt(&self) -> Value {
        json!({
            "name": self.name, "backend": self.backend, "physical_kind": self.kind,
            "driver": self.driver, "driver_info": self.driver_info, "vendor_id": self.vendor_id,
            "device_id": self.device_id,
        })
    }
}

fn physical_adapter_kind(kind: &str) -> bool {
    matches!(kind, "IntegratedGpu" | "DiscreteGpu")
}

fn matches_adapter_label(expected: &str, observed: Option<&str>) -> bool {
    observed == Some(expected)
}

struct Passes {
    records: Vec<PassRecord>,
    route: &'static str,
    adapter: Option<String>,
    fallback: bool,
    cancelled: bool,
    reason: Option<String>,
    scene: u64,
}

struct Session {
    ctx: Arc<Mutex<RenderContext>>,
    stepped: OwnedStepped<Passes>,
    display: HeldDisplay,
    route: Route,
    generation: Option<u64>,
    expected_adapter: Option<String>,
    adapter: Option<String>,
    samples: u32,
}

impl Session {
    fn new(stone: &Stone, spec: EngineSpec, route: Route, device: &CaptureAdapter) -> Self {
        let expected_adapter =
            (route.target == LocalComputeTarget::Gpu).then(|| device.label(spec.engine));
        let ctx = context(DISTANCE, route.target);
        let samples = spec.target_samples(PATH_SAMPLES);
        let wake = {
            let mut cfg = RenderContext::lock(&ctx);
            assert!(cfg.claim_active_planes(Arc::clone(&stone.planes), None, PlanesOwner::Builtin));
            cfg.material_name.clone_from(&stone.material.name);
            cfg.material_override = Some(stone.material.clone());
            cfg.width = SIDE;
            cfg.height = SIDE;
            cfg.target_samples = PATH_SAMPLES;
            cfg.engine = spec;
            cfg.max_bounces = BOUNCES;
            cfg.exposure = EXPOSURE_COMPENSATION;
            cfg.surface_glare = SURFACE_GLARE;
            cfg.tray_reflection = 0.0;
            cfg.switches.stone_shadow = false;
            cfg.light_yaw = LIGHT_YAW;
            cfg.light_pitch = LIGHT_PITCH;
            cfg.head_shadow_deg = HEAD_SHADOW;
            cfg.backdrop = Backdrop::AsLit;
            cfg.switches.denoise_enabled = false;
            cfg.switches.girdle_frosted = false;
            cfg.live_compute_target = LiveComputeTarget::LocalOnly;
            cfg.follows.hdr_follows_camera = false;
            cfg.hdr_yaw = HDR_YAW;
            Arc::clone(&cfg.wake)
        };
        let (handoff, ready) = channel();
        let stepped = start_owned(
            &ctx,
            move |live| {
                let (handle, display) = DisplayHandle::held(wake);
                live.display = handle;
                assert!(handoff.send(display).is_ok(), "the capture takes the display handle");
            },
            |live| {
                let records = std::mem::take(&mut live.tracer.passes);
                let observation = live.tracer.engine_cache.benchmark_observation();
                Passes {
                    records,
                    route: observation.route,
                    adapter: observation.adapter_label.clone(),
                    fallback: observation.fallback,
                    cancelled: observation.cancelled,
                    reason: observation.reason.clone(),
                    scene: RenderContext::lock_for_loop(&live.ctx).scene_generation(),
                }
            },
            |live| {
                let tracer = &mut live.tracer;
                tracer.gpu_backend.drain_background_preparation(&mut tracer.hybrid_pacing);
                tracer.engine_cache.drain_background_preparation();
            },
        );
        let display = ready.recv_timeout(HANG).expect("the live loop acquired a display");
        Self {
            ctx, stepped, display, route, generation: None, expected_adapter, adapter: None, samples,
        }
    }

    fn render(&mut self, stone: &Stone, light: Light, pose: Pose) -> Picture {
        let scene = {
            let mut cfg = RenderContext::lock(&self.ctx);
            cfg.yaw = pose.yaw;
            cfg.pitch = pose.pitch();
            cfg.lighting_preset = light.preset();
            cfg.env_map = matches!(light, Light::Hdr).then(|| Arc::clone(&stone.map));
            assert_eq!(cfg.effective_exposure().to_bits(), light.effective_exposure().to_bits());
            assert_eq!(cfg.effective_backdrop().to_bits(), 0.0_f32.to_bits());
            cfg.dirty = true;
            cfg.scene_generation()
        };
        assert_ne!(self.generation, Some(scene), "each requested view needs a new scene");
        assert!(self.display.next().is_none(), "an old display work item is still queued");
        self.generation = Some(scene);

        let expected = light.axis(pose);
        let mut passes = 0;
        let mut observed = None;
        for _ in 0..(self.samples + 8) {
            let report = self.stepped.run();
            if let Some(last) = report.records.last() {
                self.check_passes(&report, scene, expected);
                observed = Some((report.route, last.sky_axis, last.view_sky_axis));
                passes += report.records.len();
            }
            if let Some(work) = self.display.next() {
                let flags = work.flags();
                assert_eq!(work.scene_generation(), scene, "display queued a stale frame");
                if !flags.converged {
                    work.settle(Delivery::Shown);
                    continue;
                }
                let (observed_route, axis, view_axis) =
                    observed.expect("a matching traced pass must precede convergence");
                assert!(!flags.camera_moving && !flags.phase.is_preview());
                assert_eq!((work.samples(), flags.samples, flags.target_samples),
                    (self.samples, self.samples, self.samples));
                let sum = work.sum().to_vec();
                reference::validate_picture(&sum);
                work.settle(Delivery::Shown);
                return Picture {
                    sum, scene, samples: self.samples, passes, axis, view_axis, observed_route,
                    adapter: self.adapter.clone(),
                };
            }
        }
        panic!("no converged display work for {} {}. Messages: {:?}",
            light.name(), pose.name, self.stepped.pushed());
    }

    fn check_passes(&mut self, report: &Passes, scene: u64, expected: Vec3) {
        assert_eq!(report.scene, scene, "a trace ran for a different scene");
        assert!(
            report.route == self.route.name && !report.fallback && !report.cancelled,
            "{} requested, {} observed, fallback={}, cancelled={}: {:?}",
            self.route.name, report.route, report.fallback, report.cancelled, report.reason
        );
        if let Some(expected) = &self.expected_adapter {
            assert!(
                matches_adapter_label(expected, report.adapter.as_deref()),
                "the physical GPU pass expected {expected:?}, measured {:?}",
                report.adapter
            );
        }
        self.adapter.clone_from(&report.adapter);
        for pass in &report.records {
            assert!(axis_matches(pass.sky_axis, expected), "engine axis {:?}, wanted {expected}", pass.sky_axis);
            assert!(axis_matches(pass.view_sky_axis, expected), "view axis {:?}, wanted {expected}", pass.view_sky_axis);
            assert!(!pass.relit, "the capture must trace its samples");
        }
    }
}

fn axis_matches(actual: Vec3, expected: Vec3) -> bool {
    actual.is_finite() && (actual - expected).length() < 1e-6
}

struct Picture {
    sum: Vec<Vec3>,
    scene: u64,
    samples: u32,
    passes: usize,
    axis: Vec3,
    view_axis: Vec3,
    observed_route: &'static str,
    adapter: Option<String>,
}

struct FileSet {
    dir: PathBuf,
    frames: Vec<Value>,
    estimator_controls: Vec<Value>,
}

fn capture_parent() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("the app belongs to the checkout")
        .canonicalize()
        .expect("the workspace is available")
        .join("target")
        .join("viewer-lighting-verification")
}

impl FileSet {
    fn new() -> Self {
        let parent = capture_parent();
        let target = parent.parent().expect("target directory");
        for dir in [target, &parent] {
            match fs::create_dir(dir) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("could not reserve the verification parent: {error}"),
            }
            assert_eq!(dir.canonicalize().expect("the parent exists"), *dir, "no redirected outputs");
        }
        let dir = tempfile::Builder::new()
            .prefix("run-")
            .tempdir_in(parent)
            .expect("a fresh private verification directory")
            .keep();
        Self::at(dir)
    }

    const fn at(dir: PathBuf) -> Self {
        Self { dir, frames: Vec::new(), estimator_controls: Vec::new() }
    }

    fn png(&mut self, stem: &str, sum: &[Vec3], samples: u32, mut evidence: Value) {
        let name = format!("{stem}.png");
        let png = encode_preview_png(SIDE, SIDE, sum, samples).expect("a complete sRGB PNG");
        self.write(&name, &png);
        evidence["png"] = json!(name);
        evidence["samples"] = json!(samples);
        self.frames.push(evidence);
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        OpenOptions::new().write(true).create_new(true).open(self.dir.join(name))
            .and_then(|mut file| file.write_all(bytes))
            .expect("write one new verification file");
    }

    fn finish(self, device: &CaptureAdapter) {
        let metadata = json!({
            "result": "pass",
            "physical_gpu": device.receipt(),
            "source": "headless desktop live loop, committed display cycles with production sRGB tone mapping",
            "width": SIDE, "height": SIDE, "exposure_compensation": EXPOSURE_COMPENSATION,
            "backdrop": "As Lit", "tray_radiance": 0.0, "tray_reflection": 0.0, "stone_shadow": false,
            "surface_glare": SURFACE_GLARE, "denoise": false, "frosted_girdle": false,
            "sample_start": 0, "max_bounces": BOUNCES, "head_shadow_deg": HEAD_SHADOW,
            "light_yaw_rad": LIGHT_YAW, "light_pitch_rad": LIGHT_PITCH,
            "distance": DISTANCE, "desktop_fov_deg": DESKTOP_FOV, "h2_reference_fov_deg": H2_FOV,
            "fixture": "H2 V-H5: round brilliant plus (0.8, 0.6, 0, -0.75), isotropic RI 1.76",
            "hdr": { "width": HDR_SIZE.0, "height": HDR_SIZE.1, "yaw_rad": HDR_YAW, "follows_camera": false },
            "unverified": ["window compositor and UI cards", "other devices and platforms",
                "remote and hybrid rendering", "alternate GPU pipelines"],
            "app_path_estimator": pleochroma::optics::raytracer::Estimator::APP_DEFAULT.cli_word(),
            "estimator_controls": self.estimator_controls,
            "frames": self.frames,
        });
        self.write("candidate-receipt.json", &serde_json::to_vec_pretty(&metadata).expect("valid receipt"));
    }
}

const fn engine_spec(engine: RenderEngine) -> EngineSpec {
    EngineSpec { engine, ray: RayOptions { aa_taps: RAY_ABSOLUTE_TAPS, fire: false } }
}

fn capture_engine(
    stone: &Stone, files: &mut FileSet, spec: EngineSpec, route: Route, device: &CaptureAdapter,
    legacy: &process::LegacyControls,
) {
    let mut session = Session::new(stone, spec, route, device);
    for light in LIGHTS {
        let warm = session.render(stone, light, WARM);
        let warm_scene = warm.scene;
        if let Some(branching) = legacy.for_light(light).filter(|_| !spec.is_ray()) {
            let correct = reference::warm(stone, spec, light);
            let comparison = reference::check_warm(light, &warm.sum, &correct, branching);
            files.estimator_controls.push(json!({
                "light": light.name(), "pose": WARM.name, "scene": warm_scene,
                "observed_route": warm.observed_route, "estimator": reference::estimator(spec, light),
                "comparison": comparison,
            }));
        }
        let mut earlier: Option<(Pose, Vec<Vec3>)> = None;
        for pose in [TOP, TILTED, TURNED_AGAIN] {
            let picture = session.render(stone, light, pose);
            let name = format!("{}-{}-{}-{}", spec.engine.label(), route.name, light.name(), pose.name);
            let comparison = reference::check(
                stone, spec, light, pose, earlier.as_ref().map(|(previous, _)| *previous), &picture.sum,
            );
            let changed_pixels = earlier.as_ref()
                .map(|(_, sum)| reference::require_camera_change(sum, &picture.sum));
            files.png(&name, &picture.sum, picture.samples, json!({
                "kind": "desktop", "engine": spec.engine.label(), "requested_route": route.name,
                "observed_route": picture.observed_route, "adapter": picture.adapter,
                "light": light.name(), "pose": pose.name, "effective_exposure": light.effective_exposure(),
                "estimator": reference::estimator(spec, light),
                "yaw_rad": pose.yaw, "tilt_deg": pose.tilt, "fov_deg": DESKTOP_FOV,
                "engine_sky_axis": picture.axis.to_array(), "view_sky_axis": picture.view_axis.to_array(),
                "warm_scene": warm_scene, "scene": picture.scene, "traced_passes": picture.passes,
                "changed_pixels_from_previous_pose": changed_pixels, "comparison": comparison,
            }));
            earlier = Some((pose, picture.sum));
        }
    }
    session.stepped.finish();
}

#[test]
#[ignore = "writes private opt-in capture evidence; requires a working GPU adapter"]
fn capture_the_integrated_viewer_lighting() -> Result<(), String> {
    process::capture()
}

fn capture_app(mut files: FileSet, legacy: &process::LegacyControls) -> Result<(), String> {
    assert_desktop_framing();
    let device = CaptureAdapter::acquire()?;
    let stone = Stone::new();
    for engine in [RenderEngine::PathTraced, RenderEngine::RayTraced] {
        let spec = engine_spec(engine);
        reference::capture_h2(&stone, &mut files, spec);
        for route in ROUTES {
            capture_engine(&stone, &mut files, spec, route, &device, legacy);
        }
    }
    files.finish(&device);
    Ok(())
}

#[test]
fn the_desktop_fov_matches_the_same_pose_reference() {
    assert_desktop_framing();
}

fn assert_desktop_framing() {
    assert_eq!(DEFAULT_FOV_DEG.to_bits(), DESKTOP_FOV.to_bits(),
        "the live camera and the same-pose reference must use the same documented field of view");
}

#[test]
fn the_gpu_route_requires_the_recorded_hardware_adapter() {
    assert!(physical_adapter_kind("IntegratedGpu"));
    assert!(physical_adapter_kind("DiscreteGpu"));
    for kind in ["Cpu", "VirtualGpu", "Other", ""] {
        assert!(!physical_adapter_kind(kind), "{kind:?}");
    }
    let adapter = CaptureAdapter {
        name: "Laptop Device".into(),
        backend: "Dx12".into(),
        kind: "DiscreteGpu".into(),
        driver: "Example Driver".into(),
        driver_info: "Example Version".into(),
        vendor_id: 0x1234,
        device_id: 0x5678,
    };
    let path_label = adapter.label(RenderEngine::PathTraced);
    let ray_label = adapter.label(RenderEngine::RayTraced);
    assert!(matches_adapter_label(&path_label, Some("Laptop Device (Dx12)")));
    assert!(matches_adapter_label(&ray_label, Some("Laptop Device (Dx12; Ray-Traced)")));
    for wrong in [
        None, Some(""), Some("llvmpipe (Vulkan)"), Some("SwiftShader Device (Vulkan)"),
        Some("Laptop Device (Vulkan)"), Some("Laptop Device (Dx12) (Dx12)"),
        Some(ray_label.as_str()),
    ] {
        assert!(!matches_adapter_label(&path_label, wrong), "{wrong:?}");
    }
    assert!(!matches_adapter_label(&ray_label, Some(path_label.as_str())));
}

#[test]
fn the_view_axis_rejects_an_earlier_or_unturned_picture() {
    let axis = Light::Grading.axis(TURNED_AGAIN);
    assert!(axis_matches(axis, TURNED_AGAIN.viewer_axis()));
    assert!(!axis_matches(Light::Grading.axis(TILTED), axis));
    assert!(!axis_matches(Vec3::Y, axis));
    assert!(!axis_matches(Vec3::NAN, axis));
    for fixed in [Light::Tent, Light::Hdr] {
        assert!(axis_matches(fixed.axis(TURNED_AGAIN), Vec3::Y));
    }
}
