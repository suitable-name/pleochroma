//! A custom material of the design library as plain values ([`LibraryMaterial`]), and the two
//! things every front end does with it: build the [`GemMaterial`] it describes
//! ([`LibraryMaterial::gem_material`]) and the [`CustomMaterialSnapshot`] a saved design file
//! carries for it ([`LibraryMaterial::snapshot`]).
//!
//! `pleochroma-vault`'s `CustomMaterialRow` holds the same data, but that crate must not depend
//! on `pleochroma` and this crate must not depend on a database. So the caller copies the row's
//! fields one for one into a [`LibraryMaterial`] and everything past that point is shared: the
//! desktop editor and the command line build the same stone from the same row.
//!
//! The crystal system and optical character are stored as the variant's `Debug` name (for
//! example `"Trigonal"`); [`crystal_system_name`] and [`crystal_system_from_name`] (and the two
//! for the optical character) are the one place that spelling is written down.

use super::{
    ColorMode, CustomBuild, CustomStructure, PER_MM_PATH_SCALE, PerAxisDispersion, Toughness,
    custom_base, custom_structure_from_json, custom_structure_to_json,
    inclusion_families_from_json, inclusion_families_to_json,
    pattern::{bands_from_rows, rows_from_bands, usable_row},
    per_axis_dispersion_from_json, structure_spec_from_json,
};
use crate::{
    crystal_axis::CrystalOrientation,
    native::{
        CustomMaterialSnapshot, RayBandsTable, dispersion_dto_from_json, dispersion_model_dto,
        dispersion_model_from_json, try_color_recipe_dto,
    },
};
use pleochroma::optics::{
    absorption::AbsorptionTensor,
    inclusions::{Family, bragg::StructureSpec},
    materials::{AbsorptionUnit, CrystalSystem, GemMaterial, OpticalCharacter},
};
use pleochroma_formats::native::CustomGemDataTable;

/// Every crystal system, for reading a stored name back.
const CRYSTAL_SYSTEMS: [CrystalSystem; 7] = [
    CrystalSystem::Cubic,
    CrystalSystem::Tetragonal,
    CrystalSystem::Hexagonal,
    CrystalSystem::Trigonal,
    CrystalSystem::Orthorhombic,
    CrystalSystem::Monoclinic,
    CrystalSystem::Triclinic,
];

/// Every optical character, for reading a stored name back.
const OPTICAL_CHARACTERS: [OpticalCharacter; 5] = [
    OpticalCharacter::Isotropic,
    OpticalCharacter::UniaxialPositive,
    OpticalCharacter::UniaxialNegative,
    OpticalCharacter::BiaxialPositive,
    OpticalCharacter::BiaxialNegative,
];

/// A crystal system's `Debug` name, e.g. `"Trigonal"`: what a library row stores.
#[must_use]
pub const fn crystal_system_name(system: CrystalSystem) -> &'static str {
    match system {
        CrystalSystem::Cubic => "Cubic",
        CrystalSystem::Tetragonal => "Tetragonal",
        CrystalSystem::Hexagonal => "Hexagonal",
        CrystalSystem::Trigonal => "Trigonal",
        CrystalSystem::Orthorhombic => "Orthorhombic",
        CrystalSystem::Monoclinic => "Monoclinic",
        CrystalSystem::Triclinic => "Triclinic",
    }
}

/// Inverse of [`crystal_system_name`]. `None` for anything unrecognized.
///
/// A hand-edited database, or a name from a newer build, gives such a name. The caller then
/// treats it like an absent field and keeps what `GemMaterial::new_custom` infers.
#[must_use]
pub fn crystal_system_from_name(name: &str) -> Option<CrystalSystem> {
    CRYSTAL_SYSTEMS
        .iter()
        .copied()
        .find(|system| crystal_system_name(*system) == name)
}

/// An optical character's `Debug` name, e.g. `"UniaxialNegative"`: what a library row stores.
#[must_use]
pub const fn optical_character_name(character: OpticalCharacter) -> &'static str {
    match character {
        OpticalCharacter::Isotropic => "Isotropic",
        OpticalCharacter::UniaxialPositive => "UniaxialPositive",
        OpticalCharacter::UniaxialNegative => "UniaxialNegative",
        OpticalCharacter::BiaxialPositive => "BiaxialPositive",
        OpticalCharacter::BiaxialNegative => "BiaxialNegative",
    }
}

