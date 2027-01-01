//! [`PreparedPicture`]: the CPU half of a frame's setup, owned and `Send`, and the renderer's
//! binding of it.
//!
//! Setting a picture up has two halves. The first needs no device and no renderer state: pack the
//! planes and tools, encode the material and the finishes, derive the environment parameters and
//! the camera block. [`PreparedData::compute`] does exactly that, and [`PreparedPicture::build`]
//! wraps it with owned copies of every input, so a producer thread can prepare a picture while the
//! GPU traces another. The second half reads or writes renderer state (the estimator, the workload
//! key, the tray and table uploads, the buffer capacities, the scene upload) and stays in
//! `GpuFrameRenderer::bind_prepared`, which is `GpuFrameRenderer::prepare_turn` without the CPU
//! half.
//!
//! The interactive path calls `prepare_turn`, which computes the data from its borrowed request
//! and binds it, so it keeps its behaviour and its bits.

use std::sync::Arc;

use glam::Vec3;

use crate::{
    geometry::{
        plane::GpuFacetPlane,
        tool::{ToolPrimitive, pack_planes_and_tools},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, Estimator, FacetFinish, LightingPreset,
            environment::{EnvRotation, TrayMirror, TrayShadowMap},
            surface::{OwnedSurfaceScene, SurfaceScene},
        },
    },
    renderer::{
        env_map::EnvironmentMap,
        gpu_backend::{GpuSceneRef, InteriorExtent, admission},
    },
};
#[cfg(not(target_arch = "wasm32"))]
use crate::{
    optics::raytracer::{environment::environment_white_balance, surface::PreparedSurface},
    renderer::buffers::{GpuCameraParams, GpuGemMaterial, GpuSurfaceScene},
};

use super::{GpuFrameError, GpuFrameScene, classify_material};
#[cfg(not(target_arch = "wasm32"))]
use super::{
    TurnRequest, TurnSetup,
    dispatch::{EnvironmentParams, environment_params},
    renderer::GpuFrameRenderer,
};

/// Why the GPU declines a picture: the human-readable reason of one of the `DECLINE_*` constants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclineReason(pub &'static str);

impl std::fmt::Display for DeclineReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

/// The stone has more concave tools than the GPU holds (the text of the backend's own decline).
pub const DECLINE_TOO_MANY_TOOLS: &str = "The stone has more concave tools than the GPU holds";

/// The request is not valid for the GPU, for example a scene without facet planes.
pub const DECLINE_INVALID: &str = "The request is not valid for the GPU";

/// The scene is not supported by the GPU kernels, for example a zoned stone with a mesh-shell zone.
pub const DECLINE_UNSUPPORTED: &str = "The scene is not supported by the GPU kernels";

/// The device was lost and has not been re-acquired.
pub const DECLINE_DEVICE_LOST: &str = "The GPU device was lost";

/// The device rejected this request; the device stays in use.
pub const DECLINE_REJECTED: &str = "The GPU rejected this request";

/// The fixed reason a [`GpuFrameError`] stands for.
#[must_use]
pub const fn error_reason(error: &GpuFrameError) -> &'static str {
    match error {
        GpuFrameError::DeviceLost(_) => DECLINE_DEVICE_LOST,
        GpuFrameError::Declined(_) => DECLINE_REJECTED,
        GpuFrameError::InvalidRequest(_) => DECLINE_INVALID,
        GpuFrameError::SceneDeclined(reason) => reason.message(),
        GpuFrameError::LegacyWavefrontCollect => {
            "The legacy GPU wavefront cannot collect exit leaves"
        }
        GpuFrameError::TrayVariant => {
            "The active GPU kernels cannot render the tray shadow or reflection"
        }
        GpuFrameError::UnsupportedEnvironment => {
            "The environment map exceeds the GPU storage binding limit"
        }
        _ => DECLINE_UNSUPPORTED,
    }
}

/// Whether `error` says that this device never runs such a scene, so there is no kernel to
/// build for it. `false` means a kernel is missing that a later attempt may build: the adapter
/// or device was not there (`Acquire`, `DeviceLost`), the driver refused (`Declined`) or the
/// request was invalid.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub const fn nothing_to_build(error: &GpuFrameError) -> bool {
    match error {
        GpuFrameError::SceneDeclined(_)
        | GpuFrameError::TrayVariant
        | GpuFrameError::LegacyWavefrontCollect
        | GpuFrameError::UnsupportedEnvironment
        | GpuFrameError::UnsupportedMaterial(_)
        | GpuFrameError::LivePassUnavailable(_)
        | GpuFrameError::DeviceLimits { .. } => true,
        GpuFrameError::Acquire(_)
        | GpuFrameError::DeviceLost(_)
        | GpuFrameError::Declined(_)
        | GpuFrameError::InvalidRequest(_) => false,
    }
}

