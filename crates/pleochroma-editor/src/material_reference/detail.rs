//! [`MaterialDetail`]: everything the Material Details page shows for one material, as plain data.
//!
//! Every chart is a path string in a 0..100 viewbox (see [`super::curves`]), every number a text,
//! so the desktop, the web app and the Android app only draw it. Built-in and custom materials
//! share one shape: a field a custom material does not have reads "Not recorded". A material
//! that fails `GemMaterial::validate`, or names a biaxial optic character without its beta-alpha
//! spread, has no page; a [`DetailProblem`] says why.
//!
//! Colors come from the app's own color code: the per-direction colors are
//! `body_colors` over the face-up path of the tensor's unit, and the face-up color is
//! `variants::face_up_swatch` (daylight) and the same oriented evaluation under a 3200 K lamp
//! (incandescent), so the swatches equal the Stone tab's color tiles.

mod colors;
mod index;
mod optics;
mod summary;
mod variants;

use self::{
    colors::{colors_detail, spectrum_detail},
    index::refractive_index_detail,
    optics::{effects_detail, optics_detail},
    summary::{durability_detail, header_detail, source_groups, weight_detail},
    variants::{variant_detail, variant_list},
};
use pleochroma::{
    color::body_color::{BodyColor, BodyColors},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::{
            GemMaterial, MaterialProblem, OpticalCharacter,
            variants::{ColorVariant, TensorRank},
        },
    },
};
use pleochroma_cut_core::material::MaterialLookup;

use super::{
    curves::{AxisTick, FraunhoferGuide, LINE_D_NM},
    facts::{CustomGemData, GemFacts},
    text::crystal_system_text,
};

const OMEGA: &str = "\u{3c9}";
const EPSILON: &str = "\u{3b5}";
const ALPHA: &str = "\u{3b1}";
const BETA: &str = "\u{3b2}";
const GAMMA: &str = "\u{3b3}";
const MINUS: &str = "\u{2212}";
const EN_DASH: &str = "\u{2013}";
const MIDDOT: &str = "\u{b7}";

/// The least CIEDE2000 between the daylight and the 3200 K color for the "Color change" chip.
pub const COLOR_CHANGE_DELTA_E: f64 = 8.0;
/// The stone width of a swatch when no design is open, millimeters.
const DEFAULT_WIDTH_MM: f64 = 7.0;

/// What the page is built for besides the material.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DetailContext {
    /// The stone width of the colors and of the Transmission mode, millimeters: the open design's,
    /// or 7 without one (0 or less also means 7).
    pub stone_width_mm: f64,
    /// The gem data of a custom material; ignored for a built-in one.
    pub custom_gem: Option<CustomGemData>,
    /// The specific gravity of a custom material; ignored for a built-in one.
    pub custom_sg: Option<f64>,
    /// The cutter's saved color variants (those of other materials are skipped).
    pub user_variants: Vec<ColorVariant>,
    /// The finished volume of the open design in cubic millimeters at `stone_width_mm`, when one is
    /// open.
    pub design_volume: Option<f64>,
}

/// A labelled value of a card ("Hardness", "8.5 (Mohs)").
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DetailRow {
    /// The row label.
    pub label: String,
    /// The value, or "Not recorded" / "Not graded".
    pub value: String,
    /// A note about the value (a source disagreement); empty when there is none.
    pub note: String,
    /// The tooltip of a missing value; empty otherwise.
    pub tooltip: String,
    /// Whether the value is a "Not recorded" / "Not graded" placeholder.
    pub missing: bool,
}

impl DetailRow {
    fn new(label: &str, value: impl Into<String>) -> Self {
        Self {
            label: label.to_owned(),
            value: value.into(),
            ..Self::default()
        }
    }
}

/// A chip of the header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailChip {
    /// The chip text ("RI 1.741–1.748").
    pub text: String,
    /// The tooltip; empty when there is none.
    pub tooltip: String,
    /// Whether the chip is drawn in the accent color ("Color change").
    pub highlight: bool,
}

/// A swatch with its out-of-gamut flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Swatch {
    /// The sRGB color.
    pub srgb: [u8; 3],
    /// Whether the color fell outside the sRGB gamut before it was mapped.
    pub out_of_gamut: bool,
}

