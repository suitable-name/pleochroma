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
//! traces every sample through it. A material that fails [`PreparedMaterial::try_new`] is
//! refused with its typed error by the caller; no public entry point prepares one by panicking.
//!
//! The prepared entry is also the only one that can run the exit-collection estimator
//! ([`Estimator::ExitCollection`](super::Estimator), set per material with
//! [`PreparedMaterial::with_estimator`] or per process with
//! [`set_default_estimator`](super::set_default_estimator)). At a polished boundary it
//! deposits the air channel and follows a crystal channel, with a proposal draw when two
//! crystal channels remain. Every other entry point, and the prepared one with
//! [`Estimator::Branching`](super::Estimator) (the default), uses the branching estimator.
//!
//! [`bounce`] holds the per-bounce facet dispatch and the Russian-roulette and mode-coupling
//! machinery, and [`inner`] the shared bounce loop. This file holds the public entry points and
//! their parameter structs, [`TraceRay`] (the per-ray inputs every entry takes) and
//! [`TraceRequest`] (the ray plus the stone of the stone-aware entries).

#[cfg(test)]
use super::surface::SurfaceScene;
use super::{
    camera::{FacetFinish, HitRecord, Ray},
    environment::{EnvironmentSource, StudioLights, environment_supports_nee},
    intersect::build_plane_soa,
};
use crate::{
    geometry::{
        plane::GpuFacetPlane,
        tool::{PreparedTools, StoneGeometry},
    },
    optics::{fluorescence::Fluorescence, materials::GemMaterial},
};
use glam::Vec3;
#[cfg(all(feature = "gpu", test))]
pub(crate) use inner::nearest_facing_plane_exit;
pub(super) use inner::shading_normal_for_hit;
use inner::{PlainOutputs, TraceSwitches};

mod attributed;
mod bounce;
mod inner;
mod path_events;
mod prepared;
// The reference tracer. It is compiled in every build because the bounce loop hooks it.
pub mod reference;
#[cfg(test)]
mod tests;
// The reference tracer's tests.
#[cfg(test)]
mod reference_tests;
// Siblings of `tests`, declared here so the shared test index stays unchanged.
#[cfg(test)]
mod optics_tables_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod zoned_prepared_tests;

pub use attributed::{
    trace_spectral_ray_attributed_soa_geom, trace_spectral_ray_attributed_soa_geom_surface,
};
pub use path_events::{ExitEvent, PathEvents, StoneStay};
#[cfg(test)]
pub use prepared::trace_spectral_ray_prepared_with_direction_match;
pub use prepared::{
    PreparedMaterial, PreparedMaterialError, PreparedTrace, PreparedTraceError,
    trace_spectral_ray_attributed_prepared, trace_spectral_ray_prepared,
    trace_spectral_ray_prepared_instrumented, trace_spectral_ray_prepared_reported,
};
pub(crate) use prepared::{
    trace_spectral_ray_attributed_frame_counted, trace_spectral_ray_frame_counted,
};

// Re-exported for `scattering::try_scatter_step`, which runs its own trailing roulette draw.
pub(super) use bounce::apply_russian_roulette;
#[cfg(test)]
pub(super) use bounce::apply_russian_roulette_draw;

/// The per-ray inputs of a trace: the camera ray, the bounce limit, the light and the sample's
/// two random draws.
///
/// The parameter struct of every entry point of this module, the one the plane-only entries
/// take directly and the one [`TraceRequest`] carries for the stone-aware ones.
///
/// `hero_rand` is an explicit `[0, 1)` value rather than derived internally from `rng_seed`, so
/// callers that want it STRATIFIED across a pixel's sample sequence (every production call site)
/// compute it via `low_discrepancy_base2` + `cranley_patterson_rotate` from the sample and pixel
/// index separately -- information a single opaque `rng_seed` cannot carry. Callers that don't
/// care about stratification can pass `(hash_u32(rng_seed) >> 8) as f32 / 16_777_216.0`: a hash
/// divided by `u32::MAX` rounds the top 128 values to exactly `1.0`, outside `[0, 1)`.
/// `rng_seed` seeds every other per-bounce draw (Fresnel branch, Russian roulette, birefringent
/// split).
#[derive(Clone, Copy)]
pub struct TraceRay<'a> {
    /// The ray the trace starts from.
    pub initial_ray: Ray,
    /// The bounce limit; the loop stops at it, and never past `MAX_TRACER_BOUNCES`.
    pub max_bounces: u32,
    /// The light the escaping paths see.
    pub environment: EnvironmentSource<'a>,
    /// Seeds every per-bounce draw.
    pub rng_seed: u32,
    /// The hero-wavelength draw in `[0, 1)`.
    pub hero_rand: f32,
}

