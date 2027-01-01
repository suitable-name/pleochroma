//! Pleochroic Beer-Lambert absorption and Stokes/Mueller frame rotation.
//!
//! [`apply_absorption_solved`]'s deterministic per-bounce attenuation, the shared
//! [`channel_absorption_alphas_solved`] it and
//! [`super::scattering::maybe_scatter_or_extinguish`] both build on, and
//! [`signed_frame_rotation_psi`]'s signed rotation angle recovery.

use super::{
    NUM_CHANNELS,
    camera::Ray,
    refraction::{RayMaterialContext, RayWavelengthCache, SolvedHeroMode},
    uniaxial_fresnel::frame::{incidence_cross, incidence_s_axis},
};
use crate::optics::{
    absorption::AbsorptionBand,
    birefringence::{
        AbsorptionTensor3, BirefringenceParams, assigned_mode_alpha, assigned_mode_e_field_uniaxial,
    },
    polarization::{MuellerMatrix, StokesVector},
    tables::beer_lambert_factors,
};
use glam::Vec3;

// Used only by the test-only `channel_absorption_alphas`.
#[cfg(test)]
use crate::optics::{
    birefringence::effective_pleochroic_alpha, polarization::electric_field_direction,
};

/// Evaluates a material's absorption coefficient at `lambda_nm` as the sum of its
/// individual chromophore [`AbsorptionBand`](crate::optics::absorption::AbsorptionBand)s.
///
/// An empty band slice sums to `0.0` (colorless material).
#[must_use]
pub fn spectral_absorption(bands: &[AbsorptionBand], lambda_nm: f32) -> f32 {
    bands.iter().map(|band| band.evaluate(lambda_nm)).sum()
}

/// Exponent below which a band's contribution is dropped (less than 4e-31 of its peak).
///
/// `exp_f32x8` clamps its argument near -87.3, where the result, and the result times a peak, is
/// a denormal number: slow to compute with and of no weight. The bound sits well above that, so
/// a kept contribution of any peak above 3e-8 is an ordinary number.
const FAR_BAND_EXPONENT: f32 = -70.0;

/// The eight values of [`spectral_absorption`] at `lambdas`, up to the few ULP of
/// [`crate::simd::exp_f32x8`], bands added in the same order.
///
/// Each band takes one vector exponential over its eight exponents instead of eight scalar
/// ones. An empty band slice gives eight zeros without an exponential. A band's contribution
/// below `exp(-70)` of its peak (under 4e-31 of the peak) is dropped, so a band far from every
/// wavelength costs no exponential and none adds a denormal number.
#[must_use]
pub fn spectral_absorption_x8(
    bands: &[AbsorptionBand],
    lambdas: &[f32; NUM_CHANNELS],
) -> [f32; NUM_CHANNELS] {
    let mut sum = [0.0f32; NUM_CHANNELS];
    for band in bands {
        let exponents: [f32; NUM_CHANNELS] = std::array::from_fn(|k| band.exponent(lambdas[k]));
        if exponents.iter().all(|&x| x < FAR_BAND_EXPONENT) {
            continue;
        }
        // A far channel gets the argument 0 and its result is not used: neither the exponential
        // nor the product below ever sees a number near the denormal range.
        let near: [f32; NUM_CHANNELS] =
            exponents.map(|x| if x < FAR_BAND_EXPONENT { 0.0 } else { x });
        let e = crate::simd::exp_f32x8(near);
        for ((s, e_k), exponent) in sum.iter_mut().zip(e).zip(exponents) {
            let weight = if exponent < FAR_BAND_EXPONENT {
                0.0
            } else {
                e_k
            };
            let contribution = band.peak * weight;
            *s += contribution;
        }
    }
    sum
}

/// The signed azimuth that rotates the Stokes reference frame from `prev_normal` to
/// `current_normal` (both plane-of-incidence normals) about propagation `axis`.
///
/// `acos` alone returns a value in [0, pi] and drops the turn direction. The sign comes from
/// the component of `prev_normal x current_normal` along `axis`, so Q and U mix with the
/// correct sign. Callers must reject near-zero normals (no defined plane of incidence)
/// first.
#[inline]
pub(crate) fn signed_frame_rotation_psi(
    prev_normal: Vec3,
    current_normal: Vec3,
    axis: Vec3,
) -> f32 {
    let cos_psi = prev_normal.dot(current_normal).clamp(-1.0, 1.0);
    let sin_psi = prev_normal
        .cross(current_normal)
        .dot(axis.normalize_or_zero());
    sin_psi.atan2(cos_psi)
}

