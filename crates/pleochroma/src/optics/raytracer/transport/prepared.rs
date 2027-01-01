//! The production entry point: [`PreparedMaterial`] and [`trace_spectral_ray_prepared`].
//!
//! A zoned material's path-length kernel depends only on the zones' geometry, so a frame builds it
//! once ([`PreparedMaterial::try_new`]) and every sample it traces borrows it. The per-zone tensors
//! depend on each sample's wavelength comb and are still built per sample. The radiance is
//! bit-identical to the unprepared entry points.

use super::{
    super::{
        FieldSolveFailures, MAX_TRACER_BOUNCES, NUM_CHANNELS,
        camera::{FacetFinish, HitRecord, Ray},
        environment::{EnvironmentSource, StudioLights, environment_supports_nee},
        estimator::{Estimator, default_estimator},
        refraction::{RayMaterialContext, RayWavelengthCache},
        surface::{PreparedSurface, SurfaceScene},
        zoned::{PreparedZoneSource, zoned_path_scale},
    },
    PathEvents, PathTermination, TraceRay, TraceRequest,
    attributed::end_record,
    inner,
};
use crate::{
    geometry::tool::{PreparedTools, StoneGeometry},
    optics::{
        materials::{GemMaterial, MaterialProblem},
        tables::{OpticsTableSet, OpticsTables, default_optics_tables},
        zoning::ZoningError,
    },
};
use glam::Vec3;
use inner::{TraceExtras, TraceSwitches};
use std::sync::Arc;

/// A [`GemMaterial`] with the per-frame set-up of its zoning done once.
///
/// A prepared material can be cloned, and its source borrow stays attached.
///
/// ```
/// use pleochroma::optics::{materials::GemMaterial, raytracer::transport::PreparedMaterial};
/// let material = GemMaterial::diamond();
/// let prepared = PreparedMaterial::try_new(&material).expect("diamond prepares");
/// assert!(std::ptr::eq(prepared.material(), &material));
/// ```
///
/// ```compile_fail,E0616
/// use pleochroma::optics::{materials::GemMaterial, raytracer::transport::PreparedMaterial};
/// fn replace<'a>(mut prepared: PreparedMaterial<'a>, replacement: &'a GemMaterial) {
///     prepared.material = replacement;
/// }
/// ```
///
/// Build one for the frame and trace samples with [`PreparedTrace::trace`]. A material without
/// zones carries nothing extra.
///
/// The kernels are shared by clones and tied to the same immutable zoning borrow.
/// [`PreparedMaterial::try_new`] validates input before building the kernels or optics tables.
///
/// The optics lookup tables (`optics::tables`) are built once per frame when they are on.
/// [`PreparedMaterial::try_new`] follows the process default
/// ([`crate::optics::tables::set_default_optics_tables`], off unless set), and
/// [`PreparedMaterial::with_optics_tables`] overrides it for this material. With them off nothing
/// is built and every trace is bit-identical to one without the feature.
///
/// The [`Estimator`] follows the process default
/// ([`crate::optics::raytracer::set_default_estimator`], [`Estimator::Branching`] unless set), and
/// [`PreparedMaterial::with_estimator`] overrides it for this material. Production tracing uses
/// that setting where exit collection applies, as documented in the estimator module.
#[derive(Clone)]
pub struct PreparedMaterial<'a> {
    /// The material every prepared trace reads.
    material: &'a GemMaterial,
    zone_kernels: Option<PreparedZoneSource<'a>>,
    optics_tables: Option<Arc<OpticsTableSet>>,
    estimator: Estimator,
}

/// Why a material could not be prepared for spectral transport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PreparedMaterialError {
    /// The material's optical or scattering parameters are invalid.
    Material(MaterialProblem),
    /// The zoning geometry or spectral data is invalid.
    Zoning(ZoningError),
    /// A zoned material needs per-millimetre absorption and a positive finite path scale.
    ZonedPathScale,
}

impl std::fmt::Display for PreparedMaterialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Material(problem) => std::fmt::Display::fmt(problem, f),
            Self::Zoning(problem) => std::fmt::Display::fmt(problem, f),
            Self::ZonedPathScale => f.write_str(
                "zoned absorption needs a positive finite path scale and per-millimetre coefficients",
            ),
        }
    }
}

