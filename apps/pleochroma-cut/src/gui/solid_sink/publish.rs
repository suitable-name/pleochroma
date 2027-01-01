//! What a landed solid frame publishes into the shared render context: its planes, tools and
//! placements (when they differ), and the record of which arrangement the solid and the
//! path-traced frames on screen were made from. Window-free, so the publish path is tested
//! directly on a `Mutex<RenderContext>`.

use super::clear_refused_stone;
use crate::bridge::render_thread::{PlanesOwner, RenderContext};
use pleochroma::geometry::{ToolPrimitive, plane::GpuFacetPlane};
use std::sync::{Arc, Mutex};

/// Records that the path-traced frame of scene `scene_generation` is on screen and says whether
/// it agrees with the solid frame on screen. Window-free: the local and the remote path
/// both present through it (`super::note_traced_frame`).
#[cfg(test)]
pub(in crate::gui) fn record_traced_frame(
    render_ctx: &Mutex<RenderContext>,
    scene_generation: u64,
) -> bool {
    admit_traced_frame(render_ctx, scene_generation).unwrap_or(false)
}

/// The presentation gate of the local and the remote path: `None` when a newer path-traced
/// frame is already on screen, so this one must not be shown; otherwise the frame is recorded
/// and `Some` says whether it agrees with the solid frame on screen.
pub(in crate::gui) fn admit_traced_frame(
    render_ctx: &Mutex<RenderContext>,
    scene_generation: u64,
) -> Option<bool> {
    let mut ctx = RenderContext::lock(render_ctx);
    ctx.admit_traced_scene(scene_generation)
        .then(|| ctx.traced_matches_solid())
}

/// Largest per-component difference two plane arrangements may show and still count as the
/// same geometry for `RenderContext::active_planes`. `GpuFacetPlane::try_new` normalises in `f32`
/// and is not idempotent (a round trip can move a normal by one ULP), so an exact compare
/// would republish on nearly every camera-follow frame. Anything a solver can distinguish
/// is far above this.
pub(super) const PLANE_REPUBLISH_EPSILON: f32 = 1e-5;

/// Whether `a` and `b` describe the same plane arrangement within `epsilon` per
/// component (same length, same order; `normal[0..3]` and `d`).
#[must_use]
pub(super) fn planes_equal_within(a: &[GpuFacetPlane], b: &[GpuFacetPlane], epsilon: f32) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(left, right)| {
            (left.d - right.d).abs() <= epsilon
                && left
                    .normal
                    .iter()
                    .zip(&right.normal)
                    .all(|(l, r)| (l - r).abs() <= epsilon)
        })
}

/// Whether the frosting (plane indices) of the published stone still names the same planes in
/// the new arrangement: the plane count is equal, the tools' placements are unchanged and
/// every frosted plane is where it was. A rotated or reordered arrangement of equal length, or a
/// replaced frosted facet, drops the finish: the background solve restates it for the new
/// geometry, and a stale index must never frost another facet.
pub(super) fn frosting_survives(
    (old, new): (&[GpuFacetPlane], &[GpuFacetPlane]),
    frosted: &[u32],
    placements_unchanged: bool,
) -> bool {
    old.len() == new.len()
        && placements_unchanged
        && frosted.iter().all(|&index| {
            let index = index as usize;
            matches!(
                (old.get(index), new.get(index)),
                (Some(before), Some(after))
                    if planes_equal_within(
                        std::slice::from_ref(before),
                        std::slice::from_ref(after),
                        PLANE_REPUBLISH_EPSILON,
                    )
            )
        })
}

/// The stone a solid-preview frame was rendered from, as
/// [`sync_planes_and_check_trace_match`] publishes it: the `(normal, offset)` planes, the
/// concave tools cut out of them and each tool's `(tier, placement)`.
#[derive(Clone, Copy)]
pub(super) struct StonePublish<'a> {
    planes: &'a [(glam::Vec3, f32)],
    tracer_planes: Option<&'a Arc<Vec<GpuFacetPlane>>>,
    tools: &'a [ToolPrimitive],
    placements: &'a [(usize, usize)],
    preform_planes: usize,
}

impl<'a> StonePublish<'a> {
    pub(super) const fn new(
        planes: &'a [(glam::Vec3, f32)],
        tracer_planes: Option<&'a Arc<Vec<GpuFacetPlane>>>,
        tools: &'a [ToolPrimitive],
        placements: &'a [(usize, usize)],
        preform_planes: usize,
    ) -> Self {
        Self {
            planes,
            tracer_planes,
            tools,
            placements,
            preform_planes,
        }
    }
}
/// Publishes `stone` when it may and must, and returns the arrangement the frame was drawn
/// from: the published one when it is the same stone, else the frame's own list.
///
/// `None` for a stone without planes and for one the tracer refuses, which also empties the
/// tracer's stone. `generation` 0 (a provisional frame) and a Library or job owner publish
/// nothing.
pub(super) fn publish_stone(
    stone: &StonePublish<'_>,
    render_ctx: &Mutex<RenderContext>,
    generation: u64,
) -> Option<Arc<Vec<GpuFacetPlane>>> {
    if stone.planes.is_empty() {
        return None;
    }
    let Some(converted) = stone.tracer_planes else {
        tracing::warn!("A solid frame is not published: a facet plane is refused");
        clear_refused_stone(render_ctx, generation);
        return None;
    };
    let mut ctx = RenderContext::lock(render_ctx);
    let same = planes_equal_within(&ctx.active_planes, converted, PLANE_REPUBLISH_EPSILON)
        && ctx.active_tools.as_slice() == stone.tools
        && ctx.active_placements.as_slice() == stone.placements
        && ctx.active_preform_planes == stone.preform_planes;
    if same {
        return Some(Arc::clone(&ctx.active_planes));
    }
    if generation == 0
        || matches!(
            ctx.planes_owner,
            PlanesOwner::Catalogue { .. } | PlanesOwner::Job { .. }
        )
    {
        return Some(Arc::clone(converted));
    }
    let design_gear = ctx.design_gear;
    let kept_frosted = frosting_survives(
        (&ctx.active_planes, converted),
        &ctx.active_frosted,
        ctx.active_placements.as_slice() == stone.placements,
    )
    .then(|| Arc::clone(&ctx.active_frosted));
    if ctx.claim_active_geometry(
        Arc::clone(converted),
        Arc::new(stone.tools.to_vec()),
        stone.placements.to_vec(),
        stone.preform_planes,
        design_gear,
        PlanesOwner::Editor { generation },
    ) {
        if let Some(kept) = kept_frosted {
            ctx.active_frosted = kept;
        }
        ctx.dirty = true;
        Some(Arc::clone(&ctx.active_planes))
    } else {
        Some(Arc::clone(converted))
    }
}

/// Publishes a drawn design frame and records the arrangement the solid view now shows: the
/// frame's own stone, also when nothing was published. A frame without planes records nothing.
/// The answer says whether the traced picture on screen shows the same stone.
pub(super) fn sync_planes_and_check_trace_match(
    stone: &StonePublish<'_>,
    render_ctx: &Mutex<RenderContext>,
    generation: u64,
) -> bool {
    let drawn = publish_stone(stone, render_ctx, generation);
    let mut ctx = RenderContext::lock(render_ctx);
    if !stone.planes.is_empty() {
        ctx.note_solid_planes(drawn);
    }
    ctx.traced_matches_solid()
}
