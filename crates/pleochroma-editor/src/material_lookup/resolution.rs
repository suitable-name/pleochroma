//! One catalog decision, reusable for any geometry of the stone.

use super::{EditorMaterialLookup, MATERIAL_MATCH_TOLERANCE, material_for_refractive_index};
use crate::stone_orientation::orientation_override;
use pleochroma::{
    cast::f64_to_f32,
    geometry::GpuFacetPlane,
    optics::{absorption::AbsorptionTensor, dispersion::DispersionModel, materials::GemMaterial},
    render_setup,
};
use pleochroma_cut_core::{
    Design, StoneRenderEffects, critical_angle_deg,
    material::{
        MaterialLookup, MaterialSelection,
        pattern::{ColorPattern, apply_color_pattern, follow_noted_pattern},
    },
};
use std::{borrow::Cow, fmt};

/// The decision made before applying this stone's color and size.
#[derive(Clone, Debug, PartialEq)]
pub enum MaterialSource {
    /// An explicit catalog choice, including one with a separate index override.
    Named(String),
    /// A named built-in matched to the schedule's original refractive index.
    Guessed { name: String, index: f64 },
    /// A refractive index entered without a species.
    Typed(f64),
}

/// Why the editor cannot prepare optics for a selection.
#[derive(Clone, Debug, PartialEq)]
pub enum MaterialProblem {
    /// Retarget requires an explicit choice even when the schedule matches a species.
    MissingTarget,
    NotInCatalog(String),
    InvalidRefractiveIndex(f64),
    /// The typed index cannot be applied to the named material: a principal index would not
    /// stay above 1.
    IndexDoesNotFit {
        material: String,
        index: f64,
    },
    NoMaterial(f64),
}

impl MaterialProblem {
    /// A diagnostic suitable for the editor's status text.
    #[must_use]
    pub fn sentence(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for MaterialProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingTarget => f.write_str("Pick a target material."),
            Self::NotInCatalog(name) => write!(
                f,
                "Material {name} is not in the library. Pick a material in the Stone tab, \
                 or save the custom material again."
            ),
            Self::InvalidRefractiveIndex(index) => {
                f.write_str("The refractive index")?;
                if index.is_finite() {
                    write!(f, " {index}")?;
                }
                f.write_str(
                    " cannot be traced. Enter a finite value that stays above 1 and within \
                     range at tracer precision in the Stone tab.",
                )
            }
            Self::IndexDoesNotFit { material, index } => write!(
                f,
                "The refractive index {index:.4} cannot be used with {material}: its principal \
                 refractive indices would not all stay above 1. Enter another value in the \
                 Stone tab."
            ),
            Self::NoMaterial(index) if !index.is_finite() => f.write_str(
                "Pick a target material in the Stone tab. This design names none and has \
                 no usable refractive index.",
            ),
            Self::NoMaterial(index) => write!(
                f,
                "Pick a target material in the Stone tab: this design names none, and its \
                 refractive index {index:.4} matches no listed material within \
                 {MATERIAL_MATCH_TOLERANCE:.2}."
            ),
        }
    }
}

impl std::error::Error for MaterialProblem {}

/// An immutable snapshot of the resolved host and this selection's own overrides.
///
/// A prepared gem belongs to a particular width and set of planes. Keep this snapshot
/// instead when comparing different shapes or replaying a measurement.
#[derive(Clone, Debug, PartialEq)]
pub struct StoneMaterial {
    source: MaterialSource,
    base: GemMaterial,
    overrides: MaterialSelection,
    n_d: f64,
}

pub fn usable_refractive_index(index: f64) -> bool {
    let tracer = f64_to_f32(index);
    tracer.is_finite() && tracer > 1.0
}

pub fn explicit_name(selection: &MaterialSelection) -> Option<&str> {
    selection.name.as_deref().filter(|s| !s.trim().is_empty())
}

/// Only a genuinely unspecified selection can acquire a library guess.
pub fn inferred_material(design: &Design, n_d: f64) -> Option<(String, GemMaterial)> {
    if explicit_name(&design.material).is_some()
        || design.material.refractive_index_override.is_some()
    {
        return None;
    }
    material_for_refractive_index(n_d)
}

fn typed_material(index: f64) -> GemMaterial {
    let mut gem = GemMaterial::new_custom_with_dispersion(
        &format!("Custom RI {index:.4}"),
        DispersionModel::Cauchy {
            a: f64_to_f32(index),
            b: 0.0,
            c: 0.0,
        },
        0.0,
        [0.0; 3],
    );
    gem.absorption = AbsorptionTensor::isotropic(Vec::new());
    gem
}

