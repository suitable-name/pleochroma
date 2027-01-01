//! Material/RI and gear-tooth view-model helpers.
//!
//! The built-in and design material combo lists, the RI-source explanation text, and the
//! gear preset/remap-preview helpers the design settings panel's gear control uses.
//!
//! Custom material names are reserved: a custom material may not carry a built-in material's
//! name or one of the combo's sentinel labels ("(none)", "Custom RI...")
//! ([`custom_material_name_problem`]). A stored library that holds a reserved name is renamed
//! once on load to a free numbered name ([`reserved_name_renames`]), and the cutter is told in
//! one visible sentence ([`renamed_materials_sentence`]).

use crate::loading::number_expr::eval_number;
use pleochroma::optics::materials::{
    GemMaterial,
    body_color::{BODY_COLOR_PRESETS, preset_index_for_rgb},
};
use pleochroma_cut_core::MaterialSelection;
use pleochroma_formats::asc::AscParseError;

// The keyed color-entry list every combo uses. The fixed-index functions below are the list's
// fallback before it is shown, the web Custom Material form's color index and the mobile combo.
mod color_entry;
mod gear_preview;
mod swatch;
mod typed_index;
pub use gear_preview::{GearRemapPreviewRow, gear_remap_preview};
pub use swatch::{display_rgb_for_stone, shown_swatch, unresolved_host, variant_swatch};
pub use typed_index::with_typed_index;
pub use color_entry::{
    ColorEntry, ColorEntryItem, across_colors, color_entries, color_entries_for_design,
    direction_colors_text, entry_for_selection, estimated_note, hex_from_rgb,
    legacy_color_on_pleochroic_host, listed_variants, rgb_from_hex, selection_with_entry,
};

/// The gear combo's fixed pill choices, before the combo's own trailing "Custom"
/// entry -- shared by the design settings panel's gear control and the new-design
/// dialog so both present the same list.
pub const GEAR_PRESETS: [i32; 6] = [96, 80, 77, 72, 64, 120];

impl MaterialComboCache {
    /// [`design_material_options`], rebuilt only when `custom`'s own name list has
    /// changed since the last call -- see this type's own doc comment. A design
    /// settings refresh calls this every time; only a save/delete/rename in the
    /// material editor (which changes `custom`'s names) actually pays for a rebuild.
    pub fn options(&mut self, custom: &[GemMaterial]) -> Vec<String> {
        let signature: Vec<String> = custom.iter().map(|m| m.name.clone()).collect();
        if self.signature.as_ref() != Some(&signature) {
            self.options = design_material_options(custom);
            self.signature = Some(signature);
        }
        self.options.clone()
    }
}

/// Caches [`design_material_options`]'s last result, keyed by the custom-material name list it
/// was built from.
///
/// The combo is refreshed on every editor update, but its contents change only when a custom
/// material is saved, deleted or renamed, so the list is rebuilt only then. The key is names
/// only: `design_material_options` lists names alone, so RI and absorption edits do not
/// change it.
///
/// `signature` is `None` until the first build. An empty default would equal the signature of
/// an empty custom list, so the first call would return no options at all.
#[derive(Default)]
pub struct MaterialComboCache {
    signature: Option<Vec<String>>,
    options: Vec<String>,
}

/// The material `ComboBox`'s preset names, in exact index order.
///
/// Index 0 is `"(none)"`. Every following index is a built-in name from
/// [`pleochroma_cut_core::MaterialCatalogue`], sorted by [`compare_material_names`]. Every
/// consumer maps an index back through this function. The list covers every built-in species
/// the renderer supports, because it comes from the catalogue with no custom materials.
///
/// The New Design dialog's material combo lists these names through
/// `EditorModel.new_material_options` (`ui/models/editor.slint`).
#[must_use]
pub fn builtin_preset_names() -> Vec<String> {
    std::iter::once(MATERIAL_NONE_LABEL.to_string())
        .chain(built_in_names_alphabetical())
        .collect()
}