/// Inverse of [`optical_character_name`], with the same "unrecognised is `None`" contract as
/// [`crystal_system_from_name`].
#[must_use]
pub fn optical_character_from_name(name: &str) -> Option<OpticalCharacter> {
    OPTICAL_CHARACTERS
        .iter()
        .copied()
        .find(|character| optical_character_name(*character) == name)
}

/// Whether `character` is one of the two biaxial optical characters (the only ones a
/// `biaxial_delta_beta_alpha` means anything for).
#[must_use]
pub const fn is_biaxial(character: OpticalCharacter) -> bool {
    matches!(
        character,
        OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative
    )
}

/// The biaxial optical character implied by a stored `n_beta - n_alpha`, by the optic-sign rule.
///
/// A biaxial crystal has three principal indices `alpha < beta < gamma`. It is optically
/// POSITIVE when `beta` lies nearer `alpha` (`gamma` is then the acute bisectrix) and NEGATIVE
/// when `beta` lies nearer `gamma`. With `delta_beta_alpha = beta - alpha` and
/// `birefringence = gamma - alpha` (the full spread, as `GemMaterial::birefringence_delta`
/// holds it for a biaxial material) that reads
///
/// ```text
/// positive:  beta - alpha < gamma - beta   <=>   2 * delta_beta_alpha < birefringence
/// negative:  otherwise
/// ```
///
/// The boundary `2 * delta_beta_alpha == birefringence` (`beta` exactly halfway) is NEGATIVE:
/// positive needs `beta` strictly nearer `alpha`. The sign of `birefringence` is ignored (the
/// uniaxial inference of `GemMaterial::new_custom` reads it signed, a biaxial spread is a
/// magnitude), so its absolute value stands for `gamma - alpha`.
///
/// `None` when the pair cannot describe a biaxial material: a delta that is not finite, zero or
/// negative, a birefringence that is not finite, or a delta larger than the birefringence
/// (`beta` would lie beyond `gamma`). A delta equal to the birefringence (`beta` on `gamma`) is
/// still NEGATIVE, by the rule above. The caller then keeps the character it already has.
///
/// Callers use this when a stored delta comes with no readable optical-character name (older
/// rows, hand-edited files, the web protocol's custom-material spec). The delta is only ever
/// written for a biaxial material, so its presence is evidence of one. A name that parses
/// always wins.
#[must_use]
pub const fn biaxial_character_from_deltas(
    delta_beta_alpha: f64,
    birefringence: f64,
) -> Option<OpticalCharacter> {
    let gamma_minus_alpha = birefringence.abs();
    let usable = delta_beta_alpha.is_finite()
        && gamma_minus_alpha.is_finite()
        && delta_beta_alpha > 0.0
        && delta_beta_alpha <= gamma_minus_alpha;
    if !usable {
        return None;
    }
    Some(if 2.0 * delta_beta_alpha < gamma_minus_alpha {
        OpticalCharacter::BiaxialPositive
    } else {
        OpticalCharacter::BiaxialNegative
    })
}

