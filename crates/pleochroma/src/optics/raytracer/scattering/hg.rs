//! Homogeneous Henyey-Greenstein volumetric scattering.
//!
//! The per-bounce extinction/scatter estimator ([`maybe_scatter_or_extinguish`]), its
//! bounce-loop wrapper ([`try_scatter_step`]), and the phase function and its importance
//! sampler. The scattering-point next-event-estimation contribution the wrapper calls
//! lives in [`super::hg_nee`].

use super::{
    super::{
        NUM_CHANNELS,
        absorption::channel_absorption_alphas_solved,
        camera::{FacetFinish, Ray},
        color::{integrate_channels_to_xyz, integrate_channels_to_xyz_families},
        refraction::{DirectionMatch, RayMaterialContext, RayWavelengthCache, SolvedHeroMode},
        sampling::{DISTANCE_SAMPLE_STREAM, PHASE_DIR_U_STREAM, PHASE_DIR_V_STREAM, unit_draw},
        surface::FacetSurface,
        zoned::{ZoneAlphas, ZonedCache, survival_weights},
    },
    NeeContext, frosted_orthonormal_basis,
    hg_nee::{NeeScatterPoint, ShadowAlphas, ShadowDeposit, nee_contribution_hg_bounded},
};
use crate::{
    geometry::plane::GpuFacetPlane,
    optics::{materials::GemMaterial, polarization::StokesVector},
};
use glam::Vec3;

/// The largest `|g|` the scattering code uses: at `|g| == 1` the phase function is a delta and
/// its sampler divides by zero.
const MAX_ASYMMETRY: f32 = 0.999;
/// The largest haze `sigma_s` the scattering code uses, per model unit.
const MAX_SIGMA_S: f32 = 1.0e6;

/// A material's `scattering_g` as the scattering code reads it: NaN becomes 0 and `|g|` is
/// limited to [`MAX_ASYMMETRY`]. Values in range pass through unchanged.
#[must_use]
pub(crate) fn clamped_asymmetry(g: f32) -> f32 {
    if g.is_nan() {
        0.0
    } else {
        g.clamp(-MAX_ASYMMETRY, MAX_ASYMMETRY)
    }
}

/// A material's `scattering_sigma_s` as the scattering code reads it: NaN becomes 0 and the
/// value is limited to `[0, MAX_SIGMA_S]`, so an infinite coefficient cannot make the free flight
/// zero and the transmittance NaN. Values in range pass through unchanged.
#[must_use]
pub(crate) const fn clamped_sigma_s(sigma_s: f32) -> f32 {
    if sigma_s.is_nan() {
        0.0
    } else {
        sigma_s.clamp(0.0, MAX_SIGMA_S)
    }
}