/// How two material names compare in a list the user reads: case-insensitively by the
/// displayed text, with the exact text as the tie-break so the order is deterministic.
///
/// This is the one comparison every material list in the apps uses (the design settings
/// combo, the render combo, the New Design lists, the Rough Planner list, the CLI's
/// "Available" line), so they cannot drift apart.
#[must_use]
pub fn compare_material_names(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

/// Sorts `names` by [`compare_material_names`].
pub fn sort_material_names(names: &mut [String]) {
    names.sort_by(|a, b| compare_material_names(a, b));
}

/// Every built-in material name (the catalogue's own set), alphabetical.
///
/// Read from the cached built-in table, so a list of names builds no catalogue entries.
fn built_in_names_alphabetical() -> Vec<String> {
    let mut names: Vec<String> = GemMaterial::built_in()
        .iter()
        .map(|gem| gem.name.clone())
        .collect();
    sort_material_names(&mut names);
    names
}

/// The render material combo's entries.
///
/// The combo sits in the viewport header on the desktop and the page header in the browser
/// app: every built-in plus every custom material whose name is not already listed, all in one
/// alphabetical list. Custom names are reserved ([`custom_material_name_problem`]), so a custom
/// material does not carry a built-in's name; a custom entry that repeats a listed name is
/// skipped and the first one kept.
#[must_use]
pub fn render_material_options(custom: &[GemMaterial]) -> Vec<String> {
    let mut names = built_in_names_alphabetical();
    for material in custom {
        if !names
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&material.name))
        {
            names.push(material.name.clone());
        }
    }
    sort_material_names(&mut names);
    names
}

/// [`builtin_preset_names`]'s index for `name`. `0` for `None` or an unrecognized name, so the
/// result is never an out-of-range `ComboBox` index.
///
/// Test-only: production code uses [`design_material_index_from_name`], which also covers
/// custom catalogue materials. This built-ins-only form serves the round-trip test.
#[cfg(test)]
#[must_use]
pub fn material_index_from_name(name: Option<&str>) -> i32 {
    let names = builtin_preset_names();
    name.and_then(|n| names.iter().position(|p| p == n))
        .map_or(0, |i| i32::try_from(i).unwrap_or(i32::MAX))
}

/// The inverse of [`material_index_from_name`]: the name at `index` in [`builtin_preset_names`], or
/// `None` for index `0` ("(none)") or an out-of-range index.
///
/// The combo never produces an out-of-range index, so that case is defensive only.
#[must_use]
pub fn material_name_from_index(index: i32) -> Option<String> {
    let names = builtin_preset_names();
    usize::try_from(index)
        .ok()
        .and_then(|i| names.get(i).cloned())
        .filter(|name| name != MATERIAL_NONE_LABEL)
}

/// Parses the Yield form's girdle-width and specific-gravity fields into
/// [`pleochroma_cut_core::Edit::SetGirdleDiameterMm`]/[`pleochroma_cut_core::Edit::SetMaterial`]'s
/// payloads.
///
/// A blank `girdle_diameter_mm` or `specific_gravity_override` parses to `None`, meaning the
/// preset's own figure is used. Anything else must be a positive, finite number.
///
/// The returned [`MaterialSelection`] is `current.with_specific_gravity_override(..)`, so the
/// name and RI override carry through from `current`: the Yield form edits only the girdle width
/// and the specific gravity, never the material.
///
/// # Errors
///
/// A message when a non-blank girdle width or specific-gravity override is not a
/// positive, finite number.
pub fn parse_yield_form(
    girdle_diameter_mm: &str,
    specific_gravity_override: &str,
    current: &MaterialSelection,
) -> Result<(Option<f64>, MaterialSelection), String> {
    let girdle_diameter_mm = if girdle_diameter_mm.trim().is_empty() {
        None
    } else {
        let value = eval_number(girdle_diameter_mm, None)
            .map_err(|error| error.message("Girdle width", girdle_diameter_mm))?;
        if !value.is_finite() || value <= 0.0 {
            return Err("Girdle width must be a positive, finite number.".to_string());
        }
        Some(value)
    };

    let specific_gravity_override = if specific_gravity_override.trim().is_empty() {
        None
    } else {
        let value = eval_number(specific_gravity_override, None)
            .map_err(|error| error.message("Specific gravity", specific_gravity_override))?;
        if !value.is_finite() || value <= 0.0 {
            return Err("Specific gravity override must be a positive, finite number.".to_string());
        }
        Some(value)
    };

    Ok((
        girdle_diameter_mm,
        current.with_specific_gravity_override(specific_gravity_override),
    ))
}