impl From<BodyColor> for Swatch {
    fn from(color: BodyColor) -> Self {
        Self {
            srgb: color.srgb,
            out_of_gamut: color.out_of_gamut,
        }
    }
}

/// The header: name, family line, split swatch and chips.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailHeader {
    /// The material's name.
    pub name: String,
    /// "Corundum · Trigonal · uniaxial (−) · built-in": the species when it differs from
    /// the name, the crystal system, the optic character in lowercase with the minus sign
    /// U+2212 for a negative character, and "custom" or "built-in".
    pub family_line: String,
    /// The face-up daylight color (left half of the split swatch).
    pub swatch_daylight: [u8; 3],
    /// The face-up 3200 K color (right half).
    pub swatch_incandescent: [u8; 3],
    /// RI range, birefringence, dispersion (B–G), SG, Mohs and "Color change".
    pub chips: Vec<DetailChip>,
    /// Whether the daylight-to-3200 K color difference reaches [`COLOR_CHANGE_DELTA_E`].
    pub color_change: bool,
}

/// One refractive-index curve.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexSeries {
    /// The direction: "nω", "nε", "nα", "nβ", "nγ" or "n".
    pub label: String,
    /// The index at the D line, four decimals.
    pub nd_text: String,
    /// The index at the D line.
    pub nd: f32,
    /// The curve as path data in the 0..100 viewbox.
    pub path: String,
    /// The series' palette position (0 cyan, 1 amber, 2 purple).
    pub ink: usize,
}

/// The indices of every series at one wavelength, for the hover card.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexSample {
    /// The wavelength, nanometers.
    pub wavelength_nm: f32,
    /// The horizontal position in the viewbox.
    pub x: f32,
    /// One index per series, in series order.
    pub indices: Vec<f32>,
}

/// The Refractive Index card.
#[derive(Debug, Clone, PartialEq)]
pub struct RefractiveIndexDetail {
    /// One series for an isotropic material, two for a uniaxial one, three for a biaxial one.
    pub series: Vec<IndexSeries>,
    /// The horizontal gridlines with their index labels.
    pub y_ticks: Vec<AxisTick>,
    /// The vertical gridlines: 400 to 700 nm.
    pub x_ticks: Vec<AxisTick>,
    /// The Fraunhofer lines G, F, D, C and B.
    pub guides: Vec<FraunhoferGuide>,
    /// The index at the top edge of the plot.
    pub top: f32,
    /// The index at the bottom edge of the plot.
    pub bottom: f32,
    /// "nD 1.7427 (β) · Dispersion B–G 0.0171, F–C 0.0100 · Abbe 73.9".
    pub readout: String,
    /// What kind of curves these are, and what the lines mark.
    pub model_line: String,
    /// The index at every 5 nm step.
    pub samples: Vec<IndexSample>,
}

/// The Optics card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpticsDetail {
    /// Crystal system, optic character, birefringence, critical angle, principal indices,
    /// dispersion model, default axis, pleochroism, inclusions and color pattern.
    pub rows: Vec<DetailRow>,
}

/// One absorption band of one direction.
#[derive(Debug, Clone, PartialEq)]
pub struct BandRow {
    /// The direction's label.
    pub ray: String,
    /// The band center, nanometers.
    pub center_nm: f32,
    /// "FWHM 3461 cm⁻¹" or "σ 20 nm".
    pub width_text: String,
    /// The peak absorption, in the tensor's unit.
    pub peak: f32,
    /// The peak, two decimals.
    pub peak_text: String,
    /// "Gaussian in energy" or "Gaussian in wavelength".
    pub shape: String,
}

/// One direction of the spectrum chart.
#[derive(Debug, Clone, PartialEq)]
pub struct SpectrumSeries {
    /// The direction's label ("ω (ordinary)", "α along c").
    pub label: String,
    /// The direction's daylight color, for the chip swatch.
    pub swatch: [u8; 3],
    /// The series' palette position.
    pub ink: usize,
    /// Relative absorption, all directions on one scale.
    pub absorption_path: String,
    /// The fraction of light that passes through a stone of the context's width along this
    /// direction, 0 (bottom) to 1 (top).
    pub transmission_path: String,
    /// The direction's bands, strongest first.
    pub bands: Vec<BandRow>,
}

