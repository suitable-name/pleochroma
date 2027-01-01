//! Publish committed custom material edits to the live render context.

use std::sync::{Arc, Mutex};

use pleochroma::optics::{
    fluorescence::Fluorescence, materials::GemMaterial, zoning::ZonedAbsorption,
};
use pleochroma_editor::material_reference::CustomGemData;

use crate::{
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{
        is_c_axis_override_available, library::detail::show_row_in_its_material,
        render::material::follow_changed_material,
        rough_colour::material_zones::size_relative_materials,
    },
};
use pleochroma_editor::material_lookup::MaterialProblem;

/// Makes `name` the material of a library design on the viewport, once an explicit apply chose
/// it: there is no design to edit, so the view selection is the whole change.
pub(in crate::gui::optics::custom_materials) fn select_in_library_view(
    ctx: &mut RenderContext,
    name: &str,
) {
    name.clone_into(&mut ctx.material_name);
    // `RenderContext::base_material` prefers the override to the name, and a refusal is
    // answered by naming a real material by hand.
    ctx.material_override = None;
    ctx.material_unresolved = None;
    ctx.dirty = true;
}

/// What a save took from the Dispersion section; a tutorial step waits for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui::optics::custom_materials) struct AuthoredDispersion {
    /// Whether the save came from typed dispersion coefficients.
    pub(in crate::gui::optics::custom_materials) typed_coefficients: bool,
    /// Whether the save stored per-axis curves the cutter changed.
    pub(in crate::gui::optics::custom_materials) axis_curve_changed: bool,
}

/// A saved "Save Custom Material": everything the callback needs
/// to apply it, show the right toast and refresh the UI afterward.
pub(in crate::gui::optics::custom_materials) struct SavedCustomMaterial {
    /// The trimmed material name that was actually saved/selected.
    pub(in crate::gui::optics::custom_materials) trimmed_name: String,
    /// Whether this save overwrote an existing custom material of the same
    /// name, rather than adding a new one.
    pub(in crate::gui::optics::custom_materials) overwrote_existing: bool,
    /// The freshly saved material's crystal-axis override availability, to show once the apply
    /// went through. `None` for a plain save, since availability is only meaningful for
    /// whatever material is currently selected.
    pub(in crate::gui::optics::custom_materials) c_axis_available: Option<bool>,
    /// The refreshed custom-material list to push into the material combo.
    pub(in crate::gui::optics::custom_materials) custom_list: Arc<Vec<GemMaterial>>,
    /// Whether the cutter also asked for the material to be applied. Publication does not do
    /// that: the caller asks the design first and switches only when it took the edit.
    pub(in crate::gui::optics::custom_materials) apply_requested: bool,
    /// The specific gravity now on file for this material, read back from
    /// `RenderContext::custom_material_specific_gravity` -- `None` when the
    /// dialog's SG field was left at its "not recorded" sentinel, in which
    /// case the toast says nothing about it.
    pub(in crate::gui::optics::custom_materials) specific_gravity: Option<f64>,
    /// What the save took from the Dispersion section.
    pub(in crate::gui::optics::custom_materials) authored: AuthoredDispersion,
    /// Whether the library row on the picture was resolved again and changed.
    pub(in crate::gui::optics::custom_materials) row_changed: bool,
}

pub(super) struct PersistedOptics {
    pub(super) material: GemMaterial,
    /// The zones as stored, when they scale with the stone.
    pub(super) relative_zones: Option<ZonedAbsorption>,
    pub(super) is_physics: bool,
    pub(super) glow: Fluorescence,
    pub(super) specific_gravity: Option<f64>,
    pub(super) gem_data: Option<CustomGemData>,
    pub(super) authored: AuthoredDispersion,
}

