//! The shared bounce loop every public entry point delegates to.
//!
//! [`trace_spectral_ray_inner`], plus its own small per-bounce helpers (primary-hit
//! capture, facet finish lookup, interior-segment absorption, and the per-sample ray
//! context builders).

use super::{
    PathTermination, TraceRequest,
    path_events::PathEvents,
    reference::{KeptFn, ReferenceSample},
};

use super::super::{
    FieldSolveFailures, NUM_CHANNELS,
    absorption::apply_segment_absorption_solved,
    camera::{FacetFinish, HitRecord, Ray},
    environment::{EnvironmentSource, StudioLights, environment_supports_nee},
    estimator::Estimator,
    intersect::{restart_before_crossed_facet, shading_normal_near_edge},
    refraction::{
        DirectionMatch, RayMaterialContext, RayWavelengthCache, SolvedHeroMode,
        build_ray_wavelength_cache, build_ray_wavelength_cache_prepared,
        build_ray_wavelength_cache_tabled,
    },
    surface::{PreparedSurface, SurfaceScene},
    zoned::PreparedZoneSource,
};
use crate::{
    geometry::{plane::GpuFacetPlane, tool::PreparedTools},
    optics::{
        fluorescence::Fluorescence, materials::GemMaterial, polarization::StokesVector,
        tables::OpticsTableSet,
    },
};
use glam::Vec3;
use std::sync::Arc;

mod bounce_body;
#[cfg(all(feature = "gpu", test))]
pub use bounce_body::nearest_facing_plane_exit;
use bounce_body::{trace_spectral_ray_core, trace_spectral_ray_core_reference};

/// Records the primary ray's first hit for the denoiser's guide buffers. Only bounce 0 writes:
/// there `current_ray` is still the camera ray, and the path is driven by the hero channel, so
/// the slot receives the hero's own first hit.
///
/// A stone seen in a Tray Reflection is reached only after a floor bounce, so it has no bounce-0
/// hit. Its pixel keeps no primary hit (facet id -1 in the guide buffers) and the denoiser passes
/// it through unfiltered. This is a documented approximation (`docs/physics.md` section 9).
fn capture_primary_hit(
    primary_hit_out: &mut Option<&mut Option<HitRecord>>,
    bounce: u32,
    hit: Option<HitRecord>,
) {
    if bounce == 0
        && let Some(slot) = primary_hit_out.as_deref_mut()
    {
        *slot = hit;
    }
}

/// The facet's finish, with `Polished` for any index `facet_finishes` doesn't cover.
fn facet_finish_for(facet_finishes: &[FacetFinish], facet_idx: usize) -> FacetFinish {
    facet_finishes.get(facet_idx).copied().unwrap_or_default()
}

/// Edge-rounded shading normal for a hit on a (possibly concave) stone.
///
/// A convex stone returns [`shading_normal_near_edge`] unchanged, so a planar result is
/// bit-identical. With tools, rounding is skipped for a hit on a tool surface, and for a plane
/// hit within `rounding_radius` of a tool: `shading_normal_near_edge` blends toward the nearest
/// *plane* normal, the wrong neighbour there. The tool-proximity test probes four in-plane
/// points one radius away. That is exact when a tool crosses the facet, and cheap since tools
/// are few.
pub(in super::super) fn shading_normal_for_hit(
    (planes, tools): (&[GpuFacetPlane], &PreparedTools),
    hit_point: Vec3,
    hit_facet_idx: usize,
    hit_normal: Vec3,
    rounding_radius: f32,
    travel: Vec3,
) -> Vec3 {
    if tools.is_empty() || rounding_radius.is_nan() || rounding_radius <= 0.0 {
        return shading_normal_near_edge(
            planes,
            hit_point,
            hit_facet_idx,
            hit_normal,
            rounding_radius,
            travel,
        );
    }
    if hit_facet_idx >= planes.len() {
        return hit_normal;
    }
    let (u, v) = crate::optics::raytracer::scattering::frosted_orthonormal_basis(hit_normal);
    let near_tool = [u, -u, v, -v].into_iter().any(|dir| {
        let probe = hit_point + dir * rounding_radius;
        tools.as_slice().iter().any(|tool| tool.contains(probe))
    });
    if near_tool {
        return hit_normal;
    }
    shading_normal_near_edge(
        planes,
        hit_point,
        hit_facet_idx,
        hit_normal,
        rounding_radius,
        travel,
    )
}