/// One custom material of the design library, as plain values: the fields of
/// `pleochroma_vault::model::material::CustomMaterialRow` that describe the material, copied
/// one for one by the caller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LibraryMaterial<'a> {
    /// The material's name.
    pub name: &'a str,
    /// The refractive index (the `n_d` of the model when `dispersion_model_json` is set).
    pub refractive_index: f32,
    /// The `n_F - n_C` figure (the model's own when `dispersion_model_json` is set).
    pub dispersion: f32,
    /// The birefringence.
    pub birefringence: f32,
    /// The body color as an absorption triple.
    pub absorption_rgb: [f32; 3],
    /// The stored [`crystal_system_name`], or `None` for "infer it from the birefringence".
    pub crystal_system: Option<&'a str>,
    /// The stored [`optical_character_name`], or `None` for "infer it from the birefringence".
    pub optical_character: Option<&'a str>,
    /// `n_beta - n_alpha` of a biaxial material, or `None`.
    pub biaxial_delta_beta_alpha: Option<f32>,
    /// The specific gravity, or `None` when none was recorded.
    pub specific_gravity: Option<f32>,
    /// The JSON of the material's [`ColorMode`] (fantasy payload and physics recipe), or
    /// `None`.
    pub color_recipe_json: Option<&'a str>,
    /// The JSON of the dispersion model (`dispersion_model_to_json`), or `None` for the plain
    /// refractive-index-and-dispersion path.
    pub dispersion_model_json: Option<&'a str>,
    /// The JSON of the seven-band body colour ([`absorption_bands_to_json`]), or `None` for "no
    /// bands": the material is then coloured from [`Self::absorption_rgb`] alone.
    pub absorption_bands_json: Option<&'a str>,
    /// The default tilt of the material's crystal axis from the stone's vertical, in degrees
    /// (0 to 90), or `None`. Read with [`Self::c_axis_azimuth_deg`] by
    /// [`Self::default_orientation`].
    pub c_axis_tilt_deg: Option<f32>,
    /// The default azimuth of the material's crystal axis, in degrees (0 to 360), or `None`.
    pub c_axis_azimuth_deg: Option<f32>,
    /// The default Second Axis turn of a biaxial material, in degrees (0 to 180), or `None`.
    pub c_axis_second_azimuth_deg: Option<f32>,
    /// The JSON of the per-axis dispersion curves (`per_axis_dispersion_to_json`), or `None` for
    /// the constant birefringence offset.
    pub per_axis_dispersion_json: Option<&'a str>,
    /// The JSON of the oriented inclusion families (`inclusion_families_to_json`), or `None`
    /// for "no inclusions".
    pub inclusion_families_json: Option<&'a str>,
    /// The JSON of the play-of-color choice (`structure_spec_to_json`), or `None` for "no
    /// structure".
    pub structure_json: Option<&'a str>,
    /// The JSON of the gem data the author entered ([`LibraryMaterial::encode_gem_data`]), or
    /// `None` for "not recorded".
    pub gem_data_json: Option<&'a str>,
}

/// The toughness words by rank, the order of `GEM_TOUGHNESS_WORDS`.
const TOUGHNESS_BY_RANK: [Toughness; 6] = [
    Toughness::VeryPoor,
    Toughness::Poor,
    Toughness::Fair,
    Toughness::Good,
    Toughness::Excellent,
    Toughness::Exceptional,
];

/// `material` colored by the body-color band rows of a library row.
///
/// This is the one place the
/// path scale of a banded custom material is chosen ([`PER_MM_PATH_SCALE`]: the bands are per
/// millimetre, and the render setup replaces the scale with the design's own stone width),
/// shared by the editor's save and by loading.
#[must_use]
pub fn with_library_bands(material: GemMaterial, rows: &[[f32; 3]]) -> GemMaterial {
    material.with_body_color_bands(rows, PER_MM_PATH_SCALE)
}

/// `material` with a stored default crystal orientation baked into its own axes: the Crystal
/// Axis becomes `c_axis`, and the Second Axis of a biaxial material becomes `alpha_axis`.
///
/// This is the one place a custom material's default axis reaches the stone, so every consumer
/// (the live render, thumbnails, tilt, scoring, the web and the command line) sees it without a
/// lookup of its own. A design's own axis setting takes precedence over it. `None` and
/// isotropic materials are returned unchanged.
#[must_use]
pub fn with_default_orientation(
    mut material: GemMaterial,
    orientation: Option<CrystalOrientation>,
) -> GemMaterial {
    let Some(orientation) = orientation else {
        return material;
    };
    if material.optical_character == OpticalCharacter::Isotropic {
        return material;
    }
    let (gamma, alpha) = orientation.to_override();
    material.c_axis = gamma;
    if material.biaxial_delta_beta_alpha.is_some() {
        material.alpha_axis = alpha;
    }
    material
}