/// The inputs of one trace through a stone: the [`TraceRay`] and the stone it traverses.
///
/// The parameter struct of the stone-aware entry points
/// ([`trace_spectral_ray_with_finish_soa_geom`], [`trace_spectral_ray_prepared`], the attributed
/// and reference twins).
///
/// `plane_soa` is the [`crate::simd::PlanesSoA32`] arena built from `geom.planes` alone, since
/// the kernel scans tools directly; `geom.planes` must be the exact slice it was built from, and
/// this is not verified. A tool facet `k` has finish index `planes.len() + k`, which
/// `facet_finishes` leaves polished unless it says otherwise. An empty `fluorescence` (see
/// [`Fluorescence::none`]) leaves the trace unchanged, with no extra RNG draw. A non-empty one
/// traces single-wavelength paths with the in-medium fluorescence vertex (see
/// `optics::fluorescence`).
#[derive(Clone, Copy)]
pub struct TraceRequest<'a> {
    /// The per-ray inputs.
    pub ray: TraceRay<'a>,
    /// The planes and tools that bound the stone.
    pub geom: StoneGeometry<'a>,
    /// The intersection arena built from `geom.planes`.
    pub plane_soa: &'a crate::simd::PlanesSoA32,
    /// The tools of `geom.tools`, prepared once per frame beside `plane_soa`.
    pub prepared_tools: &'a PreparedTools,
    /// The per-facet finish; an index with no entry is `FacetFinish::Polished`.
    pub facet_finishes: &'a [FacetFinish],
    /// The fluorescent emitters beside the material.
    pub fluorescence: &'a Fluorescence,
    /// The studio lights of the frame, built once with
    /// [`EnvironmentSource::studio_lights`]. `None` builds them once for this trace; lights that
    /// are not for `ray.environment` are ignored (the trace builds its own, so the radiance
    /// never depends on them).
    pub studio_lights: Option<&'a StudioLights>,
}

impl<'a> TraceRequest<'a> {
    /// The request with the frame's studio lights attached.
    #[must_use]
    pub const fn with_studio_lights(mut self, lights: Option<&'a StudioLights>) -> Self {
        self.studio_lights = lights;
        self
    }

    /// A request without fluorescence ([`Fluorescence::none`]) and without carried studio
    /// lights.
    ///
    /// `prepared_tools` is [`PreparedTools::new`] of `geom.tools`, built once per frame, or
    /// [`PreparedTools::none`] for a stone without tools; it is not verified against
    /// `geom.tools`.
    #[must_use]
    pub fn new(
        ray: TraceRay<'a>,
        geom: StoneGeometry<'a>,
        plane_soa: &'a crate::simd::PlanesSoA32,
        prepared_tools: &'a PreparedTools,
        facet_finishes: &'a [FacetFinish],
    ) -> Self {
        debug_assert_eq!(
            geom.tools.len(),
            prepared_tools.len(),
            "the prepared tools are those of the geometry"
        );
        Self {
            ray,
            geom,
            plane_soa,
            prepared_tools,
            facet_finishes,
            fluorescence: Fluorescence::none(),
            studio_lights: None,
        }
    }
}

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
///   environment was sampled.
/// - [`Self::NoExit`]: a ray inside the stone found no surface to leave through (degenerate
///   geometry); nothing is sampled.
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
    Escaped,
    /// A ray inside the stone found no surface to leave through (degenerate geometry). No
    /// radiance is deposited and the path did not escape.
    NoExit,
    /// A Henyey-Greenstein scattering event extinguished the path (absorbed).
    ScatterAbsorbed,
    /// Russian roulette's stochastic kill fired.
    RussianRoulette,
    /// The loop ran out of bounces (`max_bounces`) before any of the above happened.
    HitCap,
}