/// `true` when `p` is in the stone's material: inside every plane and outside every tool.
#[cfg(debug_assertions)]
fn point_in_material(planes: &[GpuFacetPlane], tools: &PreparedTools, p: Vec3) -> bool {
    planes
        .iter()
        .all(|pl| Vec3::from_array(pl.normal).dot(p) + pl.d <= 0.0)
        && !tools.as_slice().iter().any(|tool| tool.contains(p))
}

/// Debug check of the `inside_gem` state against the geometry (concave stones only).
///
/// Every boundary of the material is a crossing, so the point just before the next hit lies in
/// the material exactly when `inside_gem`. A probe within a few `1e-4` of another surface can
/// classify either way, so the check fires only when two probes straddling the `1e-4` hit
/// offset agree with each other.
///
/// `inside_gem` is the side the intersection reports (`intersect_stone_soa_side`), and the
/// classification shares no code with the intersection. The toggle alone is not enough on a
/// concave stone: a `1e-4` restart can step over a second surface (a tool's rim on a facet),
/// and the toggle would then name the wrong medium for the rest of the stretch.
#[cfg(debug_assertions)]
fn debug_assert_inside_gem_matches_geometry(
    (planes, tools): (&[GpuFacetPlane], &PreparedTools),
    ray: Ray,
    t: f32,
    inside_gem: bool,
) {
    if tools.is_empty() || t < 1e-3 {
        return;
    }
    let a = point_in_material(planes, tools, ray.origin + ray.dir * (t - 1e-4));
    let b = point_in_material(planes, tools, ray.origin + ray.dir * (t - 2e-4));
    debug_assert!(
        a != b || a == inside_gem,
        "inside_gem = {inside_gem} disagrees with the point classification {a} at t = {t}"
    );
}

/// Interior-side handling of one facet hit: flips the geometric normal to face the interior
/// ray, then applies the segment's Beer-Lambert absorption. A no-op outside the gem.
///
/// A scattering material's extinction for the segment is already applied by `try_scatter_step`,
/// so absorption is applied here only for a non-scattering material.
///
/// `ray_ctx` bundles the material context and wavelength cache, to stay within clippy's
/// argument limit.
///
/// `k_hat` is the WAVE NORMAL `k`, not the Poynting direction: the assigned-mode E-field of the
/// absorption derives from `k`, while the segment length stays geometric. See the `refraction`
/// module docs.
///
/// `segment` is the ray the path travelled (origin and direction, model units) and its length
/// `hit_t`. Only a zoned material reads the ray, since its absorption depends on where the
/// segment lies (`absorption::apply_segment_absorption_solved`).
///
/// `is_extraordinary` is the eigenmode assigned at the path's latest air->crystal entry (see
/// `absorption::channel_absorption_alphas_solved`).
///
/// `mode` carries `k_hat`, `is_extraordinary` and the hero mode the path already solved for
/// them (`PathState::hero_mode`), which the absorption reads instead of solving it again.
fn apply_interior_segment(
    ray_ctx: (&RayMaterialContext, &RayWavelengthCache),
    mode: (Vec3, bool, Option<&SolvedHeroMode>),
    segment: (Ray, f32),
    inside_gem: bool,
    normal: &mut Vec3,
    stokes: &mut [StokesVector; NUM_CHANNELS],
) {
    let (ctx, cache) = ray_ctx;
    if !inside_gem {
        return;
    }
    *normal = -*normal;
    if !ctx.material.scatters() {
        apply_segment_absorption_solved(ctx, cache, mode, segment, stokes);
    }
}

