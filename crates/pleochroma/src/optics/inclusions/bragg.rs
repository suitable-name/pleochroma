//! Bragg domains: the structural color of precious opal and labradorite.
//!
//! Neither stone is colored by absorption. Opal is a close-packed (face-centred cubic) array of
//! silica spheres of diameter `D`; labradorite carries Bøggild exsolution lamellae of one pair
//! period `d`. Both diffract: inside an ordered patch, light travelling at the angle `theta` to the
//! lattice-plane normal `g` is reflected in a narrow band around the first-order Bragg wavelength
//!
//! ```text
//! lambda_B(theta) = lambda_B(0) cos(theta)
//! opal:        lambda_B(0) = 2 sqrt(2/3) D n_eff,   n_eff^2 = phi n_s^2 + (1 - phi) n_m^2
//! labradorite: lambda_B(0) = 2 n d
//! ```
//!
//! (`phi = 0.74`, `n_s = 1.45` silica, `n_m = 1.365` the water-filled matrix, which makes
//! `lambda_B(0)` 2.33 `D`; `n = 1.56` for the lamellae). The second order, `lambda_B / 2`, is
//! included while it stays at or above 380 nm.
//!
//! # The medium
//!
//! A [`BraggStructure`] describes the stone's domains. In an active domain the volumetric
//! reflection coefficient is
//!
//! ```text
//! sigma_B(x, w, lambda) = kappa G(lambda; lambda_B(|w . g_d|)),   kappa = -ln(1 - R0) / s
//! ```
//!
//! with `s` the domain (cell) size, `R0` the peak reflectance over one domain and `G` the
//! Gaussian profile of relative width `w` ("Color Purity"). An event mirrors the ray in the
//! lattice normal perturbed by the mosaic spread; **the direction does not depend on the
//! wavelength**, so all eight channels of a hero comb share one path. The domain map is in
//! [`super::domains`], the estimator in `raytracer::scattering::delta_tracking`.
//!
//! A zoned host shows the structure too: the tracer composes the structure's delta tracking with
//! the zoned optical depth (`scattering::oriented_zoned::maybe_scatter_oriented_zoned_bragg`),
//! on the CPU and in WGSL alike (`08b_extend_scatter.wgsl`).
//!
//! The domain sizes and the mosaic spread have no published values: they are appearance
//! parameters.

use super::{CrystalDir, CrystalFrame, platelet::platelet_sample};
use crate::optics::materials::GemMaterial;
use glam::{Mat3, Vec3};