/// The JSON text a library row stores for body-colour band rows
/// (`[centre_nm, width_nm, amplitude_per_mm]` each), or `None` for no rows.
///
/// Callers pass rows produced by `pattern::rows_from_bands` or the seven-band solver, which keep
/// only bands whose row decodes to the same shape. The domain of a stored row is inferred from
/// its width (above 500 is an energy band, otherwise a wavelength band). That is a legacy
/// encoding, so a row that would change shape under this rule is a caller bug.
///
/// Only the rows [`usable_row`] accepts are written, the rule [`absorption_bands_from_json`]
/// reads them back by, so a stored list is never refused as a whole for one row the writer
/// should have left out. `None` when no row is left.
#[must_use]
pub fn absorption_bands_to_json(rows: &[[f32; 3]]) -> Option<String> {
    let usable: Vec<[f32; 3]> = rows.iter().copied().filter(usable_row).collect();
    (!usable.is_empty())
        .then(|| serde_json::to_string(&usable).ok())
        .flatten()
}

/// Inverse of [`absorption_bands_to_json`].
///
/// `None` for blank, malformed or empty text and for rows with a non-finite number or a
/// non-positive centre, width or amplitude (a centre of zero would divide by zero in an energy
/// band). The caller then colors the material from its legacy triple. The rule is [`usable_row`],
/// the same as `GemMaterial::with_body_color_bands` and the zoned path apply.
#[must_use]
pub fn absorption_bands_from_json(text: &str) -> Option<Vec<[f32; 3]>> {
    let rows: Vec<[f32; 3]> = serde_json::from_str(text.trim()).ok()?;
    usable_rows(&rows).then_some(rows)
}

/// The per-ray body-color rows of a custom material whose color depends on the direction.
///
/// One `[centre_nm, width_nm, amplitude_per_mm]` list per ray, in the same form as the isotropic
/// rows (same width rule, see [`absorption_bands_to_json`]).
///
/// A uniaxial material has `o` and `e`. A biaxial one also has `beta` (alpha is `o`, gamma is
/// `e`, as everywhere else). See [`absorption_ray_bands_to_json`] for storage.
#[derive(Debug, Clone, PartialEq)]
pub struct RayBandRows {
    /// The ordinary ray (alpha for a biaxial material).
    pub o: Vec<[f32; 3]>,
    /// The extraordinary ray (gamma for a biaxial material).
    pub e: Vec<[f32; 3]>,
    /// The beta direction of a biaxial material, `None` for a uniaxial one.
    pub beta: Option<Vec<[f32; 3]>>,
}

impl RayBandRows {
    /// Whether this is the three-direction form (a biaxial material).
    #[must_use]
    pub const fn is_biaxial(&self) -> bool {
        self.beta.is_some()
    }

    /// The per-millimetre tensor of the rows: `uniaxial` for two directions, `biaxial` for
    /// three. Rows that are not usable are dropped (the rule of `with_body_color_bands`).
    #[must_use]
    pub fn to_tensor(&self) -> AbsorptionTensor {
        let o = bands_from_rows(&self.o);
        let e = bands_from_rows(&self.e);
        match &self.beta {
            Some(beta) => AbsorptionTensor::biaxial(o, bands_from_rows(beta), e),
            None => AbsorptionTensor::uniaxial(o, e),
        }
    }

    /// The rows of a pleochroic tensor, `None` for an isotropic one or when a band could not be
    /// written as a row without changing its shape (`rows_from_bands`).
    #[must_use]
    pub fn from_tensor(tensor: &AbsorptionTensor) -> Option<Self> {
        if !tensor.is_pleochroic {
            return None;
        }
        let rows = |bands: &[pleochroma::optics::absorption::AbsorptionBand]| {
            let rows = rows_from_bands(bands);
            (rows.len() == bands.len()).then_some(rows)
        };
        Some(Self {
            o: rows(&tensor.o_ray)?,
            e: rows(&tensor.e_ray)?,
            beta: match &tensor.beta_ray {
                Some(beta) => Some(rows(beta)?),
                None => None,
            },
        })
    }

    /// The rows of a design file's `[material.custom.absorption_ray_bands_per_mm]` table, `None`
    /// when a ray has no usable rows (the rule of [`absorption_ray_bands_from_json`]). A table
    /// that a hand edit emptied or broke is ignored, and the material is colored from its other
    /// rows or its triple.
    #[must_use]
    pub fn from_table(table: &RayBandsTable) -> Option<Self> {
        let rays = Self {
            o: table.o_rows(),
            e: table.e_rows(),
            beta: table.beta_rows(),
        };
        let beta_ok = rays.beta.as_deref().is_none_or(usable_rows);
        (usable_rows(&rays.o) && usable_rows(&rays.e) && beta_ok).then_some(rays)
    }

