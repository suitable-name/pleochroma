//! Deterministic Fresnel-weighted image tracer (the Ray-Traced engine).
//!
//! Rays form a linear internal chain. Only concave geometry needs a bounded stack
//! for outside leaves that can enter another part of the stone. Output is summed
//! CIE XYZ, so existing accumulation and display code can consume it unchanged.
//!
//! # Tray reflection
//!
//! With a `TrayMirror` in the environment (the glossy tray under the stone, see
//! `optics::raytracer::environment`), every escape that meets the tray plane splits
//! deterministically: `(1 - F)` of its radiance is the matte-paper lookup and a reflected
//! branch with Schlick factor `F` is traced on, so the stone can appear mirrored.
//! The split lives in one function, `chain::resolve_escape`, used by both escape sites (the
//! branch miss and the direct resolve of an outside leaf); its WGSL twin is `wt_floor_escape`,
//! which calls `wt_floor`, the twin of `TrayMirror::hit`.
//!
//! Not mirrored: frosted facets keep their per-facet mean (`frost.rs` has no position to hit
//! the tray from), the ASET table is a direction-only lookup, and the stone-shadow lookup
//! (`WhittedEnv::leaf_at`) serves only the matte `(1 - F)` part. A reflected leaf reads the
//! environment along the mirrored direction without searching for the stone when the worklist
//! has no room or the depth cap is reached.

use crate::{
    optics::{
        inclusions::InclusionSet,
        materials::GemMaterial,
        raytracer::{
            FacetFinish,
            surface::{PreparedSurface, SurfaceScene},
        },
    },
    renderer::frame_scene::FrameScene,
};

mod aa;
pub(crate) mod chain;
pub(crate) mod env;
mod frame;
pub(crate) mod fresnel;
mod frost;
mod prep;
pub(crate) mod tint;
pub(crate) mod zoned_tint;

pub use aa::aa_offset;
pub use env::WhittedEnv;
pub use frame::{
    whitted_pixels_interleaved_geom, whitted_pixels_interleaved_prepared, whitted_primary_hit,
    whitted_tap_xyz,
};
pub use prep::{Chain, MAX_DEPTH, WhittedPrep};
pub use tint::{ABSORPTION_BINS, ABSORPTION_MODES, BinnedAbsorption};
pub use zoned_tint::renders_zones;

/// Increment when an intentional image change should invalidate cached drafts.
///
/// 5: zoned stones render their zones instead of the base zone alone.
/// 6: the frosted mean is importance-sampled, so frosted facets change slightly.
pub const WHITTED_VERSION: u32 = 6;
pub const CUTOFF: f32 = 1.0e-3;
pub const WORKLIST_CAPACITY: usize = 4;

/// Why the Ray-Traced engine declines a scene. `#[non_exhaustive]`: a later reason
/// is a new variant, so a caller outside the crate keeps a fallback arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WhittedDecline {
    UvLamp,
    Fluorescence,
}

impl WhittedDecline {
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::UvLamp | Self::Fluorescence => {
                "Ray-Traced cannot show this material's lighting effect. Use Path-Traced."
            }
        }
    }
}

impl std::fmt::Display for WhittedDecline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}
impl std::error::Error for WhittedDecline {}

/// Something the scene asks for that the Ray-Traced engine only approximates or leaves out.
///
/// The render still succeeds; a caller shows the list from [`approximations`] so the image is not
/// mistaken for the full model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhittedApproximation {
    /// Polish roughness, scratches or abraded edges (ground facets are rendered, see
    /// [`merged_finishes`]).
    SurfaceFinish,
    /// Rounded meet edges (`GemMaterial::edge_rounding_radius`).
    EdgeRounding,
    /// Oriented inclusions and structural color.
    Inclusions,
    /// Bulk scattering (silk, haze).
    Scattering,
    /// Double refraction: rays are not split by polarization.
    DoubleRefraction,
}

