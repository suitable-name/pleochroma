//! The cutter's own materials, in two halves: [`read_custom_catalog`] takes them out of the
//! library and may run on any thread, [`publish_custom_catalog`] shows them in the window.

use crate::{
    MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        custom_material_startup::{
            initial_custom_gem_data, initial_custom_materials_and_specific_gravity,
        },
        messages::MessageKind,
        optics::crystal_optics::{
            custom_material_fluorescence_from_rows, custom_material_physics_from_rows,
            library_load_warning,
        },
        rough_colour::{
            material_zones::{size_relative_materials, tell_zone_problems},
            store::attach_zoning_reporting,
        },
        show_toast,
        startup_settings::refresh_material_options,
    },
};
use pleochroma::optics::{materials::GemMaterial, zoning::ZonedAbsorption};
use pleochroma_vault::{db::sqlite::Database, model::material::CustomMaterialRow};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

/// The cutter's own materials as the library holds them, zones on, ready to be shown.
#[derive(Debug, Default)]
pub(in crate::gui) struct CustomCatalog {
    /// The library's rows.
    pub(in crate::gui) rows: Vec<CustomMaterialRow>,
    /// The materials of the rows, with their stored zones.
    pub(in crate::gui) materials: Vec<GemMaterial>,
    /// Name and specific gravity of the materials that record one.
    pub(in crate::gui) specific_gravities: Vec<(String, f64)>,
    /// What the cutter is told about rows that could not be used in full.
    pub(in crate::gui) warning: Option<String>,
    /// The zones that are stored relative to the stone, by material.
    pub(in crate::gui) relative: BTreeMap<String, ZonedAbsorption>,
    /// One entry per damaged row that was left out: its name, when it can be read.
    pub(in crate::gui) damaged: Vec<Option<String>>,
}

/// What the cutter is told about the damaged rows that were left out; `None` for none.
fn damaged_sentence(damaged: &[Option<String>]) -> Option<String> {
    const NAMED: usize = 5;
    match damaged {
        [] => None,
        [Some(name)] => Some(format!(
            "The material '{name}' in your library is damaged and was left out."
        )),
        [None] => Some("A material in your library is damaged and was left out.".to_owned()),
        _ => {
            let count = damaged.len();
            let names: Vec<&str> = damaged
                .iter()
                .filter_map(Option::as_deref)
                .take(NAMED)
                .collect();
            let head = format!("{count} materials in your library are damaged and were left out");
            if names.is_empty() {
                return Some(format!("{head}."));
            }
            let more = count - names.len();
            let rest = if more == 0 {
                String::new()
            } else {
                format!(", and {more} more")
            };
            Some(format!("{head}: {}{rest}.", names.join(", ")))
        }
    }
}

/// Reads the own materials and their zones. Writes nothing.
///
/// A relative-to-stone material is scaled to `stone_width_mm` (`0` = the default width). Takes
/// no lock and touches no window.
///
/// # Errors
///
/// The materials cannot be read.
pub(in crate::gui) fn read_custom_catalog(
    db: &Database,
    stone_width_mm: f64,
) -> anyhow::Result<CustomCatalog> {
    let read = db.read_custom_materials()?;
    let (rows, damaged) = (read.rows, read.damaged);
    let (mut materials, specific_gravities) = initial_custom_materials_and_specific_gravity(&rows);
    let report = attach_zoning_reporting(db, &mut materials, stone_width_mm);
    // A damaged zone row leaves its material in the base color, and per-axis curves in the
    // wrong order are not used: say so (the first of each).
    let sentences: Vec<String> = damaged_sentence(&damaged)
        .into_iter()
        .chain(library_load_warning(report.skipped.first(), &rows))
        .collect();
    let warning = (!sentences.is_empty()).then(|| sentences.join(" "));
    Ok(CustomCatalog {
        rows,
        materials,
        specific_gravities,
        warning,
        relative: report.relative,
        damaged,
    })
}

/// Puts `catalog` into the render context and the material pickers.
///
/// The materials named in `embedded` are the open design's own: what the context holds of them
/// stays beside the library's. No lock is held while the window is written. An open Material
/// Reference is told after the pickers.
pub(in crate::gui) fn publish_custom_catalog(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    embedded: &[String],
    catalog: CustomCatalog,
) {
    let CustomCatalog {
        rows,
        materials,
        specific_gravities,
        warning,
        relative,
        damaged: _,
    } = catalog;
    let shown = {
        let mut ctx = RenderContext::lock(render_ctx);
        let is_embedded = |name: &str| embedded.iter().any(|alias| alias == name);
        let mut render_mats = materials;
        render_mats.extend(
            ctx.custom_materials
                .iter()
                .filter(|gem| is_embedded(&gem.name))
                .cloned(),
        );
        let mut specific_gravity = specific_gravities;
        specific_gravity.extend(
            ctx.custom_material_specific_gravity
                .iter()
                .filter(|(name, _)| is_embedded(name))
                .cloned(),
        );
        let mut gem_data = initial_custom_gem_data(&rows);
        gem_data.extend(
            ctx.custom_material_gem_data
                .iter()
                .filter(|(name, _)| is_embedded(name))
                .cloned(),
        );
        let mut physics = custom_material_physics_from_rows(&rows);
        physics.extend(
            ctx.custom_material_physics
                .iter()
                .filter(|name| is_embedded(name))
                .cloned(),
        );
        let mut fluorescence = custom_material_fluorescence_from_rows(&rows);
        fluorescence.extend(
            ctx.custom_material_fluorescence
                .iter()
                .filter(|(name, _)| is_embedded(name))
                .cloned(),
        );
        ctx.custom_materials = Arc::new(render_mats);
        ctx.custom_material_specific_gravity = Arc::new(specific_gravity);
        ctx.custom_material_gem_data = Arc::new(gem_data);
        ctx.custom_material_physics = Arc::new(physics);
        ctx.custom_material_fluorescence = Arc::new(fluorescence);
        // The list is new: its zones get the stone's width.
        let unit = ctx.relative_zones.carried_into(relative, embedded);
        ctx.relative_zones.replace_all(unit);
        size_relative_materials(&mut ctx);
        Arc::clone(&ctx.custom_materials)
    };
    refresh_material_options(ui, &shown);
    crate::gui::material_reference::materials_changed();
    if let Some(text) = warning {
        show_toast(ui, &text, MessageKind::Warning);
    }
    tell_zone_problems(ui, render_ctx);
}

#[cfg(test)]
mod tests;