/// Builds the per-sample [`RayMaterialContext`].
pub(super) fn build_ray_material_context(
    material: &GemMaterial,
    lambdas: [f32; NUM_CHANNELS],
    hero_idx: usize,
    enable_internal_mode_coupling: bool,
) -> RayMaterialContext<'_> {
    // Per-material optical c-axis for anisotropic birefringence.
    let c_axis = material.c_axis;
    let is_anisotropic = crate::renderer::buffers::is_anisotropic(material);
    RayMaterialContext {
        material,
        lambdas,
        hero_idx,
        c_axis,
        is_anisotropic,
        enable_internal_mode_coupling,
    }
}

/// Bundles [`build_ray_material_context`] and [`build_ray_wavelength_cache_prepared`] into one
/// call -- see [`RayWavelengthCache`]'s doc comment for what it caches. `zone_kernels` is the
/// frame's shared zone kernels (`None` for an unprepared trace, which builds its own). `tables` is
/// the render's optics lookup tables (`None`, the default, keeps every site on its closed form).
pub(super) fn build_ray_context<'m>(
    material: &'m GemMaterial,
    lambdas: [f32; NUM_CHANNELS],
    hero_idx: usize,
    enable_internal_mode_coupling: bool,
    zone_kernels: Option<&PreparedZoneSource<'_>>,
    tables: Option<&Arc<OpticsTableSet>>,
) -> (RayMaterialContext<'m>, RayWavelengthCache) {
    let mat_ctx =
        build_ray_material_context(material, lambdas, hero_idx, enable_internal_mode_coupling);
    let wavelength_cache = match (zone_kernels, tables) {
        (None, None) => build_ray_wavelength_cache(&mat_ctx),
        (kernels, None) => build_ray_wavelength_cache_prepared(&mat_ctx, kernels),
        (kernels, tables) => build_ray_wavelength_cache_tabled(&mat_ctx, kernels, tables),
    };
    (mat_ctx, wavelength_cache)
}

/// Records why/where the bounce loop stopped into the caller's `termination_out` slot;
/// a no-op if it is `None`.
fn record_termination(
    termination_out: &mut Option<&mut (u32, PathTermination)>,
    bounce: u32,
    reason: PathTermination,
) {
    if let Some(out) = termination_out.as_deref_mut() {
        *out = (bounce, reason);
    }
}

/// The optional primary-hit and termination outputs of a trace.
pub(super) type PlainOutputs<'a, 'b> = (
    Option<&'a mut Option<HitRecord>>,
    Option<&'b mut (u32, PathTermination)>,
);

/// All optional outputs of a trace: primary hit, termination and the attribution recorder.
pub(in crate::optics::raytracer) type TraceOutputs<'a, 'b, 'c> = (
    Option<&'a mut Option<HitRecord>>,
    Option<&'b mut (u32, PathTermination)>,
    Option<&'c mut PathEvents>,
);

/// The surface scene and the prepared material's tables of one trace: what
/// [`trace_spectral_ray_inner_geom_events_surface_prepared`] reads beside the request.
///
/// `surface` is the finish of the facets and edges, `zone_kernels` the prepared material's shared
/// zone kernels (`None` builds them for this one trace, or the material has no zones) and
/// `tables` the render's optics lookup tables (`None` keeps every site on its closed form).
#[derive(Clone, Copy)]
pub(in crate::optics::raytracer) struct TraceExtras<'a> {
    /// The surface finish; [`SurfaceScene::IDEAL`] leaves the trace as it was without it.
    pub(in crate::optics::raytracer) surface: SurfaceScene<'a>,
    /// The frame's shared zone kernels.
    pub(in crate::optics::raytracer) zone_kernels: Option<&'a PreparedZoneSource<'a>>,
    /// The render's optics lookup tables.
    pub(in crate::optics::raytracer) tables: Option<&'a Arc<OpticsTableSet>>,
}

