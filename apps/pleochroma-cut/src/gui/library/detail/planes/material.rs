//! The material and size of the library detail's stone.

use super::DesignFileMaterial;
use crate::{
    bridge::render_thread::{PlanesOwner, RenderContext, RowMaterial},
    gui::{
        batch::catalogue_material::{FileMaterial, design_file_material},
        editor::material_lookup::{MATERIAL_MATCH_TOLERANCE, material_for_refractive_index},
        rough_colour::material_zones::size_relative_materials,
    },
};
use pleochroma::{optics::materials::GemMaterial, render_setup::find_material};
use pleochroma_editor::material_lookup::MaterialProblem;
use pleochroma_vault::model::material_match::usable_index;
use std::sync::Arc;

/// Updates the viewport with the file's resolved material, if it names one.
fn apply_design_file_material(
    ctx: &mut RenderContext,
    design: &DesignFileMaterial,
) -> Option<Result<String, MaterialProblem>> {
    let selection = design.selection.as_ref()?;
    match design_file_material(
        selection,
        design.custom_snapshot.as_ref(),
        &ctx.custom_materials,
        design.girdle_mm,
    ) {
        FileMaterial::Unnamed => None,
        FileMaterial::Found { name, material } => Some(Ok(install_material(ctx, name, *material))),
        FileMaterial::Refused(problem) => Some(Err(problem)),
    }
}

/// Resolves this row as the library batches do. The library's named material takes
/// precedence, with the file's data available when the library lacks it. A persisted
/// preview pick comes next, then a built-in that fits the index. If none applies,
/// the context records why the design cannot be traced.
///
/// The width is set first, the zones that scale with the stone follow it, then the material is
/// resolved; the override is this function's and nobody replaces it.
pub(in crate::gui::library::detail) fn apply_catalogue_material(
    ctx: &mut RenderContext,
    refractive_index: Option<&str>,
    preview_material: Option<&str>,
    design: &DesignFileMaterial,
) -> Option<String> {
    ctx.catalogue_row = Some(Arc::new(RowMaterial {
        refractive_index: refractive_index.map(str::to_owned),
        preview_material: preview_material.map(str::to_owned),
        file: design.clone(),
    }));
    let name = resolve_catalogue_material(ctx, refractive_index, preview_material, design);
    ctx.catalogue_own_material = name
        .as_ref()
        .and(ctx.material_override.as_ref())
        .map(|material| Arc::from(material.name.as_str()));
    name
}

/// Shows the library row on the picture in its own material again. `false`, with nothing
/// changed, when no row is on it.
pub(in crate::gui) fn show_row_in_its_material(ctx: &mut RenderContext) -> bool {
    if !matches!(ctx.planes_owner, PlanesOwner::Catalogue { .. }) {
        return false;
    }
    let Some(row) = ctx.catalogue_row.clone() else {
        return false;
    };
    let before = (
        ctx.material_name.clone(),
        ctx.material_override.clone(),
        ctx.material_unresolved.clone(),
    );
    apply_catalogue_material(
        ctx,
        row.refractive_index.as_deref(),
        row.preview_material.as_deref(),
        &row.file,
    );
    let changed = before.0 != ctx.material_name
        || before.1 != ctx.material_override
        || before.2 != ctx.material_unresolved;
    if changed {
        ctx.dirty = true;
    }
    changed
}

/// The same after a change of the material list, but only while the row shows its own
/// material. A material the cutter picked for the row stays.
pub(in crate::gui) fn refresh_row_material(ctx: &mut RenderContext) -> bool {
    // A pick on the Stone tab names the material only: it clears both.
    let shows_its_own = ctx.material_override.is_some() || ctx.material_unresolved.is_some();
    shows_its_own && show_row_in_its_material(ctx)
}

fn resolve_catalogue_material(
    ctx: &mut RenderContext,
    refractive_index: Option<&str>,
    preview_material: Option<&str>,
    design: &DesignFileMaterial,
) -> Option<String> {
    ctx.stone_width_mm = design.stone_width_mm();
    size_relative_materials(ctx);
    let refusal = match apply_design_file_material(ctx, design) {
        Some(Ok(name)) => return Some(name),
        Some(Err(problem)) if design.custom_snapshot.is_some() => {
            refuse(ctx, problem.sentence());
            return None;
        }
        Some(Err(problem)) => Some(problem),
        None => None,
    };
    if let Some(name) = preview_material.map(str::trim).filter(|name| !name.is_empty()) {
        if let Some(material) = find_material(&ctx.custom_materials, name).cloned() {
            return Some(install_material(ctx, name.to_owned(), material));
        }
        // An unavailable persisted name ends resolution. The previous row's material is cleared.
        let problem = refusal.unwrap_or_else(|| MaterialProblem::NotInCatalog(name.to_owned()));
        refuse(ctx, problem.sentence());
        return None;
    }

    let index = usable_index(refractive_index);
    if let Some((name, material)) = index.and_then(material_for_refractive_index) {
        return Some(install_material(ctx, name, material));
    }
    let sentence = match (refusal, index) {
        (Some(problem), _) => problem.sentence(),
        (None, Some(index)) => format!(
            "This design's refractive index ({index:.4}) matches no built-in preset within \
             {MATERIAL_MATCH_TOLERANCE:.2}. Pick a material in the Material list of the \
             Stone tab -- rendering it as something else would give you the optics of a \
             different stone."
        ),
        (None, None) => "This design records no usable refractive index, so there is no \
             honest material to render it in. Pick one in the Material list of the Stone tab."
            .to_owned(),
    };
    refuse(ctx, sentence);
    None
}

fn install_material(ctx: &mut RenderContext, name: String, material: GemMaterial) -> String {
    ctx.material_unresolved = None;
    ctx.material_name.clone_from(&name);
    ctx.material_override = Some(material);
    name
}

fn refuse(ctx: &mut RenderContext, sentence: String) {
    ctx.material_name.clear();
    ctx.material_override = None;
    ctx.material_unresolved = Some(sentence);
}

#[cfg(test)]
mod tests;