/// Names the source of the design's effective refractive index, shown as "Eff.
///
/// RI" in the design settings panel, so a cutter can see whether the critical angle, MARGIN and
/// renders use the material's real index or a fallback.
///
/// Follows the precedence of `Design::effective_refractive_index_with` exactly (typed override,
/// custom catalogue material, built-in preset, then the legacy imported value), so the text
/// cannot disagree with the number.
#[must_use]
pub fn ri_source_text(material: &MaterialSelection, custom: &[GemMaterial]) -> String {
    if let Some(value) = material.refractive_index_override {
        return format!("typed override ({value:.4})");
    }
    if let Some(name) = material.name.as_deref() {
        if custom.iter().any(|gem| gem.name.eq_ignore_ascii_case(name)) {
            return format!("custom catalog material '{name}'");
        }
        if pleochroma_cut_core::built_in_refractive_index(name).is_some() {
            return format!("built-in material '{name}'");
        }
        return format!(
            "'{name}' is not a recognized material -- falling back to this design's legacy imported value"
        );
    }
    "no material selected -- using this design's legacy imported value".to_string()
}

/// The material combo's leading sentinel label: no material selected.
const MATERIAL_NONE_LABEL: &str = "(none)";

/// The material combo's trailing sentinel label: a typed refractive index with no species.
pub const MATERIAL_CUSTOM_RI_LABEL: &str = "Custom RI...";
const LEGACY_CUSTOM_RI_LABEL: &str = "Custom RI\u{2026}";

/// Why a custom material may not carry a name.
enum CustomNameProblem {
    /// The name is empty after trimming.
    Empty,
    /// The name equals a built-in material's name, ignoring ASCII case.
    BuiltIn,
    /// The name equals one of the material combo's two sentinel labels.
    Reserved,
}

/// Whether `name` equals a built-in material's name, ignoring ASCII case.
fn is_built_in_material_name(name: &str) -> bool {
    GemMaterial::built_in()
        .iter()
        .any(|gem| gem.name.eq_ignore_ascii_case(name))
}

/// Whether `name` equals one of the material combo's two sentinel labels, ignoring ASCII case.
pub(crate) const fn is_reserved_material_label(name: &str) -> bool {
    name.eq_ignore_ascii_case(MATERIAL_NONE_LABEL)
        || name.eq_ignore_ascii_case(MATERIAL_CUSTOM_RI_LABEL)
        || name.eq_ignore_ascii_case(LEGACY_CUSTOM_RI_LABEL)
}

/// Why `name` is not a usable custom material name, ignoring surrounding whitespace.
fn custom_name_problem(name: &str) -> Option<CustomNameProblem> {
    let name = name.trim();
    if name.is_empty() {
        Some(CustomNameProblem::Empty)
    } else if is_built_in_material_name(name) {
        Some(CustomNameProblem::BuiltIn)
    } else if is_reserved_material_label(name) {
        Some(CustomNameProblem::Reserved)
    } else {
        None
    }
}

