//! Rendering both sides of a comparison, off the UI thread.
//!
//! # Two workers per session, latest request wins
//!
//! Each open session owns two [`LatestWorker`]s -- one for the solid raster, one for
//! the CPU tracer -- each a single `std::thread` fed through a one-slot mailbox: a
//! new request overwrites any request the thread has not picked up yet, so a burst
//! of orbit events costs one render per thread wake-up, never a queue of stale
//! ones. The two are separate so a multi-second traced pair never delays the
//! instant solid pair that keeps orbiting fluid. Neither ever touches the main
//! viewport's `SolidPreviewState`, its mesh cache, or `solid_last_solved`: the
//! solid worker owns two [`MeshCache`]s of its own (one per side), built from the
//! session's own stone (planes and concave tools).
//!
//! Every request carries the view generation it was issued at; a worker checks the
//! shared `latest` generation before (and, for the tracer, between) the expensive
//! steps and skips work that is already stale, and the UI thread checks again on
//! delivery (the editor crate's `FrameBook`: a solid pair newer than the one on screen
//! still lands during a drag, a traced pair only for the current view). Finished
//! pixels travel back as
//! `SharedPixelBuffer`s (`Send`, unlike `slint::Image`) through the `post` function
//! the wiring supplies, which hops onto the event loop.
//!
//! The solid worker also derives the overlay comparison's difference layer
//! (`super::overlay`) from the two rasterizers' pick buffers in the same pass, so
//! the layer always describes exactly the pair it is delivered with -- but only for
//! a request that asks for it ([`ViewRequest::overlay_wanted`], set while the
//! Overlay layout is showing).
//!
//! The pure halves -- [`render_solid_rgba`] and [`render_traced_rgba`] -- take only the
//! stone, pose and size, so `super::tests` exercises them without Slint or threads. The image
//! sizes, the solid style and the placeholder are the editor crate's (`compare_view::sizes`).

use super::{overlay::overlay_pixels, session::CompareSide};
use crate::{
    bridge::{
        StopCheck,
        preview_render::{
            PoseRenderError, PoseScene, PreviewOptics, render_rgba_at_pose,
            render_rgba_at_pose_ray,
        },
        solve_note::solve_sentence,
    },
    gui::solid_preview::{
        mesh_cache::MeshCache, preview_state::CameraPose, raster::SolidRasterizer, to_pixel_buffer,
    },
};
use pleochroma::{
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, CameraError, DEFAULT_FOV_DEG, DEFAULT_MAX_BOUNCES, FrameSolveReport},
    },
    render_setup::Backdrop,
};
use pleochroma_editor::compare_view::{
    overlay::pair_overlay,
    session::{Renderer, TRACED_SPP, pair_refusal, picture_unavailable_text, traced_spp_for},
    sizes::{placeholder_rgba, solid_style, traced_size},
};
use pleochroma_net::scene::effects::SceneEffects;
use pleochroma_solid::preview::StoneGeometryBuf;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};
use tracing::error;

/// Bounce cap for the traced mode, the same figure the catalogue previews use
/// (`gui::batch::preview::engine::PREVIEW_MAX_BOUNCES`): the raytracer's
/// [`DEFAULT_MAX_BOUNCES`].
const TRACED_MAX_BOUNCES: u32 = DEFAULT_MAX_BOUNCES;

/// A finished frame's pixels, `Send` so they can cross back to the UI thread.
pub(super) type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// The camera both renderers use for `pose` -- `Camera::new(.., DEFAULT_FOV_DEG)`, the
/// exact call every viewport in this app builds, so solid and traced frames line up.
///
/// # Errors
///
/// [`CameraError`] when the pose's angles or distance do not make a camera.
fn camera_for(pose: CameraPose) -> Result<Camera, CameraError> {
    Ok(Camera::new(pose.yaw, pose.pitch, pose.distance, DEFAULT_FOV_DEG)?.with_roll(pose.roll))
}

/// One side's solid renderer: its own mesh cache (rebuilt only when the stone
/// changes, i.e. never within a session) and rasterizer (resized per request).
pub(super) struct SolidSideRenderer {
    cache: MeshCache,
    raster: SolidRasterizer,
    /// The last hatch handed out, see [`Self::placeholder`].
    placeholder: Option<Pixels>,
}