impl TraceExtras<'static> {
    /// An ideal surface, no shared zone kernels and no tables.
    pub(in crate::optics::raytracer) const IDEAL: Self = Self {
        surface: SurfaceScene::IDEAL,
        zone_kernels: None,
        tables: None,
    };
}

/// The shared body of the plane-only entry points, of the unprepared stone entry points and of
/// the A/B sweeps of `transport::tests`. See [`super::trace_spectral_ray`] for the parameters.
///
/// `request.plane_soa` is the [`crate::simd::PlanesSoA32`] arena that `intersect_polyhedron_soa`
/// scans, built once by the caller from `request.geom.planes`, which is still needed since
/// `shading_normal_near_edge` reads the per-facet plane records.
///
/// `switches` come from [`TraceSwitches::branching`]: the public entry points fix them (internal
/// mode coupling and exit splitting on, next-event estimation when the environment supports it),
/// and only the tests vary them. `outputs` is the primary-hit slot and the termination slot.
///
/// `pub(super)`: called by every public entry point in `transport::mod`, and by the A/B sweeps of
/// `transport::tests`.
#[inline]
pub(super) fn trace_spectral_ray_inner(
    request: TraceRequest<'_>,
    material: &GemMaterial,
    switches: TraceSwitches,
    outputs: PlainOutputs<'_, '_>,
) -> Vec3 {
    trace_spectral_ray_inner_counted(request, material, switches, outputs).0
}

/// [`trace_spectral_ray_inner`] that also returns the path's failed field solves.
#[inline]
pub(super) fn trace_spectral_ray_inner_counted(
    request: TraceRequest<'_>,
    material: &GemMaterial,
    switches: TraceSwitches,
    outputs: PlainOutputs<'_, '_>,
) -> (Vec3, FieldSolveFailures) {
    let (primary_hit_out, termination_out) = outputs;
    let outputs = (primary_hit_out, termination_out, None);
    if switches.estimator == Estimator::ExitCollection {
        let surface = prepare_trace_surface(request, TraceExtras::IDEAL.surface);
        return trace_counted_with_resolved_finishes(
            request,
            material,
            switches,
            TraceExtras::IDEAL,
            &surface,
            outputs,
        );
    }
    // With no structured surface and branching selected, only the struck facet's
    // legacy entry is needed. There is no scene-wide eligibility decision to make.
    let scene = trace_scene(
        request,
        material,
        TraceExtras::IDEAL,
        request.facet_finishes,
        false,
    );
    let ray = request.ray;
    trace_spectral_ray_core(
        &scene,
        ray.initial_ray,
        ray.rng_seed,
        ray.hero_rand,
        switches,
        outputs,
    )
}

/// [`trace_spectral_ray_inner`] with the surface finish, the prepared material's shared zone
/// kernels and the render's optics tables in `extras`, and the attribution recorder in
/// `outputs.2`. With [`TraceExtras::IDEAL`] and no recorder it is the function above, bit for
/// bit; the recorder is only ever written by the bounce loop's hooks, never read.
///
/// With `extras.zone_kernels` `None` the kernels of a zoned material are built for this one
/// trace. With `Some` they must come from `material`'s own zoning. The radiance is bit-identical
/// either way. With `extras.tables` `None` no table is read.
///
/// `switches.estimator` requests the exit-collection estimator
/// ([`Estimator::ExitCollection`](crate::optics::raytracer::Estimator)); the default is the
/// branching estimator. The request is honoured only without next-event estimation and
/// fluorescence, over an ideal surface, without a Tray Reflection (`environment.tray_mirror()`
/// is `None`) and for a stone without tools. The GPU declines the same scenes, so a hybrid frame
/// never mixes estimators.
#[inline]
pub(in crate::optics::raytracer) fn trace_spectral_ray_inner_geom_events_surface_prepared(
    request: TraceRequest<'_>,
    material: &GemMaterial,
    switches: TraceSwitches,
    extras: TraceExtras<'_>,
    outputs: TraceOutputs<'_, '_, '_>,
) -> Vec3 {
    let surface = prepare_trace_surface(request, extras.surface);
    trace_with_resolved_finishes(request, material, switches, extras, &surface, outputs)
}