/// Why `name` cannot name a custom material, as a sentence for the screen; `None` when it can.
///
/// The material lists tell a custom material from a built-in by name alone, so a built-in's name
/// (ignoring ASCII case) and the two combo sentinel labels are reserved: a custom material may
/// not carry one, at creation or in a stored library.
#[must_use]
pub fn custom_material_name_problem(name: &str) -> Option<String> {
    let trimmed = name.trim();
    match custom_name_problem(name)? {
        CustomNameProblem::Empty => Some("A material name is required.".to_string()),
        CustomNameProblem::BuiltIn => Some(format!(
            "'{trimmed}' is a built-in material name. Pick another name."
        )),
        CustomNameProblem::Reserved => Some(format!(
            "'{trimmed}' is a reserved name. Pick another name."
        )),
    }
}

/// The first free numbered name for a custom material that must be renamed: `"{name} 2"`,
/// `"{name} 3"`, and so on, skipping every reserved name and every name in `taken` (ignoring
/// ASCII case).
#[must_use]
pub fn free_custom_material_name(name: &str, taken: &[String]) -> String {
    let base = name.trim();
    let mut number: u32 = 2;
    loop {
        let candidate = format!("{base} {number}");
        let already_taken = taken
            .iter()
            .any(|used| used.eq_ignore_ascii_case(&candidate));
        if !already_taken && custom_name_problem(&candidate).is_none() {
            return candidate;
        }
        number = number.saturating_add(1);
    }
}

/// A custom material renamed on load because its stored name is reserved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialRename {
    /// The stored name, a built-in material's name or a combo sentinel label.
    pub old: String,
    /// The free numbered name the material is stored under instead.
    pub new: String,
}

/// The renames a stored custom-material library needs on load.
///
/// Every stored name that [`custom_material_name_problem`] refuses for being a built-in
/// material's name or a combo sentinel label gets the first free numbered name
/// ([`free_custom_material_name`]) that no stored name and no earlier rename holds. An empty
/// name is not renamed.
#[must_use]
pub fn reserved_name_renames(stored: &[String]) -> Vec<MaterialRename> {
    let mut taken: Vec<String> = stored.to_vec();
    let mut renames = Vec::new();
    for name in stored {
        let reserved = matches!(
            custom_name_problem(name),
            Some(CustomNameProblem::BuiltIn | CustomNameProblem::Reserved)
        );
        if !reserved {
            continue;
        }
        let new = free_custom_material_name(name, &taken);
        taken.push(new.clone());
        renames.push(MaterialRename {
            old: name.clone(),
            new,
        });
    }
    renames
}

/// One sentence for the cutter per rename in `renames`, joined with a space; `None` for none.
///
/// A built-in collision names both materials and says how to keep the custom one; a sentinel
/// rename says why the name changed.
#[must_use]
pub fn renamed_materials_sentence(renames: &[MaterialRename]) -> Option<String> {
    if renames.is_empty() {
        return None;
    }
    let sentences: Vec<String> = renames
        .iter()
        .map(|MaterialRename { old, new }| {
            if is_built_in_material_name(old.trim()) {
                format!(
                    "Your custom material {old} is now called {new}, because {old} is a built-in \
                     material. Designs that use {old} now show the built-in {old}; pick {new} in \
                     the Stone tab to keep yours."
                )
            } else {
                format!(
                    "Your custom material {old} is now called {new}, because {old} is a reserved \
                     name."
                )
            }
        })
        .collect();
    Some(sentences.join(" "))
}