/// Homogeneous Henyey-Greenstein volumetric scattering, decided/sampled once for the
/// shared hero-driven geometric path and reweighted per channel -- the same structural
/// pattern [`apply_partial_fresnel_bounce`]/[`apply_refract_channel`] use for every
/// other stochastic decision in this module tree.
///
/// `alphas` is the caller's precomputed [`channel_absorption_alphas_solved`] result
/// (computed once in `try_scatter_step` below) rather than derived internally, so
/// `shaders/transport_physics/04_scattering.wgsl`'s WGSL translation can share this exact
/// signature.
///
/// # The estimator
///
/// 1. **Extinction, not absorption.** `sigma_t = sigma_a + sigma_s` (`sigma_a` is this
///    channel's chromatic [`channel_absorption_alphas_solved`] value, unchanged from
///    `apply_absorption_solved`; `sigma_s` is the material's achromatic
///    [`GemMaterial::scattering_sigma_s`]). A scattering event REDIRECTS the path
///    rather than destroying its energy -- loss happens only through `sigma_a`.
/// 2. **Every stochastic decision divides by the SAME value that drove it.** One
///    `[0, 1)` random (`DISTANCE_SAMPLE_STREAM`) inverts the HERO channel's own
///    exponential CDF (`sigma_t_hero`) into a free-path distance `t_free`. Both
///    branches divide by the density that draw has under the hero's own technique
///    (`pdf_hero` scattering; `survive_hero` surviving) -- never a per-channel value.
///    Each companion channel k's own physical weight (`tr_k`/`survive_k`, from k's own
///    `sigma_t_k`) sits in the numerator, and `path_pdf[k]` is updated with k's own
///    technique density for the final `spectral_mis_weight` combination. For
///    `k == hero_idx` both branches collapse to `sigma_s / sigma_t_hero` (the
///    single-scattering albedo) and exactly `1.0` -- the standard unbounded-free-path-
///    sampling identities. The estimator's shape differs from `apply_absorption_solved`'s
///    deterministic `exp(-alpha * path_len)`, so it runs only for a material that
///    scatters (`GemMaterial::scatters`: haze or oriented inclusions).
/// 3. **HG phase/pdf cancellation.** [`sample_henyey_greenstein_direction`]
///    importance-samples exactly the HG phase function's own normalized distribution,
///    so `phase / pdf == 1.0` identically -- mirroring `cosine_weighted_hemisphere`'s
///    cancellation for the frosted BSDF.
/// 4. **Achromatic direction and distance.** Exactly one `t_free` and one scattered
///    direction (from the hero's `sigma_t_hero` and the material's achromatic
///    `scattering_g`) are sampled and reused for every channel, so -- unlike the
///    polished path's `direction_matches` guard -- there is no chromatic-termination
///    check: there is only ever one direction to match.
/// 5. **Decorrelated RNG streams** ([`DISTANCE_SAMPLE_STREAM`],
///    [`PHASE_DIR_U_STREAM`], [`PHASE_DIR_V_STREAM`]), mirrored bit-for-bit in
///    `shaders/transport_physics/04_scattering.wgsl`.
///
/// # Depolarization
///
/// Like `apply_frosted_bounce` (the frosted reference, compiled for tests only), every channel's Stokes
/// vector collapses to `StokesVector::unpolarized` at a scatter event: incoherent
/// scattering off an inclusion's internal structure scrambles the phase relationship
/// polarization depends on.
///
/// # Return value
///
/// `Some((t_free, new_dir))` if a scatter event fired strictly before `hit_t` (caller
/// must redirect `current_ray` from `t_free` along its OLD direction, not advance all
/// the way to the facet); `None` if the path survived to the facet boundary
/// (`stokes`/`path_pdf` already carry that survival's extinction weight -- the caller
/// must NOT also call `apply_absorption_solved` for this same segment).
///
/// `pub(crate)`: `renderer::gpu::transport_check`'s Tier 2 ULP check calls this real
/// function directly, comparing against the WGSL translation. Visibility only.
pub(crate) fn maybe_scatter_or_extinguish(
    params: HazeScatterParams<'_>,
    stokes: &mut [StokesVector; NUM_CHANNELS],
    path_pdf: &mut [f32; NUM_CHANNELS],
) -> Option<(f32, Vec3)> {
    let HazeScatterParams {
        alphas,
        sigma_s_model,
        g,
        hero_idx,
        ray_dir,
        hit_t,
        path_scale,
        rng_seed,
        bounce,
    } = params;
    // `sigma_s_model` is per MODEL unit and independent of the stone's size
    // (`GemMaterial::scattering_sigma_s`); `alphas` are per absorption-length unit. Express the
    // scattering coefficient in absorption-length units too, so the extinction below stays one
    // consistent medium: `sigma_s * (hit_t * path_scale) == sigma_s_model * hit_t`.
    // `path_scale == 1.0` makes the division an exact no-op.
    let sigma_s = sigma_s_model / path_scale;
    let sigma_t_hero = alphas[hero_idx] + sigma_s;

    let dist_rand = unit_draw(rng_seed, bounce, DISTANCE_SAMPLE_STREAM);
    // Unbounded exponential free-path sample (see point 2 of the doc). `one_minus_u` is
    // reused as `pdf_hero` below (`exp(-sigma_t_hero * t_free) == one_minus_u`
    // algebraically) rather than recomputing the exponential. `t_free` is in
    // ABSORPTION-LENGTH units (same as `alphas`/`sigma_s`), converted back below.
    let one_minus_u = (1.0 - dist_rand).max(1e-7);
    let t_free = -(one_minus_u.ln()) / sigma_t_hero;

    // `hit_t` arrives in MODEL units; scale to absorption-length units (see
    // `GemMaterial::absorption_path_scale`). `path_scale == 1.0` (every built-in) makes
    // this an exact no-op, so `hit_t_scaled` is bit-identical to plain `hit_t`.
    let hit_t_scaled = hit_t * path_scale;

    if t_free < hit_t_scaled {
        let pdf_hero = sigma_t_hero * one_minus_u;
        // Vectorized Beer-Lambert; exp_f32x8 is a few-ULP polynomial exponential, NOT
        // bit-identical to f32::exp -- see apply_absorption_solved's comment / src/simd.rs.
        let mut tr_args = [0f32; NUM_CHANNELS];
        for k in 0..NUM_CHANNELS {
            tr_args[k] = -(alphas[k] + sigma_s) * t_free;
        }
        let tr = crate::simd::exp_f32x8(tr_args);
        for k in 0..NUM_CHANNELS {
            let sigma_t_k = alphas[k] + sigma_s;
            let tr_k = tr[k];
            let weight = tr_k * sigma_s / pdf_hero;
            stokes[k] = StokesVector::unpolarized(stokes[k].intensity() * weight);
            path_pdf[k] *= sigma_t_k * tr_k;
        }
        let u1 = unit_draw(rng_seed, bounce, PHASE_DIR_U_STREAM);
        let u2 = unit_draw(rng_seed, bounce, PHASE_DIR_V_STREAM);
        let new_dir = sample_henyey_greenstein_direction(u1, u2, g, ray_dir);
        // Convert back to MODEL units (`ray_dir` is a unit vector in model space) before
        // the caller advances `current_ray.origin` along it. `path_scale == 1.0` makes
        // this division an exact no-op; the estimator's weights are unaffected since
        // they're computed entirely in absorption-length units above.
        let t_free_model = t_free / path_scale;
        Some((t_free_model, new_dir))
    } else {
        // Vectorized Beer-Lambert (see the scatter branch above). `survive_hero` is
        // read from this same batched result at `hero_idx` so the hero lane's ratio
        // always comes from the same exponential its companions used.
        let mut survive_args = [0f32; NUM_CHANNELS];
        for k in 0..NUM_CHANNELS {
            survive_args[k] = -(alphas[k] + sigma_s) * hit_t_scaled;
        }
        let survive = crate::simd::exp_f32x8(survive_args);
        let survive_hero = survive[hero_idx];
        for k in 0..NUM_CHANNELS {
            let survive_k = survive[k];
            stokes[k] = stokes[k].scale(survive_k / survive_hero.max(1e-30));
            path_pdf[k] *= survive_k;
        }
        None
    }
}

