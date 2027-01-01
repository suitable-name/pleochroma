//! The frame of a render as each engine sees it: the camera, the frame scene, the GPU scene and
//! the Ray-Traced engine's preparation and upload.

use crate::bridge::export_thread::{
    scene_snapshot::SceneSnapshot, worker::export_ray::RayTrace,
};
use pleochroma::{
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, CameraError, DEFAULT_FOV_DEG, EnvironmentSource},
    },
    renderer::{frame_scene::FrameScene, gpu_backend::GpuSceneRef, whitted::WhittedPrep},
    simd::PlanesSoA32,
};
use std::sync::atomic::{AtomicBool, Ordering};

/// The frame of `scene` seen through `camera` at `width x height`, with `material` as the
/// stone's material and `environment` as its lighting.
pub(super) fn frame_scene_of<'a>(
    scene: &'a SceneSnapshot,
    camera: &'a Camera,
    (width, height): (u32, u32),
    material: &'a GemMaterial,
    environment: EnvironmentSource<'a>,
) -> FrameScene<'a> {
    FrameScene {
        camera,
        width,
        height,
        planes: &scene.active_planes,
        facet_finishes: &scene.facet_finishes,
        material,
        max_bounces: scene.max_bounces,
        environment,
    }
}

/// The camera of `scene` at the pose `(yaw, pitch)`, with the scene's distance, roll and pan.
///
/// # Errors
///
/// [`CameraError`] when the pose or the scene's distance does not make a camera.
pub(super) fn camera_of(
    scene: &SceneSnapshot,
    (yaw, pitch): (f32, f32),
) -> Result<Camera, CameraError> {
    Ok(Camera::new(yaw, pitch, scene.distance, DEFAULT_FOV_DEG)?
        .with_roll(scene.camera_roll)
        .with_pan(scene.camera_pan))
}

/// The GPU's view of the frame of `scene`: [`frame_scene_of`]'s fields, with no estimator
/// override.
pub(super) fn gpu_scene_of<'a>(
    scene: &'a SceneSnapshot,
    camera: &'a Camera,
    (width, height): (u32, u32),
    material: &'a GemMaterial,
    environment: EnvironmentSource<'a>,
) -> GpuSceneRef<'a> {
    GpuSceneRef {
        interior_extent: None,
        camera,
        width,
        height,
        planes: &scene.active_planes,
        facet_finishes: &scene.facet_finishes,
        material,
        max_bounces: scene.max_bounces,
        environment,
        estimator: None,
    }
}

/// Uploads the ray frame to the Whitted GPU backend, when both the backend and the preparation
/// exist. A decline or a cancel means `None`: this frame renders on the CPU, and the next frame
/// may use the backend again.
pub(super) fn upload_ray_frame(
    ray_gpu: Option<&pleochroma::renderer::gpu_backend::whitted::WhittedGpuBackend>,
    prep: Option<&WhittedPrep<'_>>,
    frame: &FrameScene<'_>,
    scene: &SceneSnapshot,
    cancel: &AtomicBool,
) -> Option<pleochroma::renderer::gpu_backend::whitted::WhittedGpuPrepared> {
    ray_gpu.zip(prep).and_then(|(gpu, prep)| {
        gpu.prepare_cancellable(frame, &scene.tools, prep, &|| {
            cancel.load(Ordering::Acquire)
        })
        .ok()
    })
}

/// The finish list of the Ray-Traced frame of `scene`.
///
/// It is the scene's own list with every ground surface word of `surface` folded in as a frosted
/// facet, which is how that engine reads a ground facet; borrowed, and free, unless a ground word
/// is missing from the scene's own list.
pub(super) fn ray_finishes_of<'a>(
    scene: &'a SceneSnapshot,
    surface: pleochroma::optics::raytracer::surface::SurfaceScene<'_>,
) -> std::borrow::Cow<'a, [pleochroma::optics::raytracer::FacetFinish]> {
    pleochroma::optics::raytracer::surface::merged_facet_finishes(
        &scene.facet_finishes,
        surface.facet_surfaces,
    )
}

/// [`frame_scene_of`] for the Ray-Traced engine: the scene's own material, and `finishes` (from
/// [`ray_finishes_of`]) as the finish list.
pub(super) fn ray_frame_of<'a>(
    scene: &'a SceneSnapshot,
    camera: &'a Camera,
    size: (u32, u32),
    environment: EnvironmentSource<'a>,
    finishes: &'a [pleochroma::optics::raytracer::FacetFinish],
) -> FrameScene<'a> {
    FrameScene {
        facet_finishes: finishes,
        ..frame_scene_of(scene, camera, size, &scene.material, environment)
    }
}

/// The frame `prep` and `soa` were made from, with both; `None` for every engine but
/// Ray-Traced.
pub(super) fn ray_trace_of<'a>(
    frame: &'a FrameScene<'a>,
    prep: Option<&'a WhittedPrep<'a>>,
    soa: Option<&'a PlanesSoA32>,
) -> Option<RayTrace<'a>> {
    prep.zip(soa)
        .map(|(prep, soa)| RayTrace { frame, prep, soa })
}

/// The Whitted preparation of `frame` when `scene` renders with the ray engine, `None` for every
/// other engine, or the reason the ray engine declines the scene.
pub(super) fn whitted_prep_of<'a>(
    scene: &SceneSnapshot,
    frame: &FrameScene<'a>,
) -> Result<Option<WhittedPrep<'a>>, String> {
    if !scene.engine.is_ray() {
        return Ok(None);
    }
    WhittedPrep::new(frame, &scene.fluorescence, scene.engine.ray)
        .map(Some)
        .map_err(|reason| reason.to_string())
}
