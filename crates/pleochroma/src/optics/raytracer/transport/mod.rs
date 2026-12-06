//! The spectral transport loop: [`trace_spectral_ray`]/[`trace_spectral_ray_with_finish`]
//! (public entries).
//!
//! [`trace_spectral_ray_with_finish_soa`] is the same, with the `PlanesSoA32`
//! intersection arena built once by the caller instead of per sample.
//! [`trace_spectral_ray_inner`](inner::trace_spectral_ray_inner) is their shared bounce
//! loop, plus the per-bounce facet dispatch and Russian-roulette/mode-coupling
//! machinery they drive.
//!
//! [`trace_spectral_ray_inner`](inner::trace_spectral_ray_inner) builds the per-trace
//! `ExitSplitCtx` and threads it alongside `radiance`/`path_pdf` into
//! [`dispatch_bounce`](bounce::dispatch_bounce) -- see `refraction`'s "Exit-event
//! spectral splitting" doc comment for the estimator. `enable_exit_splitting` is
//! hardcoded `true` at every public entry point; only this module's `#[cfg(test)]`
//! tests exercise it as an explicit A/B parameter (see `tests::exit_splitting_tests`).
//!
//! # Production entry point
//!
//! [`trace_spectral_ray_prepared`] is the entry point every frame/pass/job loop uses: the caller
//! builds one [`PreparedMaterial`] (the zoned kernels, once) next to its `PlanesSoA32` arena and
//! traces every sample through it. [`trace_spectral_ray_with_finish_soa_geom_surface`] is the same
//! trace with a material prepared per call, for tests and one-off callers.
//!
//! The prepared entry is also the only one that can run the exit-collection estimator
//! ([`Estimator::ExitCollection`](super::Estimator), set per material with
//! [`PreparedMaterial::with_estimator`] or per process with
//! [`set_default_estimator`](super::set_default_estimator)): at each partial Fresnel event it
//! collects the transmitted leaf and follows the reflection, instead of drawing a branch. Every
//! other entry point, and the prepared one with [`Estimator::Branching`](super::Estimator) (the
//! default), is the branching estimator, bit for bit.
//!
//! [`bounce`] holds the per-bounce facet dispatch and the Russian-roulette and mode-coupling
//! machinery, and [`inner`] the shared bounce loop. This file holds the public entry points.

use super::{
    camera::{FacetFinish, HitRecord, Ray},
    environment::{EnvironmentSource, environment_supports_nee},
    intersect::build_plane_soa,
    surface::SurfaceScene,
};
use crate::{
    geometry::{plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{fluorescence::Fluorescence, materials::GemMaterial},
};
use glam::Vec3;

mod attributed;
mod bounce;
mod inner;
mod path_events;
mod prepared;
// The reference tracer. It is compiled in every build because the bounce loop hooks it.
pub mod reference;
#[cfg(test)]
mod tests;
// The reference tracer's tests; they need the `beam` feature and `--cfg beam_tests`.
#[cfg(test)]
#[cfg(all(feature = "beam", beam_tests))]
#[path = "tests/reference_tests.rs"]
mod reference_tests;
// Siblings of `tests`, declared here so the shared test index stays unchanged.
#[cfg(test)]
#[path = "tests/optics_tables_tests.rs"]
mod optics_tables_tests;
#[cfg(test)]
#[path = "tests/support.rs"]
mod test_support;
#[cfg(test)]
#[path = "tests/zoned_prepared_tests.rs"]
mod zoned_prepared_tests;

pub use attributed::{
    trace_spectral_ray_attributed_soa_geom, trace_spectral_ray_attributed_soa_geom_surface,
};
pub use path_events::{ExitEvent, PathEvents};
#[cfg(test)]
pub use prepared::trace_spectral_ray_prepared_with_direction_match;
pub use prepared::{
    PreparedMaterial, trace_spectral_ray_attributed_prepared, trace_spectral_ray_prepared,
};

// Re-exported for `scattering::try_scatter_step`, which runs its own trailing roulette draw.
pub(super) use bounce::apply_russian_roulette;

/// Builds the `N`-member wrapped hero-wavelength comb from a single `hero_rand`.
///
/// Per `GEMSTONE_RENDERING_BLUEPRINT.md`'s Algorithm 2, line 5: `wavelengths[i] = 380 +
/// fmod((lambda_hero - 380) + i*(400/N), 400)`, with `lambda_hero = 380 +
/// hero_rand*400` drawn over the full visible range (`hero_rand` in `[0, 1)`). Every
/// generated wavelength stays within `[380, 780]` and the hero always lands at index 0
/// by construction. Uses a const-generic array (`std::array::from_fn`) rather than a
/// `Vec`, so calling it from the hot per-sample path costs no heap allocation.
#[must_use]
pub fn wrapped_hero_wavelengths<const N: usize>(hero_rand: f32) -> [f32; N] {
    const SPECTRUM_SPAN: f32 = 780.0 - 380.0;
    let channel_width = SPECTRUM_SPAN / N as f32;
    let lambda_hero = hero_rand.mul_add(SPECTRUM_SPAN, 380.0);
    std::array::from_fn(|k| {
        let offset = (k as f32).mul_add(channel_width, lambda_hero - 380.0);
        380.0 + offset.rem_euclid(SPECTRUM_SPAN)
    })
}

/// Why a traced path's bounce loop stopped.
///
/// For the `bounce_cost` benchmark harness
/// (`examples/bounce_cost.rs`). Maps 1:1 onto
/// [`trace_spectral_ray_inner`](inner::trace_spectral_ray_inner)'s break/fall-through
/// sites:
/// - [`Self::Escaped`]: the ray missed every facet (or exited the polyhedron) and the
///   environment was sampled. Also recorded when a ray inside the stone finds no exit facet
///   (degenerate geometry); nothing is sampled then.
/// - [`Self::ScatterAbsorbed`]: `try_scatter_step` returned
///   `ScatterStepOutcome::ScatteredAndTerminated` -- only reachable for a material
///   with nonzero `scattering_sigma_s`; plain Beer-Lambert absorption never terminates
///   a path on its own, it only dims `stokes` until [`apply_russian_roulette`]
///   eventually kills it (recorded as [`Self::RussianRoulette`], not this variant).
/// - [`Self::RussianRoulette`]: [`apply_russian_roulette`] drew a kill.
/// - [`Self::HitCap`]: the loop ran out of iterations first (at most `max_bounces`, and never
///   more than `MAX_TRACER_BOUNCES`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathTermination {
    /// The ray missed the gemstone (or exited it) and the environment was sampled.
    ///
    /// Also recorded when a ray inside the stone finds no exit facet (degenerate geometry);
    /// nothing is sampled then.
    Escaped,
    /// A Henyey-Greenstein scattering event extinguished the path (absorbed).
    ScatterAbsorbed,
    /// Russian roulette's stochastic kill fired.
    RussianRoulette,
    /// The loop ran out of bounces (`max_bounces`) before any of the above happened.
    HitCap,
}

