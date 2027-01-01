//! Shows a resolved library stone and the viewport's material, shared by the local and remote
//! detail-load paths so both can never drift apart. The planes themselves come from
//! `resolve_catalogue_planes_with_frosting`; this module also rebuilds angle-table planes for
//! it.

use super::target::DetailRequest;
pub(super) use crate::bridge::render_thread::DesignFileMaterial;
use crate::{
    LibraryModel, MainWindow, SettingsModel, TiltModel, ViewportModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{
        editor::{CataloguePlanes, GeometryFidelity},
        is_c_axis_override_available,
        library::status::{self, StatusOwner},
        render::{fit_view, stone_effects},
    },
};
use pleochroma::geometry::{
    cuts::{FacetSpec, StandardGemCuts},
    plane::GpuFacetPlane,
};
use pleochroma_cut_core::StoneRenderEffects;
use pleochroma_solid::preview::StoneGeometryBuf;
use slint::{ComponentHandle, SharedString};
use std::sync::{Arc, Mutex};
use tracing::{error, info};

mod material;
pub(super) use material::apply_catalogue_material;
pub(in crate::gui) use material::{refresh_row_material, show_row_in_its_material};

impl From<&CataloguePlanes> for DesignFileMaterial {
    /// The material facts of a resolved catalogue design; the angle-table path has none, so
    /// it converts to the default.
    fn from(resolved: &CataloguePlanes) -> Self {
        Self {
            selection: resolved.material.clone(),
            custom_snapshot: resolved.custom_material.clone(),
            girdle_mm: resolved.girdle_diameter_mm,
        }
    }
}

/// A resolved library design on its way to the picture.
pub(super) struct ResolvedStone {
    pub(super) planes: CataloguePlanes,
    /// Ascending indices of the frosted planes.
    pub(super) frosted: Vec<u32>,
    pub(super) refractive_index: Option<String>,
    /// The material the design's stored preview pictures were rendered in.
    /// [`apply_catalogue_material`] tries it before the refractive-index guess.
    pub(super) preview_material: Option<String>,
}

/// Writes the four `detail_geometry_*` values of the pane for `planes` and returns why the
/// stone is approximate, when it is.
pub(super) fn show_geometry(ui: &MainWindow, planes: &CataloguePlanes) -> Option<String> {
    let (measured, status) = geometry_label(planes);
    let model = ui.global::<LibraryModel>();
    model.set_detail_geometry_measured(measured);
    model.set_detail_geometry_ready(!planes.planes.is_empty());
    model.set_detail_geometry_failed(planes.planes.is_empty());
    model.set_detail_geometry_status(status);
    match planes.fidelity() {
        GeometryFidelity::Approximate(reason) => Some(reason.to_owned()),
        GeometryFidelity::Measured | GeometryFidelity::Schedule => None,
    }
}

/// The pane of a design whose stone could not be built at all.
pub(super) fn show_no_geometry(ui: &MainWindow, message: &str) {
    let model = ui.global::<LibraryModel>();
    model.set_detail_geometry_measured(false);
    model.set_detail_geometry_ready(false);
    model.set_detail_geometry_failed(true);
    model.set_detail_geometry_status("The 3D preview is unavailable.".into());
    status::set(
        ui,
        StatusOwner::Detail,
        format!("Could not build the picture of this design: {message}"),
    );
}

/// Shows the stone of `target`: the geometry flags and texts of the pane, the picture and its
/// material. The caller redraws the solid layer.
pub(super) fn show_resolved_stone(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    target: DetailRequest,
    stone: Result<ResolvedStone, String>,
) {
    match stone {
        Err(message) => {
            error!(
                "Resolving the planes of diagram #{} failed: {message}",
                target.entry_id
            );
            show_no_geometry(ui, &message);
        }
        Ok(stone) => {
            let reason = show_geometry(ui, &stone.planes);
            apply_reconstructed_planes(ui, render_ctx, target, stone);
            if let Some(reason) = reason {
                status::set(ui, StatusOwner::Detail, reason);
            }
        }
    }
}

/// Claims the viewport's stone for catalogue row `entry_id`: planes, tools and frosted planes.
///
/// The editor's viewport claims its stone the same way. `claim_active_geometry` resets the
/// frosting, so the frosted planes are set only after an accepted claim. Returns whether the
/// claim was accepted.
pub(super) fn claim_catalogue_stone(
    ctx: &mut RenderContext,
    entry_id: i64,
    stone: StoneGeometryBuf,
    design_gear: Option<(u32, f64)>,
) -> bool {
    let StoneGeometryBuf {
        planes,
        tools,
        placements,
        frosted,
        preform_plane_count,
    } = stone;
    let claimed = ctx.claim_active_geometry(
        Arc::new(planes),
        Arc::new(tools),
        placements,
        preform_plane_count,
        design_gear,
        PlanesOwner::Catalogue { entry_id },
    );
    if claimed {
        ctx.claim_active_frosted(frosted);
    }
    claimed
}

