//! Rank and sanity checks of a color variant against the material it is applied to.

use std::{fmt, sync::OnceLock};

use super::{ColorVariant, VariantProvenance};
use crate::{
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor, BandShape},
        materials::{GemMaterial, MaterialProblem, OpticalCharacter},
    },
    renderer::buffers::MAX_ABSORPTION_BANDS,
};

/// Most bands a variant may carry per ray: the GPU material buffer's capacity.
///
/// The constant is the GPU layout's own (`renderer::buffers`), so it cannot drift from the buffer.
pub const MAX_VARIANT_BANDS: usize = MAX_ABSORPTION_BANDS;

/// Shortest band centre (nm) a checked variant may carry.
pub const MIN_BAND_CENTRE_NM: f32 = 250.0;

/// Longest band centre (nm) a checked variant may carry.
pub const MAX_BAND_CENTRE_NM: f32 = 1300.0;

/// The absorption rank of a material or a tensor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TensorRank {
    /// One band set for every direction (cubic and amorphous hosts).
    Isotropic,
    /// Ordinary and extraordinary band sets.
    Uniaxial,
    /// Alpha, beta and gamma band sets.
    Biaxial,
}

/// What is wrong with a variant for a host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VariantProblem {
    /// A centre, width, peak or the reference path is NaN or infinite.
    NonFinite,
    /// A peak is negative, a centre or width is not above zero, or the reference path is not
    /// above zero.
    Negative,
    /// A band centre lies outside [`MIN_BAND_CENTRE_NM`] to [`MAX_BAND_CENTRE_NM`].
    CentreOutOfRange,
    /// A band is wider than its own centre allows: its sigma is not below the energy of its
    /// centre (energy bands, in cm^-1) or not below the centre wavelength (wavelength bands).
    WidthTooLarge,
    /// A ray carries more bands than the GPU holds ([`MAX_VARIANT_BANDS`]).
    TooManyBands {
        /// Which band set: `"o_ray"`, `"e_ray"` or `"beta_ray"`.
        ray: &'static str,
        /// How many bands that set has.
        count: usize,
    },
    /// The variant's rank is not one the host accepts.
    RankMismatch {
        /// The host's rank ([`host_rank`]).
        host: TensorRank,
        /// The variant's rank ([`tensor_rank`]).
        variant: TensorRank,
    },
    /// One band set is empty while another is not: a half-defined tensor. A tensor whose sets are
    /// all empty is a valid colorless variant.
    Empty,
    /// The variant applied to the host fails material validation.
    Material(MaterialProblem),
}

impl fmt::Display for VariantProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite => f.write_str("a band value is not a finite number"),
            Self::Negative => {
                f.write_str("a peak is negative, or a center, width or path is not above zero")
            }
            Self::CentreOutOfRange => write!(
                f,
                "a band center lies outside {MIN_BAND_CENTRE_NM} to {MAX_BAND_CENTRE_NM} nm"
            ),
            Self::WidthTooLarge => f.write_str("a band is wider than its own center allows"),
            Self::TooManyBands { count, .. } => write!(
                f,
                "one direction has {count} bands, at most {MAX_VARIANT_BANDS} are allowed"
            ),
            Self::RankMismatch { host, variant } => write!(
                f,
                "it has {}, and the material needs {}",
                colors(*variant),
                colors(*host)
            ),
            Self::Empty => f.write_str("one direction has no color while another has one"),
            Self::Material(problem) => fmt::Display::fmt(problem, f),
        }
    }
}

impl std::error::Error for VariantProblem {}

/// The colors a tensor of `rank` has, in the words of the Material Reference.
const fn colors(rank: TensorRank) -> &'static str {
    match rank {
        TensorRank::Isotropic => "one color for every direction",
        TensorRank::Uniaxial => "two colors, along and across the axis",
        TensorRank::Biaxial => "three colors, one for each axis",
    }
}

/// The host's absorption rank: [`TensorRank::Isotropic`] for [`OpticalCharacter::Isotropic`],
/// [`TensorRank::Uniaxial`] for the uniaxial characters, [`TensorRank::Biaxial`] for the biaxial
/// ones.
#[must_use]
pub const fn host_rank(host: &GemMaterial) -> TensorRank {
    match host.optical_character {
        OpticalCharacter::Isotropic => TensorRank::Isotropic,
        OpticalCharacter::UniaxialPositive | OpticalCharacter::UniaxialNegative => {
            TensorRank::Uniaxial
        }
        OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative => {
            TensorRank::Biaxial
        }
    }
}

