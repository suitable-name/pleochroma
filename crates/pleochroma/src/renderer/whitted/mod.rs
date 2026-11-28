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
        raytracer::{
            FacetFinish,
            surface::{SurfaceScene, merged_facet_finishes},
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

pub use aa::aa_offset;
pub use env::WhittedEnv;
pub use frame::{whitted_pixels_interleaved_geom, whitted_primary_hit, whitted_tap_xyz};
pub use prep::{Chain, MAX_DEPTH, WhittedPrep};
pub use tint::{ABSORPTION_BINS, ABSORPTION_MODES, BinnedAbsorption};

/// Increment when an intentional image change should invalidate cached drafts.
pub const WHITTED_VERSION: u32 = 4;
pub const CUTOFF: f32 = 1.0e-3;
pub const WORKLIST_CAPACITY: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// Color zones: the tint uses the base zone alone.
    Zoning,
    /// Oriented inclusions and structural color.
    Inclusions,
    /// Bulk scattering (silk, haze).
    Scattering,
    /// Double refraction: rays are not split by polarization.
    DoubleRefraction,
}

impl WhittedApproximation {
    /// A short phrase for a notice, such as "color zoning".
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SurfaceFinish => "polish roughness, scratches and abraded edges",
            Self::Zoning => "color zoning",
            Self::Inclusions => "inclusions",
            Self::Scattering => "scattering",
            Self::DoubleRefraction => "double refraction",
        }
    }
}

/// The finishes the Ray-Traced chain and the frosted mean read.
///
/// These are `scene.facet_finishes` with every
/// ground surface word folded in as a frosted facet. Build the [`FrameScene`] handed to
/// [`WhittedPrep::new`] and to the frame functions with this list.
#[must_use]
pub fn merged_finishes<'a>(
    scene: &FrameScene<'a>,
    surface: &SurfaceScene<'_>,
) -> std::borrow::Cow<'a, [FacetFinish]> {
    merged_facet_finishes(scene.facet_finishes, surface.facet_surfaces)
}

/// What the scene asks for that this engine approximates, in a fixed order.
///
/// Empty when the
/// image shows everything the scene describes. Ground surface words are not listed: they render
/// once the finishes come from [`merged_finishes`].
#[must_use]
pub fn approximations(
    scene: &FrameScene<'_>,
    surface: &SurfaceScene<'_>,
) -> Vec<WhittedApproximation> {
    let material = scene.material;
    let mut list = Vec::new();
    if surface.edge.active()
        || surface
            .facet_surfaces
            .iter()
            .any(|word| !word.is_ideal() && !word.is_ground())
    {
        list.push(WhittedApproximation::SurfaceFinish);
    }
    if material.zoning.is_some() {
        list.push(WhittedApproximation::Zoning);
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

#[cfg(test)]
mod tests_chain;
#[cfg(test)]
mod tests_frame;
#[cfg(test)]
mod tests_mirror;
#[cfg(test)]
mod tests_prep;
#[cfg(test)]
mod tests_shadow;