/// Claims the viewport for the resolved stone of `target`.
///
/// Applying claims the shared plane slot, as `push_viewport_after_background_solve` does. An
/// open Tilt Performance dialog then does not keep showing the previous design's curves.
pub(super) fn apply_reconstructed_planes(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    target: DetailRequest,
    stone: ResolvedStone,
) {
    let entry_id = target.entry_id;
    // The cutter asked for the editor's design while these planes were on their way: they leave
    // the picture, its material and a job's view alone.
    if target.picture_is_declined(ui) {
        return;
    }
    let ResolvedStone {
        planes: catalogue,
        frosted,
        refractive_index,
        preview_material,
    } = stone;
    let design_material = DesignFileMaterial::from(&catalogue);
    let CataloguePlanes {
        planes,
        gear_teeth,
        gear_index_offset,
        render_tools: tools,
        render_placements: tool_placements,
        preform_plane_count: preform_planes,
        ..
    } = catalogue;

    info!(
        "Reconstructed {} 3D facet planes for diagram #{}",
        planes.len(),
        entry_id
    );

    // Keep the editor's viewport if its live controls cannot be settled yet.
    // This is a worker landing, so no typed text is applied.
    if !crate::gui::editor::drain_queued_edits(ui) {
        crate::gui::show_toast(
            ui,
            crate::gui::editor::BUSY_EDIT_TEXT,
            crate::gui::messages::MessageKind::Warning,
        );
        return;
    }
    // A job's view ends first, so the cutter's own look is back before this row claims the
    // viewport and writes its material over it. The view ends without touching the editor.
    crate::gui::render_jobs::view::session::end(
        ui,
        crate::gui::render_jobs::view::session::EndReason::LibrarySelected,
    );
    // The stone is framed unless the cutter has zoomed. Measured before the render context
    // is locked, since it builds the stone's solid.
    let framing = fit_view::auto_frame_distance(ui, render_ctx, &planes);
    let mut ctx = RenderContext::lock(render_ctx);
    // An explicit Library selection takes the viewport, also from a design loaded in the
    // editor, which reclaims it on its next load or edit. The planes and tools go in
    // together, so they never mix two designs. A planar design claims no tools.
    // A click opens the row for editing, and this row's own planes can land after the opened
    // design has. The editor's design of this very row (with or without unsaved changes: the row a
    // design came from never covers it) then keeps the picture, so the view-only row is not put
    // back over it.
    let editor_holds_row = crate::gui::editor::editor_holds_row(entry_id);
    let held_by_editor = matches!(ctx.planes_owner, PlanesOwner::Editor { .. }) && editor_holds_row;
    let claimed = !held_by_editor
        && claim_catalogue_stone(
            &mut ctx,
            entry_id,
            StoneGeometryBuf {
                planes,
                tools,
                placements: tool_placements,
                frosted,
                preform_plane_count: preform_planes,
            },
            Some((gear_teeth, gear_index_offset)),
        );
    // The planes can also land between the opened design and its first solve: the editor holds
    // the row but does not own the picture yet. The row then shows the stone until that solve
    // lands, and the claim leaves no take-over mark, so the solve is not held off the picture
    // (`RenderContext::library_took_over_since`).
    if claimed && editor_holds_row {
        ctx.catalogue_over_generation = None;
    }
    let (resolved_material, c_axis_available, stone_width_mm) = if claimed {
        let resolved = apply_catalogue_material(
            &mut ctx,
            refractive_index.as_deref(),
            preview_material.as_deref(),
            &design_material,
        );
        // A library design is not editable and has no stone effects of its own. The Stone
        // tab's effects reset to the defaults, so the editor design's values do not leak
        // onto it. The width is the design file's girdle width when it has one (set by
        // `apply_catalogue_material`), otherwise 7 mm.
        stone_effects::apply_effects_to_context(&mut ctx, &StoneRenderEffects::default());
        // Re-checked under the lock: the cutter may have zoomed while the stone was measured.
        if let Some(framing) = framing
            && fit_view::is_unzoomed(ctx.distance)
        {
            ctx.distance = framing.distance;
            ctx.frame_shift = framing.shift;
            fit_view::note_auto_framed(framing.distance);
        }
        ctx.dirty = true;
        // The crystal-axis control follows the material this row is traced as.
        let c_axis_available = ctx
            .material_override
            .as_ref()
            .is_some_and(is_c_axis_override_available);
        // The viewport now shows a Library row, drawn whole: the picture drops its
        // "Cut: ..." pill (the Cut slider belongs to the editor's design), and the Diagram, which
        // needs the editor's design, gives way to Solid (see `push_viewport_owner`).
        crate::gui::editor::push_viewport_owner(ui, ctx.planes_owner);
        (resolved, c_axis_available, ctx.stone_width_mm)
    } else {
        (None, false, 0.0)
    };
    drop(ctx);
    if claimed {
        push_claimed_stone_controls(ui, render_ctx, stone_width_mm, c_axis_available);
    }
    if let Some(name) = resolved_material {
        show_resolved_material(ui, render_ctx, &name);
    }
    if !claimed {
        return;
    }

    // A no-op re-sweep when the planes did not change: `AxesCacheKey` hashes them.
    if ui.global::<TiltModel>().get_dialog_open() {
        ui.global::<TiltModel>().invoke_request_tilt_profile_axes();
    }
}

