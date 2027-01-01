//! The design meshes and the fit scenes of the shown plan.

use super::{click, redraw, scan_overlay::ScanOverlay, with_view};
use crate::{
    RoughPlanModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    planner::{axis, results, with_state},
};
use glam::DVec3;
use pleochroma::geometry::stone_metrics::SolidMesh;
use pleochroma_editor::rough_planner::view::{
    design_mesh::{DesignFacet, DesignMesh, MeshMiss, MeshSource},
    renderer::Hover,
    scene::RoughMesh,
};
use slint::ComponentHandle;
use std::{collections::BTreeMap, sync::Arc};

/// The design meshes of a fit scene's stones, from the answer of `RoughJob::DesignMeshes`.
pub(super) struct ResultMeshes<'a> {
    pub(super) meshes: &'a BTreeMap<i64, Option<Arc<DesignMesh>>>,
}

impl MeshSource for ResultMeshes<'_> {
    fn mesh(&self, entry_id: i64) -> Result<Arc<DesignMesh>, MeshMiss> {
        match self.meshes.get(&entry_id) {
            Some(Some(mesh)) => Ok(Arc::clone(mesh)),
            Some(None) | None => Err(MeshMiss::Unreadable),
        }
    }
}

/// The caliper-frame design mesh of a `SolidMesh` from `RoughJob::DesignMeshes`: one facet per
/// ring, with its piece normal (or its facet's plane normal on a flat design) and its drawn-edge
/// flags.
fn design_mesh_of(solid: &SolidMesh) -> DesignMesh {
    let mut flat_normals: BTreeMap<usize, DVec3> = BTreeMap::new();
    for (&id, &normal) in solid.facet_id.iter().zip(&solid.normals) {
        flat_normals.entry(id).or_insert(normal);
    }
    let facets = solid
        .rings
        .iter()
        .enumerate()
        .filter_map(|(index, (id, ring))| {
            let normal = match &solid.piece_normals {
                Some(normals) => *normals.get(index)?,
                None => *flat_normals.get(id)?,
            };
            let edge_drawn = solid
                .edge_visible
                .as_ref()
                .and_then(|flags| flags.get(index).cloned());
            Some(DesignFacet {
                normal,
                ring: ring.clone(),
                edge_drawn,
            })
        })
        .collect();
    DesignMesh { facets }
}

/// The results on screen changed (a plan was installed, brought back or cleared): the view
/// forgets the fit scenes and design meshes of an older list and asks for the new list's design
/// meshes. A selected result is shown once they arrive; otherwise the rough model is shown.
pub(in crate::planner) fn results_changed(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let (epoch, model, count) = with_state(|state| {
        (
            state.plan_epoch,
            state.shown.as_ref().map(|plan| plan.model.clone()),
            state.shown.as_ref().map_or(0, |plan| plan.layouts.len()),
        )
    });
    let model_ui = ui.global::<RoughPlanModel>();
    let selected = usize::try_from(model_ui.get_selected_result())
        .ok()
        .filter(|&index| index < count);
    let fresh_epoch = with_view(|page| page.results_epoch != epoch);
    if !fresh_epoch {
        // The same plan is shown again (a cancelled or failed rerun): the meshes stay, the
        // view returns to the rough and the selection is shown again.
        with_view(|page| {
            page.fit_result = None;
            page.pending_result = None;
            page.scene = page.model_scene.clone();
            page.shown = None;
            page.hover = Hover::None;
        });
        model_ui.set_view_mode(0);
        redraw(&ui);
        if let Some(index) = selected {
            click::show_result(ctx, index);
        }
        return;
    }
    with_view(|page| {
        page.results_epoch = epoch;
        page.result_meshes.clear();
        page.meshes_ready = false;
        page.rough = model.map(|model| Arc::new(RoughMesh::new(model)));
        page.fit_result = None;
        page.pending_result = selected;
        page.scene = page.model_scene.clone();
        page.shown = None;
        page.hover = Hover::None;
    });
    model_ui.set_view_mode(0);
    model_ui.set_view_busy(count > 0);
    redraw(&ui);
    results::request_design_meshes(ctx);
}