#[cfg(test)]
thread_local! {
    /// How many times [`BraggStructure::kappa`] ran on this thread: the delta tracker evaluates
    /// the per-structure constant once per segment, not once per tentative collision.
    pub(crate) static KAPPA_EVALUATIONS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Refractive index of the silica spheres of opal.
pub const SILICA_INDEX: f32 = 1.45;
/// Refractive index of the matrix between the spheres (water-filled gaps, 1.33 to 1.40).
pub const MATRIX_INDEX: f32 = 1.365;
/// Volume fraction of the spheres in a close-packed lattice.
pub const PACKING_FRACTION: f32 = 0.74;
/// Mean refractive index of the labradorite lamellae.
pub const LAMELLA_INDEX: f32 = 1.56;
/// Strength of the second-order reflection relative to the first.
pub const SECOND_ORDER_STRENGTH: f32 = 0.3;
/// The second order counts only at or above this wavelength, nanometres.
pub const MIN_SECOND_ORDER_NM: f32 = 380.0;

/// The effective index of the opal lattice, `sqrt(phi n_s^2 + (1 - phi) n_m^2)`.
#[must_use]
pub fn opal_effective_index() -> f32 {
    PACKING_FRACTION
        .mul_add(
            SILICA_INDEX * SILICA_INDEX,
            (1.0 - PACKING_FRACTION) * MATRIX_INDEX * MATRIX_INDEX,
        )
        .sqrt()
}

/// The ratio `lambda_B(0) / D` of opal: `2 sqrt(2/3) n_eff`, about 2.33.
#[must_use]
pub fn opal_bragg_ratio() -> f32 {
    2.0 * (2.0f32 / 3.0).sqrt() * opal_effective_index()
}

/// The normal-incidence Bragg wavelength of opal spheres of diameter `diameter_nm`.
#[must_use]
pub fn opal_wavelength_nm(diameter_nm: f32) -> f32 {
    opal_bragg_ratio() * diameter_nm
}

/// The sphere diameter whose normal-incidence Bragg wavelength is `lambda_nm`.
#[must_use]
pub fn opal_diameter_nm(lambda_nm: f32) -> f32 {
    lambda_nm / opal_bragg_ratio()
}

/// The normal-incidence Bragg wavelength of labradorite lamellae of pair period `period_nm`.
#[must_use]
pub fn lamella_wavelength_nm(period_nm: f32) -> f32 {
    2.0 * LAMELLA_INDEX * period_nm
}

/// The Bragg wavelength at the angle whose cosine is `cos_theta` to the lattice normal.
#[must_use]
pub fn bragg_wavelength_nm(lambda_b0_nm: f32, cos_theta: f32) -> f32 {
    lambda_b0_nm * cos_theta.abs()
}

/// The spectral profile of the reflection of a domain whose first-order peak is at
/// `lambda_b_nm`, at `lambda_nm`, with relative bandwidth `purity`.
///
/// A Gaussian of standard deviation `purity * lambda_b` around `lambda_b`, plus the second order
/// (`SECOND_ORDER_STRENGTH` times a Gaussian around `lambda_b / 2`) while that stays at or above
/// [`MIN_SECOND_ORDER_NM`]. The orders are far apart, so the value never exceeds
/// `1 + SECOND_ORDER_STRENGTH`; [`profile_bound`] is the tight bound.
#[must_use]
pub fn spectral_profile(lambda_nm: f32, lambda_b_nm: f32, purity: f32) -> f32 {
    if lambda_b_nm <= 0.0 {
        return 0.0;
    }
    let gaussian = |center: f32| {
        let d = (lambda_nm - center) / (purity * center);
        (-0.5 * d * d).exp()
    };
    let mut value = gaussian(lambda_b_nm);
    let half = 0.5 * lambda_b_nm;
    if half >= MIN_SECOND_ORDER_NM {
        // The product is named so no fused multiply-add is formed: the WGSL twin and the
        // pinned goldens use this exact arithmetic.
        let second = SECOND_ORDER_STRENGTH * gaussian(half);
        value += second;
    }
    value
}

/// The tight upper bound of [`spectral_profile`] over every wavelength and first-order peak, for
/// relative bandwidth `purity`; `second_order` says whether the second order can occur.
///
/// From `lambda >= 0.75 c` the second-order Gaussian is at least `0.5 / purity` standard
/// deviations out, so the profile is at most `1 + s exp(-0.125 / purity^2)`; below `0.75 c` the
/// first-order one is more than `0.25 / purity` out, so it is at most
/// `s + exp(-0.03125 / purity^2)`. The bound is the larger of the two (`s` is `SECOND_ORDER_STRENGTH`), at most `1 + s`, and `1`
/// without the second order. A `purity` that is not finite and positive gives `1 + s`.
#[must_use]
pub fn profile_bound(purity: f32, second_order: bool) -> f32 {
    if !second_order {
        return 1.0;
    }
    let loose = 1.0 + SECOND_ORDER_STRENGTH;
    if !(purity.is_finite() && purity > 0.0) {
        return loose;
    }
    let inv = 1.0 / (purity * purity);
    let above = SECOND_ORDER_STRENGTH.mul_add((-0.125 * inv).exp(), 1.0);
    let below = (-0.03125 * inv).exp() + SECOND_ORDER_STRENGTH;
    above.max(below).min(loose)
}

/// [`spectral_profile`] at eight wavelengths, up to the few ULP of [`crate::simd::exp_f32x8`].
///
/// The arithmetic before each exponential is that of [`spectral_profile`]; the first order takes
/// one vector exponential and the second order another, only when it counts. A
/// `lambda_b_nm` of zero or less gives eight zeros.
#[must_use]
pub fn spectral_profile_x8(lambdas: &[f32; 8], lambda_b_nm: f32, purity: f32) -> [f32; 8] {
    if lambda_b_nm <= 0.0 {
        return [0.0; 8];
    }
    let exponents = |center: f32| -> [f32; 8] {
        std::array::from_fn(|k| {
            let d = (lambdas[k] - center) / (purity * center);
            -0.5 * d * d
        })
    };
    let mut value = crate::simd::exp_f32x8(exponents(lambda_b_nm));
    let half = 0.5 * lambda_b_nm;
    if half >= MIN_SECOND_ORDER_NM {
        let second = crate::simd::exp_f32x8(exponents(half));
        for (v, s) in value.iter_mut().zip(second) {
            // Named product: the arithmetic is the WGSL twin's, operation for operation.
            let weighted = SECOND_ORDER_STRENGTH * s;
            *v += weighted;
        }
    }
    value
}

/// The reflected direction: `w` mirrored in the lattice normal `g` perturbed by the mosaic
/// spread `mosaic` (the GGX width of the perturbed normal), from two uniform randoms.
///
/// With `mosaic == 0` this is exactly `w - 2 (w . g) g`.
#[must_use]
pub fn bragg_reflect(w: Vec3, g: Vec3, mosaic: f32, u1: f32, u2: f32) -> Vec3 {
    platelet_sample(w, g, mosaic, u1, u2)
}

/// The domain structure of a stone, in the stone frame.
///
/// A structure read through serde passes the same limits [`BraggStructure::new`] applies: a value
/// outside them is an error, never clamped.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(try_from = "BraggStructureRaw")
)]
pub struct BraggStructure {
    /// The play-of-color seed of the design: the same seed gives the same domain map.
    pub seed: u32,
    /// The side of a domain cell, model units; also the length `s` in `kappa`.
    pub cell_size: f32,
    /// The shortest normal-incidence Bragg wavelength of any domain, nanometres.
    pub lambda_low_nm: f32,
    /// The longest normal-incidence Bragg wavelength of any domain, nanometres.
    pub lambda_high_nm: f32,
    /// The relative bandwidth `w` of the reflection ("Color Purity"), `0.01..=0.3`.
    pub purity: f32,
    /// The fraction of domains that reflect, `0..=1`.
    pub coverage: f32,
    /// The peak reflectance `R0` over one domain.
    pub peak_reflectance: f32,
    /// The mosaic spread: the GGX width of the reflecting normal about the lattice normal.
    pub mosaic: f32,
    /// The unit lattice normal shared by every domain (labradorite), or zero for a random
    /// normal per domain (opal).
    pub normal: Vec3,
    /// The map from world coordinates to the coordinates the domain map is laid out in: the
    /// identity for a stone as designed, `R^T` for a stone rotated by `R` (see [`Self::rotated`]).
    /// A point `p` looks up the domain at `lattice_from_world * p`; the random lattice normals of
    /// opal are turned back to the world by the transpose.
    ///
    /// Never serialized: the pose is applied where the stone is rendered, after a design or a
    /// wire message is read, so every stored or sent structure is unposed and reads back as the
    /// identity. Skipping it (rather than writing it only when posed) keeps the field count fixed,
    /// which postcard's positional encoding needs.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub lattice_from_world: Mat3,
}