impl std::error::Error for PreparedMaterialError {}

impl<'a> PreparedMaterial<'a> {
    /// Prepares a material the test already knows is valid, with the default table and
    /// estimator modes. Test builds only: no production path can prepare a material by
    /// panicking; they call [`Self::try_new`] and refuse the typed error.
    ///
    /// # Panics
    ///
    /// Panics with the validation error when the material or its zoning is invalid.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn new(material: &'a GemMaterial) -> Self {
        Self::try_new(material).expect("trusted material must be valid")
    }

    /// Validates and prepares a material with the default table and estimator modes.
    ///
    /// # Errors
    ///
    /// Returns the first material or zoning problem.
    pub fn try_new(material: &'a GemMaterial) -> Result<Self, PreparedMaterialError> {
        Self::build(material, default_optics_tables(), default_estimator())
    }

    /// Validates the replacement material and rebuilds all derived data from it.
    /// Preserves the requested table and estimator modes of this preparation.
    ///
    /// # Errors
    ///
    /// Returns the first problem in the replacement material or its zoning.
    pub fn try_rebuild<'b>(
        &self,
        material: &'b GemMaterial,
    ) -> Result<PreparedMaterial<'b>, PreparedMaterialError> {
        PreparedMaterial::build(material, self.optics_tables(), self.estimator)
    }

    /// Validates a source without allocating kernels or optics tables.
    /// Useful at the boundary of batch renderers that prepare accepted frames later.
    ///
    /// # Errors
    ///
    /// Returns the first material or zoning problem.
    pub fn validate_for_transport(material: &GemMaterial) -> Result<(), PreparedMaterialError> {
        Self::validate_material(material)?;
        if let Some(zoning) = &material.zoning {
            zoning.validate().map_err(PreparedMaterialError::Zoning)?;
        }
        Ok(())
    }

    fn validate_material(material: &GemMaterial) -> Result<(), PreparedMaterialError> {
        material
            .validate()
            .map_err(PreparedMaterialError::Material)?;
        if material.zoning.is_some() && zoned_path_scale(material).is_none() {
            return Err(PreparedMaterialError::ZonedPathScale);
        }
        Ok(())
    }

    fn build(
        material: &'a GemMaterial,
        tables: OpticsTables,
        estimator: Estimator,
    ) -> Result<Self, PreparedMaterialError> {
        Self::validate_material(material)?;
        let zone_kernels = material
            .zoning
            .as_ref()
            .map(PreparedZoneSource::new)
            .transpose()
            .map_err(PreparedMaterialError::Zoning)?;
        Ok(Self {
            material,
            zone_kernels,
            optics_tables: None,
            estimator,
        }
        .with_optics_tables(tables))
    }

    /// The material these kernels and lookup tables were built from.
    #[must_use]
    pub const fn material(&self) -> &'a GemMaterial {
        self.material
    }

    /// Selects the estimator the prepared traces of this material run.
    ///
    /// [`Estimator::Branching`] gives traces bit-identical to the unprepared entry points.
    #[must_use]
    pub const fn with_estimator(mut self, estimator: Estimator) -> Self {
        self.estimator = estimator;
        self
    }

    /// The estimator the prepared traces of this material run.
    #[must_use]
    pub const fn estimator(&self) -> Estimator {
        self.estimator
    }

    /// Switches the optics lookup tables on (building them for this material) or off.
    ///
    /// [`OpticsTables::Off`] drops them, so the traces of this material run the closed forms.
    #[must_use]
    pub fn with_optics_tables(mut self, mode: OpticsTables) -> Self {
        if self.optics_tables() == mode {
            return self;
        }
        self.optics_tables = match mode {
            OpticsTables::On => Some(Arc::new(OpticsTableSet::for_material(self.material))),
            OpticsTables::Off => None,
        };
        self
    }

    /// Whether this material's traces use the optics lookup tables.
    #[must_use]
    pub const fn optics_tables(&self) -> OpticsTables {
        if self.optics_tables.is_some() {
            OpticsTables::On
        } else {
            OpticsTables::Off
        }
    }

    /// The surface scene, zone kernels and optics tables of a trace through this material (also
    /// for the reference entry, which must trace exactly like the prepared production entry). The zone kernels are `None` when the material has no zones.
    #[must_use]
    pub(super) const fn extras<'s>(&'s self, surface: SurfaceScene<'s>) -> TraceExtras<'s> {
        TraceExtras {
            surface,
            zone_kernels: self.zone_kernels.as_ref(),
            tables: self.optics_tables.as_ref(),
        }
    }

    /// The optics lookup tables of this material, when they are on (for the GPU buffer).
    #[must_use]
    pub const fn optics_table_set(&self) -> Option<&Arc<OpticsTableSet>> {
        self.optics_tables.as_ref()
    }

    /// The per-ray material context and wavelength cache for a fixed channel comb.
    ///
    /// `lambdas` are the eight channel wavelengths and `hero_idx` the channel that drives the
    /// geometry, exactly as a traced sample's hero comb would. Internal mode coupling is on, like
    /// every production trace. The path cache's deterministic branch tree reads the path tracer's
    /// own refraction geometry and absorption through this pair.
    #[must_use]
    pub(crate) fn ray_context(
        &self,
        lambdas: [f32; NUM_CHANNELS],
        hero_idx: usize,
    ) -> (RayMaterialContext<'a>, RayWavelengthCache) {
        inner::build_ray_context(
            self.material,
            lambdas,
            hero_idx,
            true,
            self.zone_kernels.as_ref(),
            self.optics_tables.as_ref(),
        )
    }
}