/// The per-ray inputs of [`maybe_scatter_or_extinguish`], in the order of the WGSL twin's own
/// argument list; the per-channel state (`stokes`, `path_pdf`) stays separate.
#[derive(Clone, Copy)]
pub(crate) struct HazeScatterParams<'a> {
    /// The caller's [`channel_absorption_alphas_solved`] result, per absorption-length unit.
    pub(crate) alphas: &'a [f32; NUM_CHANNELS],
    /// `GemMaterial::scattering_sigma_s`, per MODEL unit.
    pub(crate) sigma_s_model: f32,
    /// `GemMaterial::scattering_g`.
    pub(crate) g: f32,
    pub(crate) hero_idx: usize,
    /// The unit direction of the segment (`current_ray.dir`).
    pub(crate) ray_dir: Vec3,
    /// Distance to the facet just hit, model units.
    pub(crate) hit_t: f32,
    /// `GemMaterial::absorption_path_scale`.
    pub(crate) path_scale: f32,
    pub(crate) rng_seed: u32,
    pub(crate) bounce: u32,
}

/// The inputs of [`maybe_scatter_or_extinguish_zoned`] that are not the per-channel state:
/// bundled to keep its argument count down.
pub(in super::super) struct ZonedScatterParams {
    /// `GemMaterial::scattering_sigma_s`, per MODEL unit.
    pub(in super::super) sigma_s_model: f32,
    /// `GemMaterial::scattering_g`.
    pub(in super::super) g: f32,
    pub(in super::super) hero_idx: usize,
    /// The segment's ray (origin and unit direction, model units).
    pub(in super::super) ray: Ray,
    /// Distance to the facet just hit, model units.
    pub(in super::super) hit_t: f32,
    /// `GemMaterial::absorption_path_scale`: millimetres per model unit for a zoned material.
    pub(in super::super) path_scale: f32,
    pub(in super::super) rng_seed: u32,
    pub(in super::super) bounce: u32,
}

