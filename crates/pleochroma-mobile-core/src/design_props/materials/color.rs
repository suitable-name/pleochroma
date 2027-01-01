//! The body color picker: its rows, the label and swatch of the design's color, and a pick.

use pleochroma::optics::materials::{
    GemMaterial,
    body_color::preset_label_for_rgb,
    variants::{
        ColorVariant, MATERIAL_DEFAULT_LABEL, TensorRank, VariantProvenance, built_in_variants,
        host_rank,
    },
};
use pleochroma_cut_core::{
    MaterialSelection,
    material::{CUSTOM_VARIANT_KEY, CUSTOM_VARIANT_LABEL, VariantChoice},
};
use pleochroma_editor::material::{
    ColorEntry, ColorEntryItem, color_entries_for_design, entry_for_selection, listed_variants,
    selection_with_entry,
};

use super::{apply_selection, resolved_gem};
use crate::app_state::AppState;

/// What the picker's Custom Color row says: the phone cannot edit it.
const CUSTOM_COLOR_DETAIL: &str =
    "The color saved in this design. It stays as it is; edit it on the desktop.";

/// The host the color picker and the Stone tab's color label are worked out against.
///
/// A named design's own material (`None` when it resolves to nothing). A design with no
/// material name gets an isotropic stand-in: it is offered the plain list (Material Default,
/// the presets, Custom Color) and never a variant, because a variant stored on a guessed host
/// would apply to another rank after the next index change.
fn color_host(state: &AppState) -> Option<GemMaterial> {
    let named = state
        .session
        .design
        .material
        .name
        .as_deref()
        .is_some_and(|name| !name.trim().is_empty());
    if named {
        resolved_gem(state)
    } else {
        Some(GemMaterial::new_custom("", 1.5, 0.0, 0.0, [0.0; 3]))
    }
}

/// Whether a body color can be set: not for a material whose color comes from its zones,
/// unless the stone carries its own color pattern (the pattern is what a pick replaces).
#[must_use]
pub fn body_color_available(state: &AppState) -> bool {
    state
        .session
        .design
        .material
        .color_pattern_override
        .is_some()
        || resolved_gem(state).is_none_or(|gem| gem.zoning.is_none())
}

/// The label of the design's body color: `Material Default`, a variant's or a preset's name,
/// or `Custom Color`.
///
/// A single color on a host with per-direction colors reads as the picker row that shows it,
/// `Legacy: <color> (No Pleochroism)`, and a variant the picker does not list for the host (its
/// rank no longer accepts it) reads as the `Custom Color` row that shows it.
///
/// Cheap (no spectra are worked out), because the Stone tab asks for it on every refresh.
#[must_use]
pub(in crate::design_props) fn body_color_label(state: &AppState) -> String {
    let selection = &state.session.design.material;
    if let Some(choice) = &selection.color_variant_override {
        return if variant_is_listed(state, choice) {
            choice.label.clone()
        } else {
            CUSTOM_VARIANT_LABEL.to_owned()
        };
    }
    if selection
        .body_color_bands_override
        .as_ref()
        .is_some_and(|bands| !bands.is_empty())
    {
        return CUSTOM_VARIANT_LABEL.to_owned();
    }
    let Some(rgb) = selection.body_color_override else {
        return MATERIAL_DEFAULT_LABEL.to_owned();
    };
    let Some(label) = preset_label_for_rgb(rgb) else {
        return CUSTOM_VARIANT_LABEL.to_owned();
    };
    let single_color_host = color_host(state)
        .as_ref()
        .is_none_or(|gem| host_rank(gem) == TensorRank::Isotropic);
    if single_color_host {
        label.to_owned()
    } else {
        format!("Legacy: {label} (No Pleochroism)")
    }
}

/// Whether the picker lists the design's variant `choice` under its own name: the Custom Color
/// and a variant the host does not accept are shown by the `Custom Color` row instead.
///
/// Checks only what the picker's list checks (`listed_variants`: the key, the material and
/// `validate_for`), no spectra.
fn variant_is_listed(state: &AppState, choice: &VariantChoice) -> bool {
    if choice.key == CUSTOM_VARIANT_KEY {
        return true;
    }
    let Some(host) = color_host(state) else {
        return true;
    };
    let carried = carried_variants(&state.session.design.material, &host);
    listed_variants(&host, &carried)
        .iter()
        .any(|variant| variant.key == choice.key)
}

/// One row of the body color picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorRow {
    /// The color's name (Title Case): `Material Default`, `Padparadscha`, `Red`, `Custom Color`.
    pub label: String,
    /// One line about the color: what each direction looks like for a variant with
    /// per-direction colors, whether it is estimated, and so on.
    pub detail: String,
    /// Whether this row shows the design's current color.
    pub is_selected: bool,
}

/// What the picker offers for the design as it stands.
struct ColorList {
    /// The variants a pick may copy in (the host's built-in ones and the design's own).
    variants: Vec<ColorVariant>,
    /// The rows, in picker order.
    items: Vec<ColorEntryItem>,
    /// The position of the row that shows the design's color.
    current: usize,
}

