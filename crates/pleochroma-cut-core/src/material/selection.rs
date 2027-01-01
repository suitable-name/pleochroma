//! A design's material choice ([`MaterialSelection`]) and how it resolves to a real
//! [`GemMaterial`] plus refractive index ([`MaterialSelection::resolve`]).
//!
//! Resolution goes through the [`MaterialLookup`] seam; see [`crate::material`]'s module doc
//! for the full picture.

use super::{
    pattern::{ColorPattern, apply_color_pattern},
    specific_gravity::built_in_specific_gravity,
    variant_choice::VariantChoice,
};
use crate::optics_hints::critical_angle_deg;
use pleochroma::{
    cast::f64_to_f32,
    color::metrics::{FIRE_BLUE_NM, FIRE_RED_NM},
    optics::{
        dispersion::DispersionModel,
        materials::{GemMaterial, body_color::preset_label_for_rgb},
    },
    render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM,
};

/// The sodium D line in nanometres, where a refractive index is quoted.
const D_LINE_NM: f32 = 589.3;

/// The source of the specific gravity used for the carat estimate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecificGravitySource {
    /// A finite, positive value supplied by the design.
    Override,
    /// The selected built-in or custom material's catalogue entry.
    Material,
}

/// A design's material choice for the carat-weight estimate.
///
/// Which built-in preset (if any) to default from, plus an optional per-design
/// override -- SG varies by variety and specimen even within one named species, so a
/// design must always be able to state its own number regardless of what (if
/// anything) [`super::built_in_specific_gravity`] knows about the selected name.
///
/// Stored on [`crate::design::Design`] like [`crate::preform::PreformSpec`] -- a
/// design input, mutated only through [`crate::edit::History`].
#[derive(Clone, PartialEq, Default)]
pub struct MaterialSelection {
    /// The selected preset name, exactly a `GemMaterial::name` string, or `None` for
    /// "no preset selected" (a brand-new design, or one relying entirely on
    /// `specific_gravity_override` for a species with no preset, e.g. garnet).
    pub name: Option<String>,
    /// A finite, positive user value supplies the SG even when there is no material.
    /// Missing, zero, negative and non-finite values leave the catalogue SG in effect.
    pub specific_gravity_override: Option<f64>,
    /// A user-authored refractive index (sodium D line) that overrides whatever
    /// `name` resolves to, same precedence as `specific_gravity_override`. `None`
    /// means "use the resolved material's own `n_D`".
    pub refractive_index_override: Option<f64>,
    /// A per-design body color: the `[R, G, B]` absorption triple
    /// `GemMaterial::with_body_color` applies on top of whatever `name` resolves to
    /// (see `pleochroma::optics::materials::body_color::BODY_COLOR_PRESETS` for the
    /// fixed presets). `None` means "the material's own color". Lets a cutter try a
    /// design as, say, a yellow instead of a blue sapphire without authoring a new
    /// custom material; the variant is isotropic (the base material's pleochroism
    /// is not modelled while this is set). [`Self::color_variant_override`] is the
    /// pleochroism-keeping replacement and wins over this field.
    pub body_color_override: Option<[f32; 3]>,
    /// The N-band form of the per-design body color: one `[centre_nm, width_nm,
    /// amplitude_per_mm]` row per non-zero band
    /// (`pleochroma::optics::absorption::body_color_bands`). Stored next to the nearest
    /// `body_color_override` triple, which a build without the bands reads; when non-empty
    /// the bands win over the triple in [`Self::apply_overrides`].
    pub body_color_bands_override: Option<Vec<[f32; 3]>>,
    /// Millimetres per model unit the bands' amplitudes were solved for
    /// (`GemMaterial::absorption_path_scale`); only meaningful with
    /// [`Self::body_color_bands_override`]. `None` keeps the material's own scale.
    pub absorption_path_scale_override: Option<f32>,
    /// This stone's color pattern; `None` uses the material preset unchanged.
    /// The pattern is saved with the design and changed through `Edit::SetMaterial`.
    pub color_pattern_override: Option<ColorPattern>,
    /// A named color variant of the material, or an authored per-axis color: a snapshot of
    /// the full absorption tensor ([`VariantChoice`]). Applied on top of whatever `name`
    /// resolves to, replacing ONLY the absorption tensor and its unit, so the stone keeps its
    /// own pleochroism rank, dispersion and every other property. `None` means "the
    /// material's own color" (or the legacy fields above).
    ///
    /// Takes precedence over the legacy [`Self::body_color_bands_override`] and
    /// [`Self::body_color_override`]; the builders keep the two sides exclusive (setting a
    /// variant clears the legacy fields and the other way round), so a variant never
    /// coexists with them in a selection built through them. A stone pattern still wins over
    /// the variant.
    pub color_variant_override: Option<VariantChoice>,
}

