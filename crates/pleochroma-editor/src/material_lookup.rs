//! Resolve the stone once against the editor catalog, then prepare it for each geometry.
//!
//! [`design_stone_material`] handles the design's own selection. A separate target uses
//! [`resolve_stone_material`] with the same catalog and the original schedule index.
//!
//! # Per-axis dispersion is not authored yet
//!
//! `pleochroma_vault::model::material::CustomMaterialRow::per_axis_dispersion_json` is
//! carried through the library rows, but the Material Editor does not author it yet, and a
//! save keeps the stored value. The core applies a stored curve to the material's extraordinary
//! ray (`pleochroma_cut_core::material`); without one the ray follows the constant
//! `birefringence_delta` approximation.
//!
//! # A custom material's ordinary-ray curve
//!
//! A custom material is either the Cauchy fit of a refractive index and an `n_F - n_C`
//! figure (`GemMaterial::new_custom`) or, when its author typed coefficients in the
//! Material Editor, a Sellmeier or Cauchy model of their own
//! (`GemMaterial::new_custom_with_dispersion`). Either way the curve is the material's
//! `dispersion` field, and every function here returns it unchanged. The one thing that
//! changes it is a design's refractive-index override (`MaterialSelection::
//! apply_overrides`), which moves the curve to the typed index and keeps its dispersion.

mod resolution;

pub use resolution::{
    MaterialProblem, MaterialSource, StoneMaterial, design_host_material, design_stone_material,
    resolve_stone_material,
};
pub(crate) use resolution::{explicit_name, inferred_material, usable_refractive_index};

use pleochroma::{optics::materials::GemMaterial, render_setup::find_material};
use pleochroma_cut_core::{
    Design, MaterialSelection,
    material::{BuiltinMaterials, MaterialLookup},
    native::CustomMaterialSnapshot,
};

/// Built-ins plus whatever custom catalogue materials the caller hands in.
///
/// Custom materials take precedence over built-ins, as in
/// `pleochroma::render_setup::find_material`, so a design resolves the same way in the
/// editor as in the live render. Custom names are reserved
/// ([`crate::material::custom_material_name_problem`]), so a custom material and a built-in
/// cannot share a name.
pub struct EditorMaterialLookup<'a> {
    custom: &'a [GemMaterial],
    /// Opt-in source for a CUSTOM material's specific gravity. `None` unless a caller opts in
    /// via [`Self::with_specific_gravity`]. Built-in names resolve via `BuiltinMaterials`
    /// regardless. Shaped like `RenderContext::custom_material_specific_gravity`, so a live
    /// context can pass it directly.
    specific_gravity_source: Option<&'a [(String, f64)]>,
}

impl<'a> EditorMaterialLookup<'a> {
    /// Builds a lookup with `custom` and no specific-gravity source -- opt in via
    /// [`Self::with_specific_gravity`].
    #[must_use]
    pub const fn new(custom: &'a [GemMaterial]) -> Self {
        Self {
            custom,
            specific_gravity_source: None,
        }
    }

    /// Opts this lookup into resolving a CUSTOM material's specific gravity from `entries`, a
    /// `(name, sg)` list shaped like `RenderContext::custom_material_specific_gravity`.
    #[must_use]
    pub const fn with_specific_gravity(mut self, entries: &'a [(String, f64)]) -> Self {
        self.specific_gravity_source = Some(entries);
        self
    }

    /// Borrows a custom or built-in catalog entry.
    #[must_use]
    pub fn lookup_borrowed(&self, name: &str) -> Option<&'a GemMaterial> {
        find_material(self.custom, name)
    }
}

impl MaterialLookup for EditorMaterialLookup<'_> {
    fn lookup(&self, name: &str) -> Option<GemMaterial> {
        self.lookup_borrowed(name).cloned()
    }

    /// Custom-over-built-in, matching [`Self::lookup`]'s own precedence: a custom
    /// material's own recorded SG (when [`Self::with_specific_gravity`] opted this
    /// lookup into reading it) wins, falling back to the built-in table for a name
    /// that names a built-in preset instead. The case-insensitive scan matches
    /// `RenderContext::custom_specific_gravity`'s own matching convention, so the
    /// two never disagree about what counts as the same name.
    fn specific_gravity(&self, name: &str) -> Option<f64> {
        self.specific_gravity_source
            .and_then(|entries| {
                entries
                    .iter()
                    .find(|(n, _)| n.eq_ignore_ascii_case(name))
                    .map(|(_, sg)| *sg)
            })
            .or_else(|| BuiltinMaterials.specific_gravity(name))
    }
}