/// The stored fields of a [`BraggStructure`], in the same order, before the limits are checked.
#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
struct BraggStructureRaw {
    seed: u32,
    cell_size: f32,
    lambda_low_nm: f32,
    lambda_high_nm: f32,
    purity: f32,
    coverage: f32,
    peak_reflectance: f32,
    mosaic: f32,
    normal: Vec3,
}

impl BraggStructure {
    /// Checks the limits [`Self::new`] clamps to, the one rule a structure read from storage
    /// or from the wire passes (the serde decoder calls it) and a sender checks before it
    /// ships a structure. A non-finite value fails every range.
    ///
    /// # Errors
    ///
    /// The first limit the structure breaks, as a sentence.
    pub fn validate(&self) -> Result<(), &'static str> {
        // `contains` is false for NaN, so a non-finite value fails every range below.
        if !(0.01..=5.0).contains(&self.cell_size) {
            return Err("Bragg structure: cell_size outside 0.01..=5");
        }
        if !(350.0..=900.0).contains(&self.lambda_low_nm)
            || !(350.0..=900.0).contains(&self.lambda_high_nm)
            || self.lambda_low_nm > self.lambda_high_nm
        {
            return Err("Bragg structure: wavelength range outside 350..=900 nm or reversed");
        }
        if !(0.01..=0.3).contains(&self.purity) {
            return Err("Bragg structure: purity outside 0.01..=0.3");
        }
        if !(0.0..=1.0).contains(&self.coverage) {
            return Err("Bragg structure: coverage outside 0..=1");
        }
        if !(0.01..=0.95).contains(&self.peak_reflectance) {
            return Err("Bragg structure: peak_reflectance outside 0.01..=0.95");
        }
        if !(0.0..=0.5).contains(&self.mosaic) {
            return Err("Bragg structure: mosaic outside 0..=0.5");
        }
        let normal_length_squared = self.normal.length_squared();
        if !(normal_length_squared == 0.0 || (normal_length_squared - 1.0).abs() < 1e-3) {
            return Err("Bragg structure: normal is neither zero nor a unit vector");
        }
        Ok(())
    }
}