/// Hand-written so that an unset color field is left out of the output: the desktop's
/// identity pins hash these `Debug` dumps. A color field is printed only when it is set,
/// and the color-variant field follows the same rule.
impl std::fmt::Debug for MaterialSelection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("MaterialSelection");
        out.field("name", &self.name)
            .field("specific_gravity_override", &self.specific_gravity_override)
            .field("refractive_index_override", &self.refractive_index_override);
        if let Some(rgb) = &self.body_color_override {
            out.field("body_color_override", rgb);
        }
        if let Some(bands) = &self.body_color_bands_override {
            out.field("body_color_bands_override", bands);
        }
        if let Some(scale) = &self.absorption_path_scale_override {
            out.field("absorption_path_scale_override", scale);
        }
        if let Some(choice) = &self.color_variant_override {
            out.field("color_variant_override", choice);
        }
        if let Some(pattern) = &self.color_pattern_override {
            out.field("color_pattern_override", pattern);
        }
        out.finish()
    }
}

impl MaterialSelection {
    /// No preset selected and no override: a brand-new design's starting point. Unlike the
    /// derived `Default`, this is `const`.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            name: None,
            specific_gravity_override: None,
            refractive_index_override: None,
            body_color_override: None,
            body_color_bands_override: None,
            absorption_path_scale_override: None,
            color_pattern_override: None,
            color_variant_override: None,
        }
    }

    /// Replaces only this stone's color pattern; `None` restores its material's pattern.
    #[must_use]
    pub fn with_color_pattern(mut self, pattern: Option<ColorPattern>) -> Self {
        self.color_pattern_override = pattern;
        self
    }

    /// Returns this selection with `color_variant_override` replaced by `choice`. The legacy
    /// colors (the triple, the N-band form and its path scale) are dropped: the variant would
    /// win over them anyway, and leaving them would make a later clear of the variant bring
    /// back a color nobody chose. The color pattern is left alone. `None` clears the variant
    /// (and, like the other color builders, leaves the material's own color).
    #[must_use]
    pub fn with_color_variant(mut self, choice: Option<VariantChoice>) -> Self {
        self.color_variant_override = choice;
        self.body_color_override = None;
        self.body_color_bands_override = None;
        self.absorption_path_scale_override = None;
        self
    }

    /// Returns this selection with `body_color_override` replaced by `rgb` -- every
    /// other field carries through unchanged, EXCEPT the N-band form (bands and path
    /// scale) and the color variant, which are dropped: they would win over the new
    /// triple. `None` restores the material's own color.
    #[must_use]
    pub fn with_body_color(mut self, rgb: Option<[f32; 3]>) -> Self {
        self.body_color_override = rgb;
        self.body_color_bands_override = None;
        self.absorption_path_scale_override = None;
        self.color_variant_override = None;
        self
    }

    /// Returns this selection with the N-band color set: the nearest triple in
    /// `body_color_override` (for older builds), the band rows and the path scale they
    /// were solved for. `bands = None` clears both band fields (the triple is left to the
    /// caller, see [`Self::with_body_color`]). Any color variant is dropped: it would win
    /// over the new bands.
    #[must_use]
    pub fn with_body_color_bands(
        mut self,
        triple: Option<[f32; 3]>,
        bands: Option<Vec<[f32; 3]>>,
        path_scale: Option<f32>,
    ) -> Self {
        self.body_color_override = triple;
        self.absorption_path_scale_override = bands.as_ref().and(path_scale);
        self.body_color_bands_override = bands;
        self.color_variant_override = None;
        self
    }

    /// Whether a plain color recolors this selection's material, as
    /// [`Self::apply_overrides_at_width`] renders it: a color variant (see
    /// [`Self::color_variant_override`]), an N-band color (see
    /// [`Self::body_color_bands_override`]; an empty list does not count) or a legacy triple
    /// (see [`Self::body_color_override`]). A stone pattern wins over every plain color, so
    /// while one is set the plain colors recolor nothing and this is `false`. (A zoned
    /// material ignores the plain colors as well; the selection does not know the material.)
    #[must_use]
    pub fn has_body_color_override(&self) -> bool {
        self.color_pattern_override.is_none()
            && (self.body_color_override.is_some()
                || self.color_variant_override.is_some()
                || self
                    .body_color_bands_override
                    .as_ref()
                    .is_some_and(|bands| !bands.is_empty()))
    }

    /// A short label for [`Self::body_color_override`]: the matching preset's own
    /// label (`"Yellow"`), `"custom color"` for a triple that matches no preset, or
    /// `None` when no override is set. Used to name a recolored material
    /// (`Sapphire (Yellow)`) in the undo history and the render readout.
    ///
    /// Reads the legacy triple only; a color variant has its own (owned) label, see
    /// [`Self::color_label`], which is what a caller naming the stone's color wants.
    #[must_use]
    pub fn body_color_label(&self) -> Option<&'static str> {
        self.body_color_override
            .map(|rgb| preset_label_for_rgb(rgb).unwrap_or("custom color"))
    }

    /// The label of whatever recolors this stone: the color variant's own label
    /// (`"Padparadscha"`) when one is set, else [`Self::body_color_label`]; `None` when the
    /// stone keeps its material's own color, and also while a stone pattern is set, since the
    /// pattern wins over every plain color (see [`Self::has_body_color_override`]). Used to name
    /// a recolored material in the undo history (`Sapphire (Padparadscha)`) and the render
    /// readout.
    #[must_use]
    pub fn color_label(&self) -> Option<String> {
        if self.color_pattern_override.is_some() {
            return None;
        }
        self.color_variant_override
            .as_ref()
            .map(|choice| choice.label.clone())
            .or_else(|| self.body_color_label().map(str::to_owned))
    }

    /// `gem` with this selection's per-design overrides applied: the
    /// `refractive_index_override` (the material's own curves moved to the typed index, see
    /// below), then the color: a
    /// `color_variant_override` via `GemMaterial::with_color_variant_tensor` (the host's
    /// pleochroism rank and every other property kept), else the legacy
    /// `body_color_bands_override` / `body_color_override` via
    /// `GemMaterial::with_body_color_bands` / `GemMaterial::with_body_color` (these two
    /// replace the whole tensor with an isotropic one). With none set, `gem` comes back
    /// unchanged. A stone pattern takes precedence over every plain color, replacing
    /// inherited zoning. Without a pattern, a zoned material ignores plain color.
    /// Relative patterns use the default 7 mm width here; render callers that know the
    /// stone's size use [`Self::apply_overrides_at_width`].
    ///
    /// The one place a selection turns a looked-up material into the stone that the
    /// optimizer, tilt curve, live render and export see: every "selection -> `GemMaterial`"
    /// helper routes through it, so an override cannot reach one consumer and miss another.
    ///
    /// # The index override
    ///
    /// With `delta` = typed index minus the base curve's index at 589.3 nm, every curve
    /// the material has (the base curve, and the uniaxial extraordinary or the biaxial
    /// `n_alpha` / `n_gamma` curves) is moved by that one `delta`, so the stone keeps its
    /// species' dispersion. The result is stored as a Cauchy curve:
    ///
    /// - A Cauchy curve is moved exactly: only its first coefficient changes.
    /// - Any other curve becomes the Cauchy curve through `n + delta` at [`FIRE_BLUE_NM`],
    ///   589.3 nm and [`FIRE_RED_NM`]. It is exact at those three wavelengths (to the
    ///   storage precision) and approximates the curve between them.
    /// - A flat curve stays flat.
    ///
    /// A material without its own extraordinary or outer curves keeps its constant offsets
    /// (`birefringence_delta`, `biaxial_delta_beta_alpha`).
    ///
    /// The moved material is used only as a whole, and only when its principal indices pass
    /// [`GemMaterial::principal_indices_exceed_one`]: above 1 in visible light, and finite and
    /// ordered wherever the tracers read them. Otherwise every curve is flat at the typed
    /// index (the extraordinary and outer curves are dropped), with the same test. When
    /// that fails too, or the index itself is not usable, the override is not applied, the
    /// material keeps its own curves and a warning is logged; a caller that shows errors asks
    /// [`Self::index_override_fits`] first.
    #[must_use]
    pub fn apply_overrides(&self, gem: GemMaterial) -> GemMaterial {
        self.apply_overrides_at_width(gem, f64::from(PHYSICS_DEFAULT_STONE_WIDTH_MM))
    }

    /// Applies this stone's overrides at its physical width in millimetres.
    ///
    /// Relative color patterns are resolved afresh from their authored geometry, so
    /// changing size never scales an already-scaled pattern a second time.
    ///
    /// Color precedence: the stone pattern, then (for a material without zoning) the color
    /// variant, then the legacy N-band color, then the legacy triple. A variant replaces only
    /// the absorption tensor and its unit, so the host keeps its pleochroism; the legacy
    /// fields replace the whole tensor with an isotropic one.
    #[must_use]
    pub fn apply_overrides_at_width(&self, mut gem: GemMaterial, width_mm: f64) -> GemMaterial {
        if let Some(n_d) = self.refractive_index_override {
            // The species' curves moved to the typed index, or the flat curves at it; an
            // override that neither can hold leaves the material its own curves.
            if let Some(at_index) = material_at_index(&gem, n_d) {
                gem = at_index;
            } else {
                tracing::warn!(
                    n_d,
                    material = %gem.name,
                    "the refractive index override was not applied: the material's principal indices would not all stay above 1"
                );
            }
        }
        self.apply_color_overrides(gem, width_mm)
    }

    /// Whether [`Self::apply_overrides`] can apply this selection's index override to `gem`.
    ///
    /// `true` without an override. `false` when the index is not usable, or when neither the
    /// moved nor the flat curves keep every principal index of `gem` above 1 and in order.
    #[must_use]
    pub fn index_override_fits(&self, gem: &GemMaterial) -> bool {
        self.refractive_index_override
            .is_none_or(|n_d| material_at_index(gem, n_d).is_some())
    }

    /// The color half of [`Self::apply_overrides_at_width`].
    fn apply_color_overrides(&self, mut gem: GemMaterial, width_mm: f64) -> GemMaterial {
        if let Some(pattern) = &self.color_pattern_override {
            return match apply_color_pattern(gem.clone(), pattern, width_mm) {
                Ok(patterned) => patterned,
                Err(error) => {
                    // A pattern that does not apply leaves the stone its plain material; say so,
                    // so a stone that renders without its zones can be traced to the reason.
                    tracing::warn!(%error, "the stone's color pattern was not applied");
                    gem
                }
            };
        }
        // A zoned material's color is its zones; the base zone is edited in the material
        // editor. A body-color override would be a silent no-op for the color (the zoned
        // tracer ignores `absorption`) and would flip the unit to `ModelUnit`, which breaks the
        // "zoned materials are PerMm only" invariant and mis-scales the zone geometry. So only
        // the refractive-index override applies to a zoned material.
        if gem.zoning.is_some() {
            return gem;
        }
        if let Some(choice) = &self.color_variant_override {
            // The variant wins over the legacy fields (the builders never leave both set, but
            // a hand-built selection can). It keeps the host's rank: only the tensor and its
            // unit are replaced, never an isotropic tensor built from a pleochroic one.
            return gem.with_color_variant_tensor(choice.absorption.clone(), choice.unit);
        }
        if let Some(bands) = self
            .body_color_bands_override
            .as_deref()
            .filter(|b| !b.is_empty())
        {
            // The N-band form wins over the triple stored next to it (the triple is only
            // there so an older build still shows a close color).
            let scale = self
                .absorption_path_scale_override
                .unwrap_or(gem.absorption_path_scale);
            gem = gem.with_body_color_bands(bands, scale);
        } else if let Some(rgb) = self.body_color_override {
            // with_body_color replaces the entire absorption tensor with three isotropic
            // legacy bands, which would discard a physics material's chromophore absorption.
            // The desktop therefore disables the override control for a physics material
            // (`EditorModel.design_material_is_physics`).
            gem = gem.with_body_color(rgb);
        }
        gem
    }

    /// Returns a copy of this selection with only `specific_gravity_override`
    /// replaced -- `name` and `refractive_index_override` carry through unchanged.
    /// Exists so a caller that owns just the SG field (e.g. the Yield form parser,
    /// which has no RI-override field of its own) never has to reconstruct this
    /// whole struct by hand and risk silently dropping `refractive_index_override`
    /// to `None` in the process, exactly the bug this method closes.
    #[must_use]
    pub fn with_specific_gravity_override(&self, specific_gravity_override: Option<f64>) -> Self {
        Self {
            specific_gravity_override,
            ..self.clone()
        }
    }

    /// The specific-gravity override when it is a number a weight can come from: finite and
    /// above zero. A zero, negative or non-finite override is ignored, so the preset's own figure
    /// (or none) stays in effect instead of a zero or negative carat weight.
    fn usable_specific_gravity_override(&self) -> Option<f64> {
        self.specific_gravity_override
            .filter(|sg| sg.is_finite() && *sg > 0.0)
    }

    /// A finite, positive design override takes precedence over the selected preset's
    /// representative figure. Without either, the carat estimate is unavailable.
    ///
    /// Built-ins only -- see [`Self::effective_specific_gravity_with`] for a
    /// catalogue-aware version that also resolves a CUSTOM material's own SG.
    #[must_use]
    pub fn effective_specific_gravity(&self) -> Option<f64> {
        self.effective_specific_gravity_with(&BuiltinMaterials)
    }

    /// Like [`Self::effective_specific_gravity`], but resolves `name` through
    /// `catalogue` (see [`MaterialLookup::specific_gravity`]) instead of only this
    /// crate's own built-in table, so a CUSTOM catalogue material's authored SG
    /// reaches the carat-weight estimate too. A usable per-design override still wins.
    #[must_use]
    pub fn effective_specific_gravity_with(&self, catalogue: &dyn MaterialLookup) -> Option<f64> {
        self.effective_specific_gravity_source_with(catalogue)
            .map(|(sg, _)| sg)
    }

    /// Resolves the figure and its source together, even when the design's override
    /// equals the catalogue figure. An unusable override leaves the material in effect.
    #[must_use]
    pub fn effective_specific_gravity_source_with(
        &self,
        catalogue: &dyn MaterialLookup,
    ) -> Option<(f64, SpecificGravitySource)> {
        if let Some(sg) = self.usable_specific_gravity_override() {
            return Some((sg, SpecificGravitySource::Override));
        }
        let sg = catalogue.specific_gravity(self.name.as_deref()?)?;
        Some((sg, SpecificGravitySource::Material))
    }

    /// Resolves this selection to a real [`GemMaterial`] plus its refractive index
    /// and critical angle, via `catalogue` (see [`MaterialLookup`]).
    ///
    /// Always returns something usable: an absent or unrecognized `name` falls back
    /// to [`GemMaterial::diamond`] rather than failing a caller that needs SOME
    /// concrete material to run against. `refractive_index_override` wins over the resolved
    /// material's own `n_D` when present and [`Self::index_override_fits`] that material.
    #[must_use]
    pub fn resolve(&self, catalogue: &dyn MaterialLookup) -> ResolvedMaterial {
        let gem = self
            .name
            .as_deref()
            .and_then(|name| catalogue.lookup(name))
            .unwrap_or_else(GemMaterial::diamond);
        // The override that [`Self::apply_overrides_at_width`] applies: a refused one is ignored.
        let n_d = self
            .refractive_index_override
            .filter(|&n_d| material_at_index(&gem, n_d).is_some())
            .unwrap_or_else(|| n_d_of(&gem));
        ResolvedMaterial {
            critical_angle_deg: critical_angle_deg(n_d),
            n_d,
            gem,
        }
    }
}