/// The scene data a frame derives on the CPU before it touches the renderer.
///
/// Computed from a scene, its tools and the surface finish it is traced with. Nothing here depends
/// on the sample range or the renderer.
pub(super) struct PreparedData {
    /// The planes followed by the packed tool records (the `planes` binding's content).
    packed: Vec<GpuFacetPlane>,
    /// The encoded material with the surface finish applied. Native only: the web build binds no
    /// prepared picture.
    #[cfg(not(target_arch = "wasm32"))]
    gpu_material: GpuGemMaterial,
    /// One finish word per packed entry. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    gpu_finishes: Vec<u32>,
    /// The camera block; `num_samples` is zero here and set from the request when binding.
    /// Native only.
    #[cfg(not(target_arch = "wasm32"))]
    camera: GpuCameraParams,
    /// The megakernel's `env_mode` and studio-rig parameters. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    environment: EnvironmentParams,
    /// The per-preset adaptation the CPU tracer applies. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    white_balance: Vec3,
    /// Whether the resolved surface is ideal for exit collection.
    /// Native only.
    #[cfg(not(target_arch = "wasm32"))]
    ideal_surface: bool,
}

/// Declines a frame whose plane list and tools hold `records` records in all: none.
///
/// # Errors
///
/// [`GpuFrameError::InvalidRequest`] when `records` is zero.
pub(super) fn require_facets(records: usize) -> Result<(), GpuFrameError> {
    if records == 0 {
        return Err(GpuFrameError::InvalidRequest(
            "the scene has no facet planes".to_string(),
        ));
    }
    Ok(())
}