#[cfg(feature = "serde")]
impl TryFrom<BraggStructureRaw> for BraggStructure {
    type Error = &'static str;

    fn try_from(raw: BraggStructureRaw) -> Result<Self, Self::Error> {
        let structure = Self {
            seed: raw.seed,
            cell_size: raw.cell_size,
            lambda_low_nm: raw.lambda_low_nm,
            lambda_high_nm: raw.lambda_high_nm,
            purity: raw.purity,
            coverage: raw.coverage,
            peak_reflectance: raw.peak_reflectance,
            mosaic: raw.mosaic,
            normal: raw.normal,
            lattice_from_world: Mat3::IDENTITY,
        };
        structure.validate()?;
        Ok(structure)
    }
}

/// The values [`BraggStructure::new`] limits to the range the estimator is valid for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BraggParams {
    /// The seed of the domain map.
    pub seed: u32,
    /// The cell size in model units.
    pub cell_size: f32,
    /// The range of normal-incidence Bragg wavelengths, nanometres.
    pub lambda_range_nm: (f32, f32),
    /// The relative bandwidth.
    pub purity: f32,
    /// The fraction of domains that reflect.
    pub coverage: f32,
    /// The peak reflectance of a domain.
    pub peak_reflectance: f32,
    /// The angular spread of the lattice normals.
    pub mosaic: f32,
    /// The shared lattice normal (zero for random normals).
    pub normal: Vec3,
}

impl BraggStructure {
    /// A structure with every value limited to the range the estimator is valid for.
    #[must_use]
    pub fn new(params: BraggParams) -> Self {
        let BraggParams {
            seed,
            cell_size,
            lambda_range_nm,
            purity,
            coverage,
            peak_reflectance,
            mosaic,
            normal,
        } = params;
        let finite = |x: f32, fallback: f32| if x.is_finite() { x } else { fallback };
        let low = finite(lambda_range_nm.0, 450.0).clamp(350.0, 900.0);
        let high = finite(lambda_range_nm.1, 650.0)
            .clamp(350.0, 900.0)
            .max(low);
        Self {
            seed,
            cell_size: finite(cell_size, 0.2).clamp(0.01, 5.0),
            lambda_low_nm: low,
            lambda_high_nm: high,
            purity: finite(purity, 0.05).clamp(0.01, 0.3),
            coverage: finite(coverage, 0.8).clamp(0.0, 1.0),
            peak_reflectance: finite(peak_reflectance, 0.5).clamp(0.01, 0.95),
            mosaic: finite(mosaic, 0.05).clamp(0.0, 0.5),
            normal: normal.normalize_or_zero(),
            lattice_from_world: Mat3::IDENTITY,
        }
    }