    /// The design-file table of these rows (the inverse of [`Self::from_table`]).
    #[must_use]
    pub fn to_table(&self) -> RayBandsTable {
        RayBandsTable::from_rows(&self.o, &self.e, self.beta.as_deref())
    }

    /// Whether this form suits a material of `character`: two directions for a uniaxial one,
    /// three for a biaxial one, never an isotropic one.
    #[must_use]
    pub const fn fits(&self, character: OpticalCharacter) -> bool {
        match character {
            OpticalCharacter::Isotropic => false,
            OpticalCharacter::UniaxialPositive | OpticalCharacter::UniaxialNegative => {
                !self.is_biaxial()
            }
            OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative => {
                self.is_biaxial()
            }
        }
    }
}

/// The JSON object of a stored [`RayBandRows`]: `{"o": [...], "e": [...], "beta": [...]}`. Its
/// shape differs from the plain row list, so a reader of one form cannot mistake the other.
#[derive(serde::Serialize, serde::Deserialize)]
struct RayBandsJson {
    o: Vec<[f32; 3]>,
    e: Vec<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    beta: Option<Vec<[f32; 3]>>,
}

/// Whether `rows` is a usable band list: not empty, every number finite, and every centre,
/// width and amplitude positive (the rule of [`absorption_bands_from_json`]).
fn usable_rows(rows: &[[f32; 3]]) -> bool {
    !rows.is_empty() && rows.iter().all(usable_row)
}

/// The JSON text a library row stores for per-ray body-color rows, or `None` when a ray has no
/// usable rows.
///
/// A colorless ray next to a colored one carries a negligible stand-in band, so no ray is empty.
#[must_use]
pub fn absorption_ray_bands_to_json(rays: &RayBandRows) -> Option<String> {
    let beta_ok = rays.beta.as_deref().is_none_or(usable_rows);
    (usable_rows(&rays.o) && usable_rows(&rays.e) && beta_ok)
        .then(|| {
            serde_json::to_string(&RayBandsJson {
                o: rays.o.clone(),
                e: rays.e.clone(),
                beta: rays.beta.clone(),
            })
            .ok()
        })
        .flatten()
}

/// Inverse of [`absorption_ray_bands_to_json`].
///
/// `None` for blank or malformed text, for a plain row list (the isotropic form, read by
/// [`absorption_bands_from_json`]) and for any ray without usable rows.
#[must_use]
pub fn absorption_ray_bands_from_json(text: &str) -> Option<RayBandRows> {
    let json: RayBandsJson = serde_json::from_str(text.trim()).ok()?;
    let beta_ok = json.beta.as_deref().is_none_or(usable_rows);
    (usable_rows(&json.o) && usable_rows(&json.e) && beta_ok).then_some(RayBandRows {
        o: json.o,
        e: json.e,
        beta: json.beta,
    })
}

/// `material` colored by the per-ray rows of a library row.
///
/// Only the absorption tensor and its unit change (per millimetre, with the same path scale as
/// [`with_library_bands`]). Every other field, the material's pleochroic character included, is
/// kept. The caller checks [`RayBandRows::fits`] first.
#[must_use]
pub fn with_library_ray_bands(material: GemMaterial, rays: &RayBandRows) -> GemMaterial {
    let mut material = material.with_color_variant_tensor(rays.to_tensor(), AbsorptionUnit::PerMm);
    material.absorption_path_scale = PER_MM_PATH_SCALE;
    material
}