/// The catalogue materials and their specific gravities the cutting sheet and the yield
/// readouts resolve against, passed as one value.
///
/// [`Self::lookup`] is the crate's one carat entry: the sheet, the yield readouts and any
/// text sheet rate a design's carat weight through it, so a custom material's recorded
/// specific gravity reaches every estimate the same way. A per-design specific-gravity
/// override still wins, as in [`EditorMaterialLookup`].
#[derive(Debug, Clone, Copy, Default)]
pub struct SheetMaterials<'a> {
    /// The caller's custom catalogue materials, consulted for the refractive index, the
    /// orientation and the carat estimate alike.
    pub custom: &'a [GemMaterial],
    /// The recorded specific gravities of custom materials, as `(name, sg)` pairs.
    pub specific_gravity: &'a [(String, f64)],
}

impl<'a> SheetMaterials<'a> {
    /// The lookup this value stands for: `custom` materials with `specific_gravity` as
    /// their specific-gravity source.
    #[must_use]
    pub const fn lookup(&self) -> EditorMaterialLookup<'a> {
        EditorMaterialLookup::new(self.custom).with_specific_gravity(self.specific_gravity)
    }
}

/// The `(name, specific gravity)` pairs of the custom materials that record one, in the
/// shape [`EditorMaterialLookup::with_specific_gravity`] and the yield readouts take.
///
/// `snapshots` is an iterator of `(name, snapshot)` pairs (a keyed map's entries or a
/// list's items). A snapshot without a specific gravity is left out, so the result names
/// only the materials a carat estimate can rate. The pairs keep the caller's order, so
/// the list is deterministic.
#[must_use]
pub fn custom_specific_gravity<'a>(
    snapshots: impl IntoIterator<Item = (&'a str, &'a CustomMaterialSnapshot)>,
) -> Vec<(String, f64)> {
    snapshots
        .into_iter()
        .filter_map(|(name, snapshot)| {
            snapshot
                .specific_gravity
                .map(|specific_gravity| (name.to_owned(), specific_gravity))
        })
        .collect()
}

/// The specific gravity a stone of `selection` weighs at.
///
/// It is the design's own override, else the figure of the named material, `custom`
/// (`(name, gravity)` pairs, as [`custom_specific_gravity`] gives them) before the built-ins.
/// `None` without either.
///
/// What a caller that needs only the figure hands on, such as a Design Paths run.
#[must_use]
pub fn selection_specific_gravity(
    selection: &MaterialSelection,
    custom: &[(String, f64)],
) -> Option<f64> {
    selection.effective_specific_gravity_with(
        &EditorMaterialLookup::new(&[]).with_specific_gravity(custom),
    )
}

/// The design's girdle width in millimetres when it is usable: positive and finite.
///
/// A non-finite or non-positive width reads as no width set.
/// [`crate::lch_color::stone_width_mm`] takes its stone width through this filter.
#[must_use]
pub fn usable_girdle_mm(girdle_diameter_mm: Option<f64>) -> Option<f64> {
    girdle_diameter_mm.filter(|mm| mm.is_finite() && *mm > 0.0)
}

/// Why the design's color pattern cannot be applied, as a sentence for the screen; `None` when the
/// design has no pattern or the pattern applies.
///
/// The reason depends on the pattern alone, not on the material it would be applied to. The
/// stone then renders in the material's own color, which the sentence says.
#[must_use]
pub fn design_pattern_problem(design: &Design) -> Option<String> {
    // Pattern validity is independent of the catalog. This probe cannot select a trace material.
    resolution::pattern_problem(
        GemMaterial::diamond(),
        design.material.color_pattern_override.as_ref()?,
        design.girdle_diameter_mm.unwrap_or_default(),
    )
}

/// `message` with the design's color-pattern problem ([`design_pattern_problem`]) appended as a
/// further sentence, and whether there was one.
///
/// Every open path's toast goes through this, so the wording stays in one place; a `true` means the
/// toast should be a warning.
#[must_use]
pub fn with_pattern_notice(message: &str, design: &Design) -> (String, bool) {
    design_pattern_problem(design).map_or_else(
        || (message.to_owned(), false),
        |problem| (format!("{message} {problem}"), true),
    )
}

/// How close a design's own refractive index must sit to a built-in preset's for that
/// preset to stand in for an unnamed material.
///
/// Both the resolver and the library badge use [`material_for_refractive_index`].
/// A schedule outside this tolerance gets no automatic match.
pub const MATERIAL_MATCH_TOLERANCE: f64 = 0.02;

