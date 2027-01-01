//! The design settings panel's color combo with its trailing "Custom..." entry.
//!
//! The combo lists the material's own color, the material's color variants (built in and the
//! cutter's saved ones), the nine generic presets (for a material that looks the same in every
//! direction only) and a last "Custom..." entry: the keyed list of
//! [`pleochroma_editor::material::color_entries_for_design`]. Choosing "Custom..." opens the
//! color editor under the combo (one color row, or one per direction for a pleochroic stone,
//! `render_color::setup_render_color_callbacks`). A design can also carry a color that matches no
//! entry -- one picked from the picture toolbar, a variant that is no longer listed -- and
//! the combo then sits on "Custom...". Applying the panel must KEEP such a color rather than reset
//! the design to the material's own color (the combo is authoritative on Apply), so "Custom..."
//! means "leave the color as it is".
//!
//! The color tiles hand an index back to Rust (`EditorModel.body_color_picked`). The list
//! the user sees is built here ([`shown_colors`]) and remembered for the Slint thread, so the
//! index of an Apply resolves against the SAME list the user actually saw, never against a list
//! rebuilt after the material changed.
//!
//! Everything but the remembered list is a pure function of its inputs so the rule is
//! unit-testable without a window.

use std::{borrow::Cow, cell::RefCell, rc::Rc};

use pleochroma::optics::materials::{GemMaterial, variants::ColorVariant};
use pleochroma_cut_core::{Design, MaterialSelection};
use pleochroma_editor::material::{
    ColorEntry, ColorEntryItem, across_colors, color_entries_for_design, entry_for_selection,
    legacy_color_on_pleochroic_host, listed_variants, selection_with_entry, unresolved_host,
};

use super::{
    material_lookup::design_host_material,
    state::{body_color_custom_index, body_color_index_for, with_body_color_choice},
};
use crate::gui::render::render_body_color;

/// Whether `color` is a body color that matches no preset (so the combo shows its
/// "Custom..." entry).
pub(super) fn is_custom(color: Option<[f32; 3]>) -> bool {
    color.is_some() && body_color_index_for(color) == body_color_custom_index()
}

/// The design's material as the host of its color: the material the design traces
/// (`design_stone_material`), WITHOUT any color override, so its rank and its own tensor are the
/// host's.
///
/// `None` when the design names no resolvable material, and for a design that names none at all:
/// its traced material is only a refractive-index guess, and a variant (or a Custom Color with a
/// rank) must never be stored for a guess. A refusal gives no host either: the combo never
/// offers colors for a stone that does not trace. A custom host is lent from `custom`, not
/// copied.
pub(super) fn host_material<'a>(
    design: &Design,
    custom: &'a [GemMaterial],
) -> Option<Cow<'a, GemMaterial>> {
    design_host_material(design, custom)
}

/// What the combo shows for the design on the bench ([`shown_colors`]).
pub(super) struct ShownColors {
    /// The rows, in combo order; Custom is last. Shared with the remembered list: a hit hands
    /// the same rows out without copying them.
    pub(super) items: Rc<Vec<ColorEntryItem>>,
    /// The second half of each row's tile: the color across the crystal axis of a pleochroic
    /// entry, else the row's own swatch (`None`: no swatch, as for Custom). Same length as `items`.
    pub(super) across: Rc<Vec<Option<[u8; 3]>>>,
    /// The row that shows the design's own color.
    pub(super) selected: usize,
    /// The design carries a legacy single color on a pleochroic material: the Stone tab shows the
    /// "Legacy Color: No Pleochroism" note with "Convert".
    pub(super) legacy_note: bool,
    /// The design holds a snapshot of a saved variant whose stored color has changed since: the
    /// Stone tab shows "Variant Changed: Update" next to the combo.
    pub(super) stale_variant: bool,
}

