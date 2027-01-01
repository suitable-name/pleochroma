//! Polished interface transport and spectral splitting.
//!
//! The scalar isotropic dispatch uses Fresnel amplitudes and a critical-angle TIR
//! arm. The crystal dispatch matches tangential electromagnetic fields and uses
//! the resulting flux-normalized channels at entry, exit and internal reflection.
//! See `boundary` for the field solve and `boundary_dispatch` for the two estimators.
//!
//! Each sampled crystal direction has its own wave normal and energy direction.
//! The hero controls the shared continuation; companions retain their physical
//! Stokes response along that continuation while their directions and topology
//! remain compatible. Each compatible technique accumulates its own proposal
//! density, including the conditional probability of an exit-collection path.
//!
//! Exit splitting can stage a companion's radiance along its own exit direction.
//! A bounded re-entry test and the glazed-tray rule limit which rays can split.
//! The staged value shares the hero's Russian-roulette survival factor. The comb
//! integration divides by the density sum over each channel's compatible family.
//! The collected estimator deposits its own air leaves immediately and applies
//! the prefix family weight before sampling a crystal continuation.

use super::environment::TrayMirror;

pub(crate) mod boundary;
mod boundary_dispatch;
mod boundary_math;
mod boundary_modes;
#[cfg(test)]
mod boundary_oracle;
mod boundary_roots;
mod boundary_shares;
#[cfg(test)]
pub(crate) mod boundary_tests;
pub mod context;
mod dispatch;
mod exit_split;
#[doc(hidden)]
pub use exit_split::exit_split_truncated_energy_take;
pub mod geometry;
mod hero_mode;
mod reflect_refract;
#[cfg(test)]
mod solve_sharing_tests;
#[cfg(test)]
mod tests;
pub mod tir;
mod uniaxial_entry;
#[cfg(any(test, all(feature = "gpu", feature = "gpu-self-test")))]
mod uniaxial_internal;
mod wavelength_cache;

/// Smallest cosine between two channels' refracted directions for them to count as the
/// same geometric path (`1 - 1e-6`, an angle of 1.414 mrad).
///
/// A channel whose own direction at a dispersive event is farther than this from the hero's
/// has diverged from the shared hero-driven path. This is the tolerance as a cosine; the test
/// itself is [`directions_match`], which evaluates it as a squared distance.
pub const DIRECTION_MATCH_COS_TOL: f32 = 1.0 - 1e-6;

/// Gate on `|k x c|^2` below which a wave normal counts as parallel to the optic axis.
///
/// The closed-form uniaxial solves are singular there, so the scalar path at `n_o` takes over
/// (`physics.md` section 2.1). The WGSL twin is the `uniaxial_nondegenerate` gate in
/// `shaders/transport_bounce/08a_index_setup.wgsl`, which carries the same value.
pub(super) const UNIAXIAL_AXIS_GATE_SIN2: f32 = 1e-6;

/// The direction-match tolerance as the squared distance of two unit directions: `2e-6`
/// (`|a - b|^2 = 2 (1 - cos)`, so the cosine is [`DIRECTION_MATCH_COS_TOL`]).
///
/// The GPU kernels carry the identical constant and test (`directions_match`,
/// `shaders/transport_physics/08_exit_splitting.wgsl`).
pub const DIRECTION_MATCH_DISTANCE_SQ: f32 = 2.0e-6;

/// Whether unit directions `a` and `b` are within the direction-match tolerance.
///
/// Tested as the squared distance, not as the cosine: next to 1 an `f32` cosine is too coarse
/// to resolve `1 - 1e-6`, so a dot-product test flips on one-ULP rounding. The difference
/// vector keeps the full relative precision.
#[must_use]
pub fn directions_match(a: glam::Vec3, b: glam::Vec3) -> bool {
    (a - b).length_squared() <= DIRECTION_MATCH_DISTANCE_SQ
}

/// Whether an exit event must not split channel `k` because an escape meets the tray plane.
///
/// `true` when a glossy tray is attached (`mirror`) and either the hero's outgoing exit
/// direction `hero_dir` or channel `k`'s own `dir_k` meets the tray plane when launched from
/// `hit_point + dir * 1e-4` (the exit probe's start, but for a direction behind a rounded edge). Both directions are unit length.
/// `false` without a mirror, so nothing changes bit for bit. See the "Exit-event spectral
/// splitting" section above for why the estimator needs this.
#[must_use]
pub(in crate::optics::raytracer) fn exit_leaves_via_floor(
    mirror: Option<TrayMirror>,
    hit_point: glam::Vec3,
    hero_dir: glam::Vec3,
    dir_k: glam::Vec3,
) -> bool {
    mirror.is_some_and(|mirror| {
        mirror.hit(hit_point + hero_dir * 1e-4, hero_dir).is_some()
            || mirror.hit(hit_point + dir_k * 1e-4, dir_k).is_some()
    })
}

/// How a channel's refracted direction is matched against the hero's at a dispersive event.
///
/// Production uses [`DirectionMatch::Tolerance`] with [`DIRECTION_MATCH_DISTANCE_SQ`]. The
/// reference tracer uses [`DirectionMatch::Exact`]: a channel stays
/// live only while its refractive indices are bitwise the hero's, so every live channel is
/// bitwise on the hero's path and one branch signature describes the sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DirectionMatch {
    /// The squared distance between the channel's and the hero's unit direction is at most
    /// this value.
    Tolerance(f32),
    /// The channel's indices equal the hero's bit for bit; the hero channel always matches.
    Exact,
}