/// Rotates `stokes` into this bounce's plane-of-incidence frame.
///
/// Uses [`signed_frame_rotation_psi`] when a previous polarized frame exists.
/// At exact normal incidence, uses the same deterministic transverse basis as
/// the uniaxial boundary solver. Returns the new reference axis for the next bounce.
///
/// `k_hat` is the wave normal `k`, not the Poynting vector `S`: the plane of incidence is a
/// property of `k`.
pub(crate) fn rotate_stokes_to_plane_of_incidence(
    k_hat: Vec3,
    normal: Vec3,
    prev_plane_normal: Option<Vec3>,
    stokes: &mut [StokesVector; NUM_CHANNELS],
) -> Vec3 {
    let s_cross = incidence_cross(k_hat, normal);
    let current_plane_normal = incidence_s_axis(normal, s_cross, s_cross.length());
    if let Some(prev_normal) = prev_plane_normal
        && prev_normal.length_squared() > 1e-6
    {
        let psi = signed_frame_rotation_psi(prev_normal, current_plane_normal, k_hat);
        let rot_matrix = MuellerMatrix::frame_rotation(psi);
        for s in stokes.iter_mut() {
            *s = s.apply_matrix(&rot_matrix);
        }
    }
    current_plane_normal
}

/// Applies pleochroic Beer-Lambert absorption over one interior path length.
///
/// Each channel uses `alpha = e . A . e`, where `e` is the assigned eigenmode's geometric
/// E-field direction (see [`channel_absorption_alphas_solved`]). Called only inside the gem.
///
/// `mode` is `(k_hat, is_extraordinary, solved)`: `is_extraordinary` selects the eigenmode the
/// path was assigned at its last air-to-crystal entry (uniaxial: ordinary or extraordinary;
/// biaxial: mode A or mode B), and `solved` is the hero mode the path already solved (see
/// [`SolvedHeroMode`]), read instead of solving it again; `None` solves it here, with the
/// same bits.
pub(super) fn apply_absorption_solved(
    ctx: &RayMaterialContext,
    cache: &RayWavelengthCache,
    mode: (Vec3, bool, Option<&SolvedHeroMode>),
    path_len: f32,
    stokes: &mut [StokesVector; NUM_CHANNELS],
) {
    let (k_hat, is_extraordinary, solved) = mode;
    // Model units -> absorption-length units. See `GemMaterial::absorption_path_scale`'s
    // doc comment. `absorption_path_scale == 1.0` (every built-in) makes this multiply
    // an exact IEEE 754 no-op.
    let scaled_path_len = path_len * ctx.material.absorption_path_scale;
    // A colorless stone has zero alphas, so every argument is `+-0.0` and `exp_lane(+-0.0)` is
    // exactly `1.0` (its polynomial term is `+-0.0`, `n` is 0 and `2^0` is 1), and scaling a Stokes
    // vector by `1.0` changes no bit. Skipped only where the exponential is that polynomial (no
    // optics tables) and the argument is finite: a non-finite scale would turn `0 * inf` into a NaN
    // argument, which the exponential clamps to its high end.
    if cache.colorless && cache.tables.is_none() && scaled_path_len.is_finite() {
        return;
    }
    let alphas = channel_absorption_alphas_solved(ctx, cache, k_hat, is_extraordinary, solved);
    // Vectorized Beer-Lambert: `exp_f32x8` is a few-ULP polynomial exponential, not
    // bit-identical to `f32::exp` (see the `src/simd/` docs). With the optics tables off
    // (`cache.tables == None`) `beer_lambert_factors` is exactly that call.
    let mut args = [0f32; NUM_CHANNELS];
    for (a, alpha) in args.iter_mut().zip(&alphas) {
        *a = -alpha * scaled_path_len;
    }
    let trans = beer_lambert_factors(cache.tables.as_deref(), args);
    for (k, s) in stokes.iter_mut().enumerate() {
        *s = s.scale(trans[k]);
    }
}