/// The rank of a tensor: isotropic when it is not pleochroic, biaxial when it has a `beta_ray`,
/// uniaxial otherwise.
#[must_use]
pub fn tensor_rank(tensor: &AbsorptionTensor) -> TensorRank {
    if !tensor.pleochroic() {
        TensorRank::Isotropic
    } else if tensor.beta_ray.is_some() {
        TensorRank::Biaxial
    } else {
        TensorRank::Uniaxial
    }
}

/// Whether `host` accepts a COLORED variant of rank `variant`.
///
/// An isotropic host accepts only isotropic variants, a uniaxial host uniaxial ones, a biaxial
/// host biaxial ones, and uniaxial ones only while its own tensor has no `beta_ray`. The one
/// exception is the host's own Material Default (`material_default`, which the caller has
/// already checked belongs to `host`): it carries the material's stored tensor, which may be
/// simpler than its optics, and always validates against its own material. Every other variant
/// must match the host's optics, so an anisotropic host never receives an isotropic color from
/// a variant, whatever its own stored tensor is.
///
/// A tensor with no bands at all has no pleochroism to lose and is accepted by
/// [`ColorVariant::validate_for`] before this rule is asked.
fn rank_accepted(host: &GemMaterial, variant: TensorRank, material_default: bool) -> bool {
    if material_default && variant == tensor_rank(&host.absorption) {
        return true;
    }
    match (host_rank(host), variant) {
        (TensorRank::Isotropic, TensorRank::Isotropic)
        | (TensorRank::Uniaxial, TensorRank::Uniaxial)
        | (TensorRank::Biaxial, TensorRank::Biaxial) => true,
        (TensorRank::Biaxial, TensorRank::Uniaxial) => host.absorption.beta_ray.is_none(),
        _ => false,
    }
}

/// The band sets of a tensor with their names, in o / e / beta order.
fn named_sets(tensor: &AbsorptionTensor) -> Vec<(&'static str, &[AbsorptionBand])> {
    let mut sets: Vec<(&'static str, &[AbsorptionBand])> = vec![
        ("o_ray", tensor.o_ray.as_slice()),
        ("e_ray", tensor.e_ray.as_slice()),
    ];
    if let Some(beta) = &tensor.beta_ray {
        sets.push(("beta_ray", beta.as_slice()));
    }
    sets
}

/// Checks one band against the centre range and the width limit (see
/// [`VariantProblem::CentreOutOfRange`] and [`VariantProblem::WidthTooLarge`]). The band's
/// numbers must already be finite and above zero.
pub(super) fn check_band_bounds(band: &AbsorptionBand) -> Result<(), VariantProblem> {
    if !(MIN_BAND_CENTRE_NM..=MAX_BAND_CENTRE_NM).contains(&band.center_nm) {
        return Err(VariantProblem::CentreOutOfRange);
    }
    let limit = match band.shape {
        BandShape::GaussianEnergy => 1.0e7 / band.center_nm,
        BandShape::GaussianWavelength => band.center_nm,
    };
    if band.width_nm >= limit {
        return Err(VariantProblem::WidthTooLarge);
    }
    Ok(())
}

/// Whether two bands have the same centre, width and shape, bit for bit. The peak may differ: a
/// copy of a per-model-unit color is converted to per millimetre, which scales the peaks only.
fn same_band(a: &AbsorptionBand, b: &AbsorptionBand) -> bool {
    a.center_nm.to_bits() == b.center_nm.to_bits()
        && a.width_nm.to_bits() == b.width_nm.to_bits()
        && a.shape == b.shape
}

/// The bands of `tensors` that break the limits of [`check_band_bounds`], each once
/// ([`same_band`]), in the order found.
pub(super) fn bands_outside_bounds<'a>(
    tensors: impl Iterator<Item = &'a AbsorptionTensor>,
) -> Vec<AbsorptionBand> {
    let mut found: Vec<AbsorptionBand> = Vec::new();
    for tensor in tensors {
        let outside = named_sets(tensor)
            .into_iter()
            .flat_map(|(_, bands)| bands.iter())
            .filter(|band| check_band_bounds(band).is_err());
        for band in outside {
            if !found.iter().any(|kept| same_band(kept, band)) {
                found.push(*band);
            }
        }
    }
    found
}

/// The shipped bands outside the limits: of the built-in materials' own tensors and of the data
/// files' entries (the rows marked `stand_in` that break a limit). Built at the first call.
pub(super) fn shipped_outside_bounds() -> &'static [AbsorptionBand] {
    static BANDS: OnceLock<Vec<AbsorptionBand>> = OnceLock::new();
    BANDS.get_or_init(|| {
        let own = GemMaterial::built_in()
            .iter()
            .map(|material| &material.absorption);
        let entries = super::data::file_entries()
            .iter()
            .map(|entry| &entry.absorption);
        bands_outside_bounds(own.chain(entries))
    })
}

