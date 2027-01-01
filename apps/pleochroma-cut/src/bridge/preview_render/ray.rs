//! Opt-in deterministic preview at the same pose and studio rig as catalogue previews.
use super::{
    Camera, PREVIEW_YAW, PoseScene, PreviewJob, PreviewOptics, PreviewView, SceneSnapshot,
    StopCheck, pose_scene_of, scene_camera, studio_scene, tonemap_to_rgba,
};
use crate::gui::background::run_parts;
use glam::Vec3;
use pleochroma::{
    color::ColorSpace,
    geometry::tool::PreparedTools,
    optics::raytracer::{CameraError, FacetFinish, build_plane_soa},
    render_setup::encode_png_with_icc,
    renderer::{
        cpu_frame::scatter_interleaved,
        engine::RayOptions,
        frame_scene::{FrameScene, SampleRange},
        whitted::{
            WhittedDecline, WhittedPrep, merged_finishes, whitted_pixels_interleaved_prepared,
        },
    },
    simd::PlanesSoA32,
};
use pleochroma_editor::compare_view::session::{Renderer, picture_unavailable_text};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Why [`render_rgba_at_pose_ray`] drew nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RayPoseError {
    /// The pose's angles or distance do not make a camera.
    Camera(CameraError),
    /// The Ray-Traced engine declines the scene.
    Declined(WhittedDecline),
    /// The caller raised its cancel flag before the picture was whole.
    Cancelled,
}

impl std::fmt::Display for RayPoseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // The camera error is only a clause; a refusal of the engine is a whole sentence.
            Self::Camera(error) => f.write_str(&picture_unavailable_text(
                Renderer::Ray,
                &format!("the camera is not valid: {error}"),
            )),
            Self::Declined(decline) => std::fmt::Display::fmt(decline, f),
            Self::Cancelled => f.write_str("the render was cancelled"),
        }
    }
}

impl std::error::Error for RayPoseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Camera(error) => Some(error),
            Self::Declined(decline) => Some(decline),
            Self::Cancelled => None,
        }
    }
}

impl From<CameraError> for RayPoseError {
    fn from(error: CameraError) -> Self {
        Self::Camera(error)
    }
}

impl From<WhittedDecline> for RayPoseError {
    fn from(decline: WhittedDecline) -> Self {
        Self::Declined(decline)
    }
}