/// The Absorption Spectrum card.
#[derive(Debug, Clone, PartialEq)]
pub struct SpectrumDetail {
    /// One series for a material with one color in every direction, two or three otherwise.
    pub series: Vec<SpectrumSeries>,
    /// The vertical gridlines: 400 to 700 nm.
    pub x_ticks: Vec<AxisTick>,
    /// "18 bands (6 per direction), per unit of path at 7 mm. Strongest: …".
    pub summary: String,
    /// Where the spectrum comes from.
    pub provenance: String,
    /// Whether the spectrum, or a direction of it, is an estimate.
    pub estimated: bool,
    /// The label of the variant shown ("Material Default" or a variant's label).
    pub variant_label: String,
    /// The stone width of the transmission paths, millimeters.
    pub stone_width_mm: f64,
    /// The tooltip of the Transmission mode.
    pub transmission_tooltip: String,
}

/// One row of the color table: a direction (or the face-up color) in both lights.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorRow {
    /// The direction's label, or "Face up".
    pub label: String,
    /// The color in daylight (D65).
    pub daylight: Swatch,
    /// The color under a 3200 K lamp.
    pub incandescent: Swatch,
    /// Whether this is the face-up row.
    pub face_up: bool,
}

/// The Color by Direction and Light card.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorsDetail {
    /// One row per direction (none for a material with one color), then the face-up row.
    pub rows: Vec<ColorRow>,
    /// The CIEDE2000 between the daylight and the 3200 K color.
    pub delta_e: f64,
    /// Whether it reaches [`COLOR_CHANGE_DELTA_E`].
    pub color_change: bool,
    /// The explanation of the color change (empty without one) and of what the face-up color
    /// assumes.
    pub note: String,
}

/// One entry of the Color Variants card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantDetail {
    /// The variant's stable key.
    pub key: String,
    /// The label.
    pub label: String,
    /// The face-up daylight color at the width the variant is calibrated for.
    pub swatch: [u8; 3],
    /// The first source line.
    pub source_line: String,
    /// Whether the numbers are an estimate.
    pub estimated: bool,
    /// Whether the cutter saved it.
    pub user: bool,
    /// Whether the page shows this variant's spectrum and colors.
    pub selected: bool,
}

/// The Effects card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectsDetail {
    /// The inclusion presets of the material.
    pub inclusion_presets: Vec<String>,
    /// "Play-of-color" or "Schiller" for a material with a structure.
    pub structure: Option<String>,
    /// The sheen the material switches on ("Adularescence").
    pub sheen: Option<String>,
    /// "Milky body" or "Translucent body" for a material with a hazy body.
    pub haze_body: Option<String>,
    /// The names of the typical zoning patterns.
    pub typical_zoning: Vec<String>,
    /// The one line the card shows.
    pub summary: String,
}

/// The Durability and Cutting card (without the specific gravity, see [`WeightDetail`]).
#[derive(Debug, Clone, PartialEq)]
pub struct DurabilityDetail {
    /// The gem facts as display text.
    pub facts: GemFacts,
    /// Hardness, toughness, cleavage, parting (when recorded) and fracture.
    pub rows: Vec<DetailRow>,
    /// The Mohs range for the hardness bar.
    pub mohs_range: Option<(f32, f32)>,
    /// How far the hardness bar is filled, 0 to 1 (Mohs over 10).
    pub mohs_fill: Option<f32>,
    /// Remarks that belong to no single row: the basis of the values.
    pub notes: Vec<String>,
    /// The care notes as one paragraph.
    pub care: String,
    /// "Sources: …. Values are typical for the species." or "Sources: Entered by you; …".
    pub sources: String,
}

