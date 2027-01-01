//! What the CPU and GPU tracers read of one scene, built once and reused.
//!
//! A request traces its range in sub-batches of about 100 ms. Each sub-batch used to rebuild the
//! facet surfaces, the facet finishes, the traced material (inclusions and play-of-color applied)
//! and the plane table, and the hybrid split built the material twice and the surfaces three
//! times. [`PreparedTrace`] builds them once; the sub-batch loop of a request (or one hybrid
//! sub-batch, when the caller holds none) hands the same value to both engines.
//!
//! The prepared zone kernels of the material (`PreparedMaterial`) borrow the material, so a value
//! that holds both would borrow itself. [`CpuKit`] bundles the two by reference, with the kept
//! CPU threads of the request ([`super::row_pool::RowPool`]); [`with_cpu_kit`] builds all of it
//! once for a request and lends it to the loop over its sub-batches.

use super::{
    RowTracer, resolve_facet_finishes, row_pool::RowPool, row_progress::RowCount, scene_camera,
};
use crate::assets::TrayRef;
use pleochroma::{
    geometry::tool::PreparedTools,
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, CameraError, EnvironmentSource, FacetFinish, FrameSolveReport, build_plane_soa,
            surface::{FacetSurface, SurfaceScene, merged_facet_finishes},
            transport::{PreparedMaterial, PreparedMaterialError},
        },
    },
    renderer::gpu_backend::{GpuSceneRef, InteriorExtent},
    simd::PlanesSoA32,
};
use pleochroma_net::SceneState;
use std::{borrow::Cow, ops::Deref, sync::Mutex, thread};

#[cfg(test)]
thread_local! {
    /// How many [`PreparedTrace`] values this thread built, for the tests.
    static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many zone kernel sets ([`build_zones`]) this thread built, for the tests.
    static ZONES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The number of zone kernel sets built on this thread so far (tests only).
#[cfg(test)]
pub fn zones_built_on_this_thread() -> usize {
    ZONES.with(std::cell::Cell::get)
}

/// Why a request's CPU kit could not be built: the scene is refused, never traced.
///
/// The message is the refusal text the worker sends (`VALIDATION_FAILED`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum KitError {
    /// The scene's angles or distance do not make a camera.
    Camera(CameraError),
    /// The traced material (or its zoning) cannot be prepared for spectral transport.
    Material(PreparedMaterialError),
}

impl std::fmt::Display for KitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Camera(error) => write!(f, "the scene's camera is not valid: {error}"),
            Self::Material(error) => write!(f, "the scene's material cannot be prepared: {error}"),
        }
    }
}

impl std::error::Error for KitError {}

impl From<CameraError> for KitError {
    fn from(error: CameraError) -> Self {
        Self::Camera(error)
    }
}

impl From<PreparedMaterialError> for KitError {
    fn from(error: PreparedMaterialError) -> Self {
        Self::Material(error)
    }
}

/// The zone kernels of `prep`'s traced material, under the scene's own estimator (a frame split
/// between the viewer and workers runs one estimator).
///
/// # Errors
///
/// [`PreparedMaterialError`] when the material or its zoning is invalid; the request is refused.
pub fn build_zones<'p>(
    prep: &'p PreparedTrace<'_>,
) -> Result<PreparedMaterial<'p>, PreparedMaterialError> {
    #[cfg(test)]
    ZONES.with(|built| built.set(built.get() + 1));
    Ok(PreparedMaterial::try_new(prep.material())?.with_estimator(prep.scene().estimator))
}

/// What the CPU engine reads of one request: the [`PreparedTrace`], the zone kernels built over
/// its material, and, inside [`with_cpu_kit`], the request's kept threads. It derefs to the
/// [`PreparedTrace`].
#[derive(Clone, Copy)]
pub struct CpuKit<'k> {
    prep: &'k PreparedTrace<'k>,
    zones: &'k PreparedMaterial<'k>,
    pool: Option<&'k RowPool>,
    /// The request's row counter, which every CPU pass over this kit counts its rows on
    /// (`None`: nobody watches).
    rows: RowCount<'k>,
    /// Where every CPU pass over this kit adds what it lost to failed field solves, for a
    /// request whose reply can carry it (`None`: the pass's warning is all there is).
    lost: Option<&'k Mutex<FrameSolveReport>>,
}

