//! Volumetric scattering (Henyey-Greenstein and oriented inclusions) and the frosted-facet BSDF.
//!
//! - [`hg`]: the Henyey-Greenstein per-bounce estimator, its phase function and sampler.
//! - [`hg_nee`]: the next-event estimate at a scattering point, with its shadow probe.
//! - [`oriented`]: the same estimator for a medium with oriented inclusions (silk, needles,
//!   platelets).
//! - `frosted` (tests only): the Lambertian frosted-facet BSDF kept as the GPU twin's reference,
//!   and its exterior-side next-event estimate.
//! - [`delta_tracking`]: reflection off a Bragg domain structure.
//!
//! This file holds the state the submodules share ([`NeeContext`], [`balance_heuristic`],
//! [`frosted_orthonormal_basis`]). Items used across the tree are re-exported below, so their
//! paths stay `scattering::X`.

use super::{NUM_CHANNELS, environment::EnvironmentSource};
use glam::Vec3;

// `pub`, not private: a `pub(crate)` item in a private module is only reachable through this
// file's re-export, which clippy's `redundant_pub_crate` (nursery) flags. `raytracer`'s `mod.rs`
// uses the same pattern.
pub mod delta_tracking;
#[cfg(test)]
mod delta_tracking_tests;
// The Lambertian reference of the frosted GPU twin: nothing but the tests calls it.
#[cfg(test)]
pub mod frosted;
pub mod hg;
pub mod hg_nee;
#[cfg(test)]
mod hg_nee_tests;
#[cfg(test)]
mod hostile_haze_tests;
#[cfg(test)]
mod nee_basis_tests;
#[cfg(test)]
mod nee_structure_tests;
pub mod oriented;
mod oriented_step;
#[cfg(test)]
mod oriented_tests;
pub mod oriented_zoned;
#[cfg(test)]
mod oriented_zoned_bragg_tests;
#[cfg(test)]
mod oriented_zoned_tests;
#[cfg(test)]
mod sun_nee_tests;
#[cfg(test)]
mod tests;

// hg.rs
pub(super) use hg::{ScatterRayState, ScatterStep, ScatterStepOutcome, try_scatter_step};
// Used only by the GPU twin checks (`renderer::gpu::transport_check`) and tests.
#[cfg(any(test, feature = "gpu-self-test"))]
pub(crate) use hg::{
    HazeScatterParams, henyey_greenstein_phase, maybe_scatter_or_extinguish,
    sample_henyey_greenstein_direction,
};

// hg_nee.rs: the GPU Tier 2 harness drives the real estimator with its per-case fixed
// alphas (`ShadowAlphas::Fixed`, the standalone kernel's explicit `alphas` input). The
// self-tests and the image comparisons are its only users outside this module tree.
#[cfg(all(feature = "gpu", any(test, feature = "gpu-self-test")))]
pub(crate) use hg_nee::{NeeScatterPoint, ShadowAlphas, nee_contribution_hg_scatter};

// frosted.rs
#[cfg(test)]
pub(crate) use frosted::{FrostedBounce, apply_frosted_bounce};

/// Most boundary crossings the Henyey-Greenstein NEE shadow probe follows on a concave
/// stone before it drops the sample. A groove or dimple costs two crossings (out and
/// back in) per exit, so four covers one cavity plus the final exit.
pub(crate) const HG_NEE_MAX_CROSSINGS: usize = 4;

/// The per-trace inputs of the next-event estimators, including their on/off switch.
///
/// The environment (HDR maps and the analytic sun have a light-sampling technique), the arena that
/// shadow rays probe, the tools, and the ground band of an abraded edge.
///
/// `enabled = false` skips every NEE draw without consuming RNG or touching an accumulator, so
/// the trace is bit for bit the one built without NEE. The struct is `Copy`, so passing it by
/// value costs no more than a reference.
///
/// `pub(crate)`: the GPU transport check builds an `enabled: false` instance directly.
#[derive(Clone, Copy)]
pub(crate) struct NeeContext<'a> {
    pub(crate) environment: EnvironmentSource<'a>,
    pub(crate) plane_soa: &'a crate::simd::PlanesSoA32,
    /// Convex volumes subtracted from the polyhedron `plane_soa` holds; empty for a
    /// planar stone, which keeps every NEE path on the convex shortcut. With tools
    /// the shadow probes are real: the exterior NEE must find the sampled direction
    /// unoccluded, and the HG probe walks up to [`HG_NEE_MAX_CROSSINGS`] boundaries.
    pub(crate) tools: &'a crate::geometry::tool::PreparedTools,
    /// `true` only at the public entry points when `environment` is `HdrMap` or the analytic
    /// `DaylightSun` (`environment_supports_nee`), or when a test forces it for an on/off
    /// comparison (as `ExitSplitCtx::enabled` does). Under the sun only the frosted exterior
    /// NEE fires: the Henyey-Greenstein estimator is HDR-only (see `nee_contribution_hg_scatter`).
    pub(crate) enabled: bool,
    /// The ground band of an abraded-edge scene (`None` for every other trace). A shadow ray
    /// that leaves through the band meets a ground surface, which the Henyey-Greenstein
    /// estimator drops like a frosted exit (see `nee_contribution_hg_scatter`).
    pub(crate) edge_band: Option<crate::optics::raytracer::surface::EdgeBand<'a>>,
    /// The key light's direction of a Studio environment, from the trace's `StudioLights`; `None`
    /// lets the sun entry points compute it for each call (the same bits).
    pub(crate) sun_key_dir: Option<Vec3>,
    /// The spectral bases of the path's hero wavelengths, built once by the path that owns
    /// them (a copy of the path's own array, so the context borrows nothing from the path). The
    /// HDR NEE lifts each texel with `spectral_bases[k]`.
    pub(crate) spectral_bases: [crate::renderer::env_map::SpectralBasis; NUM_CHANNELS],
}

/// Balance-heuristic MIS weight for a light-sampling technique with pdf `pdf_a` against a
/// competing (BSDF/phase) technique with pdf `pdf_b`, evaluated at a direction drawn from
/// technique `a`. The inputs are finite non-negative densities in the same measure.
/// The result is `pdf_a / (pdf_a + pdf_b)` when the sum exceeds `1e-12`, and zero
/// otherwise. With a finite sum above the cutoff the two complementary weights add
/// to one within rounding.
#[must_use]
pub(super) fn balance_heuristic(pdf_a: f32, pdf_b: f32) -> f32 {
    let denom = pdf_a + pdf_b;
    if denom > 1e-12 { pdf_a / denom } else { 0.0 }
}

/// A stable orthonormal basis `(t, b)` perpendicular to unit vector `n`: the branch-minimal
/// construction of `optics::inclusions::perpendicular_basis`, its one body.
pub(in crate::optics::raytracer) fn frosted_orthonormal_basis(n: Vec3) -> (Vec3, Vec3) {
    crate::optics::inclusions::perpendicular_basis(n)
}