/// The flat Cauchy model at exactly the typed index `n_d`, or `None` when
/// `DispersionModel::validate` refuses it (not finite, or not above 1 once stored as `f32`).
fn flat_cauchy(n_d: f64) -> Option<DispersionModel> {
    let model = DispersionModel::Cauchy {
        a: f64_to_f32(n_d),
        b: 0.0,
        c: 0.0,
    };
    model.validate().is_ok().then_some(model)
}

/// `gem` at the typed index `n_d` (see [`MaterialSelection::apply_overrides`]): its curves
/// moved, else flat, else `None`.
pub(in crate::material) fn material_at_index(gem: &GemMaterial, n_d: f64) -> Option<GemMaterial> {
    let flat = flat_cauchy(n_d)?;
    let delta = n_d - n_d_of(gem);
    let mut moved = gem.clone();
    moved.dispersion = moved_curve(&gem.dispersion, delta);
    moved.uniaxial_extraordinary_dispersion = gem
        .uniaxial_extraordinary_dispersion
        .map(|curve| moved_curve(&curve, delta));
    moved.biaxial_principal_dispersion = gem
        .biaxial_principal_dispersion
        .map(|curves| curves.map(|curve| moved_curve(&curve, delta)));
    if moved.principal_indices_exceed_one() {
        return Some(moved);
    }
    Some(flat_material(gem.clone(), flat)).filter(GemMaterial::principal_indices_exceed_one)
}