/// [`maybe_scatter_or_extinguish`] for a zoned medium: the same estimator
/// with the position-dependent extinction `sigma_t(x) = alpha_z(x) + sigma_s`.
///
/// The free-flight draw `u` sets the target optical depth `-ln(1 - u)`. A single
/// prepared segment gives the cumulative depth and the local rate at its inverse,
/// with a closed-form flight for sharp intervals and integrated weights for soft zones.
/// Every weight is the homogeneous one with `tau_k(t)` in place of `sigma_t_k * t` and the
/// local `sigma_t_k(x)` at the scatter point in place of `sigma_t_k`:
///
/// * scatter: `weight_k = tr_k * sigma_s / pdf_hero` with `tr_k = exp(-tau_k(t_free))`,
///   `pdf_hero = sigma_t_hero(x) * exp(-tau_h(t_free))` (the same `one_minus_u`), and
///   `path_pdf[k] *= sigma_t_k(x) * tr_k`;
/// * survive: `survive_k = exp(-tau_k(hit_t))`, normalised by the hero's;
///   `path_pdf[k] *= survive_k`.
///
/// For a single zone covering the segment this reduces to [`maybe_scatter_or_extinguish`].
/// `zone_alphas` are the per-zone per-channel coefficients of
/// `ZonedCache::zone_alphas_solved`. The caller disables scattering-point NEE for a zoned medium (its
/// shadow-ray transmittance would need the zone lengths of the shadow probe), which keeps the
/// phase-sampled continuation at full weight and the estimator unbiased.
pub(in super::super) fn maybe_scatter_or_extinguish_zoned(
    zoned: &ZonedCache,
    zone_alphas: &ZoneAlphas,
    params: &ZonedScatterParams,
    stokes: &mut [StokesVector; NUM_CHANNELS],
    path_pdf: &mut [f32; NUM_CHANNELS],
) -> Option<(f32, Vec3)> {
    let ZonedScatterParams {
        sigma_s_model,
        g,
        hero_idx,
        ray,
        hit_t,
        path_scale,
        rng_seed,
        bounce,
    } = *params;
    // Per absorption-length unit, like the homogeneous estimator.
    let sigma_s = f64::from(sigma_s_model) / f64::from(path_scale);
    let extinction = zoned.extinction(
        ray,
        hit_t,
        path_scale,
        zone_alphas,
        &[sigma_s; NUM_CHANNELS],
    );

    let dist_rand = unit_draw(rng_seed, bounce, DISTANCE_SAMPLE_STREAM);
    let target = -(1.0 - dist_rand).ln();

    if let Some(sample) = extinction.invert(hero_idx, target) {
        for k in 0..NUM_CHANNELS {
            let weight = sample.event_weight(hero_idx, k, sigma_s);
            stokes[k] = StokesVector::unpolarized(stokes[k].intensity() * weight);
            path_pdf[k] *= sample.event_pdf(k);
        }
        let u1 = unit_draw(rng_seed, bounce, PHASE_DIR_U_STREAM);
        let u2 = unit_draw(rng_seed, bounce, PHASE_DIR_V_STREAM);
        let new_dir = sample_henyey_greenstein_direction(u1, u2, g, ray.dir);
        Some((sample.t_model, new_dir))
    } else {
        let depths = extinction.full_depths();
        for k in 0..NUM_CHANNELS {
            let (weight, survival) = survival_weights(depths, hero_idx, k);
            stokes[k] = stokes[k].scale(weight);
            path_pdf[k] *= survival;
        }
        None
    }
}

/// The segment [`try_scatter_step`] tests for a scatter event: the ray, the distance to the
/// facet it hits and the RNG stream identity.
#[derive(Clone, Copy)]
struct ScatterSegment {
    ray: Ray,
    hit_t: f32,
    rng_seed: u32,
    bounce: u32,
}

/// The scatter-or-survive decision of [`try_scatter_step`]: the position-dependent estimator
/// for a zoned medium (`zoned` is its cache and per-zone alphas), the homogeneous one
/// otherwise.
fn scatter_or_survive(
    zoned: Option<(&ZonedCache, &ZoneAlphas)>,
    alphas: &[f32; NUM_CHANNELS],
    material: &GemMaterial,
    hero_idx: usize,
    segment: ScatterSegment,
    stokes: &mut [StokesVector; NUM_CHANNELS],
    path_pdf: &mut [f32; NUM_CHANNELS],
) -> Option<(f32, Vec3)> {
    let ScatterSegment {
        ray,
        hit_t,
        rng_seed,
        bounce,
    } = segment;
    let Some((zoned_cache, zone_alphas)) = zoned else {
        return maybe_scatter_or_extinguish(
            HazeScatterParams {
                alphas,
                sigma_s_model: clamped_sigma_s(material.scattering_sigma_s),
                g: clamped_asymmetry(material.scattering_g),
                hero_idx,
                ray_dir: ray.dir,
                hit_t,
                path_scale: material.absorption_path_scale,
                rng_seed,
                bounce,
            },
            stokes,
            path_pdf,
        );
    };
    maybe_scatter_or_extinguish_zoned(
        zoned_cache,
        zone_alphas,
        &ZonedScatterParams {
            sigma_s_model: clamped_sigma_s(material.scattering_sigma_s),
            g: clamped_asymmetry(material.scattering_g),
            hero_idx,
            ray,
            hit_t,
            path_scale: material.absorption_path_scale,
            rng_seed,
            bounce,
        },
        stokes,
        path_pdf,
    )
}