pub(super) fn publish_saved_material(
    render_ctx: &Arc<Mutex<RenderContext>>,
    trimmed: &str,
    optics: PersistedOptics,
    overwrote_existing: bool,
    apply_to_live_render: bool,
) -> SavedCustomMaterial {
    let PersistedOptics {
        material: new_mat,
        relative_zones,
        is_physics,
        glow,
        specific_gravity,
        gem_data,
        authored,
    } = optics;
    // Publication never selects the material: it updates the lists only. Read before `new_mat`
    // moves into `custom_materials` below.
    let c_axis_available = apply_to_live_render.then(|| is_c_axis_override_available(&new_mat));

    let mut ctx = RenderContext::lock(render_ctx);
    // The list is copied only while a job still holds it.
    let materials = Arc::make_mut(&mut ctx.custom_materials);
    if let Some(pos) = materials
        .iter()
        .position(|m| m.name.eq_ignore_ascii_case(trimmed))
    {
        materials[pos] = new_mat;
    } else {
        materials.push(new_mat);
    }
    // The width may have changed while the save ran.
    ctx.relative_zones.set(trimmed, relative_zones);
    size_relative_materials(&mut ctx);
    update_material_details(&mut ctx, trimmed, specific_gravity, gem_data);
    ctx.set_custom_material_physics(trimmed, is_physics);
    ctx.set_custom_material_fluorescence(trimmed, glow);
    // The specific gravity as the render context now holds it: the toast confirms what the carat
    // estimate will use.
    let saved_specific_gravity = ctx.custom_specific_gravity(trimmed);
    // Only the owner of the view writes the override: a library row resolves its material
    // again, a render job keeps its own, and the editor derives the open design's from the
    // design and the list above (`EditorModel.resync_render_material`).
    let row_changed = follow_changed_material(&mut ctx, trimmed);
    // The saved material's zones come back framed to its own axis; while the design carries an
    // axis of its own, a pattern that follows the Crystal Axis must take that one.
    crate::gui::color_pattern::follow::follow_context(&mut ctx);

    let custom_list = ctx.custom_materials.clone();
    drop(ctx);

    SavedCustomMaterial {
        trimmed_name: trimmed.to_owned(),
        overwrote_existing,
        c_axis_available,
        custom_list,
        apply_requested: apply_to_live_render,
        specific_gravity: saved_specific_gravity,
        authored,
        row_changed,
    }
}

fn update_material_details(
    ctx: &mut RenderContext,
    name: &str,
    saved_gravity: Option<f64>,
    saved_gem_data: Option<CustomGemData>,
) {
    let specific_gravity = Arc::make_mut(&mut ctx.custom_material_specific_gravity);
    let gem_data = Arc::make_mut(&mut ctx.custom_material_gem_data);
    specific_gravity.retain(|(stored, _)| !stored.eq_ignore_ascii_case(name));
    gem_data.retain(|(stored, _)| !stored.eq_ignore_ascii_case(name));
    if let Some(gravity) = saved_gravity {
        specific_gravity.push((name.to_owned(), gravity));
    }
    if let Some(data) = saved_gem_data {
        gem_data.push((name.to_owned(), data));
    }
}

/// A successfully applied "Delete Custom Material": everything the callback
/// needs to show the right toast and refresh the UI afterward.
pub(in crate::gui::optics::custom_materials) struct DeletedCustomMaterial {
    /// Whether a custom material of that name actually existed to delete.
    pub(in crate::gui::optics::custom_materials) existed: bool,
    /// The refreshed custom-material list to push into the material combo.
    pub(in crate::gui::optics::custom_materials) custom_list: Arc<Vec<GemMaterial>>,
    /// Whether the deleted material was the one on the picture, so that its owner is asked
    /// for another.
    pub(in crate::gui::optics::custom_materials) was_traced: bool,
}

/// Takes the deleted `name` off the picture, without putting another material in its place:
/// only the owner of the view decides what is shown. `false`, with nothing changed, when the
/// material was not traced or a render job holds the picture.
pub(in crate::gui::optics::custom_materials) fn forget_traced(ctx: &mut RenderContext, name: &str) -> bool {
    let traced = ctx.material_name.eq_ignore_ascii_case(name)
        || ctx
            .material_override
            .as_ref()
            .is_some_and(|m| m.name.eq_ignore_ascii_case(name));
    if !traced {
        return false;
    }
    match ctx.planes_owner {
        // The job keeps the material it was made with.
        PlanesOwner::Job { .. } => return false,
        // The open design is asked by the caller.
        PlanesOwner::Editor { .. } => {}
        PlanesOwner::Catalogue { .. } if ctx.catalogue_row.is_some() => {
            show_row_in_its_material(ctx);
        }
        _ => {
            ctx.material_name.clear();
            ctx.material_override = None;
            ctx.material_unresolved =
                Some(MaterialProblem::NotInCatalog(name.to_owned()).sentence());
        }
    }
    ctx.dirty = true;
    true
}

pub(in crate::gui::optics::custom_materials) fn publish_deleted_material(
    render_ctx: &Arc<Mutex<RenderContext>>,
    name: &str,
    existed: bool,
) -> DeletedCustomMaterial {
    let mut ctx = RenderContext::lock(render_ctx);
    // The list is copied only while a job holds it. `existed` is the answer of the delete
    // transaction.
    let materials = Arc::make_mut(&mut ctx.custom_materials);
    if existed {
        materials.retain(|m| !m.name.eq_ignore_ascii_case(name));
    }
    ctx.set_custom_material_physics(name, false);
    ctx.set_custom_material_fluorescence(name, Fluorescence::new(Vec::new()));
    if existed {
        update_material_details(&mut ctx, name, None, None);
        ctx.relative_zones.set(name, None);
    }
    let was_traced = existed && forget_traced(&mut ctx, name);
    let custom_list = ctx.custom_materials.clone();
    drop(ctx);

    DeletedCustomMaterial {
        existed,
        custom_list,
        was_traced,
    }
}