/// `gem` with every principal curve flat: the base curve becomes `model`, the other curves are
/// dropped, so their indices follow the constant offsets.
const fn flat_material(mut gem: GemMaterial, model: DispersionModel) -> GemMaterial {
    gem.dispersion = model;
    gem.uniaxial_extraordinary_dispersion = None;
    gem.biaxial_principal_dispersion = None;
    gem
}

/// `source` moved by `delta`, as a Cauchy curve: exactly for a Cauchy or a flat source, else
/// through three points.
fn moved_curve(source: &DispersionModel, delta: f64) -> DispersionModel {
    let sample = |nm: f32| f64::from(source.evaluate(nm)) + delta;
    match *source {
        DispersionModel::Cauchy { a, b, c } => DispersionModel::Cauchy {
            a: f64_to_f32(f64::from(a) + delta),
            b,
            c,
        },
        // Rounding makes a flat Sellmeier curve wobble by an ulp; fitting that would not give
        // an exactly flat curve.
        _ if is_flat_sellmeier(source) => DispersionModel::Cauchy {
            a: f64_to_f32(sample(D_LINE_NM)),
            b: 0.0,
            c: 0.0,
        },
        _ => cauchy_through([FIRE_BLUE_NM, D_LINE_NM, FIRE_RED_NM].map(|nm| (nm, sample(nm)))),
    }
}