/// What [`try_scatter_step`] found, and what `trace_spectral_ray_inner`'s bounce loop
/// should do about it.
///
/// Visible to `raytracer` and its descendants: `transport`'s bounce loop, a sibling of
/// `scattering`, consumes it directly.
pub(in super::super) enum ScatterStepOutcome {
    /// `material.scattering_sigma_s <= 0.0` -- skipped entirely (no RNG draw, no
    /// extinction applied). Caller falls through to the plain facet-dispatch code,
    /// including its own `apply_absorption_solved` call.
    NotApplicable,
    /// No scatter event fired: the path survived to the facet boundary, and
    /// `maybe_scatter_or_extinguish` already applied this segment's extinction weight.
    /// Caller falls through to facet-dispatch but must NOT also call `apply_absorption_solved`.
    ReachedBoundary,
    /// A scatter event fired and the path survived Russian roulette (or wasn't yet
    /// eligible). Caller should `continue` the bounce loop.
    ///
    /// Carries the phase density and initial interior direction only when the corresponding
    /// light probe can represent the complete escape path. Polished transmissions preserve
    /// the pair through cavity exits and re-entries. Any new direction draw ends that carry.
    ScatteredAndSurvived(Option<(f32, Vec3)>),
    /// A scatter event fired and Russian roulette terminated the path. Caller should
    /// `break` the bounce loop.
    ScatteredAndTerminated,
}

/// What a scatter step reads and does not change: the fixed-for-the-trace contexts (`ctx`,
/// `cache`, `nee`), this bounce's own state (`hit_t`, `rng_seed`, `bounce`, `is_extraordinary`)
/// and the inputs of the NEE contribution. `lambdas` and the family-integration inputs
/// (`enable_exit_splitting`, this moment's `compat` snapshot) are threaded through rather than
/// bundled into `nee`, since they vary in a way [`NeeContext`] (fixed for the whole trace)
/// deliberately does not; `facet_finishes` (the per-facet surface finish) is threaded the same
/// way so the GPU Tier 2 harness's `NeeContext` literals stay independent of it.
#[derive(Clone, Copy)]
pub(in super::super) struct ScatterStep<'a> {
    pub(in super::super) ctx: &'a RayMaterialContext<'a>,
    pub(in super::super) cache: &'a RayWavelengthCache,
    pub(in super::super) material: &'a GemMaterial,
    /// The eigenmode this path was assigned to at its most recent air->crystal entry.
    pub(in super::super) is_extraordinary: bool,
    /// The hero mode the path already solved for its wave normal and `is_extraordinary`, if
    /// any; the segment's absorption reads it instead of solving it again.
    pub(in super::super) solved: Option<&'a SolvedHeroMode>,
    /// The distance to the facet just hit.
    pub(in super::super) hit_t: f32,
    pub(in super::super) rng_seed: u32,
    pub(in super::super) bounce: u32,
    pub(in super::super) nee: NeeContext<'a>,
    /// Wavelengths for scattering, refraction and illumination.
    pub(in super::super) lambdas: &'a [f32; NUM_CHANNELS],
    /// Wavelengths of the camera sample, used only for the XYZ response.
    pub(in super::super) camera_lambdas: &'a [f32; NUM_CHANNELS],
    /// Sampling rate of the competing wavelength-shift clock per unit absorption length.
    pub(in super::super) fluorescence_sampling_rate: f32,
    pub(in super::super) enable_exit_splitting: bool,
    pub(in super::super) compat: [u8; NUM_CHANNELS],
    pub(in super::super) facet_finishes: &'a [FacetFinish],
    pub(in super::super) facet_surfaces: &'a [FacetSurface],
    pub(in super::super) planes: &'a [GpuFacetPlane],
    pub(in super::super) remaining_bounces: u32,
    pub(in super::super) direction_match: DirectionMatch,
    #[cfg(test)]
    pub(in super::super) roulette_override: Option<f32>,
}

impl ScatterStep<'_> {
    pub(super) fn scatter_survives(
        &self,
        stokes: &mut [StokesVector; NUM_CHANNELS],
        split_radiance: &mut [f32; NUM_CHANNELS],
    ) -> bool {
        if self.bounce <= 4 {
            return true;
        }
        #[cfg(test)]
        if let Some(draw) = self.roulette_override {
            return super::super::transport::apply_russian_roulette_draw(
                draw,
                stokes,
                split_radiance,
            );
        }
        super::super::transport::apply_russian_roulette(
            self.bounce,
            self.rng_seed,
            stokes,
            split_radiance,
        )
    }

    /// A scatter at distance s is observed only when the independent wavelength-shift
    /// clock survives to s. Its probability is `exp(-rate * scaled_s)`, so the inverse
    /// multiplies the event before either the direct deposit or continuation roulette.
    /// The clock is common to the camera's replicated single-wavelength channels, so
    /// the factor cancels in their relative path densities.
    pub(super) fn compensate_scatter_survival(
        &self,
        t_model: f32,
        stokes: &mut [StokesVector; NUM_CHANNELS],
    ) {
        if self.fluorescence_sampling_rate > 0.0 {
            let t_scaled = t_model * self.material.absorption_path_scale;
            let inverse_probability = (self.fluorescence_sampling_rate * t_scaled).exp();
            for s in stokes {
                *s = s.scale(inverse_probability);
            }
        }
    }
}

