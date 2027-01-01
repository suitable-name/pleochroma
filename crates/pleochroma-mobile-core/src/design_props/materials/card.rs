//! The Stone tab's material row and the fact card under it.

use pleochroma_cut_core::{MaterialLookup, critical_angle_deg};
use pleochroma_editor::{
    material_lookup::{
        EditorMaterialLookup, MaterialProblem, MaterialSource, design_stone_material,
    },
    material_reference::{
        GemFacts, Origin, dispersion_chip_text,
        facts::{cleavage_warns, toughness_chip_text},
        family_line,
    },
};

use crate::{app_state::AppState, design_props::trimmed};

/// The end of a built-in material's family line, which the card shows as a tag instead.
const BUILT_IN_SUFFIX: &str = " \u{b7} built-in";

/// What the Stone tab's material row shows for the design's current material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialSummary {
    /// The material's name, or `Not Set`.
    pub title: String,
    /// Its optics in one line, or the sentence saying what to do when none is set.
    pub detail: String,
}

/// The Stone tab's material row for the design as it stands.
#[must_use]
pub fn material_summary(state: &AppState) -> MaterialSummary {
    let design = &state.session.design;
    let Some(name) = design.material.name.clone() else {
        // The reason an unnamed design resolves to nothing is shown, not swallowed.
        let detail = match design_stone_material(design, &state.props.custom_materials) {
            Ok(material) => match material.source() {
                MaterialSource::Guessed { name, index } => {
                    format!(
                        "Looks like {name} (refractive index {}).",
                        trimmed(*index, 4)
                    )
                }
                MaterialSource::Typed(index) => {
                    format!("Refractive index {} only.", trimmed(*index, 4))
                }
                MaterialSource::Named(name) => name.clone(),
            },
            Err(MaterialProblem::NoMaterial(_)) => {
                "Pick a material to score and render this design.".to_owned()
            }
            Err(problem) => problem.sentence(),
        };
        return MaterialSummary {
            title: "Not Set".to_owned(),
            detail,
        };
    };
    let custom_sg = state.props.custom_specific_gravity();
    let lookup =
        EditorMaterialLookup::new(&state.props.custom_materials).with_specific_gravity(&custom_sg);
    let specific_gravity = design.material.effective_specific_gravity_with(&lookup);
    let detail = lookup.lookup(&name).map_or_else(
        || "This material is not in the library.".to_owned(),
        |gem| {
            let optics = format!(
                "RI {:.3} \u{b7} Dispersion {}",
                gem.dispersion.n_d(),
                dispersion_chip_text(&gem)
            );
            specific_gravity.map_or_else(
                || optics.clone(),
                |value| format!("{optics} \u{b7} SG {value:.2}"),
            )
        },
    );
    MaterialSummary {
        title: name,
        detail,
    }
}

/// The facts the Stone tab's material card shows.
///
/// A family line, up to six chips and a line about cleavage and fracture. Every field is
/// empty when the design names no known material (or the fact is not on file).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MaterialIdentity {
    /// `Orthorhombic · biaxial (+)`; a custom material's line ends in `· custom`. The built-in
    /// origin is not part of the line: the card shows it as the `builtin` tag.
    pub family: String,
    /// Whether the material is a built-in one (the card tags it `Built-in`).
    pub builtin: bool,
    /// `RI 2.417`: the effective index, so an RI override shows here.
    pub ri: String,
    /// `Critical 24.4°`, from the effective index.
    pub critical: String,
    /// `Disp. 0.044`: the dispersion between the B and G lines.
    pub dispersion: String,
    /// `SG 3.52`.
    pub specific_gravity: String,
    /// `Mohs 8.5`; empty for a material with no recorded hardness (every custom material).
    pub mohs: String,
    /// `Toughness Poor` or `Toughness Fair–good` (the shared chip text, never
    /// abbreviated); empty for a material no source grades and for a custom material.
    pub toughness: String,
    /// Whether `toughness` names a range, so the chip is too long for half a row and takes a
    /// row of its own.
    pub toughness_is_range: bool,
    /// `Cleavage distinct {110} · fracture uneven to conchoidal`, or the part that is recorded;
    /// empty when neither is.
    pub cleavage_line: String,
    /// Whether the cleavage is strong enough to be a cutting risk (the shared
    /// `cleavage_warns` rule), so the card shows the line as a warning.
    pub cleavage_warns: bool,
}

/// `text` with its first letter in lower case (`Fair to good` becomes `fair to good`).
fn lowercase_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(chars).collect()
    })
}

/// The line under the fact chips: the cleavage and the fracture of `facts`, whichever are
/// recorded.
fn cleavage_line(facts: &GemFacts) -> String {
    match (facts.cleavage.as_deref(), facts.fracture.as_deref()) {
        (Some(cleavage), Some(fracture)) => format!(
            "Cleavage {} \u{b7} fracture {}",
            lowercase_first(cleavage),
            lowercase_first(fracture)
        ),
        (Some(cleavage), None) => format!("Cleavage {}", lowercase_first(cleavage)),
        (None, Some(fracture)) => format!("Fracture {}", lowercase_first(fracture)),
        (None, None) => String::new(),
    }
}

/// The Stone tab's material card for the design as it stands. Cheap (no spectra).
#[must_use]
pub fn material_identity(state: &AppState) -> MaterialIdentity {
    let design = &state.session.design;
    let Some(name) = design.material.name.as_deref() else {
        return MaterialIdentity::default();
    };
    let custom_sg = state.props.custom_specific_gravity();
    let lookup =
        EditorMaterialLookup::new(&state.props.custom_materials).with_specific_gravity(&custom_sg);
    let Some(gem) = lookup.lookup(name) else {
        return MaterialIdentity::default();
    };
    let is_custom = state
        .props
        .custom_materials
        .iter()
        .any(|custom| custom.name.eq_ignore_ascii_case(name));
    let origin = if is_custom {
        Origin::Custom
    } else {
        Origin::Natural
    };
    // The phone has no entry form for a custom material's gem data, so a custom material has
    // none to show.
    let facts = GemFacts::for_material(name, is_custom, None);
    let index = design.effective_refractive_index_with(&state.props.custom_materials);
    let usable = index.is_finite() && index > 1.0;
    let line = family_line(&gem, origin);
    let toughness = toughness_chip_text(&facts).unwrap_or_default();
    MaterialIdentity {
        family: line
            .strip_suffix(BUILT_IN_SUFFIX)
            .map_or_else(|| line.clone(), str::to_owned),
        builtin: !is_custom,
        ri: if usable {
            format!("RI {index:.3}")
        } else {
            String::new()
        },
        critical: if usable {
            format!("Critical {:.1}\u{b0}", critical_angle_deg(index))
        } else {
            String::new()
        },
        dispersion: format!("Disp. {}", dispersion_chip_text(&gem)),
        specific_gravity: design
            .material
            .effective_specific_gravity_with(&lookup)
            .map_or_else(String::new, |value| format!("SG {value:.2}")),
        mohs: facts
            .hardness
            .as_deref()
            .map_or_else(String::new, |hardness| format!("Mohs {hardness}")),
        toughness_is_range: toughness.contains('\u{2013}'),
        toughness,
        cleavage_line: cleavage_line(&facts),
        cleavage_warns: cleavage_warns(&facts),
    }
}