    /// The structure of the stone turned by `r` in the world: the shared lattice normal turns
    /// with the stone and the domain map follows it (`lattice_from_world` becomes
    /// `lattice_from_world * r^T`). The identity returns the structure unchanged.
    #[must_use]
    pub fn rotated(&self, r: Mat3) -> Self {
        if r == Mat3::IDENTITY {
            return *self;
        }
        Self {
            normal: r * self.normal,
            lattice_from_world: self.lattice_from_world * r.transpose(),
            ..*self
        }
    }

    /// Whether the domain map is turned against the world (`lattice_from_world` is not the
    /// identity).
    #[must_use]
    pub fn is_posed(&self) -> bool {
        self.lattice_from_world != Mat3::IDENTITY
    }

    /// The world point `p` in the coordinates the domain map is laid out in; `p` itself, without
    /// any arithmetic, when the structure is not posed.
    #[must_use]
    pub fn to_lattice(&self, p: Vec3) -> Vec3 {
        if self.is_posed() {
            self.lattice_from_world * p
        } else {
            p
        }
    }

    /// The direction `v` of the domain map's coordinates turned back to the world: `v` itself,
    /// without any arithmetic, when the structure is not posed.
    #[must_use]
    pub fn lattice_to_world(&self, v: Vec3) -> Vec3 {
        if self.is_posed() {
            self.lattice_from_world.transpose() * v
        } else {
            v
        }
    }

    /// The reflection coefficient of an active domain at its peak, per model unit:
    /// `-ln(1 - R0) / s`.
    #[must_use]
    pub fn kappa(&self) -> f32 {
        #[cfg(test)]
        KAPPA_EVALUATIONS.with(|count| count.set(count.get() + 1));
        -(1.0 - self.peak_reflectance).ln() / self.cell_size
    }

    /// A true upper bound of [`Self::sigma`] over every domain, direction and wavelength, per
    /// model unit: the delta-tracking majorant, `kappa` times [`profile_bound`]. It includes the
    /// second order only when a domain can reach it (`lambda_high >= 2 * MIN_SECOND_ORDER_NM`);
    /// without it the value is `kappa` itself.
    ///
    /// The eight-wide exponential of [`spectral_profile_x8`] may exceed the bound by a few ULP;
    /// the tracker clamps the acceptance probability and the null weight, so that excess cannot
    /// leave `[0, 1]`.
    #[must_use]
    pub fn majorant(&self) -> f32 {
        let second = self.lambda_high_nm >= 2.0 * MIN_SECOND_ORDER_NM;
        self.kappa() * profile_bound(self.purity, second)
    }

    /// The reflection coefficient of `domain` for a ray at cosine `cos_theta` to its normal, at
    /// `lambda_nm`, per model unit.
    #[must_use]
    pub fn sigma(&self, domain: &super::domains::Domain, cos_theta: f32, lambda_nm: f32) -> f32 {
        self.sigma_with_kappa(self.kappa(), domain, cos_theta, lambda_nm)
    }

    /// [`Self::sigma`] for a `kappa` the caller computed once with [`Self::kappa`].
    #[must_use]
    pub fn sigma_with_kappa(
        &self,
        kappa: f32,
        domain: &super::domains::Domain,
        cos_theta: f32,
        lambda_nm: f32,
    ) -> f32 {
        if !domain.active {
            return 0.0;
        }
        let lambda_b = bragg_wavelength_nm(domain.lambda_b0_nm, cos_theta);
        kappa * spectral_profile(lambda_nm, lambda_b, self.purity)
    }