/// The per-ray state a scatter step can mutate. `nee_xyz` is the XYZ output's NEE accumulator
/// (`trace_spectral_ray_inner`'s): the deposit is integrated to XYZ with the event's own
/// `path_pdf`/`compat`, not the final ones of the whole path.
pub(in super::super) struct ScatterRayState<'s> {
    pub(in super::super) current_ray: &'s mut Ray,
    pub(in super::super) current_k: &'s mut Vec3,
    pub(in super::super) stokes: &'s mut [StokesVector; NUM_CHANNELS],
    pub(in super::super) path_pdf: &'s mut [f32; NUM_CHANNELS],
    pub(in super::super) split_radiance: &'s mut [f32; NUM_CHANNELS],
    pub(in super::super) nee_xyz: &'s mut Vec3,
}

/// The direct light sample from a Henyey-Greenstein scattering point, MIS-weighted against the
/// phase-sampled continuation, integrated to XYZ. A no-op (no RNG draw, a zero deposit)
/// whenever `!nee.enabled`.
///
/// # NEE spectral weighting
///
/// The deposit is a self-contained direct-lighting sample, so it is combined into XYZ with
/// `path_pdf`/`compat` as they stand now (this event's own technique densities), not the final
/// values after the rest of the path. The caller adds it to `nee_xyz` unconditionally: Russian
/// roulette rescales `stokes`/`split_radiance` only, never `nee_xyz`.
///
/// `alphas` belongs to the segment that led HERE (evaluated at the direction the ray arrived
/// along), which is not the direction the shadow ray travels: an anisotropic material's
/// assigned-mode coefficients are re-evaluated at the shadow direction inside, exactly as the
/// next loop iteration re-evaluates them at the new direction for the phase-sampled
/// continuation (see `ShadowAlphas`). An isotropic material's coefficients do not depend on
/// direction, so its array is reused as it is and such a trace stays bit-identical.
fn hg_scatter_nee_xyz(
    step: &ScatterStep<'_>,
    nee: &NeeContext<'_>,
    alphas: &[f32; NUM_CHANNELS],
    (scatter_point, old_dir): (Vec3, Vec3),
    stokes: &[StokesVector; NUM_CHANNELS],
    path_pdf: &[f32; NUM_CHANNELS],
) -> Vec3 {
    let ScatterStep {
        ctx: mat_ctx,
        cache,
        material,
        is_extraordinary,
        rng_seed,
        bounce,
        lambdas,
        camera_lambdas,
        enable_exit_splitting,
        compat,
        facet_finishes,
        ..
    } = *step;
    let mut nee_deposit = [0.0f32; NUM_CHANNELS];
    let mut nee_path_pdf = *path_pdf;
    let shadow_alphas = if mat_ctx.is_anisotropic {
        ShadowAlphas::AssignedMode {
            ctx: mat_ctx,
            cache,
            is_extraordinary,
        }
    } else {
        ShadowAlphas::Fixed(alphas)
    };
    nee_contribution_hg_bounded(
        &NeeScatterPoint {
            nee: *nee,
            n_inside_hero: cache.n_o_ch[mat_ctx.hero_idx],
            scatter_point,
            scatter_dir_in: old_dir,
            rng_seed,
            bounce,
            shadow_alphas,
            facet_finishes,
        },
        lambdas,
        clamped_asymmetry(material.scattering_g),
        stokes,
        ShadowDeposit {
            radiance: &mut nee_deposit,
            path_pdf: Some(&mut nee_path_pdf),
        },
        (
            clamped_sigma_s(material.scattering_sigma_s),
            material.absorption_path_scale,
        ),
        step.shadow_policy(),
    );
    if enable_exit_splitting {
        integrate_channels_to_xyz_families(
            &nee_deposit,
            camera_lambdas,
            &nee_path_pdf,
            mat_ctx.hero_idx,
            compat,
        )
    } else {
        integrate_channels_to_xyz(
            &nee_deposit,
            camera_lambdas,
            &nee_path_pdf,
            mat_ctx.hero_idx,
        )
    }
}