pub(super) fn prepare_trace_surface<'a, 's>(
    request: TraceRequest<'a>,
    surface: SurfaceScene<'s>,
) -> PreparedSurface<'a, 's> {
    let count = request
        .geom
        .planes
        .len()
        .saturating_add(request.geom.tools.len());
    PreparedSurface::new(request.facet_finishes, surface, count)
}

/// Traces with the frame's canonical finishes, without merging them per ray.
#[inline]
pub(super) fn trace_with_resolved_finishes(
    request: TraceRequest<'_>,
    material: &GemMaterial,
    switches: TraceSwitches,
    extras: TraceExtras<'_>,
    surface: &PreparedSurface<'_, '_>,
    outputs: TraceOutputs<'_, '_, '_>,
) -> Vec3 {
    trace_counted_with_resolved_finishes(request, material, switches, extras, surface, outputs).0
}

/// [`trace_with_resolved_finishes`] that also returns the path's failed field solves.
#[inline]
pub(super) fn trace_counted_with_resolved_finishes(
    request: TraceRequest<'_>,
    material: &GemMaterial,
    switches: TraceSwitches,
    extras: TraceExtras<'_>,
    surface: &PreparedSurface<'_, '_>,
    outputs: TraceOutputs<'_, '_, '_>,
) -> (Vec3, FieldSolveFailures) {
    let ray = request.ray;
    let scene = trace_scene(
        request,
        material,
        TraceExtras {
            surface: surface.surface(),
            ..extras
        },
        surface.finishes(),
        surface.is_ideal(),
    );
    trace_spectral_ray_core(
        &scene,
        ray.initial_ray,
        ray.rng_seed,
        ray.hero_rand,
        switches,
        outputs,
    )
}

/// The reference tracer's shared body: the production switches, except `direction_match = Exact`
/// and `exit_splitting = false`, with the signature accumulator and the `kept` zeroing on.
/// `extras` holds the surface scene, the prepared material's zone kernels and the render's optics
/// tables, and `outputs` is the primary-hit slot and the `kept` callback. See
/// [`super::reference::trace_spectral_ray_reference_prepared`].
///
/// The zone kernels are the prepared material's, as in the production prepared entry. No
/// production entry point reaches this function.
#[inline]
pub(super) fn trace_spectral_ray_reference_inner(
    request: TraceRequest<'_>,
    material: &GemMaterial,
    extras: TraceExtras<'_>,
    surface: &PreparedSurface<'_, '_>,
    outputs: (Option<&mut Option<HitRecord>>, Option<&KeptFn<'_>>),
) -> ReferenceSample {
    let ray = request.ray;
    let scene = trace_scene(
        request,
        material,
        TraceExtras {
            surface: surface.surface(),
            ..extras
        },
        surface.finishes(),
        surface.is_ideal(),
    );
    let switches = TraceSwitches::branching(true, false, environment_supports_nee(ray.environment))
        .with_direction_match(DirectionMatch::Exact);
    trace_spectral_ray_core_reference(
        &scene,
        ray.initial_ray,
        ray.rng_seed,
        ray.hero_rand,
        switches,
        outputs,
    )
}

const fn trace_scene<'a>(
    request: TraceRequest<'a>,
    material: &'a GemMaterial,
    extras: TraceExtras<'a>,
    facet_finishes: &'a [FacetFinish],
    ideal_surface: bool,
) -> TraceScene<'a> {
    TraceScene {
        planes: request.geom.planes,
        tools: request.prepared_tools,
        plane_soa: request.plane_soa,
        facet_finishes,
        material,
        fluorescence: request.fluorescence,
        max_bounces: request.ray.max_bounces,
        environment: request.ray.environment,
        surface_glare: request.ray.environment.surface_glare(),
        surface: extras.surface,
        ideal_surface,
        zone_kernels: extras.zone_kernels,
        tables: extras.tables,
        studio_lights: request.studio_lights,
    }
}