/// Pushes the controls that follow a claimed Library stone: the zones and effects for its
/// width, the crystal-axis availability and the color readouts. Runs after the render context
/// is unlocked.
fn push_claimed_stone_controls(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    stone_width_mm: f32,
    c_axis_available: bool,
) {
    crate::gui::rough_colour::material_zones::tell_zone_problems(ui, render_ctx);
    stone_effects::push_effects_to_controls(ui, &StoneRenderEffects::default());
    crate::gui::render::stone_width::push_shown_width(ui, stone_width_mm);
    ui.global::<SettingsModel>()
        .set_c_axis_override_available(c_axis_available);
    // The color readouts show the color at this size, and the color control now
    // targets the view (a library design is never edited).
    ui.global::<ViewportModel>().invoke_render_color_refresh();
}

/// Shows `name` as the Material dropdown's selection and the Stone tab's material facts.
fn show_resolved_material(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>, name: &str) {
    // The shown name is set as well as the traced material, since they are separate state.
    // A name the list does not hold gives the place -1.
    crate::gui::startup_settings::show_traced_material(ui, name);
    // The Stone tab's material facts follow the material the library row is shown in.
    let (custom, custom_gem, custom_sg) = {
        let ctx = RenderContext::lock(render_ctx);
        (
            ctx.custom_materials.clone(),
            ctx.custom_material_gem_data.clone(),
            ctx.custom_material_specific_gravity.clone(),
        )
    };
    crate::gui::editor::push_gem_card(ui, Some(name), &custom, &custom_gem, &custom_sg);
}

/// Whether the detail pane may call a record's geometry measured, and the status line it shows.
/// Only [`GeometryFidelity::Measured`] is measured; a rebuilt stone says its depths are
/// approximate, an approximate stand-in says why, and unusable frosting is named.
pub(super) fn geometry_label(resolved: &CataloguePlanes) -> (bool, SharedString) {
    let (measured, mut status) = match resolved.fidelity() {
        GeometryFidelity::Measured => (true, String::new()),
        GeometryFidelity::Schedule => (
            false,
            "Reconstructed from the cutting instructions. Facet depths are approximate.".to_owned(),
        ),
        GeometryFidelity::Approximate(reason) => (false, format!("Approximate preview. {reason}")),
    };
    if resolved.finishes_unavailable {
        status.push_str(" Facet finishes are not available.");
    }
    (measured, status.into())
}

/// Builds a design's 3D facet planes from its shape, gear and facet specs.
///
/// Supplied angles and gear take precedence over a display-only standard shape.
pub fn reconstruct_planes(
    shape: Option<&str>,
    index_gear: Option<&str>,
    facet_specs: &[FacetSpec],
) -> Vec<GpuFacetPlane> {
    let Some(gear_num) = library_gear_teeth(index_gear) else {
        tracing::warn!(gear = ?index_gear, "invalid gear tooth count in library angles");
        return Vec::new();
    };
    if !facet_specs.is_empty() {
        return StandardGemCuts::try_from_database_angles(facet_specs, gear_num).unwrap_or_else(
            |error| {
                tracing::warn!(%error, "invalid library angle geometry");
                Vec::new()
            },
        );
    }
    let shape = shape.unwrap_or_default().to_ascii_lowercase();
    if ["emerald", "baguette", "rect"]
        .into_iter()
        .any(|name| shape.contains(name))
    {
        StandardGemCuts::emerald_cut()
    } else {
        StandardGemCuts::standard_round_brilliant()
    }
}

/// Maps tier/slot frosting onto the angle-table plane order. A bad tier or slot
/// makes the finish unavailable rather than applying it to an unrelated plane.
pub(in crate::gui) fn table_frosted_planes<'a>(
    tier_counts: &[usize],
    plane_count: usize,
    tiers: impl Iterator<Item = (u32, &'a [u32])>,
) -> Option<Vec<u32>> {
    if tier_counts.iter().sum::<usize>() != plane_count {
        return None;
    }
    let mut planes = Vec::new();
    for (tier, slots) in tiers {
        let tier = usize::try_from(tier).ok()?;
        let count = *tier_counts.get(tier)?;
        let offset: usize = tier_counts[..tier].iter().sum();
        if slots.is_empty() {
            for plane in offset..offset + count {
                planes.push(u32::try_from(plane).ok()?);
            }
        } else {
            for &slot in slots {
                let slot = usize::try_from(slot).ok()?;
                if slot >= count {
                    return None;
                }
                planes.push(u32::try_from(offset + slot).ok()?);
            }
        }
    }
    planes.sort_unstable();
    planes.dedup();
    Some(planes)
}

fn library_gear_teeth(text: Option<&str>) -> Option<u32> {
    let Some(text) = text else { return Some(96) };
    text.trim()
        .parse()
        .ok()
        .filter(|count| (1..=pleochroma::geometry::cuts::MAX_GEAR_TEETH).contains(count))
}

#[cfg(test)]
mod tests;