/// The design's own color variant as a listable one, when it is neither a Custom Color nor one
/// of the host's built-in variants (a variant saved on another device): the design file carries
/// the whole tensor, so the phone can list it under its own name. Empty otherwise.
fn carried_variants(selection: &MaterialSelection, host: &GemMaterial) -> Vec<ColorVariant> {
    let Some(choice) = &selection.color_variant_override else {
        return Vec::new();
    };
    if choice.key == CUSTOM_VARIANT_KEY
        || built_in_variants(&host.name)
            .iter()
            .any(|variant| variant.key == choice.key)
    {
        return Vec::new();
    }
    vec![ColorVariant {
        key: choice.key.clone(),
        label: choice.label.clone(),
        material: host.name.clone(),
        absorption: choice.absorption.clone(),
        unit: choice.unit,
        reference_path_mm: choice.reference_path_mm,
        provenance: VariantProvenance::User,
    }]
}

/// The picker's rows for the design, `None` when its material resolves to nothing.
///
/// The editor's keyed list with the phone's rules applied: Custom is listed only while the
/// design's color is the Custom one (there is no editor to make another), under its
/// `Custom Color` name; a material whose color is its zones keeps `Material Default` as the one
/// choice, which restores the zones.
fn color_list(state: &AppState) -> Option<ColorList> {
    let host = color_host(state)?;
    let selection = &state.session.design.material;
    let carried = carried_variants(selection, &host);
    let mut items = color_entries_for_design(&host, &carried, selection);
    let shown = items
        .get(entry_for_selection(selection, &items))?
        .entry
        .clone();
    let zoned = host.zoning.is_some();
    items.retain(|item| match &item.entry {
        ColorEntry::MaterialDefault => true,
        ColorEntry::Custom => shown == ColorEntry::Custom,
        ColorEntry::Variant { .. } | ColorEntry::Preset(_) => !zoned,
    });
    if let Some(row) = items
        .iter_mut()
        .find(|item| item.entry == ColorEntry::Custom)
    {
        CUSTOM_VARIANT_LABEL.clone_into(&mut row.label);
        CUSTOM_COLOR_DETAIL.clone_into(&mut row.tooltip);
    }
    let current = items
        .iter()
        .position(|item| item.entry == shown)
        .unwrap_or(0);
    Some(ColorList {
        variants: listed_variants(&host, &carried),
        items,
        current,
    })
}

/// The body color picker's rows for the design.
///
/// `Material Default`, the material's built-in variants, a variant the design file carries, the
/// generic presets (single-color materials only) and, while the design has one, its
/// `Custom Color`. Empty when the material resolves to nothing. Compute it when the picker opens
/// or the design changes, not per frame: every row's detail is worked out from its spectrum.
#[must_use]
pub fn color_rows(state: &AppState) -> Vec<ColorRow> {
    let Some(list) = color_list(state) else {
        return Vec::new();
    };
    let current = list.current;
    list.items
        .into_iter()
        .enumerate()
        .map(|(position, item)| ColorRow {
            label: item.label,
            detail: item.tooltip,
            is_selected: position == current,
        })
        .collect()
}

/// Sets the design's body color to row `index` of [`color_rows`].
///
/// The pick goes through the editor's `selection_with_entry`: `Material Default` and a preset
/// replace the stone's color pattern as the desktop does (a plain color is an intentional
/// replacement; `Material Default` restores the material's own color, its zones for a zoned
/// material), a variant is copied into the design as a snapshot and keeps the material's
/// pleochroism, and the Custom Color row keeps the color the design has.
///
/// On the phone a tap is the pick itself, never an untouched Apply of the row the design
/// already sits on: `selection_with_entry` keeps the stone's color pattern when the picked row
/// is that row, so a tap on `Material Default`, a preset or a variant clears the pattern there
/// too.
///
/// # Errors
///
/// A sentence when `index` names no row, the material's color comes from its zones (and the
/// stone has no pattern of its own to replace), or the editor refuses.
pub fn set_color_entry(state: &mut AppState, index: i32) -> Result<bool, String> {
    if !body_color_available(state) {
        return Err(
            "This material's color comes from its zones, so it cannot be recolored.".to_owned(),
        );
    }
    let unavailable = || "That color is not available.".to_owned();
    let list = color_list(state).ok_or_else(unavailable)?;
    let item = usize::try_from(index)
        .ok()
        .and_then(|position| list.items.get(position))
        .ok_or_else(unavailable)?;
    let current = &state.session.design.material;
    let mut next = selection_with_entry(current.clone(), &item.entry, current, &list.variants);
    if next == *current
        && item.entry != ColorEntry::Custom
        && current.color_pattern_override.is_some()
    {
        next = current.clone().with_color_pattern(None);
    }
    apply_selection(state, next)
}

/// The face-up color of the design's body color as sRGB bytes, `None` for Custom Color (which has
/// no swatch of its own) or when the material resolves to nothing.
///
/// Works out the picker's list, so it is as costly as [`color_rows`]: ask only when the design's
/// material selection changed.
#[must_use]
pub fn body_color_swatch(state: &AppState) -> Option<[u8; 3]> {
    let list = color_list(state)?;
    list.items.get(list.current)?.swatch_rgb()
}
