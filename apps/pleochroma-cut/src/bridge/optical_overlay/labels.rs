//! Facet names for the optical overlay, bound to the exact geometry they describe.
use crate::bridge::render_thread::{PlanesOwner, RenderContext};
use pleochroma::geometry::{GpuFacetPlane, tool::ToolPrimitive};
use std::sync::Arc;

/// One registration: the names, and the stone and the `Arc`s of the geometry they describe. The
/// record lives in the window's own `RenderContext`, so two windows never share names.
pub(super) struct LabelRecord {
    owner: PlanesOwner,
    planes: Arc<Vec<GpuFacetPlane>>,
    tools: Arc<Vec<ToolPrimitive>>,
    labels: Arc<Vec<String>>,
}
/// Register facet labels with the exact geometry they describe, in the window's context.
pub fn facet_labels(ctx: &mut RenderContext, editor_generation: u64, labels: Arc<Vec<String>>) {
    if ctx.planes_owner
        != (PlanesOwner::Editor {
            generation: editor_generation,
        })
    {
        return;
    }
    ctx.optical_overlay.labels = Some(LabelRecord {
        owner: ctx.planes_owner,
        planes: ctx.active_planes.clone(),
        tools: ctx.active_tools.clone(),
        labels,
    });
}
/// The registered names, if they describe the context's current geometry.
pub(super) fn captured_labels(ctx: &RenderContext) -> Option<Arc<Vec<String>>> {
    let record = ctx.optical_overlay.labels.as_ref()?;
    (record.owner.same_stone(ctx.planes_owner)
        && Arc::ptr_eq(&record.planes, &ctx.active_planes)
        && Arc::ptr_eq(&record.tools, &ctx.active_tools))
    .then(|| record.labels.clone())
}
/// Whether two captures carry the very same names (by identity).
pub(super) fn same_labels(a: Option<&Arc<Vec<String>>>, b: Option<&Arc<Vec<String>>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}