/// The geometry, effective facet finishes, and fixed auxiliary inputs shared by a batch of rays.
pub struct PreparedTrace<'a> {
    geom: StoneGeometry<'a>,
    plane_soa: &'a crate::simd::PlanesSoA32,
    tools: &'a PreparedTools,
    fluorescence: &'a crate::optics::fluorescence::Fluorescence,
    studio_lights: Option<&'a StudioLights>,
    surface: PreparedSurface<'a, 'a>,
}

/// Why the supplied intersection data cannot be bound to the trace geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreparedTraceError {
    /// The intersection arena was built for different planes.
    PlaneArena,
    /// The tool decomposition was built for different tools.
    ToolArena,
}

impl std::fmt::Display for PreparedTraceError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::PlaneArena => "the arena must match the trace planes",
            Self::ToolArena => "the prepared tools must match the trace tools",
        })
    }
}

impl std::error::Error for PreparedTraceError {}

impl<'a> PreparedTrace<'a> {
    /// Resolve the facet policy once for geometry and intersection data the test knows match.
    /// Test builds only: production callers use [`Self::try_new`] and refuse the typed error.
    ///
    /// # Panics
    /// Panics if the plane arena or prepared tools were built from different geometry.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn new(
        geom: StoneGeometry<'a>,
        (plane_soa, tools): (&'a crate::simd::PlanesSoA32, &'a PreparedTools),
        facet_finishes: &'a [FacetFinish],
        surface: SurfaceScene<'a>,
        fluorescence: &'a crate::optics::fluorescence::Fluorescence,
        studio_lights: Option<&'a StudioLights>,
    ) -> Self {
        Self::try_new(
            geom,
            (plane_soa, tools),
            facet_finishes,
            surface,
            fluorescence,
            studio_lights,
        )
        .expect("intersection data must match the trace geometry")
    }

    /// Resolves the facet policy once for the supplied geometry and intersection data.
    ///
    /// # Errors
    /// Returns which intersection data differs from the supplied source geometry.
    pub fn try_new(
        geom: StoneGeometry<'a>,
        (plane_soa, tools): (&'a crate::simd::PlanesSoA32, &'a PreparedTools),
        facet_finishes: &'a [FacetFinish],
        surface: SurfaceScene<'a>,
        fluorescence: &'a crate::optics::fluorescence::Fluorescence,
        studio_lights: Option<&'a StudioLights>,
    ) -> Result<Self, PreparedTraceError> {
        if !plane_soa.matches_planes(geom.planes) {
            return Err(PreparedTraceError::PlaneArena);
        }
        if !tools
            .primitives()
            .map(bytemuck::bytes_of)
            .eq(geom.tools.iter().map(bytemuck::bytes_of))
        {
            return Err(PreparedTraceError::ToolArena);
        }
        Ok(Self {
            geom,
            plane_soa,
            tools,
            fluorescence,
            studio_lights,
            surface: PreparedSurface::new(
                facet_finishes,
                surface,
                geom.planes.len().saturating_add(geom.tools.len()),
            ),
        })
    }

    /// Trace a ray with this scene's immutable effective finish policy.
    ///
    /// For an environment with a different pose, the tracer derives lights for that pose.
    #[must_use]
    pub fn trace(
        &self,
        ray: TraceRay<'_>,
        material: &PreparedMaterial<'_>,
        primary_hit_out: Option<&mut Option<HitRecord>>,
    ) -> Vec3 {
        trace_spectral_ray_frame(
            TraceRequest {
                ray,
                geom: self.geom,
                plane_soa: self.plane_soa,
                prepared_tools: self.tools,
                facet_finishes: &[],
                fluorescence: self.fluorescence,
                studio_lights: self.studio_lights,
            },
            material,
            primary_hit_out,
            &self.surface,
        )
    }
}