/// Attempts a Henyey-Greenstein scattering event on the segment from `current_ray`'s
/// current origin to the facet just hit (`hit_t` away), mutating
/// `current_ray`/`stokes`/`path_pdf` in place and returning what happened -- extracted
/// out of `trace_spectral_ray_inner`'s bounce loop to keep that function under
/// clippy's line-count lint.
///
/// Gated on [`GemMaterial::scatters`] (`scattering_sigma_s > 0.0`, or oriented inclusions) --
/// a material that does not scatter returns [`ScatterStepOutcome::NotApplicable`]
/// immediately, before drawing from any new RNG stream. A material with oriented inclusions
/// dispatches to [`super::oriented::try_scatter_step_oriented`]. See
/// [`maybe_scatter_or_extinguish`] for the estimator itself.
///
/// Applies Russian roulette (via the same [`apply_russian_roulette`] the polished/
/// frosted facet-dispatch path calls at the end of every bounce, same `bounce > 4`
/// gate) when a scatter event fires, since it otherwise never reaches the bounce
/// loop's own trailing call.
///
/// `current_k` is the wave normal `k`, while [`maybe_scatter_or_extinguish`]'s
/// `ray_dir` argument stays `current_ray.dir` (`S`) -- different roles. A fired
/// scatter event collapses `k == S` going forward (`*current_k = new_dir`): scattering
/// already depolarizes the Stokes vector, so there's no wave-normal-vs-Poynting
/// distinction left to carry past it.
///
/// `is_extraordinary` names which eigenmode this path was assigned to at its most recent
/// air->crystal entry -- see [`channel_absorption_alphas_solved`]'s doc comment. Does
/// not need `prev_plane_normal`: the assigned-mode absorption this calls reads no
/// Stokes-frame azimuth at all.
pub(in super::super) fn try_scatter_step(
    step: &ScatterStep<'_>,
    state: ScatterRayState<'_>,
) -> ScatterStepOutcome {
    let ScatterStep {
        ctx: mat_ctx,
        cache,
        material,
        is_extraordinary,
        solved,
        hit_t,
        rng_seed,
        bounce,
        nee,
        ..
    } = *step;
    let ScatterRayState {
        current_ray,
        current_k,
        stokes,
        path_pdf,
        split_radiance,
        nee_xyz,
    } = state;
    if !material.scatters() {
        return ScatterStepOutcome::NotApplicable;
    }
    // Oriented inclusions (silk, needles, platelets) have their own estimator.
    if let Some(set) = material.oriented_inclusions() {
        return super::oriented::try_scatter_step_oriented(
            set,
            step,
            ScatterRayState {
                current_ray,
                current_k,
                stokes,
                path_pdf,
                split_radiance,
                nee_xyz,
            },
        );
    }
    let alphas =
        channel_absorption_alphas_solved(mat_ctx, cache, *current_k, is_extraordinary, solved);
    // A zoned medium: the position-dependent estimator, and no scattering-point NEE (the shadow
    // ray's transmittance would need its own zone lengths); with `nee.enabled` false the
    // phase-sampled continuation keeps full weight, exactly as for an analytic sun.
    let zoned_alphas = cache.zoned.as_ref().map(|zoned| {
        zoned.zone_alphas_solved(mat_ctx, cache, *current_k, is_extraordinary, solved)
    });
    let nee = if zoned_alphas.is_some() {
        NeeContext {
            enabled: false,
            ..nee
        }
    } else {
        step.with_shadow_policy(nee)
    };
    let scatter = scatter_or_survive(
        cache.zoned.as_ref().zip(zoned_alphas.as_ref()),
        &alphas,
        material,
        mat_ctx.hero_idx,
        ScatterSegment {
            ray: *current_ray,
            hit_t,
            rng_seed,
            bounce,
        },
        stokes,
        path_pdf,
    );
    let Some((t_free, new_dir)) = scatter else {
        return ScatterStepOutcome::ReachedBoundary;
    };
    let old_dir = current_ray.dir;
    let scatter_point = current_ray.origin + t_free * old_dir;
    step.compensate_scatter_survival(t_free, stokes);

    *nee_xyz += hg_scatter_nee_xyz(
        step,
        &nee,
        &alphas,
        (scatter_point, old_dir),
        stokes,
        path_pdf,
    );

    current_ray.origin = scatter_point;
    current_ray.dir = new_dir;
    *current_k = new_dir;
    // The phase-sampled continuation's own technique density at the direction it just
    // drew -- see `ScatterStepOutcome::ScatteredAndSurvived`'s doc comment for how the
    // caller uses this. `None` (not merely `0.0`) whenever NEE is off, so the caller can
    // tell "no competing technique" apart from "competing technique has zero density
    // here" (a zero density would give the escape branch the weight 0 through
    // `balance_heuristic`, so a density of 0 must be carried as `None`, as
    // `oriented::mis_phase_carry` does). The Henyey-Greenstein density is positive for
    // every `|g| < 1`.
    let phase_pdf_for_mis = step.phase_path_is_shared(&nee, *current_ray).then(|| {
        (
            henyey_greenstein_phase(
                new_dir.dot(old_dir),
                clamped_asymmetry(material.scattering_g),
            ),
            new_dir,
        )
    });
    // `split_radiance` rides along on this same survival rescale, exactly like the
    // bounce loop's own trailing Russian-roulette call -- see `apply_russian_roulette`.
    if !step.scatter_survives(stokes, split_radiance) {
        return ScatterStepOutcome::ScatteredAndTerminated;
    }
    ScatterStepOutcome::ScatteredAndSurvived(phase_pdf_for_mis)
}