impl Default for DirectionMatch {
    fn default() -> Self {
        Self::Tolerance(DIRECTION_MATCH_DISTANCE_SQ)
    }
}

/// The match verdict of one channel against the hero at one dispersive event.
///
/// `Tolerance` compares the squared distance of the two directions with its bound
/// ([`directions_match`] for the default bound). `Exact` ignores the directions and compares
/// the three index slots (`idx_k`, `idx_hero`) bitwise, then the mode-dependent indices `extra`
/// names ([`ExactExtra`]); `is_hero` is `true` for the hero's own channel, which always
/// matches.
#[must_use]
pub(crate) fn direction_matches(
    mode: DirectionMatch,
    dir_k: glam::Vec3,
    dir_hero: glam::Vec3,
    is_hero: bool,
    idx_k: [f32; 3],
    idx_hero: [f32; 3],
    extra: ExactExtra<'_>,
) -> bool {
    match mode {
        DirectionMatch::Tolerance(max_distance_sq) => {
            (dir_k - dir_hero).length_squared() <= max_distance_sq
        }
        DirectionMatch::Exact => {
            is_hero
                || (idx_k.map(f32::to_bits) == idx_hero.map(f32::to_bits) && extra.indices_match())
        }
    }
}

/// The mode-dependent indices an `Exact` match also compares, beyond the three slots: the raw
/// extraordinary index (uniaxial e-mode) and the three principal indices (biaxial).
#[derive(Clone, Copy)]
pub(crate) struct ExactExtra<'a> {
    /// The material whose indices are compared.
    pub(crate) material: &'a crate::optics::materials::GemMaterial,
    /// The channel's wavelength and the hero's.
    pub(crate) lambdas: (f32, f32),
    /// Compare the raw extraordinary index.
    pub(crate) uniaxial_e: bool,
    /// Compare the biaxial principal indices.
    pub(crate) biaxial: bool,
}

impl ExactExtra<'_> {
    /// `true` when every named index is bitwise the hero's. Evaluated only under `Exact`.
    fn indices_match(&self) -> bool {
        let (lambda_k, lambda_hero) = self.lambdas;
        let material = self.material;
        if self.uniaxial_e {
            let n_e = |lambda: f32| {
                material.extraordinary_index_at(lambda, material.dispersion.evaluate(lambda))
            };
            if n_e(lambda_k).to_bits() != n_e(lambda_hero).to_bits() {
                return false;
            }
        }
        if self.biaxial {
            let bits = |lambda: f32| {
                material
                    .biaxial_indicatrix(lambda)
                    .map(|b| [b.n_alpha, b.n_beta, b.n_gamma].map(f32::to_bits))
            };
            if bits(lambda_k) != bits(lambda_hero) {
                return false;
            }
        }
        true
    }
}

/// Lower clamp on the per-channel unpolarised reflectance or transmittance.
///
/// It scales `path_pdf` (never divides `stokes` directly), keeping the density strictly
/// positive for every live technique.
pub const R_UNPOL_PDF_MIN: f32 = 1e-4;

/// Upper clamp paired with [`R_UNPOL_PDF_MIN`]: `1 - 1e-4`.
pub const R_UNPOL_PDF_MAX: f32 = 1.0 - 1e-4;

/// Lower clamp on the reflect-vs-transmit selection probability.
///
/// `[0.02, 0.98]` caps the `1/p` and `1/(1-p)` weights at 50x where the unclamped
/// reflectance approaches 0 or 1 at grazing incidence, without biasing the estimator
/// (the contribution is weighted by the true `R`/`T` over this same `p`).
pub const R_UNPOL_SELECT_MIN: f32 = 0.02;

/// Upper clamp paired with [`R_UNPOL_SELECT_MIN`].
pub const R_UNPOL_SELECT_MAX: f32 = 0.98;

#[cfg(any(test, feature = "field-solve-injection"))]
pub use boundary_dispatch::InjectedFieldSolveFailure;
pub(in crate::optics::raytracer) use context::{
    BounceContext, BounceRay, BounceState, ExitEvent, ExitSplitCtx, PathModeState, RngDraw,
};
pub(crate) use context::{RayMaterialContext, RayWavelengthCache};
pub(in crate::optics::raytracer) use dispatch::{
    apply_collect_bounce, apply_partial_fresnel_bounce,
};
#[cfg(test)]
pub(crate) use exit_split::leaf_mis_weight;
#[cfg(all(feature = "gpu", any(test, feature = "gpu-self-test")))]
pub(crate) use exit_split::{ChannelTransmissionInputs, compute_channel_transmission};
pub(crate) use geometry::{BounceRefractionGeometry, compute_bounce_refraction_geometry};
pub(crate) use hero_mode::SolvedHeroMode;
// Its users outside this module: the GPU twin checks (re-exported by `raytracer`).
#[cfg(all(feature = "gpu", any(test, feature = "gpu-self-test")))]
pub(crate) use geometry::theta_c_for_bounce;
pub(crate) use tir::tir_phase_delta;
pub(in crate::optics::raytracer) use tir::{TirBounce, apply_tir_bounce};
pub(crate) use uniaxial_entry::entry_eigenmode_selection;
#[cfg(all(feature = "gpu", any(test, feature = "gpu-self-test")))]
pub(crate) use uniaxial_internal::compute_uniaxial_exit_transmission;
pub(in crate::optics::raytracer) use wavelength_cache::{
    build_ray_wavelength_cache, build_ray_wavelength_cache_prepared,
    build_ray_wavelength_cache_tabled,
};
