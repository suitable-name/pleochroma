//! The Current Design render of the preview worker: the stone as the viewport draws it (its
//! design's finishes, render effects, haze and rounded edges, and its material's physics color
//! data) with the edited pattern applied.

use super::{Frame, Rendered, Request, preview_material};
use crate::{
    bridge::{
        StopCheck,
        preview_render::{PoseRenderError, PoseScene, PreviewOptics, render_rgba_at_pose},
        render_effects::{drawn_material, stone_scene_effects},
        solve_note::solve_sentence,
    },
    gui::{
        color_pattern::render_caches::{RenderCaches, SharedStone, SolvedStone},
        render::camera_lighting::fit_distance_for_radius,
    },
};
use pleochroma::{
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{DEFAULT_MAX_BOUNCES, FrameSolveReport},
    },
    render_setup::material_for_measured_stone,
    renderer::engine::RenderEngine,
};
use pleochroma_cut_core::{Design, material::pattern::follow_c_axis};
use pleochroma_editor::{color_pattern::model::f32_of, stone_orientation::orientation_override};
use pleochroma_net::scene::effects::SceneEffects;
use pleochroma_solid::preview::StoneGeometryBuf;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

/// The engine that traces this picture (`render_rgba_at_pose`), whatever the viewport uses:
/// the status chip names it.
pub(super) const STAGE_ENGINE: RenderEngine = RenderEngine::PathTraced;

/// Samples per pixel of the quick first frame of the Stone render.
const QUICK_SPP: u32 = 6;
/// Samples per pixel of the refined Stone render.
const DESIGN_SPP: u32 = 32;
/// The camera of the Current Design render: yaw and pitch in radians. Nearly from above, so the
/// table shows the colors the light brings out.
const DESIGN_YAW: f32 = 0.6;
const DESIGN_PITCH: f32 = 1.0;

/// The yaw, pitch and distance of the Current Design camera for a stone `radius` large.
fn design_pose(radius: f64) -> (f32, f32, f32) {
    (DESIGN_YAW, DESIGN_PITCH, fit_distance_for_radius(radius))
}

/// `material`, the request's material with its pattern, sized for the design's stone, whose
/// model width on its planes the caller measured (`None`: no measurable width).
///
/// Drawn in the orientation the design gives the stone, so the pattern's colors are the ones the
/// Design picture shows. "Follows Crystal Axis": the zones turn to the axis the stone now has
/// (the design's own, else the material's default).
pub(super) fn sized_design_material(
    request: &Request,
    material: GemMaterial,
    model_width: Option<f64>,
) -> GemMaterial {
    let girdle = request.design.girdle_diameter_mm.unwrap_or(0.0);
    let orientation = orientation_override(&request.design.render_effects, &material);
    let mut material =
        material_for_measured_stone(material, f32_of(girdle), model_width, orientation);
    if request.pattern.axis.follows_crystal_axis() {
        let c_axis = material.c_axis;
        if let Some(zoning) = material.zoning.as_mut() {
            follow_c_axis(zoning, c_axis);
        }
    }
    material
}

/// The one optical scene the Current Design preview draws: the design's solved stone with its
/// authored frosted facets and its frosted-girdle flag, its render effects and the
/// physics color data of the material, so the picture shows what the viewport shows.
pub(super) fn pose_scene<'a>(
    design: &Design,
    stone: &'a StoneGeometryBuf,
    material: &'a GemMaterial,
    effects: &'a SceneEffects,
    physics_color: Option<&'a Arc<Fluorescence>>,
) -> PoseScene<'a> {
    PoseScene {
        planes: &stone.planes,
        tools: &stone.tools,
        frosted: &stone.frosted,
        girdle_frosted: design.render_effects.girdle_frosted,
        material,
        effects: Some(effects),
        physics_color,
    }
}

/// Renders the design with the pattern on the worker thread: a quick frame, then a refined one,
/// each handed to `emit` unless a newer ticket made it stale (then nothing is emitted).
///
/// `shared` keeps the solved stone, and `caches` its mesh and model width, between requests, so
/// a slider move on an unchanged design solves, meshes and measures nothing.
pub(super) fn render_design(
    request: &Request,
    latest: &AtomicU64,
    shared: &SharedStone,
    caches: &mut RenderCaches,
    emit: &mut dyn FnMut(Rendered),
) {
    if latest.load(Ordering::SeqCst) != request.ticket {
        return;
    }
    let stone = shared.of(request.stone_id, &request.design);
    render_design_with(
        request,
        latest,
        &stone,
        caches,
        emit,
        &|scene, pose, size, spp, optics, stop| {
            render_rgba_at_pose(scene, pose, size, spp, DEFAULT_MAX_BOUNCES, optics, stop)
        },
    );
}

/// What traces one frame: [`render_rgba_at_pose`], which the tests replace.
pub(super) type PoseTracer<'t> = &'t dyn Fn(
    &PoseScene<'_>,
    (f32, f32, f32, f32),
    (u32, u32),
    u32,
    PreviewOptics,
    StopCheck<'_>,
)
    -> Result<(Vec<u8>, FrameSolveReport), PoseRenderError>;

/// [`render_design`] with its tracer.
pub(super) fn render_design_with(
    request: &Request,
    latest: &AtomicU64,
    solved: &SolvedStone,
    caches: &mut RenderCaches,
    emit: &mut dyn FnMut(Rendered),
    trace: PoseTracer<'_>,
) {
    let current = || latest.load(Ordering::SeqCst) == request.ticket;
    let stone = &solved.geometry;
    if stone.planes.is_empty() {
        emit(Err(
            "The open design does not solve, so it cannot be drawn here.".to_owned(),
        ));
        return;
    }
    if !current() {
        return;
    }
    let radius = caches.radius(stone);
    let model_width = caches.width(&stone.planes);
    let material = preview_material(&request.base, &request.pattern, request.width_mm);
    let sized = sized_design_material(request, material, model_width);
    let effects = stone_scene_effects(
        &request.design,
        solved.tiers.as_deref(),
        &stone.planes,
        &sized,
        &request.machine,
    );
    let material = drawn_material(sized, &request.design.render_effects);
    let (width, height) = request.size;
    let expected = (width as usize) * (height as usize) * 4;
    // Resolved once: the quick and the refined frame stand on one tray.
    let optics = PreviewOptics::of(request.backdrop);
    for (spp, done) in [(QUICK_SPP, false), (DESIGN_SPP, true)] {
        if !current() {
            return;
        }
        let (rgba, lost) = match trace(
            &pose_scene(
                &request.design,
                stone,
                &material,
                &effects,
                request.physics_color.as_ref(),
            ),
            {
                let (yaw, pitch, distance) = design_pose(radius);
                (yaw, pitch, distance, 0.0)
            },
            request.size,
            spp,
            optics,
            // A newer ticket ends this trace within a sample of each thread.
            &|| !current(),
        ) {
            Ok(picture) => picture,
            Err(PoseRenderError::Cancelled) => return,
            Err(error) => {
                emit(Err(format!("The preview could not be drawn: {error}")));
                return;
            }
        };
        if rgba.len() != expected {
            emit(Err("The preview could not be drawn.".to_owned()));
            return;
        }
        let mut image = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
        image.make_mut_bytes().copy_from_slice(&rgba);
        if !current() {
            return;
        }
        let note = solve_sentence(&lost);
        emit(Ok(Frame { image, done, note }));
    }
}