/// `value`, or zero when it is not finite or is negative.
const fn non_negative_or_zero(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// `value`, or zero when it is not finite.
const fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

impl LibraryMaterial<'_> {
    /// The [`GemMaterial`] this row describes.
    ///
    /// `GemMaterial::new_custom`'s own inference (cubic or trigonal, isotropic or uniaxial from
    /// the sign of the birefringence) is applied first. The crystal system, optical character
    /// and biaxial delta the row stores then replace what it inferred. A field the row lacks
    /// keeps the inferred value.
    ///
    /// A row that stores a biaxial delta but no readable optical-character name (empty, `None`
    /// or unrecognized) takes its biaxial character from [`biaxial_character_from_deltas`]. The
    /// delta is only ever stored for a biaxial material. A delta that rule rejects leaves the
    /// inferred character, and is not installed: the stored delta reaches the material only for
    /// a biaxial character and only when it passes the same rule, so the tracer never sees a
    /// biaxial stone that the optical character does not describe. A biaxial material holds the
    /// magnitude of its birefringence (`gamma - alpha`).
    ///
    /// The plain numbers are made safe for the tracer: a negative or missing dispersion, color
    /// component or birefringence reads as zero, and a refractive index and dispersion that
    /// `DispersionModel::validate` refuses give the curve of Diamond, as an unrecognized name
    /// resolves to Diamond.
    ///
    /// A row whose `dispersion_model_json` holds a usable Sellmeier or Cauchy model builds its
    /// curve with `GemMaterial::new_custom_with_dispersion`. A row without one (or with one that
    /// fails `DispersionModel::validate`) takes the `new_custom` path from `refractive_index`
    /// and `dispersion`. A stored physics recipe renders from its `resolved_bands` while physics
    /// is the active color mode.
    ///
    /// Stored per-axis dispersion curves and inclusion families are applied last, through
    /// [`super::with_custom_physics`] (the same function a design file's snapshot uses).
    ///
    /// This function reads the row and makes its numbers safe; the build order itself (crystal
    /// optics, delta, color, orientation, render physics) is [`CustomBuild::build`], which a
    /// design file's snapshot calls too. Where the two sources differ they keep their own rule
    /// (see the comments in this function and in `gem_material_from_custom_snapshot`).
    #[must_use]
    pub fn gem_material(&self) -> GemMaterial {
        let birefringence = finite_or_zero(self.birefringence);
        let color = self.absorption_rgb.map(non_negative_or_zero);
        let curve = self
            .dispersion_model_json
            .and_then(dispersion_model_from_json);
        let plain_path = curve.is_none();
        let mut base = custom_base(
            self.name,
            curve,
            self.refractive_index,
            non_negative_or_zero(self.dispersion),
            birefringence,
            color,
        );
        if plain_path {
            self.keep_a_usable_curve(&mut base);
        }
        // A name that parses wins; without one, the stored delta is evidence of a biaxial
        // material and the optic-sign rule picks which of the two. The rule reads the safe
        // `f32` values, widened.
        let delta_rule =
            |delta: f32| biaxial_character_from_deltas(f64::from(delta), f64::from(birefringence));
        let named = self.optical_character.and_then(optical_character_from_name);
        let from_delta = || self.biaxial_delta_beta_alpha.and_then(delta_rule);
        // The stored delta is passed on only when the optic-sign rule accepts it, as a design
        // file's snapshot passes its own (`gem_material_from_custom_snapshot`). Where the two
        // sources still differ, this adapter keeps the row's reading: an active physics recipe
        // is the color mode's own test (the file's also knows an edited top-level color), and
        // the bands are read by the all-rows-usable rule.
        let physics = self
            .color_recipe_json
            .and_then(ColorMode::from_json)
            .filter(ColorMode::is_physics);
        CustomBuild {
            base,
            crystal_system: self.crystal_system.and_then(crystal_system_from_name),
            optical_character: named.or_else(from_delta),
            biaxial_delta: self
                .biaxial_delta_beta_alpha
                .filter(|&delta| delta_rule(delta).is_some()),
            physics_tensor: physics.map(|mode| mode.resolve_tensor()),
            ray_bands: self.absorption_ray_bands(),
            bands: self.absorption_bands(),
            orientation: self.default_orientation(),
            per_axis: self.per_axis_dispersion(),
            families: self.inclusion_families(),
            structure: self.custom_structure(),
        }
        .build()
    }

    /// Gives `material`, built from the typed index and dispersion, the curve of Diamond when
    /// they are not usable.
    ///
    /// `new_custom` floors the index at 1 and turns a missing one into 1, so the typed index is
    /// checked itself as well as the curve. A row with a stored dispersion model skips this: the
    /// model carries its own index and was validated when it was read.
    fn keep_a_usable_curve(&self, material: &mut GemMaterial) {
        let usable = self.refractive_index.is_finite()
            && self.refractive_index > 1.0
            && material.dispersion.validate().is_ok();
        if !usable {
            tracing::warn!(
                name = self.name,
                "a library row's refractive index and dispersion are not usable; \
                 the curve of Diamond is used"
            );
            material.dispersion = GemMaterial::diamond().dispersion;
        }
    }

    /// The usable per-axis dispersion curves, if the row stores any.
    #[must_use]
    pub fn per_axis_dispersion(&self) -> Option<PerAxisDispersion> {
        self.per_axis_dispersion_json
            .and_then(per_axis_dispersion_from_json)
    }

    /// The usable inclusion families in the crystal frame, if the row stores any.
    #[must_use]
    pub fn inclusion_families(&self) -> Option<Vec<Family>> {
        self.inclusion_families_json
            .and_then(inclusion_families_from_json)
    }

    /// The usable play-of-color choice, if the row stores one.
    ///
    /// Applied by [`Self::gem_material`] only when the stored text names the kind of built-in
    /// structure the material imitates (see [`Self::custom_structure`]).
    #[must_use]
    pub fn structure_spec(&self) -> Option<StructureSpec> {
        self.structure_json.and_then(structure_spec_from_json)
    }

    /// The usable play-of-color choice with the structure kind it names, if the row stores one.
    #[must_use]
    pub fn custom_structure(&self) -> Option<CustomStructure> {
        self.structure_json.and_then(custom_structure_from_json)
    }

    /// The gem data the row stores, if the text parses and holds at least one value. A value
    /// outside its scale stays in the table; its checked views
    /// (`CustomGemDataTable::mohs_range`, `CustomGemDataTable::toughness_ranks`) read it as
    /// not recorded.
    #[must_use]
    pub fn gem_data(&self) -> Option<CustomGemDataTable> {
        self.gem_data_json.and_then(Self::decode_gem_data)
    }

    /// The table of stored gem-data JSON `json`: `None` for text that is not valid JSON and for
    /// a table with no value in it.
    #[must_use]
    pub fn decode_gem_data(json: &str) -> Option<CustomGemDataTable> {
        serde_json::from_str::<CustomGemDataTable>(json)
            .ok()
            .filter(|table| !table.is_empty())
    }

    /// The JSON text the library row stores for `table` (the same keys as the file's
    /// `[material.custom.gem_data]` table), or `None` for a table with no value in it, so an
    /// editor that cleared every field writes `NULL`.
    #[must_use]
    pub fn encode_gem_data(table: &CustomGemDataTable) -> Option<String> {
        if table.is_empty() {
            return None;
        }
        serde_json::to_string(table).ok()
    }

    /// The toughness word at `rank` on the scale of `GEM_TOUGHNESS_WORDS` (0 very poor to 5
    /// exceptional), as the `Toughness` the Material Reference shows; `None` past the scale.
    #[must_use]
    pub fn toughness_from_rank(rank: u8) -> Option<Toughness> {
        TOUGHNESS_BY_RANK.get(usize::from(rank)).copied()
    }

    /// The default crystal-axis orientation of this material: `Some` only when the tilt and the
    /// azimuth are both stored and finite (the Second Axis turn rides along when stored). `None`
    /// is the material's built-in axis, untouched. A built-in material has no library row, so it
    /// never has a default.
    #[must_use]
    pub fn default_orientation(&self) -> Option<CrystalOrientation> {
        let tilt = self.c_axis_tilt_deg.filter(|v| v.is_finite())?;
        let azimuth = self.c_axis_azimuth_deg.filter(|v| v.is_finite())?;
        let second = self.c_axis_second_azimuth_deg.filter(|v| v.is_finite());
        Some(CrystalOrientation::from_angles(
            f64::from(tilt),
            f64::from(azimuth),
            second.map(f64::from),
        ))
    }

    /// The usable body-color band rows, if the row stores any (the isotropic form).
    #[must_use]
    pub fn absorption_bands(&self) -> Option<Vec<[f32; 3]>> {
        self.absorption_bands_json
            .and_then(absorption_bands_from_json)
    }

    /// The usable per-ray body-color rows, if the row stores them instead (a material whose
    /// color depends on the direction).
    #[must_use]
    pub fn absorption_ray_bands(&self) -> Option<RayBandRows> {
        self.absorption_bands_json
            .and_then(absorption_ray_bands_from_json)
    }

    /// The [`CustomMaterialSnapshot`] a design file carries for this material. A design saved
    /// under a custom material then does not reload as Diamond on a machine without the row.
    ///
    /// The snapshot holds the numbers the cutter typed (refractive index, dispersion,
    /// birefringence, specific gravity), not values re-derived from the resolved material, plus
    /// the dispersion model when one is stored and valid. The crystal system and optical
    /// character go in as text, and the biaxial delta as a number. The open path
    /// (`gem_material_from_custom_snapshot`) restores all three, so a biaxial material keeps its
    /// crystal optics without the library row. An empty or unrecognized name leaves what the
    /// birefringence implies, unless a usable biaxial delta is stored with it.
    /// [`biaxial_character_from_deltas`] then picks the biaxial character on the open path.
    ///
    /// Both color payloads travel: the top-level body color and, when the row holds a recipe,
    /// the [`ColorMode`] with its fallback color set to the top-level color. A later edit of
    /// only the top-level color makes the two differ, which the open path detects. Per-ray
    /// colors go in their own table, beside the seven-band form.
    #[must_use]
    pub fn snapshot(&self) -> CustomMaterialSnapshot {
        let mut snapshot = CustomMaterialSnapshot::new(
            f64::from(self.refractive_index),
            f64::from(self.dispersion),
            f64::from(self.birefringence),
            // A specific gravity of zero or less (or not a number) is not a recorded one.
            self.specific_gravity
                .filter(|sg| sg.is_finite() && *sg > 0.0)
                .map(f64::from),
            self.crystal_system.unwrap_or_default(),
            self.optical_character.unwrap_or_default(),
        )
        .with_biaxial_delta(self.biaxial_delta_beta_alpha.map(f64::from))
        .with_body_color(Some(self.absorption_rgb))
        .with_dispersion_model(
            self.dispersion_model_json
                .and_then(dispersion_dto_from_json),
        );
        if let Some(mut dto) = self
            .color_recipe_json
            .and_then(ColorMode::from_json)
            .filter(|mode| mode.last_recipe.is_some())
            .and_then(|mode| try_color_recipe_dto(&mode))
        {
            if let Some(top_level) = snapshot.absorption_rgb {
                dto.fallback_rgb = top_level;
            }
            snapshot = snapshot.with_color_recipe(Some(dto));
        }
        if let Some(rows) = self.absorption_bands() {
            snapshot = snapshot.with_absorption_bands(&rows);
        }
        // A per-ray color travels in its own table, so the stone is as pleochroic on a machine
        // without the library row (the open path applies it when the rays fit the optical
        // character).
        if let Some(rays) = self.absorption_ray_bands() {
            snapshot = snapshot.with_absorption_ray_bands(Some(rays.to_table()));
        }
        // Written under the rule of `default_orientation`: both angles stored and finite.
        let finite = |angle: Option<f32>| angle.filter(|v| v.is_finite());
        if let (Some(tilt), Some(azimuth)) = (
            finite(self.c_axis_tilt_deg),
            finite(self.c_axis_azimuth_deg),
        ) {
            snapshot = snapshot.with_default_orientation(
                Some(tilt),
                Some(azimuth),
                finite(self.c_axis_second_azimuth_deg),
            );
        }
        // The render-physics data travels as the canonical re-serialization of what parsed, so
        // unusable stored text is not carried into the file.
        snapshot = match self.per_axis_dispersion() {
            Some(PerAxisDispersion::Uniaxial(e)) => {
                snapshot.with_axis_dispersion(Some(dispersion_model_dto(&e)), None, None)
            }
            Some(PerAxisDispersion::Biaxial([alpha, gamma])) => snapshot.with_axis_dispersion(
                None,
                Some(dispersion_model_dto(&alpha)),
                Some(dispersion_model_dto(&gamma)),
            ),
            None => snapshot,
        };
        snapshot
            .with_inclusion_families(
                self.inclusion_families()
                    .and_then(|families| inclusion_families_to_json(&families)),
                self.custom_structure()
                    .and_then(|structure| custom_structure_to_json(&structure)),
            )
            .with_gem_data(self.gem_data())
    }
}

#[cfg(test)]
mod tests;