impl Default for SolidSideRenderer {
    fn default() -> Self {
        Self {
            cache: MeshCache::default(),
            raster: SolidRasterizer::one_pixel(),
            placeholder: None,
        }
    }
}

impl SolidSideRenderer {
    /// The hatch that stands for a side without a picture, built once for each size.
    fn placeholder(&mut self, size: (u32, u32)) -> Pixels {
        let wanted = (size.0.max(1), size.1.max(1));
        if let Some(kept) = &self.placeholder
            && (kept.width(), kept.height()) == wanted
        {
            return kept.clone();
        }
        let built = rgba_to_pixels(&placeholder_rgba(wanted), wanted);
        self.placeholder = Some(built.clone());
        built
    }

    /// Rasterizes `stone` (planes and concave tools) at `pose` into a `size` frame;
    /// returns whether the stone closed into a solid (when not, or when the size is one the
    /// rasterizer refuses, the frame is background only).
    ///
    /// # Errors
    ///
    /// [`CameraError`] when `pose` does not make a camera; nothing is drawn then.
    pub(super) fn render(
        &mut self,
        stone: &StoneGeometryBuf,
        preform_planes: usize,
        pose: CameraPose,
        size: (u32, u32),
        high_contrast: bool,
    ) -> Result<bool, CameraError> {
        if let Err(error) = self.raster.resize(size.0.max(1), size.1.max(1)) {
            // The rasterizer is the empty one now: nothing is drawn.
            tracing::warn!("Compare: a side is not drawn: {error}");
            return Ok(false);
        }
        let camera = camera_for(pose)?;
        let style = solid_style(preform_planes, high_contrast);
        if let Some(cached) = self.cache.get_or_build_geometry(stone) {
            self.raster.render_prepared(cached, &camera, &style);
            Ok(true)
        } else {
            self.raster.render_empty(&camera, &style);
            Ok(false)
        }
    }
}

/// [`SolidSideRenderer::render`] on a fresh renderer, returning the RGBA8 buffer --
/// the pure stone + pose + size -> pixels form the tests pin (the worker keeps its
/// renderers across requests instead, so the mesh is built once per session).
#[cfg(test)]
#[must_use]
pub(super) fn render_solid_rgba(
    stone: &StoneGeometryBuf,
    preform_planes: usize,
    pose: CameraPose,
    size: (u32, u32),
) -> Vec<u8> {
    let mut renderer = SolidSideRenderer::default();
    renderer
        .render(stone, preform_planes, pose, size, false)
        .expect("the test pose is a valid camera");
    renderer.raster.into_color()
}

/// [`render_solid_rgba`]'s twin for the pick buffer (`facet_id + 1` per pixel, `0`
/// uncovered) -- what the difference overlay is computed from.
#[cfg(test)]
#[must_use]
pub(super) fn render_solid_pick(
    stone: &StoneGeometryBuf,
    preform_planes: usize,
    pose: CameraPose,
    size: (u32, u32),
) -> Vec<u32> {
    let mut renderer = SolidSideRenderer::default();
    renderer
        .render(stone, preform_planes, pose, size, false)
        .expect("the test pose is a valid camera");
    renderer.raster.into_pick()
}

/// Traces `scene` (planes, concave tools, material and effects) at `pose` into a `size`
/// frame through `bridge::preview_render`'s CPU path (the catalogue previews' own
/// lighting, backdrop and tone-mapping), at `spp` samples per pixel
/// (`TRACED_SPP` unless the side is a slow concave one, see
/// `traced_spp_for` of the editor crate).
///
/// # Errors
///
/// [`PoseRenderError`] when `pose` does not make a camera or the material cannot be prepared.
pub(super) fn render_traced_rgba(
    scene: &PoseScene<'_>,
    pose: CameraPose,
    size: (u32, u32),
    spp: u32,
    optics: PreviewOptics,
    stop: StopCheck<'_>,
) -> Result<(Vec<u8>, FrameSolveReport), PoseRenderError> {
    render_rgba_at_pose(
        scene,
        (pose.yaw, pose.pitch, pose.distance, pose.roll),
        size,
        spp,
        TRACED_MAX_BOUNCES,
        optics,
        stop,
    )
}