/// The limits for a band of a `User` variant: [`check_band_bounds`], but a band that ships with
/// the program outside those limits is accepted wherever it is found.
pub(super) fn check_user_band(band: &AbsorptionBand) -> Result<(), VariantProblem> {
    match check_band_bounds(band) {
        Err(_)
            if shipped_outside_bounds()
                .iter()
                .any(|kept| same_band(kept, band)) =>
        {
            Ok(())
        }
        result => result,
    }
}

/// Checks the numbers and the band counts of a tensor (everything but the rank).
fn validate_tensor(tensor: &AbsorptionTensor) -> Result<(), VariantProblem> {
    let sets = named_sets(tensor);
    let all = || sets.iter().flat_map(|(_, bands)| bands.iter());
    if all().any(|b| !b.center_nm.is_finite() || !b.width_nm.is_finite() || !b.peak.is_finite()) {
        return Err(VariantProblem::NonFinite);
    }
    if all().any(|b| b.peak < 0.0 || b.center_nm <= 0.0 || b.width_nm <= 0.0) {
        return Err(VariantProblem::Negative);
    }
    for (ray, bands) in &sets {
        if bands.len() > MAX_VARIANT_BANDS {
            return Err(VariantProblem::TooManyBands {
                ray,
                count: bands.len(),
            });
        }
    }
    let any_empty = sets.iter().any(|(_, bands)| bands.is_empty());
    let any_filled = sets.iter().any(|(_, bands)| !bands.is_empty());
    if tensor.beta_ray.is_none() && any_empty && any_filled {
        return Err(VariantProblem::Empty);
    }
    Ok(())
}

impl ColorVariant {
    /// Checks this variant for `host`: finite numbers, nonnegative peaks, positive centres,
    /// widths and reference path, at most [`MAX_VARIANT_BANDS`] bands per ray, no half-empty
    /// tensor, and a rank the host accepts (see [`VariantProblem`] and the rank rule in the
    /// module's `rank_accepted`).
    ///
    /// An all-empty tensor (no band in any ray) is a valid colorless variant for every host,
    /// whatever its `pleochroic` flag says: there is no pleochroism to lose, so a data entry
    /// needs no `pleochroic = true` trick to be colorless on a pleochroic host. The Material
    /// Default exception of the rank rule applies only to the Material Default OF `host`
    /// (`material` equal to the host's name, ASCII case ignored).
    ///
    /// The band bounds (centre within [`MIN_BAND_CENTRE_NM`] to [`MAX_BAND_CENTRE_NM`], sigma
    /// below the energy of the centre) apply to a [`VariantProvenance::User`] variant. A built-in
    /// entry is held to them when its data file is parsed, where a band marked `stand_in` is
    /// exempt; the Material Default is the material's own tensor. A band that ships with the
    /// program outside the bounds is accepted in a `User` variant too (same centre, width and
    /// shape, bit for bit; the peak is free): a copy or a snapshot of a shipped color carries it.
    ///
    /// # Errors
    ///
    /// The first [`VariantProblem`] found: the tensor checks (`NonFinite`, `Negative`,
    /// `TooManyBands`, `Empty`), then for a `User` variant the band bounds (`CentreOutOfRange`,
    /// `WidthTooLarge`), then the reference path (`NonFinite`, `Negative`), then `RankMismatch`.
    pub fn validate_for(&self, host: &GemMaterial) -> Result<(), VariantProblem> {
        validate_tensor(&self.absorption)?;
        if matches!(self.provenance, VariantProvenance::User) {
            for (_, bands) in named_sets(&self.absorption) {
                bands.iter().try_for_each(check_user_band)?;
            }
        }
        if !self.reference_path_mm.is_finite() {
            return Err(VariantProblem::NonFinite);
        }
        if self.reference_path_mm <= 0.0 {
            return Err(VariantProblem::Negative);
        }
        let colorless = named_sets(&self.absorption)
            .iter()
            .all(|(_, bands)| bands.is_empty());
        let variant = tensor_rank(&self.absorption);
        let material_default = matches!(self.provenance, VariantProvenance::MaterialDefault)
            && self.material.eq_ignore_ascii_case(&host.name);
        if colorless || rank_accepted(host, variant, material_default) {
            host.clone()
                .with_color_variant(self)
                .validate()
                .map_err(VariantProblem::Material)
        } else {
            Err(VariantProblem::RankMismatch {
                host: host_rank(host),
                variant,
            })
        }
    }
}