/// Whether every term of a Sellmeier curve is independent of the wavelength: it has no weight,
/// or its resonance is at zero.
fn is_flat_sellmeier(source: &DispersionModel) -> bool {
    match source {
        DispersionModel::Sellmeier1 { b1, c1 } => *b1 == 0.0 || *c1 == 0.0,
        DispersionModel::Sellmeier3 { b, c } => {
            b.iter().zip(c).all(|(b, c)| *b == 0.0 || *c == 0.0)
        }
        DispersionModel::Cauchy { .. } => false,
    }
}

/// The Cauchy curve through three `(wavelength in nm, index)` points: divided differences in
/// `x = 1 / lambda_um^2`, solved in `f64` and narrowed once.
fn cauchy_through(points: [(f32, f64); 3]) -> DispersionModel {
    let [(x0, y0), (x1, y1), (x2, y2)] = points.map(|(nm, n)| {
        let um = f64::from(nm) * 1.0e-3;
        ((um * um).recip(), n)
    });
    let first = (y1 - y0) / (x1 - x0);
    let second = (y2 - y1) / (x2 - x1);
    let c = (second - first) / (x2 - x0);
    let b = c.mul_add(-(x0 + x1), first);
    let a = b.mul_add(-x0, c.mul_add(-(x0 * x0), y0));
    DispersionModel::Cauchy {
        a: f64_to_f32(a),
        b: f64_to_f32(b),
        c: f64_to_f32(c),
    }
}