/// The public entry point uses branching, enables exit splitting and enables next-event
/// estimation where the environment supports it. The legacy rough-facet relabel switch is on.
fn production_switches(environment: EnvironmentSource<'_>) -> TraceSwitches {
    TraceSwitches::branching(true, true, environment_supports_nee(environment))
}

/// Traces a single spectral ray through the 3D gemstone polyhedron with:
/// 1. 8-Channel Stratified Hero Wavelength Spectral Sampling (HWSS)
/// 2. Full 4D Stokes-Mueller polarized wave tracking (TIR phase shift, Brewster extinction)
/// 3. Birefringent Extraordinary Ray Walk-Off & Optical Doubling
/// 4. Directional Pleochroic Beer-Lambert Absorption Tensors
///
/// The ray, bounce limit, light and random draws are the [`TraceRay`]; see its doc comment for
/// `hero_rand` and `rng_seed`.
///
/// The unprepared trace entry points require a material accepted by
/// [`PreparedMaterial::validate_for_transport`]. For user-supplied materials,
/// [`PreparedMaterial::try_new`] validates and prepares once before tracing via
/// [`trace_spectral_ray_prepared`].
#[must_use]
pub fn trace_spectral_ray(
    ray: TraceRay<'_>,
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    primary_hit_out: Option<&mut Option<HitRecord>>,
) -> Vec3 {
    // `&[]` for `facet_finishes` makes every facet polished. The boundary
    // solve supplies the outgoing mode directly, including internal conversion.
    //
    // A single traced ray is not a hot per-sample batch loop, so the `PlanesSoA32`
    // arena is built fresh here -- see [`trace_spectral_ray_with_finish_soa`] for the
    // entry point a caller tracing many samples against the same `planes` should use.
    let plane_soa = build_plane_soa(planes);
    inner::trace_spectral_ray_inner(
        TraceRequest::new(
            ray,
            StoneGeometry::planes_only(planes),
            &plane_soa,
            PreparedTools::none(),
            &[],
        ),
        material,
        production_switches(ray.environment),
        (primary_hit_out, None),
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
#[must_use]
pub fn trace_spectral_ray_with_finish(
    ray: TraceRay<'_>,
    planes: &[GpuFacetPlane],
    facet_finishes: &[FacetFinish],
    material: &GemMaterial,
    primary_hit_out: Option<&mut Option<HitRecord>>,
) -> Vec3 {
    let plane_soa = build_plane_soa(planes);
    trace_spectral_ray_with_finish_soa(
        ray,
        planes,
        &plane_soa,
        facet_finishes,
        material,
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
#[must_use]
pub fn trace_spectral_ray_with_finish_soa(
    ray: TraceRay<'_>,
    planes: &[GpuFacetPlane],
    plane_soa: &crate::simd::PlanesSoA32,
    facet_finishes: &[FacetFinish],
    material: &GemMaterial,
    primary_hit_out: Option<&mut Option<HitRecord>>,
) -> Vec3 {
    inner::trace_spectral_ray_inner(
        TraceRequest::new(
            ray,
            StoneGeometry::planes_only(planes),
            plane_soa,
            PreparedTools::none(),
            facet_finishes,
        ),
        material,
        production_switches(ray.environment),
        (primary_hit_out, None),
    )
}

/// [`trace_spectral_ray`] for a stone with tools.
///
/// `geom.tools` are subtracted from the polyhedron `geom.planes` define. With no tools
/// and an empty `fluorescence` it is [`trace_spectral_ray`], bit for bit; the plane-only
/// entry points stay as they are so no caller has to change.
///
/// Builds the `PlanesSoA32` arena and the [`PreparedTools`] fresh, like [`trace_spectral_ray`];
/// a batch caller should use [`trace_spectral_ray_with_finish_soa_geom`].
#[must_use]
pub fn trace_spectral_ray_geom(
    ray: TraceRay<'_>,
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    fluorescence: &Fluorescence,
    primary_hit_out: Option<&mut Option<HitRecord>>,
) -> Vec3 {
    let plane_soa = build_plane_soa(geom.planes);
    let prepared_tools = PreparedTools::new(geom.tools);
    trace_spectral_ray_with_finish_soa_geom(
        TraceRequest {
            fluorescence,
            ..TraceRequest::new(ray, geom, &plane_soa, &prepared_tools, &[])
        },
        material,
        primary_hit_out,
    )
}

/// [`trace_spectral_ray_with_finish_soa`] for a stone with tools.
///
/// `request.plane_soa` is built from `request.geom.planes` alone, since the kernel scans tools
/// directly. A tool facet `k` has finish index `planes.len() + k`, which
/// `request.facet_finishes` leaves polished unless it says otherwise.
///
/// An empty `request.fluorescence` (see [`Fluorescence::none`]) leaves the trace unchanged, with
/// no extra RNG draw. A non-empty one traces single-wavelength paths with the in-medium
/// fluorescence vertex (see `optics::fluorescence`).
#[must_use]
pub fn trace_spectral_ray_with_finish_soa_geom(
    request: TraceRequest<'_>,
    material: &GemMaterial,
    primary_hit_out: Option<&mut Option<HitRecord>>,
) -> Vec3 {
    inner::trace_spectral_ray_inner(
        request,
        material,
        production_switches(request.ray.environment),
        (primary_hit_out, None),
    )
}

/// [`trace_spectral_ray_with_finish_soa_geom`] that also returns the path's failed field solves.
///
/// The radiance is that function's bit for bit.
#[must_use]
pub fn trace_spectral_ray_with_finish_soa_geom_reported(
    request: TraceRequest<'_>,
    material: &GemMaterial,
    primary_hit_out: Option<&mut Option<HitRecord>>,
) -> (Vec3, super::FieldSolveFailures) {
    inner::trace_spectral_ray_inner_counted(
        request,
        material,
        production_switches(request.ray.environment),
        (primary_hit_out, None),
    )
}

/// [`trace_spectral_ray_with_finish_soa_geom`] with the surface finish of the facets and edges.
///
/// `surface` carries the per-facet [`FacetSurface`](super::surface::FacetSurface) words (parallel
/// to the planes, tool facets after them), the faceting machine and the abraded-edge setting.
/// With [`SurfaceScene::IDEAL`] this is [`trace_spectral_ray_with_finish_soa_geom`], bit for bit.
/// The scalar call resolves legacy finishes and structured words together. A ground word is
/// reported as frosted to coarse consumers.
///
/// Test builds only: production callers prepare the material once with
/// [`PreparedMaterial::try_new`] and call [`trace_spectral_ray_prepared`], reporting a refused
/// material to their own caller.
///
/// # Panics
///
/// Panics if the material fails [`PreparedMaterial::validate_for_transport`].
#[cfg(test)]
#[must_use]
pub(crate) fn trace_spectral_ray_with_finish_soa_geom_surface(
    request: TraceRequest<'_>,
    material: &GemMaterial,
    primary_hit_out: Option<&mut Option<HitRecord>>,
    surface: SurfaceScene<'_>,
) -> Vec3 {
    // Prepares the material for this one call (a zoned material builds its kernels here); a frame
    // that traces many samples prepares once and calls [`trace_spectral_ray_prepared`] instead.
    trace_spectral_ray_prepared(
        request,
        &PreparedMaterial::try_new(material).expect("the test material must prepare"),
        primary_hit_out,
        surface,
    )
}

/// Instrumented variant of [`trace_spectral_ray_with_finish`] for the `bounce_cost`
/// benchmark harness.
///
/// Identical computation, plus how many bounces the path took and why it stopped --
/// see [`PathTermination`]'s doc comment.
#[must_use]
pub fn trace_spectral_ray_with_finish_instrumented(
    ray: TraceRay<'_>,
    planes: &[GpuFacetPlane],
    facet_finishes: &[FacetFinish],
    material: &GemMaterial,
) -> (Vec3, u32, PathTermination) {
    let plane_soa = build_plane_soa(planes);
    let mut termination = (
        ray.max_bounces.min(super::MAX_TRACER_BOUNCES),
        PathTermination::HitCap,
    );
    let outputs: PlainOutputs<'_, '_> = (None, Some(&mut termination));
    let radiance = inner::trace_spectral_ray_inner(
        TraceRequest::new(
            ray,
            StoneGeometry::planes_only(planes),
            &plane_soa,
            PreparedTools::none(),
            facet_finishes,
        ),
        material,
        production_switches(ray.environment),
        outputs,
    );
    (radiance, termination.0, termination.1)
}