/// Copies an RGBA8 buffer into a [`Pixels`] of `size`; a length mismatch (never
/// expected) yields the placeholder instead of panicking on the worker thread.
fn rgba_to_pixels(rgba: &[u8], size: (u32, u32)) -> Pixels {
    let (width, height) = (size.0.max(1), size.1.max(1));
    let expected = (width as usize) * (height as usize) * 4;
    let mut buffer = Pixels::new(width, height);
    if rgba.len() == expected {
        buffer.make_mut_bytes().copy_from_slice(rgba);
    } else {
        buffer
            .make_mut_bytes()
            .copy_from_slice(&placeholder_rgba((width, height)));
    }
    buffer
}

/// What one worker needs about one side, cloned out of the [`CompareSide`] once
/// when the session is ready.
#[derive(Clone)]
pub(super) struct SideGeometry {
    physics_color: Option<Arc<Fluorescence>>,
    effects: SceneEffects,
    stone: StoneGeometryBuf,
    /// The design's frosted-girdle flag: the traced renders frost the girdle like the
    /// figures and the live viewport do.
    pub(super) girdle_frosted: bool,
    preform_planes: usize,
    material: Option<GemMaterial>,
}

impl SideGeometry {
    /// The render-relevant part of `side`: an empty stone for a side that does not
    /// solve, `None` material for one whose material does not resolve.
    #[must_use]
    pub(super) fn from_side(side: &CompareSide) -> Self {
        Self {
            physics_color: side.physics_color.clone(),
            effects: side.effects.clone(),
            stone: side.stone.clone(),
            girdle_frosted: side.girdle_frosted,
            preform_planes: side.preform_planes,
            material: side.picture.clone(),
        }
    }

    /// What a traced render of this side draws in `material`.
    pub(super) fn pose_scene<'a>(&'a self, material: &'a GemMaterial) -> PoseScene<'a> {
        PoseScene {
            planes: &self.stone.planes,
            tools: &self.stone.tools,
            frosted: &self.stone.frosted,
            girdle_frosted: self.girdle_frosted,
            material,
            effects: Some(&self.effects),
            physics_color: self.physics_color.as_ref(),
        }
    }
}

/// One view to render: its generation, the shared pose, and the image-slot size in
/// physical pixels.
#[derive(Debug, Clone, Copy)]
pub(super) struct ViewRequest {
    /// The view generation this request was issued at.
    pub(super) generation: u64,
    /// The shared camera pose.
    pub(super) pose: CameraPose,
    /// The image-slot size in physical pixels.
    pub(super) size: (u32, u32),
    /// Captured renderer: changing it also changes the request generation.
    pub(super) renderer: Renderer,
    /// Whether the Overlay layout is showing, i.e. whether the solid worker builds
    /// the difference layer for this request. Read when the request is issued;
    /// switching layouts issues a fresh request (`mode_changed`), so a layer is never
    /// owed to an older generation. The traced worker never reads it.
    pub(super) overlay_wanted: bool,
    /// Whether the app's theme is high contrast when the request is issued: the solid
    /// worker then draws with `SolidStyle::high_contrast`. The traced worker never
    /// reads it.
    pub(super) high_contrast: bool,
    /// The tray of the traced pair. The solid worker never reads it.
    pub(super) backdrop: Backdrop,
}

