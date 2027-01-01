//! Builder-style constructors and opt-in setters for [`super::GemMaterial`]:
//! [`super::GemMaterial::new_custom`] and the `with_*`/scattering-recommendation methods.

use super::{AbsorptionUnit, CrystalSystem, GemMaterial, OpticalCharacter};
use crate::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor, is_clear_ray_row, legacy_rgb_bands},
    dispersion::DispersionModel,
};
use glam::Vec3;

/// A [`GemMaterial`] value the tracer would have to repair before it can read it, as reported by
/// [`GemMaterial::validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MaterialProblem {
    /// `scattering_g` is NaN, infinite, or has `|g| >= 1`.
    ScatteringAsymmetry,
    /// `scattering_sigma_s` is NaN, infinite or negative.
    ScatteringCoefficient,
    /// `c_axis` is not a unit vector (non-finite, zero or any other length), or `alpha_axis`
    /// has no finite length.
    CrystalAxis,
    /// `birefringence_delta` is not finite, or a constant-offset uniaxial extraordinary index
    /// (`n_d + birefringence_delta`) falls below 1.
    Birefringence,
    /// `biaxial_delta_beta_alpha` lies outside `0..=birefringence_delta` on a biaxial material
    /// with the achromatic offsets.
    BiaxialOffsets,
    /// A principal index leaves the finite physical range or the principal curves cross.
    PrincipalIndices,
    /// `absorption.beta_ray` is present on a material without `biaxial_delta_beta_alpha` (a third
    /// band set the tracers never read), or a zone's tensor has one on such a material.
    BetaRayWithoutBiaxialHost,
}

impl std::fmt::Display for MaterialProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CrystalAxis => f.write_str(
                "the c-axis must be a unit vector and the second axis must have a finite length",
            ),
            Self::Birefringence => f.write_str(
                "the birefringence must be finite and keep the extraordinary index at or above 1",
            ),
            Self::BiaxialOffsets => f.write_str(
                "the biaxial beta-alpha offset must lie between 0 and the total birefringence",
            ),
            Self::PrincipalIndices => {
                f.write_str("principal refractive indices must be finite, at least 1, and ordered")
            }
            Self::BetaRayWithoutBiaxialHost => {
                f.write_str("a third (beta) absorption band set needs a biaxial material")
            }
            Self::ScatteringAsymmetry => {
                f.write_str("the scattering asymmetry g must be finite with |g| < 1")
            }
            Self::ScatteringCoefficient => {
                f.write_str("the scattering coefficient sigma_s must be finite and not negative")
            }
        }
    }
}

impl std::error::Error for MaterialProblem {}

/// How far from 1 the length of an admitted crystal axis may be: the unit-normal tolerance of
/// the scene's planes and camera.
const AXIS_UNIT_TOLERANCE: f32 = 1e-4;

/// Whether every engine can read `axis` as stored. A zero, NaN or infinite axis, a finite one
/// whose squared length overflows and any other length all fall outside the interval.
fn unit_direction(axis: Vec3) -> bool {
    let (low, high) = (1.0 - AXIS_UNIT_TOLERANCE, 1.0 + AXIS_UNIT_TOLERANCE);
    (low * low..=high * high).contains(&axis.length_squared())
}