/// Traces a single spectral ray through the 3D gemstone polyhedron with:
/// 1. 8-Channel Stratified Hero Wavelength Spectral Sampling (HWSS)
/// 2. Full 4D Stokes-Mueller polarized wave tracking (TIR phase shift, Brewster extinction)
/// 3. Birefringent Extraordinary Ray Walk-Off & Optical Doubling
/// 4. Directional Pleochroic Beer-Lambert Absorption Tensors
///
/// # `hero_rand`
///
/// An explicit `[0, 1)` parameter rather than derived internally from `rng_seed`, so
/// callers that want it STRATIFIED across a pixel's sample sequence (every production
/// call site) compute it via `low_discrepancy_base2` + `cranley_patterson_rotate` from
/// the sample and pixel index separately -- information a single opaque `rng_seed`
/// cannot carry. Callers that don't care about stratification can pass
/// `(hash_u32(rng_seed) >> 8) as f32 / 16_777_216.0`: a hash divided by `u32::MAX` rounds the
/// top 128 values to exactly `1.0`, outside `[0, 1)`. `rng_seed` seeds every other per-bounce
/// draw (Fresnel branch, Russian roulette, birefringent split).
#[expect(
    clippy::too_many_arguments,
    reason = "the crate's public raytracing entry point: each parameter is one \
              independent input a caller supplies once per traced ray; wrapping it in \
              a context struct would only make every caller build a struct instead of \
              calling a function"
)]
#[must_use]
pub fn trace_spectral_ray(
    initial_ray: Ray,
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    max_bounces: u32,
    environment: EnvironmentSource<'_>,
    rng_seed: u32,
    hero_rand: f32,
    primary_hit_out: Option<&mut Option<HitRecord>>,
) -> Vec3 {
    // Internal o<->e mode re-coupling is always on for the public entry point; the
    // bool parameter exists only so this module's `#[cfg(test)]` tests can A/B it (see
    // `tests::mode_coupling_tests::internal_mode_coupling_changes_zircon_render`).
    // `&[]` for `facet_finishes` gives every facet the default finish, `Polished`.
    //
    // A single traced ray is not a hot per-sample batch loop, so the `PlanesSoA32`
    // arena is built fresh here -- see [`trace_spectral_ray_with_finish_soa`] for the
    // entry point a caller tracing many samples against the same `planes` should use.
    let plane_soa = build_plane_soa(planes);
    inner::trace_spectral_ray_inner(
        initial_ray,
        planes,
        &plane_soa,
        &[],
        material,
        max_bounces,
        environment,
        rng_seed,
        hero_rand,
        primary_hit_out,
        true,
        true,
        environment_supports_nee(environment),
        None,
    )
}