/// The design settings panel's material combo, in the exact order it lists.
///
/// A leading `"(none)"`, then every built-in and custom name in one alphabetical list
/// ([`compare_material_names`]), then a final `"Custom RI..."` sentinel (see
/// [`design_material_name_from_index`]).
///
/// Custom names are reserved ([`custom_material_name_problem`]), so a custom material never has
/// a built-in's name; a custom entry whose name repeats a listed name or a sentinel label is
/// skipped and the first one kept.
///
/// Callers that refresh often should use [`MaterialComboCache::options`], which returns the
/// cached list until the custom names change.
#[must_use]
pub fn design_material_options(custom: &[GemMaterial]) -> Vec<String> {
    let mut names: Vec<String> = built_in_names_alphabetical();
    for material in custom {
        let reserved_label = is_reserved_material_label(material.name.trim());
        let already_listed = names
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&material.name));
        if !reserved_label && !already_listed {
            names.push(material.name.clone());
        }
    }
    sort_material_names(&mut names);
    let mut options: Vec<String> = Vec::with_capacity(names.len() + 2);
    options.push(MATERIAL_NONE_LABEL.to_string());
    options.extend(names);
    options.push(MATERIAL_CUSTOM_RI_LABEL.to_string());
    options
}

/// The inverse of [`design_material_name_from_index`]: `options`' index for `name`, matched
/// case-insensitively against the listed name.
///
/// `0` ("(none)") when `name` is absent or not found.
#[must_use]
pub fn design_material_index_from_name(name: Option<&str>, options: &[String]) -> i32 {
    name.and_then(|n| options.iter().position(|o| o.eq_ignore_ascii_case(n)))
        .map_or(0, |i| i32::try_from(i).unwrap_or(i32::MAX))
}

/// The row of `options` that shows `selection`: its name, "Custom RI..." for a typed index
/// without a name, else 0, "(none)".
#[must_use]
pub fn design_material_index(selection: &MaterialSelection, options: &[String]) -> i32 {
    let name = match (&selection.name, selection.refractive_index_override) {
        (None, Some(_)) => Some(MATERIAL_CUSTOM_RI_LABEL),
        (name, _) => name.as_deref(),
    };
    design_material_index_from_name(name, options)
}

/// The material as a card names it: the name, "Custom RI" for a typed index without a name,
/// "" for none.
#[must_use]
pub fn material_title(selection: &MaterialSelection) -> &str {
    match (&selection.name, selection.refractive_index_override) {
        (Some(name), _) => name,
        (None, Some(_)) => "Custom RI",
        (None, None) => "",
    }
}

/// The name at `index` in `options`, or `None` for index `0` ("(none)"), the trailing
/// `"Custom RI..."` sentinel, or an out-of-range index.
///
/// Selecting `"Custom RI..."` clears `MaterialSelection::name`, so a species with no preset
/// (e.g. garnet) can take a typed refractive index. A listed name names exactly one material:
/// custom names are reserved, so a stored name never differs from its row's label.
#[must_use]
pub fn design_material_name_from_index(index: i32, options: &[String]) -> Option<String> {
    usize::try_from(index)
        .ok()
        .and_then(|i| options.get(i))
        .filter(|name| !is_reserved_material_label(name))
        .cloned()
}

/// Whether two selections name the same material: the names match case-insensitively, and two
/// nameless selections count as the same.
#[must_use]
pub const fn same_material(new: Option<&str>, old: Option<&str>) -> bool {
    match (new, old) {
        (Some(new), Some(old)) => new.eq_ignore_ascii_case(old),
        (None, None) => true,
        _ => false,
    }
}

/// Parses the design settings panel's material combo index and RI override text into a new
/// [`MaterialSelection`].
///
/// The specific gravity override is carried through from `current`, since
/// [`pleochroma_cut_core::Edit::SetMaterial`]
/// replaces the whole selection. Color overrides and variants carry through only while the
/// material stays the same (case-insensitively, [`same_material`]): a color picked for one
/// species does not apply to another.
///
/// An empty override field means `None`, which uses the resolved material's own `n_D`. A
/// non-blank field must be a finite refractive index above 1.0.
///
/// # Errors
///
/// A message when a non-blank RI override is not a finite number greater than 1.0.
pub fn parse_design_material_form(
    combo_index: i32,
    ri_override_text: &str,
    options: &[String],
    current: &MaterialSelection,
) -> Result<MaterialSelection, String> {
    let refractive_index_override =
        with_typed_index(current, ri_override_text)?.refractive_index_override;
    let name = design_material_name_from_index(combo_index, options);
    let keeps_color = same_material(name.as_deref(), current.name.as_deref());
    Ok(MaterialSelection {
        name,
        specific_gravity_override: current.specific_gravity_override,
        refractive_index_override,
        body_color_override: current.body_color_override.filter(|_| keeps_color),
        body_color_bands_override: current
            .body_color_bands_override
            .clone()
            .filter(|_| keeps_color),
        absorption_path_scale_override: current
            .absorption_path_scale_override
            .filter(|_| keeps_color),
        color_pattern_override: current
            .color_pattern_override
            .clone()
            .filter(|_| keeps_color),
        // A variant belongs to its material: kept while the material stays, dropped with it.
        color_variant_override: current
            .color_variant_override
            .clone()
            .filter(|_| keeps_color),
    })
}