/// The `DesignMeshes` job of plan epoch `epoch` answered with the meshes by entry id. An answer
/// of an older result list is dropped. With a result waiting for its scene, that scene is now
/// built and shown; otherwise the meshes wait for the next result selection.
pub(in crate::planner) fn design_meshes_ready(
    ctx: &Ctx,
    epoch: u64,
    list: Vec<(i64, Option<SolidMesh>)>,
) {
    if !with_state(|state| state.mesh_epoch == epoch) {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let meshes: BTreeMap<i64, Option<Arc<DesignMesh>>> = list
        .into_iter()
        .map(|(id, mesh)| (id, mesh.map(|mesh| Arc::new(design_mesh_of(&mesh)))))
        .collect();
    let pending = with_view(|page| {
        page.result_meshes = meshes;
        page.meshes_ready = true;
        page.pending_result
    });
    ui.global::<RoughPlanModel>().set_view_busy(false);
    if let Some(index) = pending {
        click::show_result(ctx, index);
    }
}

/// The `DesignMeshes` job of plan epoch `epoch` failed: the view stops waiting, says so, and a
/// later result selection draws the layouts' stones as boxes.
pub(in crate::planner) fn design_meshes_failed(ctx: &Ctx, epoch: u64) {
    if !with_state(|state| state.mesh_epoch == epoch) {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    with_view(|page| {
        page.result_meshes.clear();
        page.meshes_ready = true;
        page.pending_result = None;
    });
    ui.global::<RoughPlanModel>().set_view_busy(false);
    show_message(ctx, MessageKind::Error, "Could not draw this layout");
}

/// Shows the rough model again, leaving the shown result (a pick on the rough's axis works on
/// the rough).
pub(in crate::planner) fn show_rough(ctx: &Ctx) {
    click::deselect(ctx);
}

/// Redraws the picture from the state as it is now.
pub(in crate::planner) fn redraw_now(ctx: &Ctx) {
    if let Some(ui) = ctx.ui.upgrade() {
        redraw(&ui);
    }
}

/// Builds the fit scene of result `index` from the state's effective layout and shows it.
fn rebuild_fit(ctx: &Ctx, index: usize) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let scene = with_state(|state| {
        let plan = state.shown.as_ref()?;
        let layout = axis::effective_layout_at(state, index)?;
        let (titles, statuses) = (plan.titles.clone(), plan.statuses.clone());
        with_view(|page| page.build_fit(&layout, &titles, &statuses))
    });
    if let Some(scene) = scene {
        with_view(|page| {
            page.scene = Some(scene);
            page.shown = None;
            page.hover = Hover::None;
        });
    }
    redraw(&ui);
}

/// The shown result's layout changed (a box pose, a re-fit): its fit scene is built again and
/// drawn.
pub(in crate::planner) fn fit_changed(ctx: &Ctx) {
    let index = with_view(|page| page.fit_result);
    if let Some(index) = index {
        rebuild_fit(ctx, index);
    } else {
        redraw_now(ctx);
    }
}

/// The stone turned by hand changed the layout of result `index`: its fit scene is built again
/// and drawn.
pub(in crate::planner) fn redraw_result(ctx: &Ctx, index: usize) {
    rebuild_fit(ctx, index);
}

/// The scan layers the frame on screen draws, when the model view shows a scan and one of its
/// layers is on.
pub(super) fn overlay_snapshot(model: &RoughPlanModel<'_>) -> Option<ScanOverlay> {
    let problems = model.get_show_problems();
    let outline = model.get_show_outline();
    if !(problems || outline) {
        return None;
    }
    with_state(|state| {
        let layers = state.shape.scan_layers(&state.history.model.base)?.clone();
        let base = state.shape.readout()?.model.base;
        let factor = layers.scale_for(&base)?;
        Some(ScanOverlay {
            layers,
            base,
            factor,
            problems,
            outline,
        })
    })
}