/// The Henyey-Greenstein phase function, normalized to integrate to `1.0` over the
/// full sphere (4*pi steradians).
///
/// `cos_theta` is the cosine of the angle between the SCATTERED direction and the ray's
/// ORIGINAL propagation direction (not "look back toward the source") -- so `g > 0`
/// means forward scattering, matching
/// [`crate::optics::materials::GemMaterial::scattering_g`]. `g == 0.0` reduces to the
/// isotropic constant `1 / (4*pi)`.
///
/// Not called by [`maybe_scatter_or_extinguish`]'s own estimator (point 3 of its doc:
/// [`sample_henyey_greenstein_direction`] importance-samples this exact distribution,
/// so `phase / pdf` cancels to `1.0` and is never evaluated at a real scattering event).
///
/// IS called by [`nee_contribution_hg_scatter`] (`hg_nee.rs`): NEE evaluates the phase
/// function at the LIGHT-sampled direction (not the phase-sampled one), where no such
/// cancellation applies, plus at the phase-sampled continuation's own direction for the
/// complementary MIS weight -- see that function's doc comment. Also exposed so a Tier 2
/// GPU self-test can pin `phase / pdf == 1.0` at a phase-sampled direction directly.
#[must_use]
pub(crate) fn henyey_greenstein_phase(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    // `base^1.5` as `base * sqrt(base)`, not `powf(1.5)`: the WGSL twin cannot get an
    // accurate `pow` (GPUs lower it to exp2/log2, which amplifies error with the
    // magnitude of `base`), whereas `sqrt` is near-exact everywhere.
    let base = (2.0 * g).mul_add(-cos_theta, 1.0 + g2).max(1e-6);
    let denom = base * base.sqrt();
    (1.0 - g2) / (4.0 * std::f32::consts::PI * denom)
}

/// Importance-samples a direction from the Henyey-Greenstein phase function about
/// `forward` (the ray's current propagation direction), from two independent uniform
/// `[0, 1)` randoms.
///
/// # Derivation
///
/// The marginal density in `mu = cos_theta` is `p(mu) = (1 - g^2) / (2 * (1 + g^2 -
/// 2*g*mu)^1.5)`. Inverting its CDF (under [`henyey_greenstein_phase`]'s sign
/// convention) gives, for `g != 0`, `mu = (1 + g^2 - ((1 - g^2) / (1 - g +
/// 2*g*u1))^2) / (2*g)`, with the isotropic special case `mu = 1 - 2*u1` near `g == 0`
/// (the general formula divides by `g` twice and is unstable there). `phi` is uniform
/// (no azimuthal dependence); the direction reuses [`frosted_orthonormal_basis`], the
/// same basis `cosine_weighted_hemisphere` (the frosted reference) uses,
/// for a line-for-line WGSL translation.
///
/// Because this samples exactly [`henyey_greenstein_phase`]'s own distribution,
/// `henyey_greenstein_phase(dot(result, forward), g) / pdf(result) == 1.0` for every
/// `(u1, u2, g)` -- see [`maybe_scatter_or_extinguish`] point 3.
#[must_use]
pub(crate) fn sample_henyey_greenstein_direction(u1: f32, u2: f32, g: f32, forward: Vec3) -> Vec3 {
    let cos_theta = if g.abs() < 1e-3 {
        2.0f32.mul_add(-u1, 1.0)
    } else {
        let one_minus_g2 = g.mul_add(-g, 1.0);
        let denom = (2.0 * g).mul_add(u1, 1.0 - g);
        let sq = one_minus_g2 / denom;
        sq.mul_add(-sq, g.mul_add(g, 1.0)) / (2.0 * g)
    };
    let cos_theta = cos_theta.clamp(-1.0, 1.0);
    let sin_theta = f32::mul_add(cos_theta, -cos_theta, 1.0).max(0.0).sqrt();
    let phi = 2.0 * std::f32::consts::PI * u2;
    let (sin_p, cos_p) = phi.sin_cos();
    let (t, b) = frosted_orthonormal_basis(forward);
    (t * (sin_theta * cos_p) + b * (sin_theta * sin_p) + forward * cos_theta).normalize_or_zero()
}