impl WhittedApproximation {
    /// A short phrase for a notice, such as "double refraction".
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SurfaceFinish => "polish roughness, scratches and abraded edges",
            Self::EdgeRounding => "edge rounding",
            Self::Inclusions => "inclusions",
            Self::Scattering => "scattering",
            Self::DoubleRefraction => "double refraction",
        }
    }
}

/// The finishes the Ray-Traced chain and the frosted mean read.
///
/// These are `scene.facet_finishes` with every ground surface word folded in as a frosted
/// facet. Build the [`FrameScene`] handed to [`WhittedPrep::new`] and to the frame functions
/// with this list.
#[must_use]
pub fn merged_finishes<'a>(
    scene: &FrameScene<'a>,
    surface: &SurfaceScene<'_>,
) -> std::borrow::Cow<'a, [FacetFinish]> {
    PreparedSurface::new(scene.facet_finishes, *surface, usize::MAX).into_finishes()
}

/// What the scene asks for that this engine approximates, in a fixed order: surface finish, edge
/// rounding, inclusions, scattering, double refraction.
///
/// Empty when the image shows everything the scene describes. Ground surface words are not
/// listed: they render once the finishes come from [`merged_finishes`].
#[must_use]
pub fn approximations(
    material: &GemMaterial,
    surface: &SurfaceScene<'_>,
) -> Vec<WhittedApproximation> {
    let policy = PreparedSurface::new(&[], *surface, usize::MAX);
    approximations_for_surface(material, &policy)
}

/// The approximations for an already resolved scene, including legacy finish precedence.
#[must_use]
pub fn approximations_for_surface(
    material: &GemMaterial,
    policy: &PreparedSurface<'_, '_>,
) -> Vec<WhittedApproximation> {
    let mut list = Vec::new();
    if policy.surface().edge.active() || policy.has_rough_polish() {
        list.push(WhittedApproximation::SurfaceFinish);
    }
    if material.edge_rounding_radius > 0.0 {
        list.push(WhittedApproximation::EdgeRounding);
    }
    if material
        .inclusions
        .as_ref()
        .is_some_and(InclusionSet::is_active)
    {
        list.push(WhittedApproximation::Inclusions);
    }
    if material.scattering_sigma_s > 0.0 {
        list.push(WhittedApproximation::Scattering);
    }
    if material.birefringence_delta.abs() > 0.0 {
        list.push(WhittedApproximation::DoubleRefraction);
    }
    list
}

/// The one-sentence notice for a list from [`approximations`]; `None` when the list is empty.
#[must_use]
pub fn approximation_notice(list: &[WhittedApproximation]) -> Option<String> {
    let labels: Vec<&str> = list.iter().map(|item| item.label()).collect();
    let (final_label, leading) = labels.split_last()?;
    let names = if leading.is_empty() {
        (*final_label).to_owned()
    } else {
        format!("{} and {final_label}", leading.join(", "))
    };
    let pronoun = match list {
        [
            WhittedApproximation::EdgeRounding
            | WhittedApproximation::Scattering
            | WhittedApproximation::DoubleRefraction,
        ] => "it",
        _ => "them",
    };
    Some(format!(
        "Ray-Traced leaves out {names}. Path-Traced shows {pronoun}."
    ))
}

#[cfg(test)]
mod decline_tests;
#[cfg(test)]
mod fma_twin_tests;
#[cfg(test)]
mod tests_approx;
#[cfg(test)]
mod tests_chain;
#[cfg(test)]
mod tests_frame;
#[cfg(test)]
mod tests_frost;
#[cfg(test)]
mod tests_hygiene;
#[cfg(test)]
mod tests_mirror;
#[cfg(test)]
mod tests_prep;
#[cfg(test)]
mod tests_prep_tray;
#[cfg(test)]
mod tests_shadow;
#[cfg(test)]
mod tests_zoned;