impl GemMaterial {
    /// Checks the values the scattering medium reads: `scattering_g` must be finite with
    /// `|g| < 1`, and `scattering_sigma_s` finite and not negative. The scattering code clamps
    /// what it reads (`optics::raytracer::scattering::hg`), so a material that fails here still
    /// renders; the check refuses the input where it enters.
    ///
    /// It also checks the crystal data. `c_axis` must be a unit vector (length within 1e-4 of
    /// 1): the path tracer and the GPU upload read it as stored, while the Ray-Traced tint
    /// normalises it, so any other length would show a differently oriented stone in each, and
    /// an axis whose squared length overflows would lose its direction. A caller holding a
    /// direction of another length normalises it first, as the render setup does for its axis
    /// overrides. `alpha_axis` is projected perpendicular to `c_axis` by its readers, so it
    /// only needs a finite length. Further: a finite `birefringence_delta` whose constant
    /// extraordinary offset keeps the index at or above 1, and a biaxial `beta - alpha` offset
    /// between 0 and the total birefringence. A `beta_ray` band set (on the material or in a
    /// zone) is refused unless the material is biaxial: the tracers read it only then.
    ///
    /// # Errors
    ///
    /// The first [`MaterialProblem`] found: asymmetry, coefficient, crystal axis, birefringence,
    /// biaxial offsets, stray beta ray.
    pub fn validate(&self) -> Result<(), MaterialProblem> {
        if !self.scattering_g.is_finite() || self.scattering_g.abs() >= 1.0 {
            return Err(MaterialProblem::ScatteringAsymmetry);
        }
        if !self.scattering_sigma_s.is_finite() || self.scattering_sigma_s < 0.0 {
            return Err(MaterialProblem::ScatteringCoefficient);
        }
        if !unit_direction(self.c_axis)
            || self
                .alpha_axis
                .is_some_and(|v| !v.length_squared().is_finite())
        {
            return Err(MaterialProblem::CrystalAxis);
        }
        let delta = self.birefringence_delta;
        let constant_offset_uniaxial = self.biaxial_delta_beta_alpha.is_none()
            && self.uniaxial_extraordinary_dispersion.is_none();
        if !delta.is_finite() || (constant_offset_uniaxial && self.dispersion.n_d() + delta < 1.0) {
            return Err(MaterialProblem::Birefringence);
        }
        if let Some(offset) = self.biaxial_delta_beta_alpha
            && self.biaxial_principal_dispersion.is_none()
            && !(0.0..=delta).contains(&offset)
        {
            return Err(MaterialProblem::BiaxialOffsets);
        }
        self.validate_principal_indices()?;
        if self.stray_beta_ray() {
            return Err(MaterialProblem::BetaRayWithoutBiaxialHost);
        }
        Ok(())
    }

    fn validate_principal_indices(&self) -> Result<(), MaterialProblem> {
        if self
            .biaxial_delta_beta_alpha
            .is_some_and(|offset| !offset.is_finite())
        {
            return Err(MaterialProblem::BiaxialOffsets);
        }
        if self
            .principal_groups()
            .iter()
            .all(|group| DispersionModel::physical_indices(group))
        {
            Ok(())
        } else {
            Err(MaterialProblem::PrincipalIndices)
        }
    }

    /// Whether every principal index passes [`Self::validate`] and is above 1 from 380 to
    /// 780 nm.
    ///
    /// The principal indices are the curves the tracers read, the constant offsets included.
    /// They have to be finite, at least 1 and in order over the whole range `validate` checks,
    /// from 300 to 780 nm. Stricter than `validate` in one point (a visible index of exactly 1
    /// is refused) and narrower in all others: nothing but the indices is looked at.
    #[must_use]
    pub fn principal_indices_exceed_one(&self) -> bool {
        let groups = self.principal_groups();
        groups
            .iter()
            .all(|group| DispersionModel::physical_indices(group))
            && groups
                .iter()
                .flatten()
                .all(|&(curve, offset)| curve.stays_above_one(offset))
    }

    /// The principal curves, each with its constant offset, in the groups whose members must
    /// stay in ascending order. The second group is empty unless the order of two curves is
    /// not prescribed.
    fn principal_groups(&self) -> [Vec<(&DispersionModel, f64)>; 2] {
        let delta = f64::from(self.birefringence_delta);
        let base = (&self.dispersion, 0.0);
        let ordered = if let Some(offset) = self.biaxial_delta_beta_alpha {
            let offset = f64::from(offset);
            if let Some([alpha, gamma]) = &self.biaxial_principal_dispersion {
                vec![(alpha, 0.0), base, (gamma, 0.0)]
            } else {
                vec![
                    (&self.dispersion, -offset),
                    base,
                    (&self.dispersion, delta - offset),
                ]
            }
        } else if let Some(extraordinary) = &self.uniaxial_extraordinary_dispersion {
            let extraordinary = (extraordinary, 0.0);
            match self.optical_character {
                OpticalCharacter::UniaxialNegative => vec![extraordinary, base],
                OpticalCharacter::UniaxialPositive => vec![base, extraordinary],
                _ => return [vec![base], vec![extraordinary]],
            }
        } else {
            let extraordinary = (&self.dispersion, delta);
            if delta < 0.0 {
                vec![extraordinary, base]
            } else {
                vec![base, extraordinary]
            }
        };
        [ordered, Vec::new()]
    }