/// Plain (non-scattering) Beer-Lambert absorption over one interior segment.
///
/// `segment` is the segment's ray (`origin`, unit `dir`, model units) and its length
/// `path_len`. Without zones this is exactly [`apply_absorption_solved`] (the ray is ignored).
/// A zoned material
/// takes the per-channel optical depth `sum_z alpha_z * len_z` from
/// `zoned::segment_optical_depths`, which every zoned absorption site shares, including
/// `scattering::hg::maybe_scatter_or_extinguish_zoned`.
///
/// `mode` is `(k_hat, is_extraordinary, solved)`; `solved` is the hero mode the path already
/// solved (see [`SolvedHeroMode`]), read instead of solving it again.
#[inline]
pub(crate) fn apply_segment_absorption_solved(
    ctx: &RayMaterialContext,
    cache: &RayWavelengthCache,
    mode: (Vec3, bool, Option<&SolvedHeroMode>),
    segment: (Ray, f32),
    stokes: &mut [StokesVector; NUM_CHANNELS],
) {
    let (ray, path_len) = segment;
    let (k_hat, is_extraordinary, solved) = mode;
    if let Some(depths) = super::zoned::segment_optical_depths(
        ctx,
        cache,
        (k_hat, is_extraordinary, solved),
        ray,
        path_len,
    ) {
        let mut args = [0f32; NUM_CHANNELS];
        for (a, depth) in args.iter_mut().zip(&depths) {
            *a = -depth;
        }
        let trans = beer_lambert_factors(cache.tables.as_deref(), args);
        for (k, s) in stokes.iter_mut().enumerate() {
            *s = s.scale(trans[k]);
        }
        return;
    }
    apply_absorption_solved(
        ctx,
        cache,
        (k_hat, is_extraordinary, solved),
        path_len,
        stokes,
    );
}

/// Per-channel absorption coefficient `alpha` of the ASSIGNED eigenmode.
///
/// A colorless stone (`cache.colorless`) returns zeros without solving an eigen direction.
///
/// Evaluated once per bounce and shared by [`apply_absorption_solved`] and
/// [`super::scattering::maybe_scatter_or_extinguish`], which needs the same `sigma_a` to form
/// `sigma_t = sigma_a + sigma_s`.
///
/// Takes no Stokes vector: the assigned mode's polarization is exact geometry, not something
/// read off the light's Stokes state, which can drift in azimuth after internal reflections.
/// See [`crate::optics::birefringence::assigned_mode_alpha`].
///
/// # Isotropic-by-symmetry materials
///
/// For `!ctx.is_anisotropic` there is no eigenmode assignment, so `is_extraordinary` is
/// ignored and the result is `midpoint(quadratic_form(eigen_a), quadratic_form(eigen_b))`:
/// the unpolarized limit of [`crate::optics::birefringence::effective_pleochroic_alpha`].
/// Both eigen directions are geometry-only. Built-in isotropic materials have equal
/// eigen-absorptions, so the result does not depend on the directions. An isotropic but
/// dichroic material would need a full diattenuator Mueller matrix, which is not implemented.
///
/// There is no shortcut to the plain channel alpha for an isotropic stone with color: the
/// averaged quadratic forms differ from it in the last bit for some directions, and the GPU kernel
/// computes this same form.
///
/// `pub(crate)`: `renderer::gpu::transport_check` feeds this real function's output to the
/// standalone WGSL scattering kernel, so the two cannot diverge.
///
/// `k_hat` is the wave normal `k`, not the Poynting vector `S`: the eigen-polarizations are
/// transverse to `k`.
///
/// `solved` is the hero mode a path already solved, read instead of solving it again. It answers
/// only for the very wave normal and mode it was solved for ([`SolvedHeroMode::state_for`]); any
/// other read, or `None`, solves for itself with the same bits.
pub(crate) fn channel_absorption_alphas_solved(
    ctx: &RayMaterialContext,
    cache: &RayWavelengthCache,
    k_hat: Vec3,
    is_extraordinary: bool,
    solved: Option<&SolvedHeroMode>,
) -> [f32; NUM_CHANNELS] {
    let mut alphas = [0.0f32; NUM_CHANNELS];

    // A colorless stone has a zero tensor in every channel: each quadratic form is zero
    // whatever the direction, so no eigen direction is needed.
    if cache.colorless {
        return alphas;
    }

    let axes = AbsorptionAxes::of_solved(ctx, cache, k_hat, is_extraordinary, solved);
    for (alpha_slot, tensor) in alphas.iter_mut().zip(&cache.tensor_ch) {
        // Against the cached tensor rather than rebuilding a fresh `AbsorptionTensor3`
        // every bounce -- see `RayWavelengthCache::tensor_ch`'s doc comment.
        *alpha_slot = axes.alpha(tensor);
    }
    alphas
}

/// The direction or directions a bounce reads an absorption tensor along, shared by the material's
/// own tensors ([`channel_absorption_alphas_solved`]) and every zone's ([`super::zoned`]).
pub(crate) enum AbsorptionAxes {
    /// An isotropic-by-symmetry material: both eigen directions, whose quadratic forms are
    /// averaged.
    Unpolarized(Vec3, Vec3),
    /// An anisotropic material: the assigned eigenmode's E-field direction.
    Assigned(Vec3),
}