/// The design settings panel's color combo options, in the fixed-index contract the web and
/// mobile combos still use.
///
/// The desktop combo lists a material's variants and uses the keyed [`color_entries`] instead.
///
/// `"Material Default"` (index 0, no override) followed by every
/// [`pleochroma::optics::materials::body_color::BODY_COLOR_PRESETS`] label, in
/// that table's own order -- so combo index `i >= 1` is preset `i - 1` -- and a last
/// entry, [`BODY_COLOR_CUSTOM_LABEL`], that opens the hue/saturation/brightness picker
/// ([`body_color_custom_index`]).
#[must_use]
pub fn body_color_options() -> Vec<String> {
    std::iter::once("Material Default".to_string())
        .chain(BODY_COLOR_PRESETS.iter().map(|p| p.label.to_string()))
        .chain(std::iter::once(BODY_COLOR_CUSTOM_LABEL.to_string()))
        .collect()
}

/// The label of the last [`body_color_options`] entry.
pub const BODY_COLOR_CUSTOM_LABEL: &str = "Custom...";

/// The index of the trailing "Custom..." entry of [`body_color_options`]: one past the last
/// preset.
#[must_use]
pub fn body_color_custom_index() -> i32 {
    i32::try_from(BODY_COLOR_PRESETS.len() + 1).unwrap_or(i32::MAX)
}

/// [`body_color_options`]' index for `rgb`.
///
/// `0` for no override, `preset + 1` for a triple that matches a preset exactly, and
/// [`body_color_custom_index`] for a triple that matches none (a color picked with the
/// picker, or typed into a design file by hand).
#[must_use]
pub fn body_color_index_for(rgb: Option<[f32; 3]>) -> i32 {
    rgb.map_or(0, |rgb| {
        preset_index_for_rgb(rgb).map_or_else(body_color_custom_index, |index| {
            i32::try_from(index).unwrap_or(i32::MAX).saturating_add(1)
        })
    })
}

/// The inverse of [`body_color_index_for`] for the fixed entries.
///
/// `None` ("Material Default") for index `0`, an out-of-range index, or the custom index. A
/// custom triple is in no table, so the caller keeps the design's current triple. Otherwise
/// preset `index - 1`'s absorption triple.
#[must_use]
pub fn body_color_from_index(index: i32) -> Option<[f32; 3]> {
    usize::try_from(index)
        .ok()
        .and_then(|i| i.checked_sub(1))
        .and_then(|i| BODY_COLOR_PRESETS.get(i))
        .map(|preset| preset.absorption_rgb)
}

/// `material` with the color the combo's selected `index` stands for, given the design's
/// `current` selection.
///
/// The custom entry keeps the design's current color and pattern under the rules of
/// `selection_with_entry`'s Custom row: a variant only while the material stays, the triple and
/// the L*C*h bands through a change of material (`color_entry::keep_current`). Every other
/// index sets that preset's triple (or none) and DROPS the bands, which would otherwise win
/// over it. A preset replaces the stone's pattern too (the desktop's rule): an intentional
/// plain-color replacement clears the pattern override.
#[must_use]
pub fn with_body_color_choice(
    material: MaterialSelection,
    index: i32,
    current: &MaterialSelection,
) -> MaterialSelection {
    if index == body_color_custom_index() {
        color_entry::keep_current(material, current)
    } else {
        material
            .with_color_pattern(None)
            .with_body_color(body_color_from_index(index))
    }
}