/// [`trace_spectral_ray`] with an explicit per-facet `finish`.
///
/// See [`FacetFinish`]'s doc comment for why this is a separate function and its
/// CPU-only status. `facet_finishes[i]` is looked up for `planes[i]`; an index with no
/// entry (a shorter slice, or `&[]`) defaults to `FacetFinish::Polished`, so `&[]` here
/// is equivalent to calling `trace_spectral_ray`.
///
/// A thin wrapper that builds the `PlanesSoA32` arena fresh and delegates to
/// [`trace_spectral_ray_with_finish_soa`] -- see that function's doc comment for the
/// entry point a caller tracing many samples against the same `planes` should use.
#[expect(
    clippy::too_many_arguments,
    reason = "see trace_spectral_ray's own reason, plus the per-facet finish slice"
)]
#[must_use]
pub fn trace_spectral_ray_with_finish(
    initial_ray: Ray,
    planes: &[GpuFacetPlane],
    facet_finishes: &[FacetFinish],
    material: &GemMaterial,
    max_bounces: u32,
    environment: EnvironmentSource<'_>,
    rng_seed: u32,
    hero_rand: f32,
    primary_hit_out: Option<&mut Option<HitRecord>>,
) -> Vec3 {
    let plane_soa = build_plane_soa(planes);
    trace_spectral_ray_with_finish_soa(
        initial_ray,
        planes,
        &plane_soa,
        facet_finishes,
        material,
        max_bounces,
        environment,
        rng_seed,
        hero_rand,
        primary_hit_out,
    )
}

/// [`trace_spectral_ray_with_finish`] with the [`crate::simd::PlanesSoA32`] arena built
/// by the CALLER and passed in, rather than rebuilt from `planes` on every call.
///
/// For a batch or frame tracing many samples against the same `planes`, build `plane_soa` once
/// with [`build_plane_soa`] outside the sample loop: rebuilding it per call is a measurable share
/// of the cost. `planes` must be the exact slice `plane_soa` was built from; this function does
/// not verify that. Results are bit-identical to [`trace_spectral_ray_with_finish`].
#[expect(
    clippy::too_many_arguments,
    reason = "see trace_spectral_ray's own reason, plus the per-facet finish slice and \
              the caller-supplied plane_soa arena alongside the planes slice it was \
              built from"
)]
#[must_use]
pub fn trace_spectral_ray_with_finish_soa(
    initial_ray: Ray,
    planes: &[GpuFacetPlane],
    plane_soa: &crate::simd::PlanesSoA32,
    facet_finishes: &[FacetFinish],
    material: &GemMaterial,
    max_bounces: u32,
    environment: EnvironmentSource<'_>,
    rng_seed: u32,
    hero_rand: f32,
    primary_hit_out: Option<&mut Option<HitRecord>>,
) -> Vec3 {
    inner::trace_spectral_ray_inner(
        initial_ray,
        planes,
        plane_soa,
        facet_finishes,
        material,
        max_bounces,
        environment,
        rng_seed,
        hero_rand,
        primary_hit_out,
        true,
        true,
        environment_supports_nee(environment),
        None,
    )
}

/// [`trace_spectral_ray`] for a stone with tools.
///
/// `geom.tools` are subtracted from the polyhedron `geom.planes` define. With no tools
/// and an empty `fluorescence` it is [`trace_spectral_ray`], bit for bit; the plane-only
/// entry points stay as they are so no caller has to change.
///
/// Builds the `PlanesSoA32` arena fresh, like [`trace_spectral_ray`]; a batch caller
/// should use [`trace_spectral_ray_with_finish_soa_geom`].
#[expect(
    clippy::too_many_arguments,
    reason = "see trace_spectral_ray's own reason"
)]
#[must_use]
pub fn trace_spectral_ray_geom(
    initial_ray: Ray,
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    fluorescence: &Fluorescence,
    max_bounces: u32,
    environment: EnvironmentSource<'_>,
    rng_seed: u32,
    hero_rand: f32,
    primary_hit_out: Option<&mut Option<HitRecord>>,
) -> Vec3 {
    let plane_soa = build_plane_soa(geom.planes);
    trace_spectral_ray_with_finish_soa_geom(
        initial_ray,
        geom,
        &plane_soa,
        &[],
        material,
        fluorescence,
        max_bounces,
        environment,
        rng_seed,
        hero_rand,
        primary_hit_out,
    )
}