/// Draws `stone` with the Ray-Traced engine at `camera_pose`, on the backdrop of `optics`.
/// `stop` is asked between two slices of [`RAY_SLICE_PIXELS`] pixels.
///
/// The slices are shared out over `threads` threads; the picture is the same for any number.
///
/// # Errors
/// Returns [`RayPoseError::Declined`] for a renderer refusal instead of substituting a different
/// renderer, [`RayPoseError::Camera`] for a pose that makes no camera, and
/// [`RayPoseError::Cancelled`] when `stop` said `true`.
pub fn render_rgba_at_pose_ray(
    stone: &PoseScene<'_>,
    camera_pose: (f32, f32, f32, f32),
    size: (u32, u32),
    (ray, max_bounces): (RayOptions, u32),
    optics: PreviewOptics,
    (threads, stop): (usize, StopCheck<'_>),
) -> Result<Vec<u8>, RayPoseError> {
    let (width, height) = size;
    if width == 0 || height == 0 {
        return Ok(Vec::new());
    }
    let scene = studio_scene(stone, camera_pose, max_bounces, optics);
    let camera = scene_camera(&scene)?;
    // Ground surface words render as frosted facets, as in the live Ray-Traced view; the
    // rest of the effects is what that view leaves out and its notice names.
    let words = scene.facet_surfaces();
    let plain = frame_scene(&scene, &camera, size, &scene.facet_finishes);
    let finishes = merged_finishes(&plain, &scene.surface_scene(&words)).into_owned();
    let frame = frame_scene(&scene, &camera, size, &finishes);
    let prep = WhittedPrep::new(&frame, &scene.fluorescence, ray)?;
    let soa = build_plane_soa(&scene.active_planes);
    let tools = PreparedTools::new(&scene.tools);
    let Some(sums) = trace_slices(&frame, &tools, &soa, &prep, (threads, stop)) else {
        return Err(RayPoseError::Cancelled);
    };
    Ok(tonemap_to_rgba(&sums, 1.0 / f32::from(prep.taps)))
}

/// The pixel sums of a picture, traced on `threads` threads; `None` when `stop` ended the trace.
fn trace_slices(
    frame: &FrameScene<'_>,
    tools: &PreparedTools,
    soa: &PlanesSoA32,
    prep: &WhittedPrep<'_>,
    (threads, stop): (usize, StopCheck<'_>),
) -> Option<Vec<Vec3>> {
    let pixels = frame.width as usize * frame.height as usize;
    // Interleaved slices give the same sums bit for bit as one whole partition.
    let slices = u32::try_from(pixels.div_ceil(RAY_SLICE_PIXELS)).unwrap_or(u32::MAX);
    let samples = SampleRange::new(0, u32::from(prep.taps));
    let next = AtomicU32::new(0);
    let lanes = threads.min(slices as usize).max(1);
    let parts = run_parts("preview-ray-slices", lanes, |_| {
        let mut traced = Vec::new();
        loop {
            let first = next.fetch_add(1, Ordering::Relaxed);
            // `stop` is asked once per slice, never by a thread that found none.
            if first >= slices || stop() {
                break;
            }
            let sums = whitted_pixels_interleaved_prepared(
                frame, tools, soa, prep, first, slices, samples,
            );
            traced.push((first, sums));
        }
        traced
    });
    // A panic of the tracer goes on to the guard of the lane or worker, which reports it.
    let parts = parts.unwrap_or_else(|text| std::panic::resume_unwind(Box::new(text)));
    let mut sums = vec![Vec3::ZERO; pixels];
    let mut done = 0;
    for (first, slice) in parts.into_iter().flatten() {
        scatter_interleaved(&mut sums, first, slices, &slice);
        done += 1;
    }
    (done == slices).then_some(sums)
}

/// The frame the Ray-Traced engine draws of `scene`, lit for `camera`. The engine draws no
/// inclusions, so it takes the scene's own material.
pub(super) fn frame_scene<'a>(
    scene: &'a SceneSnapshot,
    camera: &'a Camera,
    (width, height): (u32, u32),
    facet_finishes: &'a [FacetFinish],
) -> FrameScene<'a> {
    FrameScene {
        camera,
        width,
        height,
        planes: &scene.active_planes,
        facet_finishes,
        material: &scene.material,
        max_bounces: scene.max_bounces,
        environment: scene.lighting_for(camera, scene.yaw),
    }
}

/// The pixels of one Ray-Traced slice: the work between two reads of the cancel flag.
const RAY_SLICE_PIXELS: usize = 1024;

/// The catalogue's fixed front/top scene with the frozen deterministic engine.
pub(super) fn render_view_ray(
    job: &PreviewJob<'_>,
    view: PreviewView,
    cancel: &AtomicBool,
) -> Option<Vec<u8>> {
    // Held until the picture is encoded: the batch lanes share the cores.
    let permits = super::cpu_permits::acquire_share();
    match render_rgba_at_pose_ray(
        &pose_scene_of(job),
        (
            PREVIEW_YAW,
            view.pitch(),
            job.distance,
            0.0,
        ),
        (job.size, job.size),
        (job.engine.ray, job.max_bounces),
        job.optics,
        (permits.threads(), &|| cancel.load(Ordering::Relaxed)),
    ) {
        Ok(rgba) => encode_png_with_icc(&rgba, job.size, job.size, ColorSpace::Srgb).ok(),
        Err(RayPoseError::Cancelled) => None,
        Err(reason) => {
            tracing::warn!("Ray-Traced preview not drawn: {reason}");
            None
        }
    }
}

#[cfg(test)]
mod tests;