impl<'k> CpuKit<'k> {
    /// A kit with no kept threads: every CPU pass starts its own. It counts no rows; see
    /// [`Self::counting`].
    pub(crate) const fn unpooled(
        prep: &'k PreparedTrace<'k>,
        zones: &'k PreparedMaterial<'k>,
    ) -> Self {
        Self {
            prep,
            zones,
            pool: None,
            rows: None,
            lost: None,
        }
    }

    /// This kit, counting the rows its passes finish on `rows`.
    pub(crate) const fn counting(self, rows: RowCount<'k>) -> Self {
        Self { rows, ..self }
    }

    /// This kit, adding what its passes lose to failed field solves to `lost`.
    pub(crate) const fn reporting(self, lost: &'k Mutex<FrameSolveReport>) -> Self {
        Self {
            lost: Some(lost),
            ..self
        }
    }

    /// Adds one pass's `report` to the kit's collector, if it has one: where the report of any
    /// engine that traces for this request goes.
    pub(crate) fn add_lost(&self, report: FrameSolveReport) {
        if let Some(lost) = self.lost
            && !report.is_clean()
        {
            crate::blocks::lock::lock(lost).merge(report);
        }
    }

    /// [`Self::add_lost`] for a finished graphics-card pass: logged like a processor pass's
    /// losses, then handed to the collector.
    pub(crate) fn add_gpu_lost(&self, report: FrameSolveReport) {
        super::warn_solve_failures(&report);
        self.add_lost(report);
    }

    /// The counter the passes over this kit count their rows on.
    pub(crate) const fn rows(&self) -> RowCount<'k> {
        self.rows
    }

    /// The zone kernels of the material.
    pub(crate) const fn zones(&self) -> &'k PreparedMaterial<'k> {
        self.zones
    }

    /// The request's kept threads, if it has them.
    pub(crate) const fn pool(&self) -> Option<&'k RowPool> {
        self.pool
    }

    /// How many kept threads the request started (`None` without a pool).
    #[cfg(test)]
    pub(crate) fn threads_started(&self) -> Option<usize> {
        self.pool.map(RowPool::threads_started)
    }
}

impl<'k> Deref for CpuKit<'k> {
    type Target = PreparedTrace<'k>;

    fn deref(&self) -> &PreparedTrace<'k> {
        self.prep
    }
}