/// [`trace_spectral_ray_with_finish_soa`] for a stone with tools.
///
/// `plane_soa` is built from `geom.planes` alone, since the kernel scans tools directly. A tool
/// facet `k` has finish index `planes.len() + k`, which `facet_finishes` leaves polished unless
/// it says otherwise.
///
/// An empty `fluorescence` (see [`Fluorescence::none`]) leaves the trace unchanged, with no
/// extra RNG draw. A non-empty one traces single-wavelength paths with the in-medium
/// fluorescence vertex (see `optics::fluorescence`).
#[expect(
    clippy::too_many_arguments,
    reason = "see trace_spectral_ray_with_finish_soa's own reason"
)]
#[must_use]
pub fn trace_spectral_ray_with_finish_soa_geom(
    initial_ray: Ray,
    geom: StoneGeometry<'_>,
    plane_soa: &crate::simd::PlanesSoA32,
    facet_finishes: &[FacetFinish],
    material: &GemMaterial,
    fluorescence: &Fluorescence,
    max_bounces: u32,
    environment: EnvironmentSource<'_>,
    rng_seed: u32,
    hero_rand: f32,
    primary_hit_out: Option<&mut Option<HitRecord>>,
) -> Vec3 {
    inner::trace_spectral_ray_inner_geom(
        initial_ray,
        geom.planes,
        geom.tools,
        plane_soa,
        facet_finishes,
        material,
        fluorescence,
        max_bounces,
        environment,
        rng_seed,
        hero_rand,
        primary_hit_out,
        true,
        true,
        environment_supports_nee(environment),
        None,
    )
}

/// [`trace_spectral_ray_with_finish_soa_geom`] with the surface finish of the facets and edges.
///
/// `surface` carries the per-facet [`FacetSurface`](super::surface::FacetSurface) words (parallel
/// to the planes, tool facets after them), the faceting machine and the abraded-edge setting.
/// With [`SurfaceScene::IDEAL`] this is [`trace_spectral_ray_with_finish_soa_geom`], bit for bit.
/// A ground word is also reported as a frosted facet to the readers of `facet_finishes`
/// (see [`merged_facet_finishes`](super::surface::merged_facet_finishes)); a batch caller merges
/// the list once with that function so no trace has to allocate.
#[expect(
    clippy::too_many_arguments,
    reason = "see trace_spectral_ray_with_finish_soa_geom's own reason, plus the surface scene"
)]
#[must_use]
pub fn trace_spectral_ray_with_finish_soa_geom_surface(
    initial_ray: Ray,
    geom: StoneGeometry<'_>,
    plane_soa: &crate::simd::PlanesSoA32,
    facet_finishes: &[FacetFinish],
    material: &GemMaterial,
    fluorescence: &Fluorescence,
    max_bounces: u32,
    environment: EnvironmentSource<'_>,
    rng_seed: u32,
    hero_rand: f32,
    primary_hit_out: Option<&mut Option<HitRecord>>,
    surface: SurfaceScene<'_>,
) -> Vec3 {
    // Prepares the material for this one call (a zoned material builds its kernels here); a frame
    // that traces many samples prepares once and calls [`trace_spectral_ray_prepared`] instead.
    trace_spectral_ray_prepared(
        initial_ray,
        geom,
        plane_soa,
        facet_finishes,
        &PreparedMaterial::new(material),
        fluorescence,
        max_bounces,
        environment,
        rng_seed,
        hero_rand,
        primary_hit_out,
        surface,
    )
}

/// Instrumented variant of [`trace_spectral_ray_with_finish`] for the `bounce_cost`
/// benchmark harness.
///
/// Identical computation, plus how many bounces the path took and why it stopped --
/// see [`PathTermination`]'s doc comment.
#[expect(
    clippy::too_many_arguments,
    reason = "see trace_spectral_ray's own reason, plus the per-facet finish slice and \
              the bounce_cost harness's own instrumentation"
)]
#[must_use]
pub fn trace_spectral_ray_with_finish_instrumented(
    initial_ray: Ray,
    planes: &[GpuFacetPlane],
    facet_finishes: &[FacetFinish],
    material: &GemMaterial,
    max_bounces: u32,
    environment: EnvironmentSource<'_>,
    rng_seed: u32,
    hero_rand: f32,
) -> (Vec3, u32, PathTermination) {
    let plane_soa = build_plane_soa(planes);
    let mut termination = (
        max_bounces.min(super::MAX_TRACER_BOUNCES),
        PathTermination::HitCap,
    );
    let radiance = inner::trace_spectral_ray_inner(
        initial_ray,
        planes,
        &plane_soa,
        facet_finishes,
        material,
        max_bounces,
        environment,
        rng_seed,
        hero_rand,
        None,
        true,
        true,
        environment_supports_nee(environment),
        Some(&mut termination),
    );
    (radiance, termination.0, termination.1)
}
