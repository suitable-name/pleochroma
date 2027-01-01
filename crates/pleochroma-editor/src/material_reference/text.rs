//! The shared wording of the Material Reference.
//!
//! It holds the family line, the Dispersion chip text, the Stone tab's identity card lines
//! ([`material_identity`]), the optic-character and number texts of the table, and the window's
//! own phrases. The desktop, web and mobile front ends and the CLI call these, so one material
//! reads the same everywhere.

use pleochroma::optics::materials::{GemMaterial, OpticalCharacter};
use pleochroma_cut_core::{
    Design,
    material::{SgBasis, built_in_specific_gravity, crystal_system_name},
};

use super::{
    facts::{CustomGemData, NOT_RECORDED, derived_note},
    rows::{Column, Filter, Origin},
};

/// What a table cell shows for a value that is not recorded.
pub const DASH: &str = "\u{2014}";

/// What the table, the header chip and the Optics card show for a birefringence of zero: an
/// isotropic material's birefringence is recorded as "None", never a dash.
pub const NONE_TEXT: &str = "None";

/// The placeholder of the table's search field. It names every field the search reads: name,
/// species, crystal system, optic character and cleavage.
pub const SEARCH_PLACEHOLDER: &str = "Search by name, species, system, optic character or cleavage";

/// What the table's search field matches: the tooltip of the field and the start of what a
/// screen reader says about it.
pub const SEARCH_MATCHES: &str =
    "Matches the name, species, crystal system, optic character and cleavage.";

/// The tooltip of the Dispersion column toggle.
pub const DISPERSION_TOGGLE_TOOLTIP: &str = "B\u{2013}G: the figure gem references print, n at 430.8 nm minus n at 686.7 nm. F\u{2013}C: the optical figure, 486.1 to 656.3 nm, which the Material Editor uses. Both come from this material's index curve.";

/// The crystal family of a material: "Cubic · isotropic · built-in", or
/// "Trigonal · uniaxial (−) · built-in" for a negative uniaxial one.
///
/// It is the crystal system, the optic character in lowercase as [`optic_character_text`]
/// prints it, and "custom" for a material of the user's own, "built-in" for every other
/// origin. A custom system reads "Not recorded" here. Call [`family_line_with_data`] when
/// the user's recorded data is available.
#[must_use]
pub fn family_line(material: &GemMaterial, origin: Origin) -> String {
    family_line_with_data(material, origin, None)
}

/// The crystal system as recorded. A custom material's rendering fallback is not a gem fact.
pub(super) fn crystal_system_text(
    material: &GemMaterial,
    is_custom: bool,
    data: Option<&CustomGemData>,
) -> &'static str {
    if is_custom {
        data.and_then(|data| data.crystal_system)
            .map_or(NOT_RECORDED, crystal_system_name)
    } else {
        crystal_system_name(material.crystal_system)
    }
}

/// The family line with the custom material's recorded crystal system, when available.
/// Built-ins always use their own classification.
#[must_use]
pub fn family_line_with_data(
    material: &GemMaterial,
    origin: Origin,
    data: Option<&CustomGemData>,
) -> String {
    let character = optic_character_text(material.optical_character).to_lowercase();
    let source = if origin == Origin::Custom {
        "custom"
    } else {
        "built-in"
    };
    format!(
        "{} \u{b7} {character} \u{b7} {source}",
        crystal_system_text(material, origin == Origin::Custom, data)
    )
}

/// The Stone tab's identity card lines of the design's material.
///
/// The crystal family (`Trigonal · uniaxial (−) · built-in`, the shared [`family_line`]), its
/// dispersion in the B-G convention (`0.044`) and that chip's tooltip.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MaterialIdentity {
    /// The family line; empty while the design names no known material.
    pub family: String,
    /// The B-G dispersion to three decimals; empty without a known material.
    pub dispersion: String,
    /// The Dispersion chip's tooltip; empty without a known material.
    pub dispersion_tip: String,
}

