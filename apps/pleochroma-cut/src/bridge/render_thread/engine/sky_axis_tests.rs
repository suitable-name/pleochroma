//! The Ray-Traced engine's kept preparation follows the axis of the frame's lighting.

use super::{
    BackendFrame, EngineAccumulator, EnginePass, FrameOutputs, HybridPacing, ViewportGpu,
    accumulate_engine_samples,
};
use crate::{
    bridge::render_thread::{RenderContext, context::snapshot_frame_inputs, pass_end::PassEnd},
    settings::model::LocalComputeTarget,
};
use glam::Vec3;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, DEFAULT_FOV_DEG, EnvironmentSource, LightingPreset, surface::SurfaceScene,
        },
    },
    renderer::engine::{EngineSpec, RenderEngine},
};
use std::sync::{Arc, Mutex, atomic::AtomicBool};

/// The picture edge in pixels.
const EDGE: u32 = 16;

/// The camera, the turned lighting and the scene generation of one frame.
struct View {
    yaw: f32,
    pitch: f32,
    distance: f32,
    camera: Camera,
    environment: EnvironmentSource<'static>,
    /// The same lighting fixed to the stone.
    fixed: EnvironmentSource<'static>,
    generation: u64,
}

/// The view after `edit`, read from the context as the live loop reads it.
fn view_after(ctx: &Arc<Mutex<RenderContext>>, edit: impl FnOnce(&mut RenderContext)) -> View {
    edit(&mut RenderContext::lock(ctx));
    let inp = snapshot_frame_inputs(ctx);
    let camera = Camera::new(inp.yaw, inp.pitch, inp.distance, DEFAULT_FOV_DEG)
        .expect("a valid pose")
        .with_roll(inp.camera_roll)
        .with_pan(inp.camera_pan);
    let fixed = inp
        .lighting_preset
        .studio(inp.exposure, inp.light_yaw, inp.light_pitch)
        .with_backdrop(inp.backdrop)
        .with_surface_glare(inp.surface_glare)
        .with_head_shadow(inp.head_shadow_deg);
    let environment = fixed.for_viewer(camera.forward);
    View {
        yaw: inp.yaw,
        pitch: inp.pitch,
        distance: inp.distance,
        camera,
        environment,
        fixed,
        generation: inp.scene_generation,
    }
}

/// One Ray-Traced CPU pass of `view` through `cache`, into a zeroed picture.
fn draw(cache: &mut EngineAccumulator, gpu: &mut ViewportGpu, view: &View) -> Vec<Vec3> {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let frame = BackendFrame {
        width: EDGE,
        height: EDGE,
        yaw: view.yaw,
        pitch: view.pitch,
        distance: view.distance,
        camera: &view.camera,
        planes: &planes,
        tools: &[],
        fluorescence: Fluorescence::none(),
        facet_finishes: &[],
        surface: SurfaceScene::IDEAL,
        ray_surface_words: &[],
        material: &material,
        max_bounces: 4,
        environment: view.environment,
        spp: 1,
        sample_offset: 0,
        scene_generation: None,
    };
    let pixels = (EDGE * EDGE) as usize;
    let mut accum = vec![Vec3::ZERO; pixels];
    let mut depth = vec![0.0; pixels];
    let mut normal = vec![Vec3::ZERO; pixels];
    let mut facet_id = vec![0; pixels];
    let done = accumulate_engine_samples(
        cache,
        EnginePass {
            engine: EngineSpec {
                engine: RenderEngine::RayTraced,
                ..EngineSpec::default()
            },
            generation: view.generation,
            shared_hdr: None,
            compute: LocalComputeTarget::Cpu,
            cancel: &AtomicBool::new(false),
        },
        gpu,
        &frame,
        &mut FrameOutputs {
            accum: &mut accum,
            depth: &mut depth,
            normal: &mut normal,
            facet_id: &mut facet_id,
        },
        &mut HybridPacing::new(),
    );
    assert_eq!(done, PassEnd::Done(()));
    accum
}

/// The axis of the preparation `cache` holds.
fn kept_axis(cache: &EngineAccumulator) -> Vec3 {
    cache.prep.as_ref().expect("a preparation").prep.sky_axis()
}

/// The direction to the eye of the orbit camera of `view`, `(cos p sin y, sin p, cos p cos y)`.
fn eye(view: &View) -> Vec3 {
    Vec3::new(
        view.pitch.cos() * view.yaw.sin(),
        view.pitch.sin(),
        view.pitch.cos() * view.yaw.cos(),
    )
}

/// A kept preparation is built again when the camera turns under the Grading tray: the
/// prepared axis is the direction to the eye and the picture is that of a fresh engine. It
/// follows the axis itself, not only the scene generation; a pan and a roll keep the axis, the
/// Light Tent keeps `+Y`. Fails when the preparation of an older axis draws a frame.
#[test]
fn a_turned_camera_prepares_again() {
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let mut gpu = ViewportGpu::without_card();
    let mut cache = EngineAccumulator::default();
    let tilted = |degrees: f32| std::f32::consts::FRAC_PI_2 - degrees.to_radians();

    let first = view_after(&ctx, |held| {
        held.lighting_preset = LightingPreset::IsoHemisphere;
        (held.yaw, held.pitch) = (0.35, tilted(30.0));
    });
    let _ = draw(&mut cache, &mut gpu, &first);
    assert!((kept_axis(&cache) - eye(&first)).length() < 1e-6);

    let turned = view_after(&ctx, |held| held.pitch = tilted(40.0));
    assert_ne!(
        turned.generation, first.generation,
        "test premise: a new scene"
    );
    let picture = draw(&mut cache, &mut gpu, &turned);
    assert!((kept_axis(&cache) - eye(&turned)).length() < 1e-6);
    let fresh = draw(&mut EngineAccumulator::default(), &mut gpu, &turned);
    assert_eq!(picture, fresh);
    let fixed = View {
        environment: turned.fixed,
        ..turned
    };
    assert_ne!(
        draw(&mut EngineAccumulator::default(), &mut gpu, &fixed),
        fresh,
        "control: the light fixed to the stone draws another picture"
    );

    // The same generation with a camera that looks elsewhere: the axis alone decides.
    let elsewhere = View {
        generation: turned.generation,
        ..view_after(&ctx, |held| held.pitch = tilted(55.0))
    };
    let picture = draw(&mut cache, &mut gpu, &elsewhere);
    assert!((kept_axis(&cache) - eye(&elsewhere)).length() < 1e-6);
    assert_eq!(
        picture,
        draw(&mut EngineAccumulator::default(), &mut gpu, &elsewhere)
    );

    let framed = view_after(&ctx, |held| {
        held.camera_pan = [0.4, -0.3];
        held.camera_roll = 0.7;
    });
    let _ = draw(&mut cache, &mut gpu, &framed);
    assert!((kept_axis(&cache) - eye(&framed)).length() < 1e-6);

    let tent = view_after(&ctx, |held| {
        held.lighting_preset = LightingPreset::LightTent;
        held.dirty = true;
    });
    let _ = draw(&mut cache, &mut gpu, &tent);
    assert_eq!(kept_axis(&cache), Vec3::Y);
}
