//! The material catalogue and the edits that choose a material.
//!
//! That covers the rows the picker lists, picking one, the refractive-index override, the
//! body color and the custom materials made in the compact form.
//!
//! A material pick is one undoable edit on the design (the shared transition of
//! `pleochroma_editor::material_pick`: the material, plus the look of a material that has
//! one, such as a schiller), and it also records the pick as the render material name in the
//! settings (the render follows the design while the link is on, see the parent module).
//! Everything here reads and writes through the shared editor helpers, so the rules (what an
//! RI pick keeps, when a typed color survives a species change) are the desktop's.
//!
//! # The body color picker
//!
//! The picker lists the shared keyed color entries of the editor crate
//! (`pleochroma_editor::material::color_entries_for_design`), read-only: the material's own color,
//! its built-in color variants, a variant the design file carries (saved on another device), the
//! nine generic presets on a single-color (isotropic) host only, and, only while the design has
//! one, its Custom Color. The phone has no color editor, so a Custom Color stays as saved and is
//! never offered as something to pick. A pick goes through `selection_with_entry`, so picking a
//! variant copies its whole per-axis tensor into the design (`color_variant_override`) and keeps
//! the material's pleochroism. A tap is the pick itself: picking `Material Default`, a preset or
//! a variant replaces the stone's color pattern, also on the row the design already sits on.

use std::sync::OnceLock;

use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Edit, MaterialLookup, MaterialSelection, built_in_specific_gravity, critical_angle_deg,
};
use pleochroma_editor::{
    material::{body_color_options, with_typed_index},
    material_lookup::{EditorMaterialLookup, design_stone_material},
    material_pick::{combo_pick_edit, material_pick_edit, picked_selection, repeats_selection},
    material_reference::dispersion_chip_text,
};

use crate::{app_state::AppState, design_state::apply_keeping_solve};

mod card;
mod color;
mod custom;
mod details;

pub use card::{MaterialIdentity, MaterialSummary, material_identity, material_summary};
pub(super) use color::body_color_label;
pub use color::{ColorRow, body_color_available, body_color_swatch, color_rows, set_color_entry};
pub use custom::{CustomMaterialInput, add_custom_material, custom_material_from_form};
pub use details::{
    DetailColor, DetailCurve, DetailLine, DetailTick, MaterialDetailsView, material_details,
};

/// How many body colors the custom-material form offers: `Material Default` (clear) and the
/// nine generic presets. The form builds one isotropic color, so it keeps the fixed index
/// contract of `body_color_names`; the design's own picker is keyed ([`color_rows`]).
const PICKABLE_COLORS: usize = 10;

/// One line of the material picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialRow {
    /// The material's name, exactly as the design stores it.
    pub name: String,
    /// The refractive index at the sodium D line, three decimals.
    pub ri_text: String,
    /// The dispersion between the B and G lines (the figure gem references print), three
    /// decimals.
    pub dispersion_text: String,
    /// The specific gravity, two decimals; empty when none is on file.
    pub sg_text: String,
    /// Whether this is a custom material of the session.
    pub is_custom: bool,
    /// Whether this is the design's material.
    pub is_selected: bool,
}

impl MaterialRow {
    /// The supporting line of the row: `RI 2.417 · Dispersion 0.044 · SG 3.52` (no SG part
    /// when none is on file).
    #[must_use]
    pub fn detail_text(&self) -> String {
        let mut text = format!(
            "RI {} \u{b7} Dispersion {}",
            self.ri_text, self.dispersion_text
        );
        if !self.sg_text.is_empty() {
            text.push_str(" \u{b7} SG ");
            text.push_str(&self.sg_text);
        }
        text
    }
}

/// The catalogue facts of one built-in material.
struct BuiltIn {
    name: String,
    ri: f32,
    dispersion: String,
    specific_gravity: Option<f64>,
}

/// Every built-in material, alphabetical (ignoring case). Built once: the table builders
/// allocate, and the picker reads it on every keystroke of the search field.
fn built_ins() -> &'static [BuiltIn] {
    static TABLE: OnceLock<Vec<BuiltIn>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table: Vec<BuiltIn> = GemMaterial::all_materials()
            .iter()
            .map(|gem| BuiltIn {
                name: gem.name.clone(),
                ri: gem.dispersion.n_d(),
                dispersion: dispersion_chip_text(gem),
                specific_gravity: built_in_specific_gravity(&gem.name)
                    .map(|specific_gravity| specific_gravity.representative),
            })
            .collect();
        table.sort_by_key(|material| material.name.to_ascii_lowercase());
        table
    })
}

