//! The live view's scene: the solved design's planes and the scene spec built from them.

use super::{
    design_cache::{live_frosted, live_tools},
    hdr::sync_hdr,
};
use crate::app::{
    Ctx,
    solve::{gave_up, is_solving},
    state::SolveState,
    view_solve::solve_for_view,
};
use pleochroma::geometry::{GpuFacetPlane, tool::ToolPrimitive};
use pleochroma_editor::solve_policy::design_to_gpu_planes_from_solved;
use pleochroma_web_core::{
    host::WorkerPool,
    scene::SceneSpec,
    settings::{SceneInputs, render_material, scene_spec_with_frosting},
};

/// The solved design's planes, or why there are none yet.
fn live_planes(ctx: &Ctx) -> Result<Vec<GpuFacetPlane>, String> {
    let needs_solve = {
        let app = ctx.state.borrow();
        let Some(design) = &app.design else {
            return Err(String::new());
        };
        let current = design.session.current_generation();
        if design.session.design.tiers.is_empty() {
            return Ok(design_to_gpu_planes_from_solved(
                &design.session.design,
                &[],
            ));
        }
        match app.drawn_solve() {
            SolveState::Solved {
                generation, planes, ..
            } if *generation == current => return Ok(planes.clone()),
            SolveState::Failed {
                generation,
                message,
            } if *generation == current => {
                return Err(format!(
                    "The design does not solve, so there is nothing to render: {message}"
                ));
            }
            _ => true,
        }
    };
    if needs_solve && !is_solving(ctx) {
        if let Some(message) = gave_up(ctx) {
            // The solve Worker failed repeatedly: nothing will start another attempt until
            // the design changes or Solve is pressed.
            return Err(format!(
                "The design could not be solved, so there is nothing to render: {message}. \
                 Edit the design or press Solve to try again."
            ));
        }
        // `crate::render::solve_finished` is called when the answer lands.
        solve_for_view(ctx);
    }
    Err("Solving the design...".to_string())
}

/// The live scene for the current state (ignoring the view tab) with the concave tools cut
/// out of its planes -- what the Workers trace -- or why there is none. Also used by the
/// export, which renders the same pair at its own size.
pub fn live_geometry(
    ctx: &Ctx,
    pool: &WorkerPool,
) -> Result<(SceneSpec, Vec<ToolPrimitive>), String> {
    let planes = live_planes(ctx)?;
    if planes.is_empty() {
        return Err("Nothing to render: the design has no facets yet.".to_string());
    }
    let hdr_id = sync_hdr(ctx, pool);
    let tools = live_tools(ctx);
    let frosted = live_frosted(ctx);
    let app = ctx.state.borrow();
    let design = app.design.as_ref().map(|d| &d.session.design);
    let material = render_material(&app.settings, design, &app.custom_materials)?;
    let spec = scene_spec_with_frosting(
        &app.settings,
        &SceneInputs {
            planes: &planes,
            material: &material,
            custom_materials: &app.custom_materials,
            library: &app.custom_records,
            width: app.view.render_width,
            height: app.view.render_height,
            hdr_id,
        },
        &frosted,
    );
    drop(app);
    Ok((spec, tools))
}

/// The stone, material and light of the live view, without a frame size or an HDR map, and
/// the concave tools cut out of the stone: what the Tilt dialog's sweep measures
/// (`crate::metrics::tilt`), which the desktop scores under the lighting preset whatever
/// lights the viewport. (The metrics HUD takes the live scene itself, whose `hdr_id` names
/// the map it is scored under.) The planes are the solved design's, so this starts a solve
/// when there is none for the current design and answers "Solving..." until it lands.
pub fn optics_geometry(ctx: &Ctx) -> Result<(SceneSpec, Vec<ToolPrimitive>), String> {
    let planes = live_planes(ctx)?;
    if planes.is_empty() {
        return Err("Nothing to measure: the design has no facets yet.".to_string());
    }
    let tools = live_tools(ctx);
    // The design's frosting travels in the spec's finishes: the tilt sweep scores the frosted
    // stone the viewport draws (a frosted facet scatters light), and its params name them.
    let frosted = live_frosted(ctx);
    let app = ctx.state.borrow();
    let design = app.design.as_ref().map(|d| &d.session.design);
    let material = render_material(&app.settings, design, &app.custom_materials)?;
    let spec = scene_spec_with_frosting(
        &app.settings,
        &SceneInputs {
            planes: &planes,
            material: &material,
            custom_materials: &app.custom_materials,
            library: &app.custom_records,
            width: app.view.render_width,
            height: app.view.render_height,
            hdr_id: None,
        },
        &frosted,
    );
    Ok((spec, tools))
}