/// Specific gravity and the weight comparison.
#[derive(Debug, Clone, PartialEq)]
pub struct WeightDetail {
    /// "3.73 (3.68–3.78)", or "3.34" without a range; "Not recorded" without a figure.
    pub sg_text: String,
    /// The representative specific gravity.
    pub sg: Option<f64>,
    /// How much heavier (positive) or lighter than diamond a stone of the same size is, percent;
    /// `None` without a usable specific gravity or without a diamond figure.
    pub vs_diamond_percent: Option<i32>,
    /// The full line: "3.73 (3.68–3.78): 6 % heavier than diamond at the same size", or the
    /// specific gravity text alone when there is no diamond figure to compare with.
    pub line: String,
    /// The basis note of a derived figure.
    pub basis_note: Option<String>,
    /// "This design: about 1.32 ct at 7 mm", with a design open.
    pub design_line: Option<String>,
}

/// A group of citations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceGroup {
    /// "Optics", "Color", "Gem data" or "Specific gravity".
    pub title: String,
    /// The citations.
    pub lines: Vec<String>,
}

/// Everything the details page shows for one material.
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialDetail {
    /// The material's name.
    pub name: String,
    /// Whether it is a material of the user's own.
    pub is_custom: bool,
    /// The header.
    pub header: DetailHeader,
    /// The Refractive Index card.
    pub ri: RefractiveIndexDetail,
    /// The Optics card.
    pub optics: OpticsDetail,
    /// The Absorption Spectrum card.
    pub spectrum: SpectrumDetail,
    /// The Color by Direction and Light card.
    pub colors: ColorsDetail,
    /// The Color Variants card: Material Default, the data file's variants, then the cutter's.
    pub variants: Vec<VariantDetail>,
    /// The Effects card.
    pub effects: EffectsDetail,
    /// The Durability and Cutting card.
    pub durability: DurabilityDetail,
    /// Specific gravity and weight.
    pub weight: WeightDetail,
    /// The sources, grouped.
    pub sources: Vec<SourceGroup>,
}

/// Why a material has no details page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailProblem {
    /// The lookup has no material of that name.
    NotInCatalogue,
    /// The optic character is biaxial and the beta-alpha spread is missing.
    NoBiaxialSpread,
    /// The material fails `GemMaterial::validate`.
    Unusable(MaterialProblem),
}

impl DetailProblem {
    /// What to tell the cutter about the material called `name`.
    #[must_use]
    pub fn sentence(&self, name: &str) -> String {
        match self {
            Self::NotInCatalogue => format!("'{name}' is no longer in the material list."),
            Self::NoBiaxialSpread => format!(
                "'{name}' has no details: it is recorded as biaxial, but n{BETA} {MINUS} \
                 n{ALPHA} is missing. Set it in the Material Editor."
            ),
            Self::Unusable(problem) => format!("'{name}' has no details: {problem}."),
        }
    }
}

/// The details page of the material `name`, showing its own color (the Material Default).
///
/// # Errors
///
/// The [`DetailProblem`] when `lookup` has no such material or the material has no complete
/// optics (see [`material_detail_for_variant`]).
pub fn material_detail(
    name: &str,
    lookup: &dyn MaterialLookup,
    ctx: &DetailContext,
) -> Result<MaterialDetail, DetailProblem> {
    material_detail_for_variant(name, lookup, ctx, "")
}

/// Whether `material` has the optics this page reads: an optic character of biaxial carries the
/// beta-alpha spread its three principal indices need, and it passes `GemMaterial::validate`.
fn optics_complete(material: &GemMaterial) -> Result<(), DetailProblem> {
    let biaxial_without_spread = matches!(
        material.optical_character,
        OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative
    ) && material.biaxial_delta_beta_alpha.is_none();
    if biaxial_without_spread {
        return Err(DetailProblem::NoBiaxialSpread);
    }
    material.validate().map_err(DetailProblem::Unusable)
}

