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
        tool::{GPU_MAX_TOOL_PRIMITIVES, ToolPrimitive, pack_planes_and_tools},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, Estimator, FacetFinish, LightingPreset,
            environment::{EnvRotation, TrayMirror, TrayShadowMap, environment_white_balance},
            surface::{OwnedSurfaceScene, SurfaceScene},
        },
    },
    renderer::{
        buffers::{GpuCameraParams, GpuGemMaterial, GpuSurfaceScene},
        env_map::EnvironmentMap,
        gpu_backend::{GpuSceneRef, bragg_density_decline},
    },
};

use super::{
    GpuFrameError, GpuFrameScene, TurnRequest, TurnSetup, classify_material,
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

/// The scene is not supported by the GPU kernels, for example a zoned material.
pub const DECLINE_UNSUPPORTED: &str = "The scene is not supported by the GPU kernels";

/// The scene data a frame derives on the CPU before it touches the renderer.
///
/// Computed from a scene, its tools and the surface finish it is traced with. Nothing here depends
/// on the sample range or the renderer.
pub(super) struct PreparedData {
    /// The planes followed by the packed tool records (the `planes` binding's content).
    pub(super) packed: Vec<GpuFacetPlane>,
    /// The encoded material with the surface finish applied.
    pub(super) gpu_material: GpuGemMaterial,
    /// One finish word per packed entry.
    pub(super) gpu_finishes: Vec<u32>,
    /// The camera block; `num_samples` is zero here and set from the request when binding.
    pub(super) camera: GpuCameraParams,
    /// The megakernel's `env_mode` and studio-rig parameters.
    pub(super) environment: EnvironmentParams,
    /// The per-preset adaptation the CPU tracer applies.
    pub(super) white_balance: Vec3,
    /// Whether the surface is ideal for exit collection (see `GpuSurfaceScene::is_ideal_for_cpu`).
    pub(super) ideal_surface: bool,
}

impl PreparedData {
    /// Derives the data of one frame from its scene, tools and surface finish.
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::InvalidRequest`] when the scene has no facet planes and no tools.
    pub(super) fn compute(
        scene: &GpuFrameScene<'_>,
        tools: &[ToolPrimitive],
        surface: &GpuSurfaceScene,
    ) -> Result<Self, GpuFrameError> {
        let packed = pack_planes_and_tools(scene.planes, tools).into_owned();
        // The shader takes its plane count from the binding's length and the plane buffer
        // never shrinks, so an empty list would trace the previous stone. Declined before any
        // buffer is touched.
        if packed.is_empty() {
            return Err(GpuFrameError::InvalidRequest(
                "the scene has no facet planes".to_string(),
            ));
        }
        let environment = environment_params(scene.environment);
        // The per-preset adaptation the CPU tracer applies (identity for an HDR map and
        // for the lit D65 models, Planckian for the rest), so a hybrid frame's CPU and
        // GPU tiles agree.
        let white_balance = environment_white_balance(scene.environment);
        let gpu_material = surface.apply_to_material(GpuGemMaterial::encode(scene.material));
        // One entry per packed `planes` entry, not per facet: the binding sizes `planes` and
        // `facet_finishes` from the same length, and a facet id (planes, then tools) only
        // ever indexes the first `planes + tools` of them -- the rest are never read.
        let gpu_finishes = surface.encode_finishes(scene.facet_finishes, packed.len());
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
            ideal_surface: surface.is_ideal_for_cpu(),
        })
    }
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
    /// (same id), and copied into a fresh [`Arc`] otherwise.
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
                tray_shadow: tray_shadow.cloned(),
                tray_mirror,
            },
            EnvironmentSource::HdrMap {
                map,
                exposure,
                rotation,
            } => Self::Hdr {
                map: shared
                    .filter(|candidate| candidate.id() == map.id())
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
    planes: Vec<GpuFacetPlane>,
    facet_finishes: Vec<FacetFinish>,
    material: GemMaterial,
    environment: OwnedEnvironment,
    tools: Vec<ToolPrimitive>,
    surface: OwnedSurfaceScene,
    estimator: Option<Estimator>,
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
    /// [`GPU_MAX_TOOL_PRIMITIVES`] tools ([`DECLINE_TOO_MANY_TOOLS`]), a play-of-color structure too
    /// dense for the GPU (`bragg_density_decline`), a material the kernels do not support
    /// ([`DECLINE_UNSUPPORTED`]) or a scene without facet planes ([`DECLINE_INVALID`]).
    pub fn build(
        scene: &GpuSceneRef<'_>,
        tools: &[ToolPrimitive],
        surface: SurfaceScene<'_>,
    ) -> Result<Self, DeclineReason> {
        Self::build_shared(scene, tools, surface, None)
    }

    /// [`Self::build`], sharing `shared_hdr` as the picture's HDR map when it is the scene's map
    /// (same id) rather than copying the map.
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
        // The whole-batch declines of the batch entry point, now per picture. Checked before the
        // material is encoded, like the single-picture path checks them before any turn.
        if tools.len() > GPU_MAX_TOOL_PRIMITIVES {
            return Err(DeclineReason(DECLINE_TOO_MANY_TOOLS));
        }
        if let Some(reason) = bragg_density_decline(scene.material, scene.planes) {
            return Err(DeclineReason(reason));
        }
        if !scene.material.gpu_supported() {
            return Err(DeclineReason(DECLINE_UNSUPPORTED));
        }
        let frame_scene = GpuFrameScene {
            camera: scene.camera,
            width: scene.width,
            height: scene.height,
            planes: scene.planes,
            facet_finishes: scene.facet_finishes,
            material: scene.material,
            max_bounces: scene.max_bounces,
            environment: scene.environment,
        };
        let data =
            PreparedData::compute(&frame_scene, tools, &GpuSurfaceScene::from_scene(&surface))
                .map_err(|_| DeclineReason(DECLINE_INVALID))?;
        Ok(Self {
            camera: Camera {
                origin: scene.camera.origin,
                forward: scene.camera.forward,
                right: scene.camera.right,
                up: scene.camera.up,
                fov_tan: scene.camera.fov_tan,
            },
            width: scene.width,
            height: scene.height,
            max_bounces: scene.max_bounces,
            planes: scene.planes.to_vec(),
            facet_finishes: scene.facet_finishes.to_vec(),
            material: scene.material.clone(),
            environment: OwnedEnvironment::from_source(scene.environment, shared_hdr),
            tools: tools.to_vec(),
            surface: surface.to_owned_parts(),
            estimator: scene.estimator,
            pipeline_class: classify_material(scene.material),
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
        self.width as usize * self.height as usize
    }
}

impl GpuFrameRenderer {
    /// Binds `prepared` to this renderer and sizes its buffers: `prepare_turn` without the CPU half.
    ///
    /// `scene` must be `prepared.scene()`, held by the caller so the returned setup can borrow it.
    /// `sample_offset` and `spp` are the sample range to trace. Like `prepare_turn`, this uploads
    /// the scene buffers (taking them out of `self.scene_buffers`, which the caller puts back) and
    /// must run on every turn, with nothing of another picture's chunks still reading a buffer it
    /// replaces.
    ///
    /// # Errors
    ///
    /// As `prepare_turn`: [`GpuFrameError::UnsupportedEnvironment`], [`GpuFrameError::TrayVariant`],
    /// [`GpuFrameError::LegacyWavefrontCollect`] and [`GpuFrameError::DeviceLost`].
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            dead_code,
            reason = "the stream feeder is native-only: the browser build never binds a prepared picture"
        )
    )]
    pub(crate) fn bind_prepared<'a>(
        &mut self,
        prepared: &'a PreparedPicture,
        scene: &'a GpuFrameScene<'a>,
        sample_offset: u32,
        spp: u32,
    ) -> Result<TurnSetup<'a>, GpuFrameError> {
        let request = TurnRequest {
            scene,
            tools: &prepared.tools,
            pipeline_class: prepared.pipeline_class,
            sample_offset,
            spp,
            cancel: None,
            max_chunks: usize::MAX,
            // The picture's surface finish is already part of its data.
            surface: None,
            estimator: prepared.estimator,
        };
        self.bind_data(&request, &prepared.data)
    }
}

#[cfg(test)]
mod tests {
    use bytemuck::Zeroable;

    use super::{
        DECLINE_INVALID, DECLINE_TOO_MANY_TOOLS, DeclineReason, GPU_MAX_TOOL_PRIMITIVES,
        PreparedPicture, ToolPrimitive,
    };
    use crate::{
        optics::{
            materials::GemMaterial,
            raytracer::{Camera, LightingPreset, surface::SurfaceScene},
        },
        renderer::gpu_backend::GpuSceneRef,
    };

    const fn assert_send_static<T: Send + 'static>() {}

    #[test]
    fn a_prepared_picture_is_send_and_static() {
        assert_send_static::<PreparedPicture>();
    }

    fn scene<'a>(camera: &'a Camera, gem: &'a GemMaterial) -> GpuSceneRef<'a> {
        GpuSceneRef {
            camera,
            width: 4,
            height: 3,
            planes: &[],
            facet_finishes: &[],
            material: gem,
            max_bounces: 4,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
            estimator: None,
        }
    }

    #[test]
    fn too_many_tool_primitives_decline_the_whole_picture() {
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
        let gem = GemMaterial::diamond();
        let tools = vec![ToolPrimitive::zeroed(); GPU_MAX_TOOL_PRIMITIVES + 1];
        let result = PreparedPicture::build(&scene(&camera, &gem), &tools, SurfaceScene::IDEAL);
        assert_eq!(
            result.err(),
            Some(DeclineReason(DECLINE_TOO_MANY_TOOLS)),
            "a picture over the tool limit declines at build time"
        );
    }

    #[test]
    fn a_scene_without_planes_or_tools_declines_as_invalid() {
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0);
        let gem = GemMaterial::diamond();
        let result = PreparedPicture::build(&scene(&camera, &gem), &[], SurfaceScene::IDEAL);
        assert_eq!(result.err(), Some(DeclineReason(DECLINE_INVALID)));
    }
}