/// What a worker reports back.
pub(super) enum FrameEvent {
    /// A solid pair.
    Solid {
        /// The before side, `None` when there is none.
        before: Option<Pixels>,
        /// The after side, `None` when there is none.
        after: Option<Pixels>,
        /// The transparent RGBA8 difference layer for the overlay comparison, four
        /// bytes per pixel of `before`'s own size; fully transparent when either
        /// side has no solid to compare. `None` unless both sides are there and the
        /// request asked for it ([`ViewRequest::overlay_wanted`]).
        overlay: Option<Pixels>,
    },
    /// The tracer finished a side and moved on to the next one.
    TracedProgress {
        /// The side now being traced, 1-based among the sides that are there.
        side: u8,
    },
    /// A traced pair.
    Traced {
        /// The before side, `None` when there is none.
        before: Option<Pixels>,
        /// The after side, `None` when there is none.
        after: Option<Pixels>,
        /// The samples per pixel each side was traced at (before, after): below
        /// [`TRACED_SPP`] only for a slow concave side, and [`TRACED_SPP`] for an
        /// absent one.
        spp: [u32; 2],
        /// A preparation refusal for either side (placeholder pixels remain honest), or the
        /// note that a side's picture lost light to a failed field solve.
        refusal: Option<String>,
    },
    /// A worker panicked on a request; its thread keeps serving later views, but the
    /// request it was on produced no frame.
    WorkerFailed {
        /// The renderer whose picture failed.
        renderer: Renderer,
    },
}

/// A worker report, tagged with the session and view it belongs to.
pub(super) struct FrameMsg {
    /// The session that issued the request -- a replaced session's late frames are
    /// dropped on this alone.
    pub(super) session_id: u64,
    /// The view generation the request was issued at.
    pub(super) generation: u64,
    /// The report itself.
    pub(super) event: FrameEvent,
}

pub(super) use crate::gui::latest_worker::LatestWorker;

/// Tells the UI thread that drawing `renderer`'s picture panicked on the view `generation` of
/// session `session_id`. It is shown while that view is the current one.
fn report_worker_failure(
    post: fn(FrameMsg),
    session_id: u64,
    generation: u64,
    renderer: Renderer,
) {
    post(FrameMsg {
        session_id,
        generation,
        event: FrameEvent::WorkerFailed { renderer },
    });
}

/// Whether `generation` is still the newest view.
fn is_current(latest: &AtomicU64, generation: u64) -> bool {
    latest.load(Ordering::Acquire) == generation
}

/// One side's solid pixels -- the rasterized solid, or the placeholder for a side
/// that does not solve -- and whether the renderer's pick buffer holds a real solid
/// (`false` for the placeholder and for planes that do not close).
fn solid_side_pixels(
    renderer: &mut SolidSideRenderer,
    side: &SideGeometry,
    request: ViewRequest,
) -> (Pixels, bool) {
    if side.stone.planes.is_empty() {
        return (renderer.placeholder(request.size), false);
    }
    // A pose that makes no camera draws nothing: the hatch stands for the side.
    let Ok(closed) = renderer.render(
        &side.stone,
        side.preform_planes,
        request.pose,
        request.size,
        request.high_contrast,
    ) else {
        return (renderer.placeholder(request.size), false);
    };
    (to_pixel_buffer(&renderer.raster), closed)
}

/// How one traced side went: the pixels, the samples per pixel it was traced at, and an
/// estimate of the seconds it would take at [`TRACED_SPP`] (`None` for a placeholder).
struct TracedSide {
    pixels: Pixels,
    spp: u32,
    full_estimate_secs: Option<f64>,
    /// Why the side has no picture, or what its picture lost ([`solve_sentence`]).
    refusal: Option<String>,
}

/// How one traced side is drawn: the same for both sides of a pair.
#[derive(Clone, Copy)]
struct TracedView {
    /// The shared camera pose.
    pose: CameraPose,
    /// The picture size in pixels.
    size: (u32, u32),
    /// The traced renderer.
    renderer: Renderer,
    /// The tray both sides stand on.
    optics: PreviewOptics,
}