/// The per-trace inputs of one traced ray, bundled to keep the loop's argument count down.
/// `surface_glare` is read from the environment (`EnvironmentSource::surface_glare`).
#[derive(Clone, Copy)]
struct TraceScene<'a> {
    planes: &'a [GpuFacetPlane],
    /// Convex volumes subtracted from the polyhedron, prepared once per frame; empty for a
    /// planar stone.
    tools: &'a PreparedTools,
    plane_soa: &'a crate::simd::PlanesSoA32,
    facet_finishes: &'a [FacetFinish],
    material: &'a GemMaterial,
    /// Fluorescent emitters beside the material; empty (the usual case) leaves the
    /// whole trace exactly as it was without the field.
    fluorescence: &'a Fluorescence,
    max_bounces: u32,
    environment: EnvironmentSource<'a>,
    surface_glare: f32,
    /// The surface finish of the facets and edges; [`SurfaceScene::IDEAL`] (the usual case)
    /// leaves the whole trace exactly as it was without the field.
    surface: SurfaceScene<'a>,
    ideal_surface: bool,
    /// The frame's shared zone kernels, built once by `PreparedMaterial`; `None` builds them
    /// per trace (unprepared callers) or means the material has no zones.
    zone_kernels: Option<&'a PreparedZoneSource<'a>>,
    /// The render's optics lookup tables (`optics::tables`); `None` (the usual case) leaves the
    /// whole trace exactly as it was without the field.
    tables: Option<&'a Arc<OpticsTableSet>>,
    /// The frame's studio lights (rig and head-shadow pair); `None` builds them per trace. Used
    /// only when they are for `environment` (`StudioLights::is_for`).
    studio_lights: Option<&'a StudioLights>,
}

/// The A/B switches of the bounce loop. The public entry points hardcode every one
/// (`nee` follows the environment kind); only this module's tests vary them.
#[derive(Clone, Copy)]
pub(in crate::optics::raytracer) struct TraceSwitches {
    internal_mode_coupling: bool,
    exit_splitting: bool,
    nee: bool,
    /// The dispersive-event match rule; the default (the cosine test) everywhere except the
    /// reference tracer, which sets `Exact`.
    direction_match: DirectionMatch,
    /// The estimator asked for. The bounce loop honours [`Estimator::ExitCollection`] only
    /// without next-event estimation and fluorescence, over an ideal surface, with exit
    /// splitting on, without a Tray Reflection and for a stone without tools;
    /// [`Estimator::Branching`] everywhere but the prepared production entry.
    estimator: Estimator,
}

impl TraceSwitches {
    /// The switches of a branching-estimator trace with the default direction-match rule.
    ///
    /// `internal_mode_coupling = false` fixes the eigenmode at entry for the whole interior
    /// traversal. `nee` is `true` at the public entry points when the environment is an HDR map
    /// (the studio rig has no importance distribution for NEE samples, see
    /// `NeeContext::enabled`), or when a test forces it for an on/off comparison.
    #[must_use]
    pub(in crate::optics::raytracer) fn branching(
        internal_mode_coupling: bool,
        exit_splitting: bool,
        nee: bool,
    ) -> Self {
        Self {
            internal_mode_coupling,
            exit_splitting,
            nee,
            direction_match: DirectionMatch::default(),
            estimator: Estimator::Branching,
        }
    }

    /// These switches with the estimator `estimator`.
    #[must_use]
    pub(in crate::optics::raytracer) const fn with_estimator(
        mut self,
        estimator: Estimator,
    ) -> Self {
        self.estimator = estimator;
        self
    }

    /// These switches with the direction-match rule `direction_match`.
    #[must_use]
    pub(in crate::optics::raytracer) const fn with_direction_match(
        mut self,
        direction_match: DirectionMatch,
    ) -> Self {
        self.direction_match = direction_match;
        self
    }
}