/// What a list was built from: it is rebuilt only when one of these changes, not on every panel
/// refresh (a refresh runs after every edit).
#[derive(Debug, Clone, PartialEq)]
struct ShownKey {
    /// The material the rows were drawn for: they read its color, its crystal frame and its
    /// rank.
    host: GemMaterial,
    /// The legacy preset triple of the design (the "Legacy" row exists only for it).
    legacy_triple: Option<[f32; 3]>,
    /// The design stores the N-band form of the old L*C*h editor (no "Legacy" row then, even for
    /// a preset triple).
    legacy_bands: bool,
    /// The saved variants themselves (key, label and tensor), not only their number, so an
    /// in-place edit or rename of one rebuilds the list and its swatch.
    saved_variants: Vec<ColorVariant>,
}

impl ShownKey {
    /// The key of the list built for `host` and `design`.
    fn of(host: &GemMaterial, design: &Design, saved_variants: &[ColorVariant]) -> Self {
        Self {
            host: host.clone(),
            legacy_triple: design.material.body_color_override,
            legacy_bands: has_legacy_bands(design),
            saved_variants: saved_variants.to_vec(),
        }
    }

    /// Whether [`Self::of`] of these inputs would equal this key, compared in place without
    /// copying any tensor. The cheap fields go first, the whole host after them.
    fn matches(
        &self,
        host: &GemMaterial,
        design: &Design,
        saved_variants: &[ColorVariant],
    ) -> bool {
        self.host.name == host.name
            && self.host.absorption_unit == host.absorption_unit
            && self.legacy_triple == design.material.body_color_override
            && self.legacy_bands == has_legacy_bands(design)
            && self.host == *host
            && self.saved_variants == saved_variants
    }
}

/// The design stores the N-band form of the old L*C*h editor.
fn has_legacy_bands(design: &Design) -> bool {
    design
        .material
        .body_color_bands_override
        .as_ref()
        .is_some_and(|bands| !bands.is_empty())
}

/// Whether the design's color is a snapshot of a saved variant that no longer matches the stored
/// one.
///
/// The choice's key is a saved variant of `saved_variants` whose tensor, unit, reference width or
/// label differs (a rename is a change: "Update" refreshes the name the design shows). A variant
/// that was deleted, or a built-in or Custom Color, is never stale (there is nothing to update
/// from).
pub(super) fn variant_is_stale(
    material: &MaterialSelection,
    saved_variants: &[ColorVariant],
) -> bool {
    let Some(choice) = &material.color_variant_override else {
        return false;
    };
    saved_variants
        .iter()
        .find(|variant| variant.key == choice.key)
        .is_some_and(|stored| {
            stored.absorption != choice.absorption
                || stored.unit != choice.unit
                || stored.reference_path_mm.to_bits() != choice.reference_path_mm.to_bits()
                || stored.label != choice.label
        })
}

/// The list the combo was last given, and the variants behind its rows.
#[derive(Clone)]
struct Shown {
    key: ShownKey,
    items: Rc<Vec<ColorEntryItem>>,
    across: Rc<Vec<Option<[u8; 3]>>>,
    variants: Vec<ColorVariant>,
    /// How many times this slot's list was rebuilt (the first build counts).
    #[cfg(test)]
    builds: u32,
    /// How many calls reused the list since its last rebuild.
    #[cfg(test)]
    hits: u32,
}

/// The combo's list as the Slint thread last saw it (see the module doc). It is carried by the
/// editor state of the window whose combo it describes, so two windows never share a list.
#[derive(Clone, Default)]
pub(in crate::gui::editor) struct ShownList(RefCell<Option<Shown>>);