/// The material called `name` and where it comes from: a custom material first, then a built-in.
fn find_material<'a>(name: &str, custom: &'a [GemMaterial]) -> Option<(&'a GemMaterial, Origin)> {
    custom
        .iter()
        .find(|m| m.name.eq_ignore_ascii_case(name))
        .map(|m| (m, Origin::Custom))
        .or_else(|| {
            GemMaterial::built_in()
                .iter()
                .find(|m| m.name.eq_ignore_ascii_case(name))
                .map(|m| (m, Origin::Natural))
        })
}

/// The Stone tab's identity card lines of `design`'s material. All three fields are empty while
/// the design names no known material.
#[must_use]
pub fn material_identity(design: &Design, custom: &[GemMaterial]) -> MaterialIdentity {
    material_identity_with_data(design, custom, None)
}

/// The Stone tab identity with the named material's recorded data, when available.
/// A built-in always uses the catalogue classification.
#[must_use]
pub fn material_identity_with_data(
    design: &Design,
    custom: &[GemMaterial],
    data: Option<&CustomGemData>,
) -> MaterialIdentity {
    let Some((material, origin)) = design
        .material
        .name
        .as_deref()
        .and_then(|name| find_material(name, custom))
    else {
        return MaterialIdentity::default();
    };
    MaterialIdentity {
        family: family_line_with_data(material, origin, data),
        dispersion: dispersion_chip_text(material),
        dispersion_tip: dispersion_chip_tooltip(material),
    }
}

/// The Dispersion chip's figure: the B-G dispersion of the material's base curve to three
/// decimals ("0.044" for Diamond). The chip's own label and tooltip are the front end's.
#[must_use]
pub fn dispersion_chip_text(material: &GemMaterial) -> String {
    format!("{:.3}", material.dispersion.delta_b_g())
}

/// The F-C dispersion of the material's base curve to three decimals, the figure the Material
/// Editor works in.
#[must_use]
pub fn dispersion_fc_text(material: &GemMaterial) -> String {
    format!("{:.3}", material.dispersion.delta_f_c())
}

/// The optic character as the table prints it: "Isotropic", "Uniaxial (+)", "Biaxial (−)".
#[must_use]
pub const fn optic_character_text(character: OpticalCharacter) -> &'static str {
    match character {
        OpticalCharacter::Isotropic => "Isotropic",
        OpticalCharacter::UniaxialPositive => "Uniaxial (+)",
        OpticalCharacter::UniaxialNegative => "Uniaxial (\u{2212})",
        OpticalCharacter::BiaxialPositive => "Biaxial (+)",
        OpticalCharacter::BiaxialNegative => "Biaxial (\u{2212})",
    }
}

/// The tooltip of the Dispersion chip: the B-G convention, and the F-C figure beside it.
#[must_use]
pub fn dispersion_chip_tooltip(material: &GemMaterial) -> String {
    format!(
        "Dispersion (B\u{2013}G): how much the refractive index differs between violet (G line, 430.8 nm) and red (B line, 686.7 nm) light. It makes the colored flashes (fire). The Material Editor's figure, F\u{2013}C, is {}. See the glossary.",
        dispersion_fc_text(material)
    )
}

/// The basis note of a specific gravity computed from cited figures.
///
/// For example "Derived: midpoint of the cited range 2.80-2.91." `None` when the built-in's
/// figure is cited as printed, and for a name with no built-in specific gravity.
#[must_use]
pub fn sg_basis_note(material_name: &str) -> Option<String> {
    match built_in_specific_gravity(material_name)?.basis {
        SgBasis::Cited => None,
        SgBasis::Derived(note) => Some(derived_note(note)),
    }
}