/// [`material_detail`] showing the color variant with key `variant_key`: its spectrum, colors and
/// sources replace the Material Default's. An empty or unknown key shows the Material Default.
///
/// # Errors
///
/// The [`DetailProblem`] when `lookup` has no such material, the material fails
/// `GemMaterial::validate`, or its optic character is biaxial without the beta-alpha spread.
pub fn material_detail_for_variant(
    name: &str,
    lookup: &dyn MaterialLookup,
    ctx: &DetailContext,
    variant_key: &str,
) -> Result<MaterialDetail, DetailProblem> {
    let material = lookup.lookup(name).ok_or(DetailProblem::NotInCatalogue)?;
    optics_complete(&material)?;
    let built_in = is_built_in(&material);
    let variants = variant_list(&material, built_in, ctx);
    let selected = variants
        .iter()
        .position(|v| v.key == variant_key)
        .unwrap_or(0);
    let variant = &variants[selected];
    let width = effective_width(ctx.stone_width_mm);

    let kind = Kind::of(&material);
    let colors = colors_detail(&material, variant, width, built_in);
    let ri = refractive_index_detail(&material, kind);
    let facts = GemFacts::for_material(&material.name, !built_in, ctx.custom_gem.as_ref());
    let weight = weight_detail(&material, built_in, lookup, ctx, width);
    let durability = durability_detail(&material, built_in, facts);
    let spectrum = spectrum_detail(&material, variant, width, built_in);
    let effects = effects_detail(&material.name);
    let system = crystal_system_text(&material, !built_in, ctx.custom_gem.as_ref());
    let optics = optics_detail(&material, kind, variant, &effects, system);
    let header = header_detail(
        &material,
        built_in,
        &ri,
        &colors,
        &durability,
        &weight,
        ctx.custom_gem.as_ref(),
    );
    let sources = source_groups(&material, built_in, variant, &durability, &weight);
    let variant_details = variants
        .iter()
        .enumerate()
        .map(|(i, v)| variant_detail(&material, v, i == selected))
        .collect();

    Ok(MaterialDetail {
        name: material.name,
        is_custom: !built_in,
        header,
        ri,
        optics,
        spectrum,
        colors,
        variants: variant_details,
        effects,
        durability,
        weight,
        sources,
    })
}

// ---------------------------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------------------------

/// The weight card of the material `name` alone, as [`material_detail`] puts it on the page;
/// `None` for a name `lookup` does not have.
#[must_use]
pub fn weight_of(
    name: &str,
    lookup: &dyn MaterialLookup,
    ctx: &DetailContext,
) -> Option<WeightDetail> {
    let material = lookup.lookup(name)?;
    Some(weight_detail(
        &material,
        is_built_in(&material),
        lookup,
        ctx,
        effective_width(ctx.stone_width_mm),
    ))
}

/// Whether `material` is the built-in of its name (a custom material that shares a name is not).
fn is_built_in(material: &GemMaterial) -> bool {
    GemMaterial::built_in()
        .iter()
        .any(|m| m.name == material.name && m == material)
}

fn effective_width(width_mm: f64) -> f64 {
    if width_mm.is_finite() && width_mm > 0.0 {
        width_mm
    } else {
        DEFAULT_WIDTH_MM
    }
}

/// A width as text: "7" or "6.5".
fn mm_text(width_mm: f64) -> String {
    if (width_mm - width_mm.round()).abs() < 0.05 {
        format!("{width_mm:.0}")
    } else {
        format!("{width_mm:.1}")
    }
}

/// The three optics regimes the charts distinguish, taken from the material's optic character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Isotropic,
    Uniaxial,
    Biaxial,
}

impl Kind {
    /// The kind of `material`, from its optic character alone; a material whose character is
    /// biaxial carries its beta-alpha spread (see [`optics_complete`]).
    const fn of(material: &GemMaterial) -> Self {
        match material.optical_character {
            OpticalCharacter::Isotropic => Self::Isotropic,
            OpticalCharacter::UniaxialPositive | OpticalCharacter::UniaxialNegative => {
                Self::Uniaxial
            }
            OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative => Self::Biaxial,
        }
    }

    fn labels(self) -> Vec<String> {
        match self {
            Self::Isotropic => vec!["n".to_owned()],
            Self::Uniaxial => vec![format!("n{OMEGA}"), format!("n{EPSILON}")],
            Self::Biaxial => vec![format!("n{ALPHA}"), format!("n{BETA}"), format!("n{GAMMA}")],
        }
    }
}