    /// The empty beta axis of an entirely clear tensor can be discarded on a non-biaxial host.
    pub(super) fn beta_compatible(&self, tensor: &AbsorptionTensor) -> bool {
        self.biaxial_delta_beta_alpha.is_some() || tensor.beta_ray.is_none() || !tensor.has_bands()
    }

    /// Whether a beta ray band set (the material's or a zone's) sits on a material without
    /// `biaxial_delta_beta_alpha`.
    fn stray_beta_ray(&self) -> bool {
        if self.biaxial_delta_beta_alpha.is_some() {
            return false;
        }
        let zoned = self.zoning.iter().flat_map(|zoning| {
            std::iter::once(&zoning.base)
                .chain(zoning.zones.iter().map(|zone| &zone.absorption))
                .map(|zone| &zone.tensor)
        });
        std::iter::once(&self.absorption)
            .chain(zoned)
            .any(|tensor| !self.beta_compatible(tensor))
    }

    /// Creates a custom gemstone material with specified physical optical properties.
    ///
    /// # `dispersion_delta` convention: Fraunhofer F-C, not B-G
    ///
    /// `dispersion_delta` is the Fraunhofer **F-C** interval, `n(486.1nm) - n(656.3nm)`, like
    /// every built-in material in [`Self::all_materials`]. Gemological tables usually publish
    /// the wider **B-G** interval, `n(430.8nm) - n(686.7nm)`; convert it first by multiplying by
    /// 0.579 (range 0.569-0.587). The desktop editor's preset templates carry F-C values taken
    /// from the matching built-ins (Diamond 0.0256, Sapphire 0.0106, ...).
    ///
    /// The constructor fits the single-term Cauchy `n(lambda) = a + b / lambda_um^2`. The F-C
    /// interval of that curve is `b` times `1 / F^2 - 1 / C^2` (about 1.910 um^-2), so
    /// `b = delta / 1.910` reproduces the requested F-C delta exactly. The factor is computed
    /// from the wavelengths, not typed in. Regression test:
    /// `new_custom_dispersion_delta_measures_exactly_at_f_and_c`.
    ///
    /// A negative `dispersion_delta` is clamped to 0 (no dispersion), and `a` is floored at 1.0,
    /// which raises `n_d` above `mean_ri` when `mean_ri - b / 0.5893^2` falls below 1. The F-C
    /// delta is reproduced exactly only when neither clamp applies.
    ///
    /// A non-finite or negative entry of `absorption_rgb` counts as 0.
    #[must_use]
    pub fn new_custom(
        name: &str,
        mean_ri: f32,
        dispersion_delta: f32,
        birefringence_delta: f32,
        absorption_rgb: [f32; 3],
    ) -> Self {
        // Cauchy dispersion model fit: n(lambda) = A + B / lambda^2, lambda in um, anchored at
        // the sodium D line; the F-C conversion is the one every F-C figure of the crate uses.
        let b = (dispersion_delta * crate::optics::dispersion::CAUCHY_B_PER_F_MINUS_C).max(0.0);
        let a = (mean_ri - b / crate::optics::dispersion::LINE_D_UM_SQUARED).max(1.0);

        Self {
            name: name.to_string(),
            crystal_system: if birefringence_delta == 0.0 {
                CrystalSystem::Cubic
            } else {
                CrystalSystem::Trigonal
            },
            optical_character: if birefringence_delta > 0.0 {
                OpticalCharacter::UniaxialPositive
            } else if birefringence_delta < 0.0 {
                OpticalCharacter::UniaxialNegative
            } else {
                OpticalCharacter::Isotropic
            },
            dispersion: DispersionModel::Cauchy { a, b, c: 0.0 },
            birefringence_delta,
            // The `[R, G, B]` triple becomes the band set of `legacy_rgb_bands`.
            absorption: AbsorptionTensor::isotropic(legacy_rgb_bands(
                absorption_rgb.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 }),
            )),
            // `new_custom` takes no axis argument, so the c-axis is Vec3::Y.
            c_axis: Vec3::Y,
            // `new_custom` is a uniaxial or isotropic constructor, so it carries no biaxial
            // data (`optical_character` and `crystal_system` never give a Biaxial* value here).
            biaxial_delta_beta_alpha: None,
            alpha_axis: None,
            scattering_sigma_s: 0.0,
            scattering_g: 0.0,
            edge_rounding_radius: 0.0,
            absorption_path_scale: 1.0,
            absorption_unit: AbsorptionUnit::ModelUnit,
            zoning: None,
            inclusions: None,
            uniaxial_extraordinary_dispersion: None,
            biaxial_principal_dispersion: None,
        }
    }

    /// Creates a custom gemstone material from a full dispersion model (Sellmeier with one
    /// or three terms, or Cauchy) instead of [`Self::new_custom`]'s refractive index plus
    /// `n_F - n_C` pair.
    ///
    /// The mean refractive index is the model's own [`DispersionModel::n_d`]. Everything
    /// else (crystal system and optical character from the sign of `birefringence_delta`,
    /// the isotropic absorption bands of `absorption_rgb`, no scattering) is exactly what
    /// `new_custom` builds for the same values, so the two constructors differ only in the
    /// dispersion curve.
    ///
    /// The model is used as given. Call [`DispersionModel::validate`] first: an unchecked
    /// curve is floored at an index of 1 rather than rejected, which renders a clear block.
    #[must_use]
    pub fn new_custom_with_dispersion(
        name: &str,
        dispersion: DispersionModel,
        birefringence_delta: f32,
        absorption_rgb: [f32; 3],
    ) -> Self {
        let mut material = Self::new_custom(
            name,
            dispersion.n_d(),
            0.0,
            birefringence_delta,
            absorption_rgb,
        );
        material.dispersion = dispersion;
        material
    }

    /// Opts a material into a homogeneous Henyey-Greenstein scattering medium (silk, rutile,
    /// cloud inclusions), leaving every other field, including `absorption`, untouched. See
    /// `scattering_sigma_s` and `scattering_g` for the parameters. `sigma_s <= 0.0`, the default
    /// of every built-in, disables the scattering and keeps the Beer-Lambert path.
    #[must_use]
    pub const fn with_scattering(mut self, sigma_s: f32, g: f32) -> Self {
        self.scattering_sigma_s = sigma_s;
        self.scattering_g = g;
        self
    }

    /// A sensible default Henyey-Greenstein asymmetry for a caller who only wants to
    /// dial the AMOUNT of scattering ([`Self::with_scattering_amount`]) without thinking
    /// about anisotropy separately: mild forward scattering, physically typical for
    /// small needle-like/particulate inclusions (silk, rutile) at visible wavelengths --
    /// not a measured value for any specific species, just a reasonable "character"
    /// default.
    pub const DEFAULT_SCATTERING_G: f32 = 0.4;

    /// [`Self::with_scattering`] with [`Self::DEFAULT_SCATTERING_G`] for `g`, for a
    /// caller who wants a single "how much inclusion haze" knob. Two independent
    /// physical parameters genuinely exist here -- `sigma_s` (amount) and `g`
    /// (character: forward-scattering silk reads very differently from near-isotropic
    /// cloud) -- so this is a convenience on top of [`Self::with_scattering`], not a
    /// replacement for it; a caller who cares about the distinction should call
    /// `with_scattering` directly with an explicit `g`.
    #[must_use]
    pub const fn with_scattering_amount(self, sigma_s: f32) -> Self {
        self.with_scattering(sigma_s, Self::DEFAULT_SCATTERING_G)
    }

    /// A plausible per-species `(sigma_s, g)` starting point for "this species is
    /// typically included/hazy" -- e.g. Emerald's proverbial *jardin* -- keyed by this
    /// material's own `name`.
    ///
    /// # These are aesthetic choices, not measurements
    ///
    /// Unlike this material's Sellmeier dispersion coefficients or its pleochroic
    /// absorption bands (both cited to specific spectroscopic sources in
    /// [`Self::all_materials`]), there is no published "typical `sigma_s`" for any gem
    /// species -- inclusion density varies enormously by individual specimen, locality,
    /// and treatment, and clarity is conventionally assessed by eye/loupe grading, not a
    /// volumetric scattering coefficient. The numbers are chosen to look plausible and are not
    /// derived from a citable source; they are not GIA clarity grades. Every built-in's own
    /// `scattering_sigma_s` stays `0.0`, so this has no effect until a caller opts in via
    /// `material.with_recommended_scattering()`.
    #[must_use]
    pub fn recommended_scattering(&self) -> (f32, f32) {
        Self::recommended_scattering_arm(&self.name).unwrap_or((0.0, Self::DEFAULT_SCATTERING_G))
    }

    /// The explicit per-species arm [`Self::recommended_scattering`] delegates to, or
    /// `None` for any name with no dedicated arm (that method then falls back to
    /// `(0.0, Self::DEFAULT_SCATTERING_G)`).
    ///
    /// Kept as an `Option`-returning function, not a `_ =>` catch-all in
    /// [`Self::recommended_scattering`], so `every_builtin_has_an_explicit_scattering_arm` can
    /// tell a real entry from a forgotten name: a species tuned to the default numbers would
    /// otherwise look the same. A catch-all also fails silently on name drift, for example
    /// `"Moissanite"` instead of `"Synthetic Moissanite"` (see `Self::all_materials`).
    pub(super) fn recommended_scattering_arm(name: &str) -> Option<(f32, f32)> {
        match name {
            // Typically visibly included (the proverbial "jardin", French for garden --
            // multi-phase fluid inclusions and growth-tube silk are part of how an
            // untreated natural emerald is expected to look, not a flaw to hide).
            "Emerald" => Some((0.6, 0.35)),
            // Silk (fine rutile needles) is common in natural corundum; heat treatment
            // (the overwhelming majority of the commercial supply) dissolves much of it,
            // so this is a moderate, not extreme, default.
            "Ruby" => Some((0.3, 0.5)),
            "Sapphire" => Some((0.25, 0.5)),
            // Natural rutilated quartz is famous for coarse, strongly forward-scattering
            // needles; ordinary rock crystal is usually clean. This default sits toward
            // the light-haze end since "Quartz" here is the generic rock-crystal entry.
            // Peridot shares this same light-haze tier: it commonly shows "lily pad"
            // (chromite + stress-fracture) inclusions.
            "Quartz" | "Peridot" => Some((0.15, 0.3)),
            // Elbaite tourmaline commonly carries visible needle/fingerprint inclusions.
            // Labradorite shares the tier: translucent with an olive-grey body, and a denser haze
            // would scatter the light before it reached the lamellae. Choosing it switches the
            // haze on (`MaterialLook`) with the default asymmetry 0.4, so `g` is that here too.
            "Tourmaline" | "Labradorite" => Some((0.25, 0.4)),
            // Faceted gem-quality diamond is typically eye-clean; a small isotropic
            // haze (cloud inclusions) rather than a strong directional character.
            "Diamond" => Some((0.02, 0.0)),
            // Typically eye-clean once faceted (heat-treated zircon in particular).
            // Ordinary (non-color-change) chrysoberyl, amethyst, citrine, ametrine
            // (bicolor amethyst/citrine quartz, pyrope, spessartine, benitoite and andalusite share
            // this same light-default tier: they are likewise typically eye-clean.
            "Zircon"
            | "Alexandrite"
            | "Topaz"
            | "Spinel"
            | "Tanzanite"
            | "Chrysoberyl (Yellow)"
            | "Amethyst"
            | "Citrine"
            | "Ametrine"
            | "Pyrope Garnet"
            | "Spessartine Garnet"
            | "Color-Change Garnet (Pyrope-Spessartine)"
            | "Benitoite"
            | "Andalusite" => Some((0.02, 0.2)),
            // Lab-grown, essentially inclusion-free by construction. "Synthetic
            // Moissanite" -- see this function's own doc comment -- is
            // [`Self::all_materials`]'s actual built-in name; matching the bare
            // "Moissanite" instead would silently miss it, since that name never
            // appears there. Lab-grown YAG/GGG and Schott catalogue glass share this
            // same "essentially inclusion-free" tier.
            "Synthetic Moissanite"
            | "Cubic Zirconia"
            | "YAG"
            | "GGG"
            | "Glass (N-BK7)"
            | "Glass (F2)" => Some((0.0, 0.0)),
            // Aquamarine/Morganite: typically eye-clean beryl varieties (unlike
            // Emerald's proverbial jardin above -- beryl's clarity expectation varies
            // sharply by variety, not just by species).
            "Aquamarine" => Some((0.1, 0.3)),
            // Rutile joins Morganite in this same light-default tier -- rutile's own
            // name is synonymous with the fine acicular inclusions it forms in OTHER
            // species (see e.g. Ruby/Sapphire's "silk" comment above), but as a species
            // in its own right it is typically faceted from clean synthetic boules.
            // Black opal and moonstone sit in it too (see the precious opal comment below).
            // Titanite (Sphene) joins them: faceted sphene is mostly eye-clean, with the odd
            // fingerprint. So does Nanosital: transparent glass-ceramic is relatively clean, with
            // minute gas bubbles and sometimes light cloudy patches (Gems & Gemology 62(2), 2026).
            "Morganite"
            | "Rutile"
            | "Precious Opal (Black)"
            | "Moonstone"
            | "Titanite (Sphene)"
            | "Nanosital" => Some((0.05, 0.2)),
            // Almandine commonly carries needle/rutile inclusions.
            "Almandine Garnet" => Some((0.15, 0.4)),
            // Tsavorite is frequently included (fine growth-tube inclusions,
            // moderately forward-scattering).
            "Grossular Garnet (Tsavorite)" => Some((0.2, 0.3)),
            // Demantoid's "horsetail" byssolite inclusions are a famous, often
            // deliberately showcased identification feature -- strongly
            // forward-scattering, not a flaw to hide (the same "characteristic
            // inclusion, not a defect" reasoning as Emerald's jardin above).
            "Andradite Garnet (Demantoid)" => Some((0.35, 0.6)),
            // Common (body-color) opal: some visible internal haze/crazing is
            // typical, though this entry deliberately does not model
            // play-of-color -- see this entry's own comment in
            // `built_in_materials_andalusite_through_glass`.
            "Opal" => Some((0.1, 0.2)),
            // Precious opal: white opal's milky, translucent body takes a dense haze (1.2 matches
            // the photos of white opals); black opal's dark body hides most of it. Choosing the
            // white opal switches the haze on (`MaterialLook`) with the default asymmetry 0.4,
            // so `g` is that here too. Aesthetic starting points like the rest of this table.
            // Precious Opal (Black) and Moonstone join the 0.05 tier above.
            "Precious Opal (White)" => Some((1.2, 0.4)),
            _ => None,
        }
    }

    /// [`Self::with_scattering`] using [`Self::recommended_scattering`]'s per-species
    /// `(sigma_s, g)` pair -- see that method's doc comment for why these are aesthetic
    /// defaults, not measurements. `GemMaterial::emerald().with_recommended_scattering()`
    /// reads at the call site the way a caller who wants "this species' typical included
    /// look" would expect.
    #[must_use]
    pub fn with_recommended_scattering(self) -> Self {
        let (sigma_s, g) = self.recommended_scattering();
        self.with_scattering(sigma_s, g)
    }

    /// Body-color variant: replaces this material's absorption with the isotropic
    /// band set `absorption_rgb` expands to (the same `[R, G, B]` triple
    /// [`Self::new_custom`] takes -- see [`super::body_color::BODY_COLOR_PRESETS`]
    /// for the fixed presets), leaving every other field -- dispersion,
    /// birefringence, c-axis, biaxial data, scattering, edge rounding, path scale --
    /// untouched. `GemMaterial::sapphire().with_body_color(yellow)` is a yellow
    /// sapphire with sapphire's own optics.
    ///
    /// A color variant is deliberately ISOTROPIC: whatever pleochroism the base
    /// material's own absorption tensor models is dropped. This is a quick what-if
    /// ("this design in a yellow instead of a blue sapphire"), not a mineralogical
    /// record of a real yellow specimen. `name` is left unchanged on purpose, so
    /// every lookup keyed by name (specific gravity, the RI presets, the render
    /// material dropdown) keeps resolving to the same species.
    ///
    /// The triple's numbers are per model unit, tuned for a 7 mm stone, so the material becomes
    /// [`AbsorptionUnit::ModelUnit`] (whatever the base was).
    ///
    /// A color variant also drops any color zones: it replaces the color,
    /// and a zoned material's color is its zones (a zoned stone left as `ModelUnit` would break
    /// the zoned tracer's per-millimetre rule).
    #[must_use]
    pub fn with_body_color(mut self, absorption_rgb: [f32; 3]) -> Self {
        self.absorption = AbsorptionTensor::isotropic(legacy_rgb_bands(absorption_rgb));
        self.absorption_unit = AbsorptionUnit::ModelUnit;
        self.zoning = None;
        self
    }

    /// N-band body-color variant (the path-aware L*C*h editor): like
    /// [`Self::with_body_color`] but the isotropic absorption is the explicit band list
    /// `rows` (`[centre_nm, width_nm, amplitude_per_mm]` each, see
    /// `absorption::body_color_bands`) and [`Self::absorption_path_scale`] becomes
    /// `path_scale` (millimetres per model unit). The bands are per millimetre, so the material
    /// becomes [`AbsorptionUnit::PerMm`] and `render_setup::apply_material_overrides` replaces
    /// the scale with the stone's real `W / model_width` (7 mm when no size is set); `path_scale`
    /// only matters to a caller that traces the material without that step. Rows with a
    /// non-positive or non-finite amplitude, width OR CENTRE are dropped (a centre of zero would
    /// divide by zero in an energy band's `1e7 / centre`); an empty result is a colorless stone.
    /// The one exception is the explicit clear ray row (`absorption::CLEAR_RAY_ROW`, amplitude exactly
    /// zero), which is kept as a zero-absorption band.
    ///
    /// The domain of a row is inferred from its width, a LEGACY ENCODING: a width above 500 is an
    /// energy band (the width is the wavenumber sigma in cm^-1), any other width a Gaussian in
    /// wavelength (sigma in nm). The encoding is ambiguous for an energy band whose sigma is at
    /// most 500 cm^-1 (it reads back as a 500 nm wavelength Gaussian) and for a wavelength band
    /// wider than 500 nm (it reads back as an energy band). A versioned band representation is
    /// pending; until then `rows_from_bands` in `pleochroma-cut-core` refuses to write a band
    /// that would change shape. The same rule is in that crate's `bands_from_rows`, and a test
    /// keeps the two in lock-step.
    ///
    /// This also drops any color zones, like [`Self::with_body_color`]: a
    /// color variant replaces the color, and a zoned material's color is its zones.
    #[must_use]
    pub fn with_body_color_bands(mut self, rows: &[[f32; 3]], path_scale: f32) -> Self {
        let bands = rows
            .iter()
            .filter(|r| {
                is_clear_ray_row(r)
                    || (r.iter().all(|v| v.is_finite()) && r[0] > 0.0 && r[1] > 0.0 && r[2] > 0.0)
            })
            .map(|r| {
                if r[1] > 500.0 {
                    let mut b = AbsorptionBand::energy(r[0], r[1] * 2.35482, r[2]);
                    b.width_nm = r[1]; // exactly restore the wavenumber sigma
                    b
                } else {
                    AbsorptionBand::new(r[0], r[1], r[2])
                }
            })
            .collect();
        self.absorption = AbsorptionTensor::isotropic(bands);
        self.absorption_unit = AbsorptionUnit::PerMm;
        if path_scale.is_finite() && path_scale > 0.0 {
            self.absorption_path_scale = path_scale;
        }
        self.zoning = None;
        self
    }

    /// Facet edge rounding: opts a material into a nonzero
    /// meet-edge rounding radius -- see [`Self::edge_rounding_radius`]'s doc comment for
    /// units/range. `radius <= 0.0` (the default every built-in keeps) reproduces
    /// today's perfectly sharp, measure-zero edges exactly.
    #[must_use]
    pub const fn with_edge_rounding(mut self, radius: f32) -> Self {
        self.edge_rounding_radius = radius;
        self
    }

    /// Model-units-to-absorption-length-units scale: opts a material into a
    /// physical size other than the implicit "girdle radius ~1 model unit" every
    /// built-in cut renders at -- see [`Self::absorption_path_scale`]'s doc comment.
    /// `scale == 1.0` (the default every built-in keeps) reproduces today's
    /// behaviour exactly (a multiply by exactly `1.0` is an IEEE 754 no-op).
    ///
    /// A non-finite or non-positive `scale` is ignored and the material keeps the scale it has
    /// (the guard `render_setup` and the worker's scene validation apply): the scale multiplies
    /// every interior path length and divides the scattering coefficient, so zero, a negative or
    /// NaN would collapse, invert or poison the trace.
    #[must_use]
    pub const fn with_absorption_path_scale(mut self, scale: f32) -> Self {
        if scale.is_finite() && scale > 0.0 {
            self.absorption_path_scale = scale;
        }
        self
    }

    /// Replaces this material's absorption tensor with physically-based chromophore
    /// absorption bands. These are per millimetre, so the material becomes
    /// [`AbsorptionUnit::PerMm`].
    ///
    /// This also drops any color zones, like [`Self::with_body_color`]: the tensor replaces the
    /// color, and a zoned material's color is its zones, which the tracer would otherwise keep
    /// rendering while every swatch showed the new tensor.
    #[must_use]
    pub fn with_chromophore_absorption(mut self, mut tensor: AbsorptionTensor) -> Self {
        self.canonicalize_clear_beta(&mut tensor);
        self.absorption = tensor;
        self.absorption_unit = AbsorptionUnit::PerMm;
        self.zoning = None;
        self
    }

    /// Drops an unused beta axis only when every band set is clear.
    pub(super) fn canonicalize_clear_beta(&self, tensor: &mut AbsorptionTensor) {
        if self.biaxial_delta_beta_alpha.is_none() && !tensor.has_bands() {
            tensor.beta_ray = None;
            tensor.is_pleochroic = false;
        }
    }

    /// Sets what the numbers of [`Self::absorption`] are measured per (see [`AbsorptionUnit`]),
    /// for a caller that installs a tensor by hand.
    #[must_use]
    pub const fn with_absorption_unit(mut self, unit: AbsorptionUnit) -> Self {
        self.absorption_unit = unit;
        self
    }

    /// True if the bands are energy-domain Gaussians rather than legacy RGB bands. A pure-host
    /// recipe has no bands, so this is not a reliable color-mode test; `render_setup` and the
    /// desktop pass an explicit physics flag instead. Kept for the web scene path until it does.
    #[must_use]
    pub fn is_physics_color(&self) -> bool {
        self.absorption
            .o_ray
            .iter()
            .any(|b| b.shape == crate::optics::absorption::BandShape::GaussianEnergy)
            || self
                .absorption
                .e_ray
                .iter()
                .any(|b| b.shape == crate::optics::absorption::BandShape::GaussianEnergy)
            || self.absorption.beta_ray.as_ref().is_some_and(|bands| {
                bands
                    .iter()
                    .any(|b| b.shape == crate::optics::absorption::BandShape::GaussianEnergy)
            })
    }
}