impl AbsorptionAxes {
    /// The axes at wave normal `k_hat` for the eigenmode `is_extraordinary` names (ignored for a
    /// material that is isotropic by symmetry). The biaxial hero mode is read from `solved` when
    /// it was solved for exactly this wave normal and mode ([`SolvedHeroMode::state_for`]) and
    /// solved here otherwise; the axes are bit-identical either way.
    #[must_use]
    pub(crate) fn of_solved(
        ctx: &RayMaterialContext,
        cache: &RayWavelengthCache,
        k_hat: Vec3,
        is_extraordinary: bool,
        solved: Option<&SolvedHeroMode>,
    ) -> Self {
        let c_axis = ctx.c_axis;
        if !ctx.is_anisotropic {
            let (eigen_a, eigen_b) = cache.hero_indicatrix.map_or_else(
                || {
                    (
                        BirefringenceParams::ordinary_eigen_polarization(k_hat, c_axis),
                        BirefringenceParams::extraordinary_eigen_polarization(k_hat, c_axis),
                    )
                },
                |ind| ind.eigen_polarizations(k_hat),
            );
            return Self::Unpolarized(eigen_a, eigen_b);
        }
        // Bit-identical to a fresh `material.biaxial_indicatrix(ctx.lambdas[ctx.hero_idx])`
        // call -- see `RayWavelengthCache::hero_indicatrix`'s doc comment.
        Self::Assigned(cache.hero_indicatrix.map_or_else(
            || {
                let ordinary_hero = cache.n_o_ch[ctx.hero_idx];
                let extraordinary_hero = cache.n_e_ch[ctx.hero_idx];
                assigned_mode_e_field_uniaxial(
                    k_hat,
                    c_axis,
                    is_extraordinary,
                    ordinary_hero,
                    extraordinary_hero,
                )
            },
            |ind| {
                solved
                    .and_then(|mode| mode.state_for(k_hat, is_extraordinary))
                    .map_or_else(
                        || ind.mode_state(k_hat, is_extraordinary).e_hat,
                        |state| state.e_hat,
                    )
            },
        ))
    }

    /// `tensor`'s absorption coefficient along these axes.
    #[must_use]
    pub(crate) fn alpha(&self, tensor: &AbsorptionTensor3) -> f32 {
        match *self {
            Self::Unpolarized(eigen_a, eigen_b) => f32::midpoint(
                tensor.quadratic_form(eigen_a),
                tensor.quadratic_form(eigen_b),
            ),
            Self::Assigned(e_mode_hat) => assigned_mode_alpha(tensor, e_mode_hat),
        }
    }
}

/// Test-only reference: the per-channel alpha as a degree-of-polarization blend between the
/// light's Stokes-derived electric-field direction and the eigenmodes' unpolarized average.
///
/// The transport path uses [`channel_absorption_alphas_solved`]. This function remains as
/// the reference that the tests pin the assigned-mode path against, and as an unpolarized
/// probe for `raytracer::scattering`'s tests. `birefringence::pleochroic_channel_alpha` computes
/// the same per-channel combination from its own inputs.
#[cfg(test)]
pub(crate) fn channel_absorption_alphas(
    ctx: &RayMaterialContext,
    cache: &RayWavelengthCache,
    current_plane_normal: Vec3,
    k_hat: Vec3,
    stokes: &[StokesVector; NUM_CHANNELS],
) -> [f32; NUM_CHANNELS] {
    let c_axis = ctx.c_axis;
    // Bit-identical to a fresh `material.biaxial_indicatrix(ctx.lambdas[ctx.hero_idx])`
    // call -- see `RayWavelengthCache::hero_indicatrix`'s doc comment.
    let indicatrix = cache.hero_indicatrix;
    let (eigen_a, eigen_b) = indicatrix.map_or_else(
        || {
            (
                BirefringenceParams::ordinary_eigen_polarization(k_hat, c_axis),
                BirefringenceParams::extraordinary_eigen_polarization(k_hat, c_axis),
            )
        },
        |ind| ind.eigen_polarizations(k_hat),
    );

    let mut alphas = [0.0f32; NUM_CHANNELS];
    for (k, alpha_slot) in alphas.iter_mut().enumerate() {
        // Calls `effective_pleochroic_alpha` against the cached tensor rather than
        // rebuilding a fresh `AbsorptionTensor3` every bounce -- see
        // `RayWavelengthCache::tensor_ch`'s doc comment.
        let e_hat = electric_field_direction(&stokes[k], current_plane_normal, k_hat);
        *alpha_slot = effective_pleochroic_alpha(
            &cache.tensor_ch[k],
            e_hat,
            eigen_a,
            eigen_b,
            stokes[k].degree_of_polarization(),
        );
    }
    alphas
}

#[cfg(test)]
mod colorless_mechanism_tests;

/// The remaining tests of this file: path scale, colorless shortcut, assigned-mode alphas,
/// the eight-channel sum and the frame rotation sign.
#[cfg(test)]
mod inline_tests;