/// A material's refractive index at the sodium D line (589.3nm), read from its own
/// dispersion curve -- the one place this module evaluates `GemMaterial::dispersion`,
/// shared by [`MaterialSelection::resolve`] and [`built_in_refractive_index`].
///
/// Visible across [`crate::material`]'s submodules only: [`super::catalogue`] needs it
/// too, for [`super::catalogue::MaterialEntry::ri_d`].
pub(in crate::material) fn n_d_of(gem: &GemMaterial) -> f64 {
    f64::from(gem.dispersion.evaluate(D_LINE_NM))
}

/// Looks up a built-in material by name, matched EXACTLY (case-insensitively
/// only) against `pleochroma::optics::materials::GemMaterial::all_materials`.
///
/// Deliberately NOT [`GemMaterial::by_name`], whose own substring fallback would
/// resolve a query like "My Blue Sapphire" to Sapphire just because it CONTAINS
/// that name -- wrong for anything treating a match here as "this design's
/// material really is this built-in species" (a diagram title mentioning a gem in
/// passing is not the same claim). See `by_name`'s own doc comment for why that
/// fallback exists there (a looser, diagram-title-tolerant lookup a different
/// caller wants); this crate's own material resolution needs the stricter one.
#[must_use]
pub fn built_in_material_by_exact_name(name: &str) -> Option<GemMaterial> {
    built_in_ref_by_exact_name(name).cloned()
}