/// The entries of a gear list: the presets in their order, then "Custom".
#[must_use]
pub fn gear_option_labels() -> Vec<String> {
    GEAR_PRESETS
        .iter()
        .map(ToString::to_string)
        .chain(["Custom".to_owned()])
        .collect()
}

/// The presets by size, the order of the Design sheet's segments.
fn sorted_gear_presets() -> [i32; GEAR_PRESETS.len()] {
    let mut sorted = GEAR_PRESETS;
    sorted.sort_unstable();
    sorted
}

/// The segments of the Design sheet: the presets by size, then "Other".
#[must_use]
pub fn gear_segment_labels() -> Vec<String> {
    sorted_gear_presets()
        .iter()
        .map(ToString::to_string)
        .chain(["Other".to_owned()])
        .collect()
}

/// The segment that stands for `gear_teeth`; the last one for a gear that is not a preset.
#[must_use]
pub fn gear_segment_of(gear_teeth: i32) -> i32 {
    let sorted = sorted_gear_presets();
    let at = sorted
        .iter()
        .position(|&g| g == gear_teeth)
        .unwrap_or(sorted.len());
    i32::try_from(at).unwrap_or(i32::MAX)
}

/// The gear combo's index for `gear_teeth`.
///
/// It is a position in [`GEAR_PRESETS`] when it
/// matches exactly, else `GEAR_PRESETS.len()` (the trailing "Custom" entry), matching
/// [`gear_choice_to_teeth`]'s inverse mapping.
#[must_use]
pub fn gear_index_from_teeth(gear_teeth: i32) -> i32 {
    GEAR_PRESETS
        .iter()
        .position(|&g| g == gear_teeth)
        .map_or_else(
            || i32::try_from(GEAR_PRESETS.len()).unwrap_or(i32::MAX),
            |i| i32::try_from(i).unwrap_or(i32::MAX),
        )
}

/// The inverse of [`gear_index_from_teeth`]: resolves the gear combo's selected index
/// (plus, only for the trailing "Custom" entry, the paired text field) to a real gear
/// tooth count.
///
/// `preset_index` outside `0..=GEAR_PRESETS.len()` is defensive-only and
/// falls back to reading `custom_text`, same as an explicit "Custom" pick.
///
/// # Errors
///
/// A message when the custom tooth count is not a positive whole number, or exceeds
/// [`AscParseError::MAX_GEAR_TEETH`], the largest gear the file formats take.
pub fn gear_choice_to_teeth(preset_index: i32, custom_text: &str) -> Result<i32, String> {
    if let Ok(i) = usize::try_from(preset_index)
        && let Some(&teeth) = GEAR_PRESETS.get(i)
    {
        return Ok(teeth);
    }
    parse_gear_teeth(custom_text)
}

/// A typed tooth count.
///
/// # Errors
///
/// The sentences of [`gear_choice_to_teeth`] for a typed count.
pub fn parse_gear_teeth(text: &str) -> Result<i32, String> {
    let teeth: i32 = text
        .trim()
        .parse()
        .map_err(|_| format!("Gear tooth count '{}' is not a whole number.", text.trim()))?;
    if teeth <= 0 {
        return Err("Gear tooth count must be a positive whole number.".to_string());
    }
    let max_teeth = i32::try_from(AscParseError::MAX_GEAR_TEETH).unwrap_or(i32::MAX);
    if teeth > max_teeth {
        return Err(format!(
            "Gear tooth count must be between 1 and {max_teeth}."
        ));
    }
    Ok(teeth)
}

#[cfg(test)]
mod tests;