/// Infer a built-in from the schedule's `n_d` only when the selection has neither
/// a material name nor a typed refractive index.
///
/// The nearest candidate within [`MATERIAL_MATCH_TOLERANCE`] wins. Ties keep the first
/// preset in candidate order. Returns `None` if no candidate is close enough.
#[must_use]
pub fn material_for_refractive_index(n_d: f64) -> Option<(String, GemMaterial)> {
    let (name, _) = nearest_built_in_material(n_d, MATERIAL_MATCH_TOLERANCE)?;
    let gem = BuiltinMaterials.lookup(&name)?;
    Some((name, gem))
}

/// The built-in species [`nearest_built_in_material`] guesses for a nameless design, from its
/// refractive index alone.
///
/// Guessing is limited to these common species. An exhaustive search names some stones
/// wrongly: at `n_d` 1.76, Benitoite lies closer than Sapphire. Only species a cutter is likely
/// to hold are listed.
const RI_INFERENCE_CANDIDATES: [&str; 13] = [
    "Diamond",
    "Sapphire",
    "Ruby",
    "Emerald",
    "Zircon",
    "Alexandrite",
    "Topaz",
    "Spinel",
    "Quartz",
    "Tourmaline",
    "Tanzanite",
    "Synthetic Moissanite",
    "Cubic Zirconia",
];

/// The built-in preset (from [`RI_INFERENCE_CANDIDATES`]) whose `n_D` is closest to `n_d`, when
/// that distance is within `tolerance`, else `None`.
///
/// Ties keep the first match in list order, so the result is deterministic.
#[must_use]
pub fn nearest_built_in_material(n_d: f64, tolerance: f64) -> Option<(String, f64)> {
    matching_materials(n_d, tolerance)
        .min_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(name, ri, _)| (name.to_owned(), ri))
}

fn matching_materials(n_d: f64, tolerance: f64) -> impl Iterator<Item = (&'static str, f64, f64)> {
    RI_INFERENCE_CANDIDATES
        .into_iter()
        .filter_map(|name| {
            pleochroma_cut_core::built_in_refractive_index(name).map(|ri| (name, ri))
        })
        .map(move |(name, ri)| (name, ri, (ri - n_d).abs()))
        .filter(move |&(_, _, diff)| diff <= tolerance)
}

/// Every [`RI_INFERENCE_CANDIDATES`] preset within `tolerance` of `n_d`, nearest first. The guess
/// badge's tooltip lists these, so a cutter can see what else was close before trusting the
/// nearest name.
#[must_use]
pub fn material_guess_candidates(n_d: f64, tolerance: f64) -> Vec<(String, f64)> {
    let mut matches: Vec<_> = matching_materials(n_d, tolerance).collect();
    matches.sort_by(|a, b| a.2.total_cmp(&b.2));
    matches
        .into_iter()
        .map(|(name, ri, _)| (name.to_string(), ri))
        .collect()
}

/// The inferred-material badge for a design that names no material.
///
/// Returns the guess label (`"Sapphire? (from RI 1.76)"`), the guessed name, and a tooltip
/// listing the other close candidates (`""` when there are none). A named or typed
/// selection, even an invalid one, never gets a guess.
#[must_use]
pub fn material_guess(design: &Design, n_d: f64) -> Option<(String, String, String)> {
    let (name, _) = inferred_material(design, n_d)?;
    Some(material_guess_label(name, n_d))
}

/// Format a guess already checked against the library's custom catalog.
pub(crate) fn material_guess_label(name: String, n_d: f64) -> (String, String, String) {
    let text = format!("{name}? (from RI {n_d:.2})");
    let others: Vec<String> = material_guess_candidates(n_d, MATERIAL_MATCH_TOLERANCE)
        .into_iter()
        .filter(|(candidate, _)| candidate != &name)
        .map(|(candidate, ri)| format!("{candidate} ({ri:.3})"))
        .collect();
    let others_text = if others.is_empty() {
        String::new()
    } else {
        format!("Also within tolerance: {}", others.join(", "))
    };
    (text, name, others_text)
}

/// The inferred-material badge for a material the editor applied when a library design opened
/// (`crate::loading::apply_library_material`).
///
/// Returns the same three strings as [`material_guess`]. `applied` is the name the load applied.
/// The badge shows only while the design still has that material, so a later pick in the Stone
/// tab is never labelled a guess. `None` when nothing was applied.
#[must_use]
pub fn applied_material_guess(
    design: &Design,
    n_d: f64,
    applied: Option<&str>,
) -> Option<(String, String, String)> {
    let applied = applied?;
    let current = design.material.name.as_deref()?;
    if !current.eq_ignore_ascii_case(applied) {
        return None;
    }
    let text = format!("{current}? (from library, RI {n_d:.2})");
    let note = "Applied from the library entry when this design was opened. Pick another \
                material in the Stone tab to change it."
        .to_owned();
    Some((text, current.to_owned(), note))
}

#[cfg(test)]
mod tests;