    /// [`Self::sigma_with_kappa`] at eight wavelengths: zeros for an inactive domain, else
    /// `kappa` times [`spectral_profile_x8`] at the domain's Bragg wavelength for `cos_theta`.
    #[must_use]
    pub fn sigma_x8_with_kappa(
        &self,
        kappa: f32,
        domain: &super::domains::Domain,
        cos_theta: f32,
        lambdas: &[f32; 8],
    ) -> [f32; 8] {
        if !domain.active {
            return [0.0; 8];
        }
        let lambda_b = bragg_wavelength_nm(domain.lambda_b0_nm, cos_theta);
        spectral_profile_x8(lambdas, lambda_b, self.purity).map(|profile| kappa * profile)
    }
}

/// The three layouts a design can ask for. A small cell is Pinfire; a large one is Harlequin or
/// Broad Flash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum StructurePattern {
    /// Many tiny points of color.
    Pinfire,
    /// Medium patches.
    Harlequin,
    /// A few large flashes.
    BroadFlash,
}

impl StructurePattern {
    /// The domain cell size of the pattern, model units.
    #[must_use]
    pub const fn cell_size(self) -> f32 {
        match self {
            Self::Pinfire => 0.05,
            Self::Harlequin => 0.2,
            Self::BroadFlash => 0.5,
        }
    }

    /// The label shown to the user.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pinfire => "Pinfire",
            Self::Harlequin => "Harlequin",
            Self::BroadFlash => "Broad Flash",
        }
    }
}

/// What kind of structure a built-in material carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructureKind {
    /// Precious opal: random lattice normal per domain.
    Opal,
    /// Labradorite: one lamella normal fixed in the crystal frame.
    Labradorite,
}

impl StructureKind {
    /// The stable lowercase name a custom material's stored structure carries.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Opal => "opal",
            Self::Labradorite => "labradorite",
        }
    }

    /// Inverse of [`Self::name`]; `None` for any other text.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim() {
            "opal" => Some(Self::Opal),
            "labradorite" => Some(Self::Labradorite),
            _ => None,
        }
    }
}

/// The kind of structure of the built-in material `material_name`, or `None` for a material
/// without play-of-color or schiller of this kind.
#[must_use]
pub fn structure_kind(material_name: &str) -> Option<StructureKind> {
    match material_name {
        "Precious Opal (White)" | "Precious Opal (Black)" => Some(StructureKind::Opal),
        "Labradorite" => Some(StructureKind::Labradorite),
        _ => None,
    }
}

/// The labradorite lamella normal in the crystal frame `(n_alpha, c x n_alpha, c = n_gamma)`.
///
/// The lamellae lie about parallel to (010), tilted about 11 degrees (literature 9 to 21) from
/// it. The app's frame is optical, not crystallographic, and the indicatrix orientation depends
/// on composition, so this is an approximation: the normal is perpendicular to `n_alpha` and
/// 11 degrees off the perpendicular to `n_gamma`.
pub const LABRADORITE_NORMAL: CrystalDir = CrystalDir::Tilted {
    tilt_deg: 79.0,
    turn_deg: 90.0,
};

/// The per-design play-of-color choice (`[render_effects.structure]`).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct StructureSpec {
    /// The layout.
    pub pattern: StructurePattern,
    /// The seed of the domain map, stored with the design (a Reseed button draws a new one).
    pub seed: u32,
    /// The cell size in model units, or `None` for the pattern's own.
    pub size: Option<f32>,
    /// The shortest normal-incidence Bragg wavelength, nanometres.
    pub color_low_nm: f32,
    /// The longest normal-incidence Bragg wavelength, nanometres.
    pub color_high_nm: f32,
    /// The relative bandwidth ("Color Purity").
    pub purity: f32,
    /// The fraction of domains that reflect ("Coverage").
    pub coverage: f32,
}

/// The seed a new design starts with.
pub const DEFAULT_SEED: u32 = 12345;

