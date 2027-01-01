//! Zoned materials in the material editor: the strip of swatches of a zoned material in the Color
//! Pattern section, its "relative to stone" check box, and what a save asks of the zones.
//!
//! The Material Editor's save gets the size rule of the zones from its form and the source of the
//! zones from the material the dialog was opened on.
//!
//! Window-free except [`push_zone_section`], which fills the dialog's section, and
//! [`tell_zone_problems`], which shows a message.
//!
//! A zoned custom material (an adopted "<plan> - <design> color", or a zoned library
//! material) is an ordinary row whose seven-band color is the BASE zone, plus a
//! `material_zoning` row holding all the zones. The Material Editor's transaction
//! (`custom_materials::transaction`) writes the zones with the material, in one step: an edited
//! color goes into the stored base zone and leaves every shaped zone as it was, the check box
//! converts the geometry, and a copy under a new name takes the zones along. This file gives it
//! the request type [`SaveZones`], the zones of a built-in ([`built_in_zoning`]) and the rule
//! for the base zone's bands ([`with_base_bands`]).
//!
//! A built-in with zones (Ametrine) has no vault row: [`built_in_zoning`] reads its zones from the
//! material table, the section shows them read-only, and a save under a new name copies them.

use super::store::StoredZoning;
use crate::{
    MainWindow, ViewportModel, Zoning,
    bridge::render_thread::RenderContext,
    gui::{
        color_pattern::StoredSection, messages::MessageKind,
        optics::crystal_optics::library_load_warning, show_toast,
    },
};
use pleochroma::optics::{
    materials::{GemMaterial, zone_swatches},
    zoning::ZonedAbsorption,
};
use pleochroma_cut_core::rough_plan::zoned_plan::resolve_relative;
pub use pleochroma_editor::material_editor::zone_colors::with_base_bands;
use pleochroma_editor::lch_color::shown_stone_width_mm;
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

crate::gui::window_local::window_local! {
    /// The vault the main window was built with, for the callers of [`registered_vault`]. Set by
    /// [`register_vault`].
    static VAULT: Option<Arc<Mutex<Database>>>, holds: Option::is_some;
}

/// Remembers the main window's vault (called when the custom-material list is built).
pub fn register_vault(db: &Arc<Mutex<Database>>) {
    VAULT.set(Some(Arc::clone(db)));
}

/// The vault [`register_vault`] was given, for code of the window's thread that was handed none.
/// `None` before the main window registered one.
#[must_use]
pub fn registered_vault() -> Option<Arc<Mutex<Database>>> {
    VAULT.with(Clone::clone)
}

pub use super::rescale::size_relative_materials;

/// Says that zones could not be scaled to the stone's width: the first problem of the last
/// sizing of the list, once. The context is locked only to take the problems.
pub fn tell_zone_problems(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let problems = RenderContext::lock(render_ctx)
        .relative_zones
        .take_problems();
    if let Some(warning) = library_load_warning(problems.first(), &[]) {
        show_toast(ui, &warning, MessageKind::Warning);
    }
}

fn to_u8(value: f32) -> u8 {
    pleochroma::cast::f32_to_u8((value.clamp(0.0, 1.0) * 255.0).round())
}

/// The color zones of the built-in material called `name` (ASCII case ignored), or `None` for a
/// built-in without zones (every one but Ametrine) and for any other name.
///
/// `GemMaterial::by_name` also matches substrings, so the name is compared again: a custom
/// material called "Ametrine Dream" must not borrow the zones of Ametrine. The geometry is in
/// millimetres through the stone's centre, so it needs no scaling.
#[must_use]
pub fn built_in_zoning(name: &str) -> Option<ZonedAbsorption> {
    GemMaterial::by_name(name)
        .filter(|material| material.name.eq_ignore_ascii_case(name))
        .and_then(|material| material.zoning)
}

/// The colors of the zones of material `name`, base zone first, each at the face-up path of a
/// stone `width_mm` wide (`0` means the default width).
///
/// The zones are those stored for a custom material (`stored`), else those of the built-in of
/// that name (Ametrine), else none. A "relative to stone" material is scaled to `width_mm` and
/// has no colors when its zones cannot be scaled to it; a built-in's zones are absolute (mm).
#[must_use]
pub fn zone_colors(stored: Option<&StoredZoning>, name: &str, width_mm: f32) -> Vec<[u8; 3]> {
    let colors = |zoning: ZonedAbsorption| -> Vec<[u8; 3]> {
        zone_swatches(&GemMaterial::diamond().with_zoning(zoning), width_mm)
            .into_iter()
            .map(|swatch| swatch.map(to_u8))
            .collect()
    };
    let Some(stored) = stored else {
        return built_in_zoning(name).map_or_else(Vec::new, colors);
    };
    if !stored.relative_to_stone {
        return colors(stored.zoning.clone());
    }
    resolve_relative(&stored.zoning, shown_stone_width_mm(width_mm)).map_or_else(Vec::new, colors)
}

/// The check box after a refresh. `shown` is `(ticked, opened_with)` of a box the open editor
/// draws, else `None`: the cutter's own tick is kept, everything else takes the `stored` value.
const fn relative_after_refresh(shown: Option<(bool, bool)>, stored: bool) -> bool {
    match shown {
        Some((ticked, opened_with)) if ticked != opened_with => ticked,
        _ => stored,
    }
}

/// What the editor's save says about the "zone geometry relative to stone size" check box:
/// `None` while the box is not drawn, so that a hidden box never changes stored zones.
#[must_use]
pub fn relative_choice(ui: &MainWindow) -> Option<bool> {
    let zoning = ui.global::<Zoning>();
    zoning
        .get_show_relative_to_stone()
        .then(|| zoning.get_material_relative_to_stone())
}

/// Fills the dialog's Color Pattern section for the selected material `name`, for a stone
/// `width_mm` wide (`0` means the default width).
///
/// Also sets the "zone geometry relative to stone size" checkbox (never ticked for a built-in)
/// and the stored setting it is compared with. A refresh under the open editor keeps a tick the
/// cutter made.
pub fn push_zone_section(ui: &MainWindow, name: &str, stored: &StoredSection, width_mm: f32) {
    let zoning = ui.global::<Zoning>();
    let shown = (ui.global::<ViewportModel>().get_material_editor_open()
        && zoning.get_show_relative_to_stone())
    .then(|| {
        (
            zoning.get_material_relative_to_stone(),
            zoning.get_material_relative_stored(),
        )
    });
    let relative = stored.zoning().is_some_and(|zones| zones.relative_to_stone);
    zoning.set_material_relative_to_stone(relative_after_refresh(shown, relative));
    zoning.set_material_relative_stored(relative);
    crate::gui::color_pattern::present_section(ui, name, stored, width_mm);
}

/// What the material editor's save asks of the stored zones.
#[derive(Debug, Clone, Copy)]
pub struct SaveZones<'a> {
    /// The (trimmed) name the material is saved under.
    pub name: &'a str,
    /// The material whose zones the dialog showed; a built-in one with zones hands them to the
    /// copy. Empty when the dialog showed none.
    pub source: &'a str,
    /// The dialog's edited seven-band body color, if it has one.
    pub bands: Option<&'a [[f32; 3]]>,
    /// The "zone geometry relative to stone size" checkbox (`None`: not asked, leave as stored).
    pub relative_to_stone: Option<bool>,
    /// The stone width setting, mm (`0` means the default width).
    pub stone_width_mm: f32,
}

#[cfg(test)]
mod tests;