/// The picker rows whose name contains `query` (ignoring case; a blank query lists
/// everything): the built-in materials alphabetically, then the session's custom ones.
#[must_use]
pub fn material_rows(state: &AppState, query: &str) -> Vec<MaterialRow> {
    let needle = query.trim().to_lowercase();
    let selected = state.session.design.material.name.as_deref();
    let is_selected = |name: &str| selected.is_some_and(|own| own.eq_ignore_ascii_case(name));
    let matches = |name: &str| needle.is_empty() || name.to_lowercase().contains(&needle);

    let built_in = built_ins()
        .iter()
        .filter(|material| matches(&material.name))
        .map(|material| MaterialRow {
            name: material.name.clone(),
            ri_text: format!("{:.3}", material.ri),
            dispersion_text: material.dispersion.clone(),
            sg_text: material
                .specific_gravity
                .map_or_else(String::new, |value| format!("{value:.2}")),
            is_custom: false,
            is_selected: is_selected(&material.name),
        });
    let mut customs: Vec<&GemMaterial> = state
        .props
        .custom_materials
        .iter()
        .filter(|gem| matches(&gem.name))
        .collect();
    customs.sort_by_key(|gem| gem.name.to_ascii_lowercase());
    let custom = customs.into_iter().map(|gem| MaterialRow {
        name: gem.name.clone(),
        ri_text: format!("{:.3}", gem.dispersion.n_d()),
        dispersion_text: dispersion_chip_text(gem),
        sg_text: state
            .props
            .snapshot_for(&gem.name)
            .and_then(|snapshot| snapshot.specific_gravity)
            .map_or_else(String::new, |value| format!("{value:.2}")),
        is_custom: true,
        is_selected: is_selected(&gem.name),
    });
    built_in.chain(custom).collect()
}

/// The name of the built-in or custom material called `wanted` (ignoring case), spelled
/// the way the catalogue spells it.
fn known_material_name(state: &AppState, wanted: &str) -> Option<String> {
    built_ins()
        .iter()
        .map(|material| material.name.as_str())
        .chain(
            state
                .props
                .custom_materials
                .iter()
                .map(|gem| gem.name.as_str()),
        )
        .find(|name| name.eq_ignore_ascii_case(wanted))
        .map(str::to_owned)
}

/// Applies `next` as the design's material: one undoable edit, none when it equals the
/// current selection. A change of material carries the looks as the desktop does
/// (`material_pick_edit`).
///
/// # Errors
///
/// The editor's refusal as a sentence.
pub(super) fn apply_selection(
    state: &mut AppState,
    next: MaterialSelection,
) -> Result<bool, String> {
    let edit = material_pick_edit(&state.session.design, next);
    apply_pick(state, edit)
}

/// Applies a material `edit`, or nothing when it only writes the current selection again.
fn apply_pick(state: &mut AppState, edit: Edit) -> Result<bool, String> {
    if repeats_selection(&state.session.design, &edit) {
        return Ok(false);
    }
    apply_keeping_solve(state, edit)
        .map(|_| true)
        .map_err(|error| error.to_string())
}

/// Makes `name` the design's material (one undoable edit) and the render material name of
/// the settings.
///
/// A plain pick keeps the design's specific-gravity override, keeps a typed color only
/// while the species stays the same, and clears the RI override. The selection is the shared one
/// of a list pick (`picked_selection`): a design that had no material yet keeps its exported
/// refractive index when the pick's own differs. A zoned custom material drops the color
/// fields, and a material with a look switches it on in the same undo step (`combo_pick_edit`).
///
/// # Errors
///
/// A sentence when `name` is not a built-in or session material, or the editor refuses.
pub fn select_material(state: &mut AppState, name: &str) -> Result<bool, String> {
    let wanted = name.trim();
    let canonical = known_material_name(state, wanted)
        .ok_or_else(|| format!("'{wanted}' is not a known material."))?;
    let next = picked_selection(&state.session.design, Some(&canonical));
    let edit = combo_pick_edit(&state.session.design, next, &state.props.custom_materials);
    let changed = apply_pick(state, edit)?;
    state.update_settings(|settings| settings.material_name = canonical);
    Ok(changed)
}

/// Sets the design's refractive-index override from `text`; blank clears it (the
/// material's own index applies). Arithmetic is allowed (`1.5+0.25`).
///
/// # Errors
///
/// A sentence when the text is not a finite number above 1.0, or the editor refuses.
pub fn set_refractive_index_override(state: &mut AppState, text: &str) -> Result<bool, String> {
    let next = with_typed_index(&state.session.design.material, text)?;
    apply_selection(state, next)
}

/// The names of the generic colors the custom-material form offers, `Material Default`
/// (clear) first; the index of a name is the form's [`CustomMaterialInput::color_index`].
///
/// This is not the design's color picker: that one is keyed and per material, see
/// [`color_rows`].
#[must_use]
pub fn body_color_names() -> Vec<String> {
    body_color_options()
        .into_iter()
        .take(PICKABLE_COLORS)
        .collect()
}

/// The design material as the tracer resolves it: a custom material first, then a
/// built-in; a material-less design is resolved by its refractive index when a built-in is
/// close enough. `None` when nothing resolves (a typed index alone has no catalog host).
pub(super) fn resolved_gem(state: &AppState) -> Option<GemMaterial> {
    let custom = &state.props.custom_materials;
    let material = design_stone_material(&state.session.design, custom).ok()?;
    EditorMaterialLookup::new(custom).lookup(material.name())
}

/// The effective refractive index and critical angle line of the Stone tab, empty when the
/// design has no usable index.
#[must_use]
pub(super) fn effective_ri_text(state: &AppState) -> String {
    let index = state
        .session
        .design
        .effective_refractive_index_with(&state.props.custom_materials);
    if index.is_finite() && index > 1.0 {
        format!(
            "Effective RI {index:.4} \u{b7} Critical angle {:.2}\u{b0}",
            critical_angle_deg(index)
        )
    } else {
        String::new()
    }
}