/// Resolve a target against the editor catalog. The original schedule index is
/// consulted only when the target supplies neither a name nor an index.
///
/// # Errors
///
/// Returns [`MaterialProblem`] for an unusable index, missing name or unmatched schedule.
pub fn resolve_stone_material(
    selection: &MaterialSelection,
    legacy_ri: f64,
    lookup: &dyn MaterialLookup,
) -> Result<StoneMaterial, MaterialProblem> {
    let ResolvedHost { source, base, n_d } = resolve_host(selection, legacy_ri, |name| {
        lookup.lookup(name).map(Cow::Owned)
    })?;
    // The nameless typed host already carries its flat index. Preserve the
    // input selection and keep only the remaining work for each rendering.
    let mut overrides = selection.clone();
    if matches!(source, MaterialSource::Typed(_)) {
        overrides.refractive_index_override = None;
    }
    if !selection.index_override_fits(&base) {
        return Err(MaterialProblem::IndexDoesNotFit {
            material: base.name.clone(),
            index: n_d,
        });
    }
    Ok(StoneMaterial {
        source,
        base: base.into_owned(),
        overrides,
        n_d,
    })
}

/// The catalogue decision for a selection, before anything of it is copied.
struct ResolvedHost<'a> {
    source: MaterialSource,
    base: Cow<'a, GemMaterial>,
    n_d: f64,
}

/// The one rule that picks a selection's host: its name through `named`, else its typed index,
/// else a built-in matched to the schedule's index.
fn resolve_host<'a>(
    selection: &MaterialSelection,
    legacy_ri: f64,
    named: impl FnOnce(&str) -> Option<Cow<'a, GemMaterial>>,
) -> Result<ResolvedHost<'a>, MaterialProblem> {
    let typed = selection.refractive_index_override;
    if let Some(index) = typed
        && !usable_refractive_index(index)
    {
        return Err(MaterialProblem::InvalidRefractiveIndex(index));
    }

    let (source, base) = if let Some(name) = explicit_name(selection) {
        let gem = named(name).ok_or_else(|| MaterialProblem::NotInCatalog(name.to_owned()))?;
        (MaterialSource::Named(gem.name.clone()), gem)
    } else if let Some(index) = typed {
        (
            MaterialSource::Typed(index),
            Cow::Owned(typed_material(index)),
        )
    } else {
        if !usable_refractive_index(legacy_ri) {
            return Err(MaterialProblem::InvalidRefractiveIndex(legacy_ri));
        }
        // A custom material can shadow an explicit name, but cannot stand in for
        // a built-in that matched by index alone.
        let (name, gem) = material_for_refractive_index(legacy_ri)
            .ok_or(MaterialProblem::NoMaterial(legacy_ri))?;
        let source = MaterialSource::Guessed {
            name,
            index: legacy_ri,
        };
        (source, Cow::Owned(gem))
    };
    let n_d = typed.unwrap_or_else(|| f64::from(base.dispersion.n_d()));
    if !usable_refractive_index(n_d) {
        return Err(MaterialProblem::InvalidRefractiveIndex(n_d));
    }
    Ok(ResolvedHost { source, base, n_d })
}

/// The catalogue material a design's color belongs to, lent from `custom` when it is a custom
/// material, so asking for it copies no absorption tensor.
///
/// It is the host [`design_stone_material`] resolves, without any override. `None` when the
/// design names no material (no name, or a blank one: the traced material is then only a typed
/// index or a guess from the index, and no color belongs to a guess) and when its selection
/// does not resolve.
#[must_use]
pub fn design_host_material<'a>(
    design: &Design,
    custom: &'a [GemMaterial],
) -> Option<Cow<'a, GemMaterial>> {
    explicit_name(&design.material)?;
    let catalog = EditorMaterialLookup::new(custom);
    resolve_host(&design.material, design.meta.refractive_index, |name| {
        catalog.lookup_borrowed(name).map(Cow::Borrowed)
    })
    .ok()
    .map(|host| host.base)
}

/// Resolve the design's selection with custom materials taking precedence over built-ins.
///
/// # Errors
///
/// Reports the same failures as [`resolve_stone_material`].
pub fn design_stone_material(
    design: &Design,
    custom: &[GemMaterial],
) -> Result<StoneMaterial, MaterialProblem> {
    // At the last rung of the catalog-aware index policy only the schedule
    // remains. Reading it directly avoids a second lookup or a default index
    // for a malformed import.
    resolve_stone_material(
        &design.material,
        design.meta.refractive_index,
        &EditorMaterialLookup::new(custom),
    )
}

