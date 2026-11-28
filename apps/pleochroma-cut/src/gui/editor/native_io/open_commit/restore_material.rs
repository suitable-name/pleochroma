//! Restoring the custom material a design file carries a snapshot of.

use crate::{
    MainWindow, PhysicscolorModel,
    bridge::render_thread::RenderContext,
    gui::optics::{physics_state::PHYSICS_COLOR_UI, physics_ui::keep_pending_recipe},
};
use pleochroma::optics::{
    chromophore::ChromophoreCatalogue, fluorescence::Fluorescence, materials::GemMaterial,
};
use pleochroma_cut_core::{
    material::ColorMode,
    native::{
        CustomMaterialSnapshot, MaterialResolution, SnapshotColor, snapshot_color,
        try_gem_material_from_custom_snapshot,
        try_gem_material_from_custom_snapshot_keeping_recipe,
    },
};
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

/// A custom material the opened file carried a snapshot for is registered in this
/// session's custom-material list (replacing a same-named entry), so the design does
/// not silently render as Diamond. Returns the note for the open toast, if any, and
/// whether the material is still unresolved (named, but neither built in nor
/// restorable).
pub(super) fn restore_custom_material(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    snapshot: Option<&CustomMaterialSnapshot>,
    material_name: Option<&str>,
    resolution: MaterialResolution,
    design_width_mm: Option<f64>,
) -> (Option<String>, bool) {
    if let (Some(snapshot), Some(name)) = (snapshot, material_name) {
        // A physics recipe renders from its stored `resolved_bands`. If an older build edited
        // the top-level color (it differs from the fallback the file recorded), the edited
        // color is restored and the user is asked whether to keep the recipe.
        let color = snapshot_color(snapshot);
        let gem: GemMaterial = match try_gem_material_from_custom_snapshot(name, snapshot) {
            Ok(gem) => gem,
            Err(error) => {
                tracing::warn!("Material '{name}': the saved material data is not usable: {error}");
                return (
                    Some(format!(
                        " '{name}' could not be restored from this file's saved material data: \
                         {error}"
                    )),
                    true,
                );
            }
        };
        let edited_elsewhere = matches!(color, SnapshotColor::EditedElsewhere(_));
        let mut ctx = RenderContext::lock(render_ctx);
        let materials = Arc::make_mut(&mut ctx.custom_materials);
        if let Some(pos) = materials
            .iter()
            .position(|m| m.name.eq_ignore_ascii_case(name))
        {
            materials[pos] = gem;
        } else {
            materials.push(gem);
        }
        ctx.set_custom_material_physics(name, matches!(color, SnapshotColor::Physics(_)));
        let catalogue = ChromophoreCatalogue::global();
        let glow = |mode: &ColorMode| mode.fluorescence(catalogue);
        ctx.set_custom_material_fluorescence(
            name,
            match &color {
                SnapshotColor::Physics(mode) => glow(mode),
                _ => Fluorescence::new(Vec::new()),
            },
        );
        ctx.pending_color_choice = match &color {
            SnapshotColor::EditedElsewhere(mode) => {
                try_gem_material_from_custom_snapshot_keeping_recipe(name, snapshot)
                    .ok()
                    .map(|kept| (name.to_string(), kept, glow(mode)))
            }
            _ => None,
        };
        // Without the physics color editor in this build there is nobody to ask: the recipe
        // the file was saved with stays in use, silently apart from the toast note below. The
        // file itself is not touched.
        let keeps_recipe_silently = edited_elsewhere && !PHYSICS_COLOR_UI;
        if keeps_recipe_silently {
            keep_pending_recipe(&mut ctx);
            tracing::info!(
                "Material '{name}': an older version edited its color after the physics recipe \
                 was saved; the saved recipe is kept (this build has no physics color editor)"
            );
        }
        drop(ctx);
        // The material's color pattern, when the file carries one (the library's own wins).
        let pattern_note =
            super::restore_pattern::restore_pattern(render_ctx, name, snapshot, design_width_mm);
        let mut note = format!(" '{name}' was restored from this file's own saved material data.");
        if let Some(sentence) = pattern_note {
            note.push(' ');
            note.push_str(sentence);
        }
        if keeps_recipe_silently {
            note.push_str(
                " Its color was edited by an older version after the original was saved; \
                 the original color is used.",
            );
        } else if edited_elsewhere {
            note.push_str(
                " Its color was changed by an older version since the physics recipe was saved.",
            );
            ui.global::<PhysicscolorModel>()
                .set_color_conflict_name(name.into());
        }
        return (Some(note), false);
    }
    // An unresolved material with no snapshot would otherwise silently become Diamond;
    // the open toast reports it instead (see `MaterialResolution`).
    let unresolved = matches!(resolution, MaterialResolution::Unresolved);
    (unresolved.then(|| format!(" {resolution}")), unresolved)
}