/// `trace_spectral_ray_with_finish_soa_geom_surface` with the material prepared once by the caller
/// per frame, pass or job ([`PreparedMaterial::try_new`]).
///
/// This is the production entry point. Its radiance is bit-identical to the unprepared function's,
/// which prepares the material per call. `prepared` must have been built from the material the
/// trace uses.
///
/// The production tracer honours [`PreparedMaterial::estimator`]. This scalar entry resolves
/// the finish policy for the supplied ray. With
/// [`Estimator::ExitCollection`], a trace without next-event estimation (a studio rig or daylight,
/// not an HDR map), without fluorescence, without a Tray Reflection, over an ideal surface and for
/// a stone without tools collects the exit leaves instead of drawing a branch at each partial
/// Fresnel event. The GPU declines the same scenes. Any other trace runs [`Estimator::Branching`].
#[must_use]
pub fn trace_spectral_ray_prepared(
    request: TraceRequest<'_>,
    prepared: &PreparedMaterial<'_>,
    primary_hit_out: Option<&mut Option<HitRecord>>,
    surface: SurfaceScene<'_>,
) -> Vec3 {
    trace_spectral_ray_prepared_reported(request, prepared, primary_hit_out, surface).0
}

/// [`trace_spectral_ray_prepared`] that also returns the path's failed field solves.
///
/// The radiance is that function's bit for bit. A sample with a failure lost that channel's
/// light, so it is invalid there.
#[must_use]
pub fn trace_spectral_ray_prepared_reported(
    request: TraceRequest<'_>,
    prepared: &PreparedMaterial<'_>,
    primary_hit_out: Option<&mut Option<HitRecord>>,
    surface: SurfaceScene<'_>,
) -> (Vec3, FieldSolveFailures) {
    let resolved = inner::prepare_trace_surface(request, surface);
    inner::trace_counted_with_resolved_finishes(
        request,
        prepared.material,
        production_switches(request.ray.environment).with_estimator(prepared.estimator),
        prepared.extras(surface),
        &resolved,
        (primary_hit_out, None, None),
    )
}

/// Trace using the material and finish policy prepared for the request's geometry.
/// The policy supplies the effective finishes and structured surface for all rays in the frame.
fn trace_spectral_ray_frame(
    request: TraceRequest<'_>,
    prepared: &PreparedMaterial<'_>,
    primary_hit_out: Option<&mut Option<HitRecord>>,
    surface: &PreparedSurface<'_, '_>,
) -> Vec3 {
    inner::trace_with_resolved_finishes(
        request,
        prepared.material,
        production_switches(request.ray.environment).with_estimator(prepared.estimator),
        prepared.extras(surface.surface()),
        surface,
        (primary_hit_out, None, None),
    )
}