impl StructureSpec {
    /// The default choice for `material_name`, or `None` when it has no structure.
    #[must_use]
    pub fn default_for(material_name: &str) -> Option<Self> {
        Some(match structure_kind(material_name)? {
            StructureKind::Opal => Self {
                pattern: StructurePattern::Harlequin,
                seed: DEFAULT_SEED,
                size: None,
                color_low_nm: 440.0,
                color_high_nm: 680.0,
                purity: 0.05,
                coverage: 0.8,
            },
            // A domain's wavelength is Gaussian about the middle of the range (`domains`), so
            // the range sets the most common flash: 400-560 nm centres on blue (480 nm) with some
            // green, which matches the flash of labradorite photos.
            StructureKind::Labradorite => Self {
                pattern: StructurePattern::BroadFlash,
                seed: DEFAULT_SEED,
                size: None,
                color_low_nm: 400.0,
                color_high_nm: 560.0,
                purity: 0.06,
                coverage: 0.9,
            },
        })
    }

    /// The structure of this choice for `material`, in the stone frame, or `None` when the
    /// material has no structure.
    ///
    /// A labradorite's lamella normal is [`LABRADORITE_NORMAL`] in the frame of the material's
    /// `c_axis` (`n_gamma`) and `alpha_axis`, so it follows the Crystal Axis; an opal's lattice
    /// normals are random.
    #[must_use]
    pub fn resolve(&self, material: &GemMaterial) -> Option<BraggStructure> {
        let kind = structure_kind(&material.name)?;
        Some(self.resolve_as(kind, material))
    }

    /// The structure of this choice for `material` read as a structure of `kind`, whatever the
    /// material is called: a custom material that stores the kind it imitates. For a built-in
    /// material of that kind the result is exactly [`Self::resolve`]'s.
    #[must_use]
    pub fn resolve_as(&self, kind: StructureKind, material: &GemMaterial) -> BraggStructure {
        let (peak_reflectance, mosaic, normal) = match kind {
            StructureKind::Opal => (0.6, 0.03, Vec3::ZERO),
            StructureKind::Labradorite => (
                0.5,
                0.10,
                CrystalFrame::new(material.c_axis, material.alpha_axis)
                    .direction(LABRADORITE_NORMAL),
            ),
        };
        BraggStructure::new(BraggParams {
            seed: self.seed,
            cell_size: self.size.unwrap_or_else(|| self.pattern.cell_size()),
            lambda_range_nm: (self.color_low_nm, self.color_high_nm),
            purity: self.purity,
            coverage: self.coverage,
            peak_reflectance,
            mosaic,
            normal,
        })
    }
}

impl GemMaterial {
    /// The material with the Bragg structure `structure` added to its inclusions (the families
    /// it already carries stay).
    #[must_use]
    pub fn with_structure(mut self, structure: BraggStructure) -> Self {
        let set = self
            .inclusions
            .unwrap_or(super::InclusionSet::EMPTY)
            .with_structure(structure);
        self.inclusions = Some(set);
        self
    }

    /// [`Self::with_structure`] for a structure resolved in this material's own crystal frame
    /// (`c_axis`, `alpha_axis`): a set that remembers no frame yet takes that one, so a later
    /// [`super::InclusionSet::rebased`] turns the lamella normal with the design's Crystal Axis.
    fn with_structure_in_own_frame(self, structure: BraggStructure) -> Self {
        let frame = CrystalFrame::new(self.c_axis, self.alpha_axis);
        let mut material = self.with_structure(structure);
        if let Some(set) = material.inclusions.as_mut()
            && set.frame.is_none()
        {
            set.frame = Some(frame);
        }
        material
    }

    /// The material with the design's play-of-color choice applied; a material without a
    /// structure is returned untouched.
    #[must_use]
    pub fn with_structure_spec(self, spec: &StructureSpec) -> Self {
        match spec.resolve(&self) {
            Some(structure) => self.with_structure_in_own_frame(structure),
            None => self,
        }
    }

    /// The material with the play-of-color choice applied as a structure of `kind`, whatever the
    /// material is called (a custom material that stores the kind it imitates).
    #[must_use]
    pub fn with_structure_spec_as(self, kind: StructureKind, spec: &StructureSpec) -> Self {
        let structure = spec.resolve_as(kind, &self);
        self.with_structure_in_own_frame(structure)
    }
}