/// The table's column heading.
#[must_use]
pub const fn column_label(column: Column) -> &'static str {
    match column {
        Column::Name => "Material",
        Column::CrystalSystem => "Crystal System",
        Column::OpticCharacter => "Optic Character",
        Column::Ri => "RI",
        Column::Birefringence => "Biref.",
        Column::Dispersion => "Disp.",
        Column::SpecificGravity => "SG",
        Column::Hardness => "Hardness",
        Column::Toughness => "Toughness",
        Column::Cleavage => "Cleavage",
    }
}

/// The filter chip's label.
#[must_use]
pub const fn filter_label(filter: Filter) -> &'static str {
    match filter {
        Filter::All => "All",
        Filter::Natural => "Natural",
        Filter::Synthetic => "Synthetic",
        Filter::Glass => "Glass",
        Filter::Custom => "My Materials",
    }
}

/// The tooltip of a filter chip.
#[must_use]
pub const fn filter_hint(filter: Filter) -> &'static str {
    match filter {
        Filter::All => "Show every material.",
        Filter::Natural => "Show only natural materials.",
        Filter::Synthetic => "Show only synthetic materials.",
        Filter::Glass => "Show only glasses.",
        Filter::Custom => "Show only your own materials.",
    }
}

/// The window subtitle.
///
/// "{n} built-in materials and {m} of your own. Click a column heading to sort; open a row for
/// its curves, spectra and colors." With no custom material the middle part is left out.
#[must_use]
pub fn subtitle(built_in: usize, custom: usize) -> String {
    if custom == 0 {
        format!(
            "{built_in} built-in materials. Click a column heading to sort; open a row for its curves, spectra and colors."
        )
    } else {
        format!(
            "{built_in} built-in materials and {custom} of your own. Click a column heading to sort; open a row for its curves, spectra and colors."
        )
    }
}

/// The phrase after the count in the footer: "hardest first", "by name", "highest RI first".
#[must_use]
pub const fn sort_phrase(column: Column, descending: bool) -> &'static str {
    match (column, descending) {
        (Column::Name, false) => "by name",
        (Column::Name, true) => "by name, reversed",
        (Column::CrystalSystem, false) => "by crystal system",
        (Column::CrystalSystem, true) => "by crystal system, reversed",
        (Column::OpticCharacter, false) => "by optic character",
        (Column::OpticCharacter, true) => "by optic character, reversed",
        (Column::Ri, false) => "lowest RI first",
        (Column::Ri, true) => "highest RI first",
        (Column::Birefringence, false) => "lowest birefringence first",
        (Column::Birefringence, true) => "highest birefringence first",
        (Column::Dispersion, false) => "lowest dispersion first",
        (Column::Dispersion, true) => "highest dispersion first",
        (Column::SpecificGravity, false) => "lightest first",
        (Column::SpecificGravity, true) => "heaviest first",
        (Column::Hardness, false) => "softest first",
        (Column::Hardness, true) => "hardest first",
        (Column::Toughness, false) => "least tough first",
        (Column::Toughness, true) => "toughest first",
        (Column::Cleavage, false) => "weakest cleavage first",
        (Column::Cleavage, true) => "strongest cleavage first",
    }
}

/// A count with its noun: the singular form for one, the plural form for every other count
/// ("0 materials", "1 material", "2 materials").
#[must_use]
pub fn count_text(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("1 {singular}")
    } else {
        format!("{count} {plural}")
    }
}

/// The footer status line of the table: "1 material, by name. Values are typical for each
/// species; a dash means not recorded."
#[must_use]
pub fn footer_text(shown: usize, column: Column, descending: bool) -> String {
    format!(
        "{}, {}. Values are typical for each species; a dash means not recorded.",
        count_text(shown, "material", "materials"),
        sort_phrase(column, descending)
    )
}

/// The toast after Copy Table: "Copied 1 material as a table." or "Copied 3 materials as a
/// table."
#[must_use]
pub fn copied_text(count: usize) -> String {
    format!(
        "Copied {} as a table.",
        count_text(count, "material", "materials")
    )
}