/// The principal indices of `material` at `lambda_nm`, in series order.
fn principal_at(material: &GemMaterial, kind: Kind, lambda_nm: f32) -> Vec<f32> {
    match kind {
        Kind::Biaxial => material.biaxial_indicatrix(lambda_nm).map_or_else(
            || vec![material.dispersion.evaluate(lambda_nm)],
            |i| vec![i.n_alpha, i.n_beta, i.n_gamma],
        ),
        Kind::Uniaxial => {
            let n_o = material.dispersion.evaluate(lambda_nm);
            vec![n_o, material.extraordinary_index_at(lambda_nm, n_o)]
        }
        Kind::Isotropic => vec![material.dispersion.evaluate(lambda_nm)],
    }
}

/// The birefringence at the D line, read from the material's index curves.
///
/// It is zero for an isotropic material, `|nε − nω|` for a uniaxial one and `nγ − nα` for a
/// biaxial one. The table cell, its sort key, the header chip and the Optics card all print
/// this one figure, so a material's birefringence reads the same everywhere on its page.
#[must_use]
pub(crate) fn birefringence_at_d(material: &GemMaterial) -> f32 {
    let at_d = principal_at(material, Kind::of(material), LINE_D_NM);
    match at_d.as_slice() {
        [first, second] => (second - first).abs(),
        [alpha, _, gamma] => gamma - alpha,
        _ => 0.0,
    }
}

/// The crystal direction of each of alpha, beta and gamma where the built-in entry names it.
///
/// The chrysoberyl entries document it beside their absorption bands (Farrell & Newnham 1965):
/// alpha is crystal c, beta crystal a, gamma crystal b. No other entry names its directions.
fn crystal_directions(name: &str) -> Option<[&'static str; 3]> {
    matches!(name, "Alexandrite" | "Chrysoberyl (Yellow)").then_some(["c", "a", "b"])
}

/// The direction labels of a tensor of `rank` on `material`.
fn ray_labels(material: &GemMaterial, rank: TensorRank, built_in: bool) -> Vec<String> {
    match rank {
        TensorRank::Isotropic => vec!["All directions".to_owned()],
        TensorRank::Uniaxial => vec![
            format!("{OMEGA} (ordinary)"),
            format!("{EPSILON} (along c)"),
        ],
        TensorRank::Biaxial => {
            let dirs = built_in
                .then(|| crystal_directions(&material.name))
                .flatten();
            [ALPHA, BETA, GAMMA]
                .iter()
                .enumerate()
                .map(|(i, letter)| {
                    dirs.map_or_else(
                        || (*letter).to_owned(),
                        |d| format!("{letter} along {}", d[i]),
                    )
                })
                .collect()
        }
    }
}

/// The per-direction colors of `colors`, in tensor order, for a tensor of `rank`.
fn ray_colors(colors: &BodyColors, rank: TensorRank) -> Vec<BodyColor> {
    match rank {
        TensorRank::Isotropic => vec![colors.unpolarised],
        TensorRank::Uniaxial => vec![colors.o_ray, colors.e_ray],
        TensorRank::Biaxial => vec![
            colors.o_ray,
            colors.beta_ray.unwrap_or(colors.o_ray),
            colors.e_ray,
        ],
    }
}

fn ray_bands(tensor: &AbsorptionTensor, rank: TensorRank) -> Vec<&[AbsorptionBand]> {
    let o: &[AbsorptionBand] = &tensor.o_ray;
    let e: &[AbsorptionBand] = &tensor.e_ray;
    match rank {
        TensorRank::Isotropic => vec![o],
        TensorRank::Uniaxial => vec![o, e],
        TensorRank::Biaxial => vec![o, tensor.beta_ray.as_deref().unwrap_or(o), e],
    }
}

fn absorption_at(bands: &[AbsorptionBand], lambda_nm: f32) -> f32 {
    bands
        .iter()
        .map(|band| band.evaluate(lambda_nm))
        .sum::<f32>()
        .max(0.0)
}

/// The two face-up colors of the header.
struct ColorPair {
    daylight: [u8; 3],
    lamp: [u8; 3],
    color_change: bool,
}

impl ColorPair {
    fn of(colors: &ColorsDetail) -> Self {
        let face_up = colors.rows.last();
        Self {
            daylight: face_up.map_or([0; 3], |r| r.daylight.srgb),
            lamp: face_up.map_or([0; 3], |r| r.incandescent.srgb),
            color_change: colors.color_change,
        }
    }
}