/// The frame path's trace that also returns the path's failed field solves.
///
/// The radiance is that of [`trace_spectral_ray_prepared`] under the frame's finishes. A sample with a failure lost that channel's
/// light, so it is invalid there.
pub fn trace_spectral_ray_frame_counted(
    request: TraceRequest<'_>,
    prepared: &PreparedMaterial<'_>,
    surface: &PreparedSurface<'_, '_>,
) -> (Vec3, FieldSolveFailures) {
    inner::trace_counted_with_resolved_finishes(
        request,
        prepared.material,
        production_switches(request.ray.environment).with_estimator(prepared.estimator),
        prepared.extras(surface.surface()),
        surface,
        (None, None, None),
    )
}

/// The switches of a prepared entry: the production ones for `environment`.
fn production_switches(environment: EnvironmentSource<'_>) -> TraceSwitches {
    TraceSwitches::branching(true, true, environment_supports_nee(environment))
}

/// [`trace_spectral_ray_prepared`] that also returns what the path did.
///
/// The `Vec3` is that function's result bit for bit (same switches, same loop; the recorder is
/// only written to). The [`PathEvents`] carry the labelling data of the hero path: how many
/// interior reflections it made before its first exit and the direction it finally escaped in.
/// The path cache tags the paths its records do not cover with them.
#[must_use]
pub fn trace_spectral_ray_attributed_prepared(
    request: TraceRequest<'_>,
    prepared: &PreparedMaterial<'_>,
    surface: SurfaceScene<'_>,
) -> (Vec3, PathEvents) {
    let surface = inner::prepare_trace_surface(request, surface);
    trace_spectral_ray_attributed_frame(request, prepared, &surface)
}

fn trace_spectral_ray_attributed_frame(
    request: TraceRequest<'_>,
    prepared: &PreparedMaterial<'_>,
    surface: &PreparedSurface<'_, '_>,
) -> (Vec3, PathEvents) {
    let (xyz, events, _) = trace_spectral_ray_attributed_frame_counted(request, prepared, surface);
    (xyz, events)
}

/// [`trace_spectral_ray_attributed_frame`] that also returns the path's failed field solves.
pub fn trace_spectral_ray_attributed_frame_counted(
    request: TraceRequest<'_>,
    prepared: &PreparedMaterial<'_>,
    surface: &PreparedSurface<'_, '_>,
) -> (Vec3, PathEvents, FieldSolveFailures) {
    let mut events = PathEvents::default();
    let mut termination = (
        request.ray.max_bounces.min(MAX_TRACER_BOUNCES),
        PathTermination::HitCap,
    );
    let (xyz, failed) = inner::trace_counted_with_resolved_finishes(
        request,
        prepared.material,
        // The attribution labels describe one branch per event, which is what the path cache
        // reads them as: always the branching estimator.
        production_switches(request.ray.environment),
        prepared.extras(surface.surface()),
        surface,
        (None, Some(&mut termination), Some(&mut events)),
    );
    end_record(&mut events, termination.1, &request);
    (xyz, events, failed)
}