/// The combo's rows for `design`, remembered for [`with_color_row`].
///
/// `custom` is the catalogue of custom materials; `saved_variants` the cutter's saved color
/// variants (they are listed for their own material only).
pub(super) fn shown_colors(
    list: &ShownList,
    design: &Design,
    custom: &[GemMaterial],
    saved_variants: &[ColorVariant],
) -> ShownColors {
    let host = host_material(design, custom).unwrap_or_else(|| Cow::Owned(unresolved_host()));
    let legacy_note = legacy_color_on_pleochroic_host(&design.material, &host);
    let stale_variant = variant_is_stale(&design.material, saved_variants);
    let mut slot = list.0.borrow_mut();
    #[cfg(test)]
    let builds_before = slot.as_ref().map_or(0, |shown| shown.builds);
    // A hit compares the inputs in place; the owned key (a copy of the host and of every saved
    // variant) is built only when the list is rebuilt.
    let shown = match slot.take() {
        Some(shown) if shown.key.matches(&host, design, saved_variants) => {
            #[cfg(test)]
            let shown = Shown {
                hits: shown.hits + 1,
                ..shown
            };
            shown
        }
        _ => {
            let items = color_entries_for_design(&host, saved_variants, &design.material);
            let variants = listed_variants(&host, saved_variants);
            Shown {
                across: Rc::new(across_colors(&host, &items, &variants)),
                items: Rc::new(items),
                variants,
                key: ShownKey::of(&host, design, saved_variants),
                #[cfg(test)]
                builds: builds_before + 1,
                #[cfg(test)]
                hits: 0,
            }
        }
    };
    let selected = entry_for_selection(&design.material, &shown.items);
    let items = Rc::clone(&shown.items);
    let across = Rc::clone(&shown.across);
    *slot = Some(shown);
    ShownColors {
        items,
        across,
        selected,
        legacy_note,
        stale_variant,
    }
}

/// The entry at combo `index` of the list last shown, with the variants behind it; `None` before
/// any list was shown or for an index outside it.
fn shown_entry(list: &ShownList, index: i32) -> Option<(ColorEntry, Vec<ColorVariant>)> {
    let at = usize::try_from(index).ok()?;
    let slot = list.0.borrow();
    let shown = slot.as_ref()?;
    Some((shown.items.get(at)?.entry.clone(), shown.variants.clone()))
}

/// The design's color face up: the swatch of its row in `shown`, else, for a color no tile
/// shows, the color at the design's own width. `None` when neither is known.
pub(super) fn design_swatch(
    design: &Design,
    custom: &[GemMaterial],
    shown: &ShownColors,
) -> Option<[u8; 3]> {
    shown
        .items
        .get(shown.selected)
        .and_then(ColorEntryItem::swatch_rgb)
        .or_else(|| {
            let width_mm = pleochroma::cast::f64_to_f32(design.girdle_diameter_mm.unwrap_or(0.0));
            render_body_color::shown_swatch(
                &design.material,
                width_mm,
                host_material(design, custom).as_deref(),
            )
        })
}

/// The row of the list last shown that shows `current`'s color; 0 before any list was shown.
pub(super) fn own_row(list: &ShownList, current: &MaterialSelection) -> i32 {
    list.0.borrow().as_ref().map_or(0, |shown| {
        i32::try_from(entry_for_selection(current, &shown.items)).unwrap_or(0)
    })
}

/// `material` with the color of row `color_index` of the list last shown ([`selection_with_entry`]).
/// `current` is the design's selection. A Custom row keeps the design's own color (a variant while
/// the material stays, the triple and the L*C*h editor's bands through a change of material name);
/// a variant or preset pick replaces it.
///
/// While the design has a color pattern (and the material stays) its color is the pattern's: the
/// combo is greyed beside it and its (stale) row is not applied, so the color and the pattern are
/// kept like a "Custom" row keeps them (an RI override never drops the pattern).
///
/// Before any list was shown the index falls back to the fixed-index contract
/// ([`with_body_color_choice`]).
pub(super) fn with_color_row(
    list: &ShownList,
    material: MaterialSelection,
    current: &MaterialSelection,
    color_index: i32,
) -> MaterialSelection {
    // A pick keeps a pattern only while the material stays the same.
    if material.color_pattern_override.is_some() {
        return selection_with_entry(material, &ColorEntry::Custom, current, &[]);
    }
    match shown_entry(list, color_index) {
        Some((entry, variants)) => selection_with_entry(material, &entry, current, &variants),
        // A row the shown list does not have is no choice: the color stays as it is.
        None if list.0.borrow().is_some() => {
            selection_with_entry(material, &ColorEntry::Custom, current, &[])
        }
        None => with_body_color_choice(material, color_index, current),
    }
}

#[cfg(test)]
mod tests;