/// One side's traced pixels at the view's size, or the placeholder when there is no
/// geometry or no resolved material to trace.
///
/// `last_full_estimate` is the previous frame's estimate of this side's time at full
/// quality: a concave side that was slow gets fewer samples this time (see
/// [`traced_spp_for`]). A planar side always gets [`TRACED_SPP`].
fn traced_side_pixels(
    side: &SideGeometry,
    view: TracedView,
    last_full_estimate: Option<f64>,
    stop: StopCheck<'_>,
) -> TracedSide {
    let TracedView {
        pose,
        size: frame_size,
        renderer,
        optics,
    } = view;
    match &side.material {
        Some(material) if !side.stone.planes.is_empty() => {
            let started = Instant::now();
            let (spp, outcome) = if renderer == Renderer::Ray {
                // Deliberately the fixed defaults (8 taps, Fire), not the Ray-Traced
                // settings: both sides must be compared with identical options, and
                // the status line ("Ray-Traced (8 taps)") and the manual say so.
                let ray = pleochroma::renderer::engine::RayOptions::default();
                // The engine itself refuses a material with physics color data.
                let ray_result = render_rgba_at_pose_ray(
                    &side.pose_scene(material),
                    (pose.yaw, pose.pitch, pose.distance, pose.roll),
                    frame_size,
                    (ray, TRACED_MAX_BOUNCES),
                    optics,
                    (
                        std::thread::available_parallelism().map_or(8, std::num::NonZero::get),
                        stop,
                    ),
                )
                .map_err(|reason| reason.to_string());
                // The Ray-Traced engine runs no field solver.
                let traced = ray_result.map(|rgba| (rgba, FrameSolveReport::default()));
                (u32::from(ray.aa_taps), traced)
            } else {
                let spp =
                    traced_spp_for(TRACED_SPP, !side.stone.tools.is_empty(), last_full_estimate);
                (
                    spp,
                    render_traced_rgba(
                        &side.pose_scene(material),
                        pose,
                        frame_size,
                        spp,
                        optics,
                        stop,
                    )
                    .map_err(|error| picture_unavailable_text(renderer, &error.to_string())),
                )
            };
            let (rgba, refusal) = match outcome {
                // A picture that lost light stays, with the note on the status line.
                Ok((rgba, lost)) => (rgba, solve_sentence(&lost)),
                Err(reason) => (placeholder_rgba(frame_size), Some(reason)),
            };
            let secs = started.elapsed().as_secs_f64();
            TracedSide {
                pixels: rgba_to_pixels(&rgba, frame_size),
                spp,
                full_estimate_secs: (renderer == Renderer::Traced)
                    .then_some(secs * f64::from(TRACED_SPP) / f64::from(spp.max(1))),
                refusal,
            }
        }
        _ => TracedSide {
            pixels: rgba_to_pixels(&placeholder_rgba(frame_size), frame_size),
            spp: TRACED_SPP,
            full_estimate_secs: None,
            refusal: None,
        },
    }
}

/// The solid pictures of the sides that are there for `request`, with the difference layer
/// only when there are two and the request wants it. Every side is rasterized (the pick
/// buffers are by-products of the raster); only the three-pass layer and its allocation
/// are skipped otherwise.
fn solid_frame(
    renderers: (&mut SolidSideRenderer, &mut SolidSideRenderer),
    sides: (Option<&SideGeometry>, Option<&SideGeometry>),
    request: ViewRequest,
) -> FrameEvent {
    let (before_renderer, after_renderer) = renderers;
    let before = sides
        .0
        .map(|side| solid_side_pixels(before_renderer, side, request));
    let after = sides
        .1
        .map(|side| solid_side_pixels(after_renderer, side, request));
    // The layer becomes its pixel buffer here, on the worker: the UI thread only wraps it.
    let overlay = match (&before, &after) {
        (Some((picture, before_solid)), Some((_, after_solid))) if request.overlay_wanted => {
            let size = (picture.width(), picture.height());
            overlay_pixels(
                &pair_overlay(
                    before_solid.then(|| before_renderer.raster.pick()),
                    after_solid.then(|| after_renderer.raster.pick()),
                    size,
                ),
                size,
            )
        }
        _ => None,
    };
    FrameEvent::Solid {
        before: before.map(|(picture, _)| picture),
        after: after.map(|(picture, _)| picture),
        overlay,
    }
}