/// [`trace_spectral_ray_prepared`] that also reports how many bounces the path took and why it
/// stopped ([`PathTermination`]), for the `bounce_cost` measurement.
///
/// The `Vec3` is that function's result bit for bit with no facet finishes, no fluorescence, no
/// primary-hit record and an ideal surface: same switches, same loop, and the estimator of
/// `prepared`, so a path under [`Estimator::ExitCollection`] reports its own length, not the
/// branching estimator's. `ids` is the sample's seed and hero draw. `studio_lights` are the
/// lights of `environment` as the production entry carries them (`None` for an HDR map).
#[must_use]
pub fn trace_spectral_ray_prepared_instrumented(
    initial_ray: Ray,
    geom: StoneGeometry<'_>,
    (plane_soa, prepared_tools): (
        &crate::simd::PlanesSoA32,
        &crate::geometry::tool::PreparedTools,
    ),
    prepared: &PreparedMaterial<'_>,
    max_bounces: u32,
    (environment, studio_lights): (EnvironmentSource<'_>, Option<&StudioLights>),
    ids: (u32, f32),
) -> (Vec3, u32, PathTermination) {
    let mut termination = (max_bounces.min(MAX_TRACER_BOUNCES), PathTermination::HitCap);
    let request = TraceRequest::new(
        TraceRay {
            initial_ray,
            max_bounces,
            environment,
            rng_seed: ids.0,
            hero_rand: ids.1,
        },
        geom,
        plane_soa,
        prepared_tools,
        &[],
    )
    .with_studio_lights(studio_lights);
    let xyz = inner::trace_spectral_ray_inner_geom_events_surface_prepared(
        request,
        prepared.material,
        production_switches(environment).with_estimator(prepared.estimator),
        prepared.extras(SurfaceScene::IDEAL),
        (None, Some(&mut termination), None),
    );
    (xyz, termination.0, termination.1)
}

/// [`trace_spectral_ray_prepared`] with the direction-match rule `direction_match`, for tests.
///
/// It runs the branching estimator whatever the prepared material asks for. For measurements of
/// the direction-match bound only.
#[cfg(test)]
#[must_use]
pub fn trace_spectral_ray_prepared_with_direction_match(
    request: TraceRequest<'_>,
    prepared: &PreparedMaterial<'_>,
    surface: SurfaceScene<'_>,
    direction_match: super::super::refraction::DirectionMatch,
) -> Vec3 {
    inner::trace_spectral_ray_inner_geom_events_surface_prepared(
        request,
        prepared.material,
        production_switches(request.ray.environment).with_direction_match(direction_match),
        prepared.extras(surface),
        (None, None, None),
    )
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;
    use crate::optics::dispersion::DispersionModel;

    /// Library path class: the only public way to prepare a material is
    /// `try_new`, and it refuses a degenerate scattering asymmetry or coefficient with the typed
    /// error instead of panicking or tracing with a repaired value.
    #[test]
    fn a_degenerate_material_is_refused_with_the_typed_error() {
        use crate::optics::materials::MaterialProblem;
        let base = GemMaterial::sapphire().with_scattering(0.5, 0.4);
        assert!(PreparedMaterial::try_new(&base).is_ok(), "positive control");
        for g in [1.0, -1.0, f32::NAN, f32::INFINITY] {
            let broken = base.clone().with_scattering(0.5, g);
            assert_eq!(
                PreparedMaterial::try_new(&broken).err(),
                Some(PreparedMaterialError::Material(
                    MaterialProblem::ScatteringAsymmetry
                )),
                "g = {g}"
            );
        }
        for sigma_s in [-0.1, f32::NAN, f32::INFINITY] {
            let broken = base.clone().with_scattering(sigma_s, 0.4);
            assert_eq!(
                PreparedMaterial::try_new(&broken).err(),
                Some(PreparedMaterialError::Material(
                    MaterialProblem::ScatteringCoefficient
                )),
                "sigma_s = {sigma_s}"
            );
        }
    }

    #[test]
    fn material_clones_keep_their_own_table_source_after_equal_size_replacements() {
        let a = GemMaterial::diamond();
        let mut b = a.clone();
        b.dispersion = DispersionModel::Cauchy {
            a: 1.65,
            b: 0.003,
            c: 0.0,
        };
        let build = |material| PreparedMaterial::new(material).with_optics_tables(OpticsTables::On);
        let a_first = build(&a);
        let b_prepared = build(&b);
        let a_again = a_first.clone().with_optics_tables(OpticsTables::On);
        let a_tables = a_first.optics_table_set().expect("tables enabled");
        assert!(Arc::ptr_eq(
            a_tables,
            a_again.optics_table_set().expect("tables shared")
        ));
        assert!(std::ptr::eq(a_again.material(), &raw const a));
        assert!(std::ptr::eq(b_prepared.material(), &raw const b));
        let b_tables = b_prepared.optics_table_set().expect("new tables");
        assert!(!Arc::ptr_eq(a_tables, b_tables));
        let a_cold = OpticsTableSet::for_material(&a);
        let b_cold = OpticsTableSet::for_material(&b);
        assert_ne!(
            a_cold.entry(),
            b_cold.entry(),
            "positive control: the index ranges differ"
        );
        assert_eq!(a_tables.entry(), a_cold.entry());
        assert_eq!(b_tables.entry(), b_cold.entry());
    }
}