/// Runs `body` over a [`CpuKit`] without kept threads (one-off calls: a probe, a test).
///
/// # Errors
///
/// [`PreparedMaterialError`] when the scene's traced material is invalid; `body` does not run.
pub fn with_unpooled_kit<R>(
    scene: &SceneState,
    rows: RowCount<'_>,
    body: impl FnOnce(&CpuKit<'_>) -> R,
) -> Result<R, PreparedMaterialError> {
    let prep = PreparedTrace::new(scene);
    let zones = build_zones(&prep)?;
    Ok(body(&CpuKit::unpooled(&prep, &zones).counting(rows)))
}

/// Runs `body` over a [`CpuKit`] built once for a request: the traced inputs, the zone kernels
/// and the CPU threads (`threads` as the request asks, `0` = every core), which stay for every
/// sub-batch `body` traces and end with it. `tray` is the request's resolved Stone Shadow and
/// Tray Reflection; the camera and environment are those every sub-batch of the request uses.
/// `rows` is the request's row counter, which the passes over the kit count their rows on.
///
/// A Ray-Traced scene takes its own threads (`whitted`), so it gets no pool.
///
/// # Errors
///
/// [`KitError::Camera`] when a Path-Traced `scene` has no valid camera, [`KitError::Material`]
/// when its traced material cannot be prepared; `body` does not run then.
pub fn with_cpu_kit<R>(
    scene: &SceneState,
    tray: TrayRef<'_>,
    threads: usize,
    rows: RowCount<'_>,
    body: impl FnOnce(&CpuKit<'_>) -> R,
) -> Result<R, KitError> {
    let prep = PreparedTrace::new(scene);
    let zones = build_zones(&prep)?;
    if scene.engine.is_ray() {
        return Ok(body(&CpuKit::unpooled(&prep, &zones).counting(rows)));
    }
    let camera = scene_camera(scene)?;
    // The studio rig, or the HDR map the request path resolved -- see
    // `crate::assets::resolved_hdr_map`.
    let hdr_map = crate::assets::resolved_hdr_map(scene);
    let environment = crate::assets::environment_for(scene, hdr_map.as_deref(), tray, &camera);
    let tracer = RowTracer::new(&prep, &zones, &camera, environment);
    let workers = super::effective_thread_count(threads).max(1);
    Ok(thread::scope(|scope| {
        let pool = RowPool::start(scope, &tracer, workers);
        body(&CpuKit {
            prep: &prep,
            zones: &zones,
            pool: Some(&pool),
            rows,
            lost: None,
        })
    }))
}

/// The number of [`PreparedTrace`] values built on this thread so far (tests only).
#[cfg(test)]
pub fn built_on_this_thread() -> usize {
    BUILT.with(std::cell::Cell::get)
}

/// The per-scene inputs of a trace, built once by [`Self::new`].
pub struct PreparedTrace<'a> {
    scene: &'a SceneState,
    material: Cow<'a, GemMaterial>,
    surfaces: Vec<FacetSurface>,
    /// The finishes as `resolve_facet_finishes` expands them (what the GPU request carries; the
    /// surface list rides with it).
    resolved: Vec<FacetFinish>,
    /// `resolved` with the ground surfaces folded in (what the CPU tracer reads).
    merged: Vec<FacetFinish>,
    plane_soa: PlanesSoA32,
    /// The scene's tools with their pieces built once for the request.
    tools: PreparedTools,
}

impl<'a> PreparedTrace<'a> {
    /// Builds the surfaces, finishes, traced material and plane table of `scene`.
    pub(crate) fn new(scene: &'a SceneState) -> Self {
        #[cfg(test)]
        BUILT.with(|built| built.set(built.get() + 1));
        let surfaces = scene.effects.surfaces();
        let resolved = resolve_facet_finishes(scene);
        let merged = merged_facet_finishes(&resolved, &surfaces).into_owned();
        Self {
            scene,
            material: scene.traced_material(),
            surfaces,
            resolved,
            merged,
            plane_soa: build_plane_soa(&scene.planes),
            tools: PreparedTools::new(&scene.tools),
        }
    }

    /// The scene this was built for.
    pub(crate) const fn scene(&self) -> &'a SceneState {
        self.scene
    }

    /// The traced material.
    pub(crate) fn material(&self) -> &GemMaterial {
        &self.material
    }

    /// The facet finishes of the CPU tracer.
    pub(crate) fn merged_finishes(&self) -> &[FacetFinish] {
        &self.merged
    }

    /// The plane table of the CPU tracer.
    pub(crate) const fn plane_soa(&self) -> &PlanesSoA32 {
        &self.plane_soa
    }

    /// The prepared tools of the CPU tracer.
    pub(crate) const fn prepared_tools(&self) -> &PreparedTools {
        &self.tools
    }

    /// The scene's facet surfaces, faceting machine and abraded edge.
    pub(crate) fn surface_scene(&self) -> SurfaceScene<'_> {
        self.scene.effects.surface_scene(&self.surfaces)
    }

    /// The request the GPU backends take for this scene: the one place the scene's size,
    /// planes, bounces and estimator are copied into a [`GpuSceneRef`].
    pub(crate) fn gpu_scene<'s>(
        &'s self,
        camera: &'s Camera,
        environment: EnvironmentSource<'s>,
    ) -> GpuSceneRef<'s> {
        gpu_scene_ref(
            self.scene,
            camera,
            environment,
            (&self.resolved, &self.material),
            None,
        )
    }
}

/// The request a GPU backend takes for `scene`.
///
/// It carries the scene's size, planes, bounces and estimator with the given `camera`,
/// `environment`, resolved `(facet finishes, traced material)` and the interior extent of a
/// play-of-color stone (`None` without one).
///
/// The one place a [`GpuSceneRef`] is built: every path that asks the GPU for a picture of a
/// scene (the sub-batches, the live passes, the cached live pass, the preview stream) goes
/// through it, so no field can be carried by one path and forgotten by another.
pub fn gpu_scene_ref<'s>(
    scene: &'s SceneState,
    camera: &'s Camera,
    environment: EnvironmentSource<'s>,
    (facet_finishes, material): (&'s [FacetFinish], &'s GemMaterial),
    interior_extent: Option<InteriorExtent>,
) -> GpuSceneRef<'s> {
    GpuSceneRef {
        interior_extent,
        camera,
        width: scene.width,
        height: scene.height,
        planes: &scene.planes,
        facet_finishes,
        material,
        max_bounces: scene.max_bounces,
        environment,
        estimator: Some(scene.estimator),
    }
}