/// Keep the renderer's unset sentinel for its unit-specific calibration. The
/// pattern converter also accepts zero and uses its own 7 mm reference width.
fn usable_width(width_mm: f64) -> f64 {
    let mm = f64_to_f32(width_mm);
    if mm.is_finite() && mm > 0.0 {
        width_mm
    } else {
        0.0
    }
}

pub(super) fn pattern_problem(
    base: GemMaterial,
    pattern: &ColorPattern,
    width_mm: f64,
) -> Option<String> {
    let error = apply_color_pattern(base, pattern, usable_width(width_mm)).err()?;
    Some(format!(
        "The stone's color pattern cannot be applied ({}); it renders in the material's own color.",
        error.to_string().trim_end_matches('.')
    ))
}

impl StoneMaterial {
    #[must_use]
    pub const fn source(&self) -> &MaterialSource {
        &self.source
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.base.name
    }

    /// The exact typed index, or the selected host's own sodium D index.
    #[must_use]
    pub const fn n_d(&self) -> f64 {
        self.n_d
    }

    #[must_use]
    pub fn critical_angle_deg(&self) -> f64 {
        critical_angle_deg(self.n_d)
    }

    #[must_use]
    pub fn source_note(&self) -> Option<String> {
        match &self.source {
            MaterialSource::Named(_) => None,
            MaterialSource::Guessed { name, index } => Some(format!(
                "Rated as {name}, guessed from the refractive index {index:.4}."
            )),
            MaterialSource::Typed(index) => Some(format!(
                "Rated using the typed refractive index {index:.4}."
            )),
        }
    }

    /// A warning for the selected target, even when it differs from the design.
    #[must_use]
    pub fn pattern_problem(&self, width_mm: f64) -> Option<String> {
        pattern_problem(
            self.base.clone(),
            self.overrides.color_pattern_override.as_ref()?,
            width_mm,
        )
    }

    /// Apply this selection's overrides at the given girdle width. The live
    /// renderer still supplies orientation and converts absorption to model units.
    ///
    /// A pattern that cannot apply leaves the material's own color; the open
    /// paths name the reason ([`super::with_pattern_notice`]).
    #[must_use]
    pub fn rendered(&self, width_mm: f64) -> GemMaterial {
        self.render_at(usable_width(width_mm))
    }

    fn render_at(&self, mm: f64) -> GemMaterial {
        let Some(pattern) = self.overrides.color_pattern_override.as_ref() else {
            return self
                .overrides
                .apply_overrides_at_width(self.base.clone(), mm);
        };

        // A pattern wins over every plain color. It is applied on the host that
        // carries the other overrides, so a pattern that cannot apply leaves that
        // host as it is; the open paths name the reason (`with_pattern_notice`).
        let index_only = MaterialSelection {
            refractive_index_override: self.overrides.refractive_index_override,
            ..MaterialSelection::none()
        };
        let host = index_only.apply_overrides_at_width(self.base.clone(), mm);
        apply_color_pattern(host.clone(), pattern, mm).unwrap_or(host)
    }

    /// Orient and size a fresh copy for the measured geometry. Only the width
    /// and axes come from the design, never its original material or pattern.
    #[must_use]
    pub fn rated(&self, design: &Design, planes: &[GpuFacetPlane]) -> GemMaterial {
        self.rate_at(
            design.girdle_diameter_mm.unwrap_or_default(),
            &design.render_effects,
            planes,
        )
    }

    /// As [`Self::rated`] for callers holding the sizing inputs separately.
    /// Pass zero for an unset girdle width.
    #[must_use]
    pub fn rated_at(
        &self,
        width_mm: f64,
        effects: &StoneRenderEffects,
        planes: &[GpuFacetPlane],
    ) -> GemMaterial {
        self.rate_at(width_mm, effects, planes)
    }

    fn rate_at(
        &self,
        width_mm: f64,
        effects: &StoneRenderEffects,
        planes: &[GpuFacetPlane],
    ) -> GemMaterial {
        let mm = usable_width(width_mm);
        let gem = self.render_at(mm);
        let orientation = orientation_override(effects, &gem);
        let mut sized =
            render_setup::material_for_stone_oriented(gem, f64_to_f32(mm), planes, orientation);
        follow_noted_pattern(&mut sized);
        sized
    }
}