impl PreparedData {
    /// Derives the data of one frame from its scene, tools and surface finish.
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::InvalidRequest`] when the scene has no facet planes and no tools.
    ///
    /// The web build keeps only the packed planes: it never binds a prepared picture.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn compute(
        scene: &GpuFrameScene<'_>,
        tools: &[ToolPrimitive],
        _surface: SurfaceScene<'_>,
    ) -> Result<Self, GpuFrameError> {
        let packed = pack_planes_and_tools(scene.planes, tools).into_owned();
        require_facets(packed.len())?;
        Ok(Self { packed })
    }

    /// Derives the data of one frame from its scene, tools and surface finish.
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::InvalidRequest`] when the scene has no facet planes and no tools.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn compute(
        scene: &GpuFrameScene<'_>,
        tools: &[ToolPrimitive],
        surface: SurfaceScene<'_>,
    ) -> Result<Self, GpuFrameError> {
        let packed = pack_planes_and_tools(scene.planes, tools).into_owned();
        // The shader takes its plane count from the binding's length and the plane buffer
        // never shrinks, so an empty list would trace the previous stone. Declined before any
        // buffer is touched.
        require_facets(packed.len())?;
        let environment = environment_params(scene.environment);
        // The per-preset adaptation the CPU tracer applies (identity for an HDR map and
        // for the lit D65 models, Planckian for the rest), so a hybrid frame's CPU and
        // GPU tiles agree.
        let white_balance = environment_white_balance(scene.environment);
        let material = GpuGemMaterial::try_encode(scene.material)
            .map_err(crate::renderer::gpu_backend::GpuSceneDecline::Zone)?;
        let facets = scene.planes.len() + tools.len();
        let surface = PreparedSurface::new(scene.facet_finishes, surface, facets);
        let gpu_material = GpuSurfaceScene::apply_prepared_to_material(&surface, material);
        // Each tool occupies several packed records, but has only one active facet ID.
        // Pad the remaining binding words with the default finish.
        let gpu_finishes = crate::renderer::buffers::encode_facet_surfaces(
            surface.surface().facet_surfaces,
            surface.finishes(),
            packed.len(),
        );
        let camera = GpuCameraParams {
            origin: scene.camera.origin.to_array(),
            fov_tan: scene.camera.fov_tan,
            forward: scene.camera.forward.to_array(),
            width: scene.width as f32,
            right: scene.camera.right.to_array(),
            height: scene.height as f32,
            up: scene.camera.up.to_array(),
            num_samples: 0,
        };
        Ok(Self {
            packed,
            gpu_material,
            gpu_finishes,
            camera,
            environment,
            white_balance,
            ideal_surface: surface.is_ideal(),
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl PreparedData {
    pub(super) fn packed(&self) -> &[GpuFacetPlane] {
        &self.packed
    }

    pub(super) const fn gpu_material(&self) -> GpuGemMaterial {
        self.gpu_material
    }

    pub(super) fn gpu_finishes(&self) -> &[u32] {
        &self.gpu_finishes
    }

    pub(super) const fn camera(&self) -> GpuCameraParams {
        self.camera
    }

    pub(super) const fn environment(&self) -> EnvironmentParams {
        self.environment
    }

    pub(super) const fn white_balance(&self) -> Vec3 {
        self.white_balance
    }

    pub(super) const fn ideal_surface(&self) -> bool {
        self.ideal_surface
    }
}

fn active_facets<T>(values: &[T], facets: usize) -> &[T] {
    &values[..values.len().min(facets)]
}

pub(super) fn active_surface(mut surface: SurfaceScene<'_>, facets: usize) -> SurfaceScene<'_> {
    surface.facet_surfaces = active_facets(surface.facet_surfaces, facets);
    surface
}

/// The lighting environment of a picture, owned: the studio rig with its tray data, or an HDR map
/// behind an [`Arc`].
enum OwnedEnvironment {
    Studio {
        preset: LightingPreset,
        exposure: f32,
        light_yaw: f32,
        light_pitch: f32,
        backdrop: f32,
        surface_glare: f32,
        head_shadow_deg: f32,
        sky_axis: Vec3,
        /// Cloning a shadow map shares its texel allocations, so this copy is cheap.
        tray_shadow: Option<TrayShadowMap>,
        tray_mirror: Option<TrayMirror>,
    },
    Hdr {
        map: Arc<EnvironmentMap>,
        exposure: f32,
        rotation: EnvRotation,
    },
}

impl OwnedEnvironment {
    /// An owned copy of `source`. An HDR map is shared through `shared` when that is the same map
    /// (identical radiance data), and copied into a fresh [`Arc`] otherwise.
    fn from_source(source: EnvironmentSource<'_>, shared: Option<&Arc<EnvironmentMap>>) -> Self {
        match source {
            EnvironmentSource::Studio {
                preset,
                exposure,
                light_yaw,
                light_pitch,
                backdrop,
                surface_glare,
                head_shadow_deg,
                sky_axis,
                tray_shadow,
                tray_mirror,
            } => Self::Studio {
                preset,
                exposure,
                light_yaw,
                light_pitch,
                backdrop,
                surface_glare,
                head_shadow_deg,
                sky_axis,
                tray_shadow: tray_shadow.cloned(),
                tray_mirror,
            },
            EnvironmentSource::HdrMap {
                map,
                exposure,
                rotation,
            } => Self::Hdr {
                map: shared
                    .filter(|candidate| {
                        std::ptr::eq(candidate.as_ref(), map) || candidate.bitwise_eq(map)
                    })
                    .map_or_else(|| Arc::new(map.clone()), Arc::clone),
                exposure,
                rotation,
            },
        }
    }

    /// The borrowed source over this environment.
    fn as_source(&self) -> EnvironmentSource<'_> {
        match self {
            Self::Studio {
                preset,
                exposure,
                light_yaw,
                light_pitch,
                backdrop,
                surface_glare,
                head_shadow_deg,
                sky_axis,
                tray_shadow,
                tray_mirror,
            } => EnvironmentSource::Studio {
                preset: *preset,
                exposure: *exposure,
                light_yaw: *light_yaw,
                light_pitch: *light_pitch,
                backdrop: *backdrop,
                surface_glare: *surface_glare,
                head_shadow_deg: *head_shadow_deg,
                sky_axis: *sky_axis,
                tray_shadow: tray_shadow.as_ref(),
                tray_mirror: *tray_mirror,
            },
            Self::Hdr {
                map,
                exposure,
                rotation,
            } => EnvironmentSource::HdrMap {
                map,
                exposure: *exposure,
                rotation: *rotation,
            },
        }
    }
}

/// One picture, prepared on the CPU: owned, `Send` and `'static`, ready to be bound to a renderer.
///
/// Holds owned copies of the camera, the size, the bounce limit, the estimator, the environment
/// (an HDR map behind an [`Arc`]), the planes, the finishes, the material, the tools and the
/// surface finish, plus the derived data of the frame: the packed planes and tools, the encoded
/// material and finishes, the environment parameters and the camera block. The sample range is not
/// part of it; it is given when binding.
///
/// The fine workload key is not stored: it hashes the renderer's pipeline kind and the estimator
/// the frame resolves to, so [`GpuFrameRenderer::bind_prepared`] computes it (through
/// `note_workload`) with the renderer at hand.
pub struct PreparedPicture {
    camera: Camera,
    width: u32,
    height: u32,
    max_bounces: u32,
    num_pixels: usize,
    planes: Vec<GpuFacetPlane>,
    facet_finishes: Vec<FacetFinish>,
    material: GemMaterial,
    environment: OwnedEnvironment,
    tools: Vec<ToolPrimitive>,
    surface: OwnedSurfaceScene,
    estimator: Option<Estimator>,
    interior_extent: Option<InteriorExtent>,
    pipeline_class: u32,
    data: PreparedData,
}

impl PreparedPicture {
    /// Prepares `scene` with its `tools` and `surface` finish. An HDR map is copied.
    ///
    /// Pure CPU work, so a producer thread can run it. See [`Self::build_shared`] to share an HDR
    /// map instead of copying it.
    ///
    /// # Errors
    ///
    /// [`DeclineReason`] when the GPU declines the picture outright: more than
    /// [`crate::geometry::tool::GPU_MAX_TOOL_PRIMITIVES`] tools ([`DECLINE_TOO_MANY_TOOLS`]), a play-of-color structure too
    /// dense for the GPU, a material the kernels do not support, or a scene without geometry.
    pub fn build(
        scene: &GpuSceneRef<'_>,
        tools: &[ToolPrimitive],
        surface: SurfaceScene<'_>,
    ) -> Result<Self, DeclineReason> {
        Self::build_shared(scene, tools, surface, None)
    }

    /// [`Self::build`], sharing `shared_hdr` as the picture's HDR map when it is the scene's map
    /// (identical radiance data) rather than copying the map.
    ///
    /// # Errors
    ///
    /// As [`Self::build`].
    pub fn build_shared(
        scene: &GpuSceneRef<'_>,
        tools: &[ToolPrimitive],
        surface: SurfaceScene<'_>,
        shared_hdr: Option<&Arc<EnvironmentMap>>,
    ) -> Result<Self, DeclineReason> {
        let frame_scene = scene.frame();
        let accepted =
            admission::admit(&frame_scene, tools, surface, scene.interior_extent.as_ref())
                .map_err(|reason| DeclineReason(reason.message()))?;
        let camera = Camera {
            origin: scene.camera.origin,
            forward: scene.camera.forward,
            right: scene.camera.right,
            up: scene.camera.up,
            fov_tan: scene.camera.fov_tan,
        };
        let planes = scene.planes.to_vec();
        let tools = tools.to_vec();
        let facets = planes.len() + tools.len();
        let facet_finishes = active_facets(scene.facet_finishes, facets).to_vec();
        let material = scene.material.clone();
        let environment = OwnedEnvironment::from_source(scene.environment, shared_hdr);
        let surface = active_surface(surface, facets).to_owned_parts();
        let snapshot = GpuFrameScene {
            camera: &camera,
            width: scene.width,
            height: scene.height,
            max_bounces: accepted.bounce_budget,
            planes: &planes,
            facet_finishes: &facet_finishes,
            material: &material,
            environment: environment.as_source(),
        };
        let data = PreparedData::compute(&snapshot, &tools, surface.as_ref())
            .map_err(|_| DeclineReason(DECLINE_INVALID))?;
        let pipeline_class = classify_material(&material);
        Ok(Self {
            camera,
            width: scene.width,
            height: scene.height,
            max_bounces: accepted.bounce_budget,
            num_pixels: accepted.layout.pixels(),
            planes,
            facet_finishes,
            material,
            environment,
            tools,
            surface,
            estimator: scene.estimator,
            interior_extent: accepted.extent,
            pipeline_class,
            data,
        })
    }

    /// The scene this picture renders, borrowing the picture's own data.
    #[must_use]
    pub fn scene(&self) -> GpuFrameScene<'_> {
        GpuFrameScene {
            camera: &self.camera,
            width: self.width,
            height: self.height,
            planes: &self.planes,
            facet_finishes: &self.facet_finishes,
            material: &self.material,
            max_bounces: self.max_bounces,
            environment: self.environment.as_source(),
        }
    }

    /// The concave tools of the stone (empty for a convex one).
    #[must_use]
    pub fn tools(&self) -> &[ToolPrimitive] {
        &self.tools
    }

    /// The surface finish the picture is traced with.
    #[must_use]
    pub const fn surface(&self) -> &OwnedSurfaceScene {
        &self.surface
    }

    /// The estimator the picture asks for; `None` follows the renderer's choice.
    #[must_use]
    pub const fn estimator(&self) -> Option<Estimator> {
        self.estimator
    }

    /// The extent of the picture's planes its owner measured; `None` lets each check measure.
    #[must_use]
    pub fn interior_extent(&self) -> Option<InteriorExtent> {
        self.interior_extent.clone()
    }

    /// The pipeline class of the picture's material (see `classify_material`).
    #[must_use]
    pub const fn pipeline_class(&self) -> u32 {
        self.pipeline_class
    }

    /// Entries in the picture's `planes` binding: the planes plus the packed tool records.
    #[must_use]
    pub const fn packed_len(&self) -> usize {
        self.data.packed.len()
    }

    /// The picture's size in pixels.
    #[must_use]
    pub const fn num_pixels(&self) -> usize {
        self.num_pixels
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl GpuFrameRenderer {
    pub(crate) fn preflight_prepared(
        &self,
        prepared: &PreparedPicture,
        spp: u32,
    ) -> Result<(), GpuFrameError> {
        use crate::renderer::gpu_backend::admission::check_geometry_binding;
        let scene = prepared.scene();
        check_geometry_binding(&scene, prepared.tools(), &self.ctx.device.limits())?;
        self.storage_chunk_pixels(prepared.num_pixels(), spp)?;
        let request = TurnRequest {
            estimator: prepared.estimator,
            ..TurnRequest::whole_run(
                &scene,
                prepared.tools(),
                prepared.pipeline_class,
                0,
                spp,
                None,
            )
        };
        let (env_mode, _, _, _, _, _, _, studio_model, _) = prepared.data.environment;
        self.turn_estimator(
            &request,
            env_mode,
            studio_model,
            prepared.data.ideal_surface,
        )?;
        Ok(())
    }

    /// Binds `prepared` to this renderer and sizes its buffers: `prepare_turn` without the CPU half.
    ///
    /// `sample_offset` and `spp` are the sample range to trace. Like `prepare_turn`, this uploads
    /// the scene buffers (taking them out of `self.scene_buffers`, which the caller puts back) and
    /// must run on every turn, with nothing of another picture's chunks still reading a buffer it
    /// replaces.
    ///
    /// # Errors
    ///
    /// As `prepare_turn`: [`GpuFrameError::UnsupportedEnvironment`], [`GpuFrameError::TrayVariant`],
    /// [`GpuFrameError::LegacyWavefrontCollect`] and [`GpuFrameError::DeviceLost`].
    ///
    /// The stream feeder is native-only: the browser build never binds a prepared picture.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn bind_prepared<'a>(
        &mut self,
        prepared: &'a PreparedPicture,
        sample_offset: u32,
        spp: u32,
    ) -> Result<TurnSetup<'a>, GpuFrameError> {
        admission::check_sample_range(sample_offset, spp)?;
        let scene = prepared.scene();
        let request = TurnRequest {
            scene: &scene,
            tools: &prepared.tools,
            pipeline_class: prepared.pipeline_class,
            sample_offset,
            spp,
            cancel: None,
            max_chunks: usize::MAX,
            // The picture's surface finish is already part of its data.
            surface: None,
            estimator: prepared.estimator,
            interior_extent: prepared.interior_extent(),
        };
        let TurnSetup {
            state,
            frame_buffers,
            byte_budget_pixels,
        } = self.bind_data(&request, &prepared.data)?;
        Ok(TurnSetup {
            state: super::ChunkFrameState { scene, ..state },
            frame_buffers,
            byte_budget_pixels,
        })
    }
}

#[cfg(test)]
mod tests;