/// [`built_in_material_by_exact_name`] without the copy: the entry of the table that is built
/// once per process ([`GemMaterial::built_in`]).
pub(in crate::material) fn built_in_ref_by_exact_name(name: &str) -> Option<&'static GemMaterial> {
    GemMaterial::built_in()
        .iter()
        .find(|m| m.name.eq_ignore_ascii_case(name))
}

/// Looks up a built-in material's own `n_D` by exactly the name
/// `pleochroma::optics::materials::GemMaterial::name` uses for that preset.
///
/// The refractive-index counterpart to [`super::built_in_specific_gravity`], built-ins
/// only. Used by [`crate::design::Design::effective_refractive_index`], which
/// (unlike [`MaterialSelection::resolve`]) has no catalogue to consult and must fall
/// back to a design's legacy schedule RI rather than to diamond when `name` is
/// absent or unrecognized.
#[must_use]
pub fn built_in_refractive_index(material_name: &str) -> Option<f64> {
    built_in_ref_by_exact_name(material_name).map(n_d_of)
}

/// Resolves a preset NAME to a real [`GemMaterial`].
///
/// The seam that keeps this crate free of a dependency on `pleochroma-vault` while
/// still letting a caller with a richer catalogue (built-ins plus custom,
/// user-authored materials) plug its own lookup into [`MaterialSelection::resolve`].
pub trait MaterialLookup {
    /// Looks up `name` (exactly a `GemMaterial::name`-style string), or `None` if
    /// this catalogue has nothing by that name.
    fn lookup(&self, name: &str) -> Option<GemMaterial>;

    /// Looks up `name`'s specific gravity, or `None` if this catalogue has no SG
    /// on file for it. Defaults to `None` so an existing implementor keeps compiling
    /// unchanged; a catalogue that actually stores custom-material SG (e.g. the
    /// app's `EditorMaterialLookup`) overrides this to read it back, the same way
    /// [`BuiltinMaterials`] overrides it for the built-in table via
    /// [`super::built_in_specific_gravity`].
    fn specific_gravity(&self, name: &str) -> Option<f64> {
        let _ = name;
        None
    }
}

/// A [`MaterialLookup`] over the built-in preset table alone.
///
/// It reads exactly `pleochroma::optics::materials::GemMaterial`'s
/// own built-in preset table, no custom/catalogue materials at all -- by exact name, ASCII case
/// ignored ([`built_in_material_by_exact_name`]), so a custom name that merely contains a
/// built-in name is unknown here, like for the specific-gravity and index lookups.
///
/// Lets a caller with no real catalogue on hand resolve a [`MaterialSelection`]
/// immediately.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BuiltinMaterials;

impl MaterialLookup for BuiltinMaterials {
    fn lookup(&self, name: &str) -> Option<GemMaterial> {
        built_in_material_by_exact_name(name)
    }

    fn specific_gravity(&self, name: &str) -> Option<f64> {
        built_in_specific_gravity(name).map(|sg| sg.representative)
    }
}

/// What [`MaterialSelection::resolve`] produces.
///
/// A real [`GemMaterial`] (for the optimizer/renderer/tilt curves) alongside the
/// scalar figures [`crate::optics_hints`] needs, computed once so a caller never
/// has to re-derive `n_d`/the critical angle from the material by hand.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedMaterial {
    /// Underlying gem material definition.
    pub gem: GemMaterial,
    /// Refractive index at the sodium D line: `refractive_index_override` when
    /// present, else `gem`'s own dispersion curve evaluated at 589.3nm.
    pub n_d: f64,
    /// [`crate::optics_hints::critical_angle_deg`] at `n_d`.
    pub critical_angle_deg: f64,
}