/// Traces the sides that are there; `None` when a newer view took over.
fn trace_sides(
    sides: (Option<&SideGeometry>, Option<&SideGeometry>),
    request: ViewRequest,
    estimates: &mut [Option<f64>; 2],
    superseded: StopCheck<'_>,
    next_side: &mut dyn FnMut(u8),
) -> Option<FrameEvent> {
    // Resolved once per request: both sides stand on one tray.
    let view = TracedView {
        pose: request.pose,
        size: traced_size(request.size),
        renderer: request.renderer,
        optics: PreviewOptics::of(request.backdrop),
    };
    let mut pictures: [Option<Pixels>; 2] = [None, None];
    let mut spp = [TRACED_SPP; 2];
    let mut refusals: [Option<String>; 2] = [None, None];
    let mut traced = 0_u8;
    for (index, side) in <[_; 2]>::from(sides).into_iter().enumerate() {
        let Some(side) = side else {
            continue;
        };
        if traced > 0 {
            next_side(traced + 1);
        }
        let result = traced_side_pixels(side, view, estimates[index], superseded);
        if superseded() {
            return None;
        }
        // Only a whole picture's time is an estimate.
        estimates[index] = result.full_estimate_secs.or(estimates[index]);
        spp[index] = result.spp;
        refusals[index] = result.refusal;
        pictures[index] = Some(result.pixels);
        traced += 1;
    }
    let [before, after] = pictures;
    Some(FrameEvent::Traced {
        before,
        after,
        spp,
        refusal: pair_refusal(refusals),
    })
}

/// Spawns a session's solid worker. `post` hands a finished report to the UI thread
/// (see `super::host`).
#[must_use]
pub(super) fn spawn_solid_worker(
    session_id: u64,
    sides: (Option<SideGeometry>, Option<SideGeometry>),
    latest: Arc<AtomicU64>,
    post: fn(FrameMsg),
) -> LatestWorker<ViewRequest> {
    let (before_side, after_side) = sides;
    let mut before_renderer = SolidSideRenderer::default();
    let mut after_renderer = SolidSideRenderer::default();
    LatestWorker::new(
        "compare-solid",
        |request: &ViewRequest| (request.generation, request.renderer),
        move |request: ViewRequest, _| {
            if !is_current(&latest, request.generation) {
                return;
            }
            let event = solid_frame(
                (&mut before_renderer, &mut after_renderer),
                (before_side.as_ref(), after_side.as_ref()),
                request,
            );
            post(FrameMsg {
                session_id,
                generation: request.generation,
                event,
            });
        },
        move |(generation, _), _| {
            error!(
                "The solid comparison render of session {session_id} failed; the next view change renders again."
            );
            report_worker_failure(post, session_id, generation, Renderer::Solid);
        },
    )
}

/// Spawns a session's traced worker -- same contract as [`spawn_solid_worker`],
/// tracing at [`traced_size`] of the requested slot and reporting progress after
/// the first side.
#[must_use]
pub(super) fn spawn_traced_worker(
    session_id: u64,
    sides: (Option<SideGeometry>, Option<SideGeometry>),
    latest: Arc<AtomicU64>,
    post: fn(FrameMsg),
) -> LatestWorker<ViewRequest> {
    let (before_side, after_side) = sides;
    // Each side's last estimate of its full-quality time, kept across requests so a slow
    // concave side stays at its reduced sample count instead of flipping back and forth.
    let mut estimates: [Option<f64>; 2] = [None, None];
    LatestWorker::new(
        "compare-traced",
        |request: &ViewRequest| (request.generation, request.renderer),
        move |request: ViewRequest, turn| {
            if !is_current(&latest, request.generation) {
                return;
            }
            // A newer view, or the end of the session, ends this trace within a sample.
            let superseded = || !is_current(&latest, request.generation) || turn.superseded();
            let report = |event| {
                post(FrameMsg {
                    session_id,
                    generation: request.generation,
                    event,
                });
            };
            let done = trace_sides(
                (before_side.as_ref(), after_side.as_ref()),
                request,
                &mut estimates,
                &superseded,
                &mut |side| report(FrameEvent::TracedProgress { side }),
            );
            if let Some(event) = done {
                report(event);
            }
        },
        move |(generation, renderer), _| {
            error!(
                "The traced comparison render of session {session_id} failed; the next view change renders again."
            );
            report_worker_failure(post, session_id, generation, renderer);
        },
    )
}

#[cfg(test)]
mod tests;
