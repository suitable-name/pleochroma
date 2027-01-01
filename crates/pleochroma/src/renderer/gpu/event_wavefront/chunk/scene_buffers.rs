//! Persistent GPU-side scene buffers of the event wavefront renderer.
//!
//! The HDR environment upload (the device's `HdrEnvCache`) and the update inputs are shared with
//! `frame::scene_buffers::FrameSceneBuffers`. TODO: fold the rest of this into it (the params
//! buffer, `planes_len` and the write-on-change bookkeeping, which the frame copy lacks).

use std::{num::NonZeroU32, sync::Arc};

use wgpu::BufferUsages;

use crate::{
    geometry::GpuFacetPlane,
    optics::raytracer::EnvironmentSource,
    renderer::{
        buffers::{GpuCameraParams, GpuGemMaterial, GpuTransportParams},
        env_map_gpu::HdrEnvGpuData,
        gpu::{
            GpuContext, compute,
            frame::{HdrEnvKey, OpticsTablesGpu, SceneBufferInputs, hdr_env_key},
        },
    },
};

use crate::renderer::{gpu::event_wavefront::EwError, gpu_backend::GpuSceneDecline};

/// Persistent GPU-side scene buffers, updated in place across frames/chunks.
///
/// `planes` below is the *packed* planes binding: pass `pack_planes_and_tools(planes, tools)`
/// wherever a `planes: &[GpuFacetPlane]` argument is taken, and a facet-finish list of the same
/// (packed) length.
pub struct SceneBuffers {
    pub camera: wgpu::Buffer,
    pub params: wgpu::Buffer,
    pub material: wgpu::Buffer,
    /// The `planes` binding: the stone's planes, then the packed concave-tool records
    /// (`geometry::tool::pack_planes_and_tools`; the tool count is
    /// `GpuTransportParams::num_tools`). Reusing the binding keeps every kernel's storage-buffer
    /// count unchanged.
    pub planes: wgpu::Buffer,
    pub planes_capacity: usize,
    /// Entries (planes plus 5 per tool) the current scene occupies in `planes`, which is also
    /// the entry count of `facet_finishes`. The binding size follows it, not the capacity: a
    /// buffer grown for an earlier, larger scene must not make `arrayLength(&planes)` lie.
    pub planes_len: NonZeroU32,
    pub facet_finishes: wgpu::Buffer,
    pub facet_finishes_capacity: usize,
    /// The HDR environment bindings 10-14: the device's shared upload
    /// (`HdrEnvCache`), the same buffers the megakernel binds.
    pub hdr_env: Arc<HdrEnvGpuData>,
    /// Map id and dimensions of the uploaded map (`EnvironmentMap::id`, width, height); `None`
    /// while the placeholder is bound.
    pub hdr_env_identity: Option<HdrEnvKey>,
    /// The optics lookup table buffer of the material being rendered, bound at
    /// `OPTICS_TABLES_BINDING` of the kernels compiled for a class with
    /// `material_class::OPTICS_TABLES`. Empty (nothing built) otherwise.
    pub optics_tables: OpticsTablesGpu,
    /// The device's CIE tables buffer (`GpuContext::cie_tables`), bound at `CIE_TABLES_BINDING` by
    /// the kernels that reach `cie_1931_cmf` or `d65_relative_spectral_power`.
    pub cie_tables: wgpu::Buffer,
    /// The bytes last written to `camera`, `material`, `planes` and `facet_finishes`.
    uploaded: UploadedScene,
}

/// The contents of the scene buffers that [`SceneBuffers::update`] writes only on a change.
struct UploadedScene {
    /// The bytes of the [`GpuCameraParams`].
    camera: Vec<u8>,
    /// The bytes of the [`GpuGemMaterial`].
    material: Vec<u8>,
    /// The packed planes binding.
    planes: Vec<GpuFacetPlane>,
    /// The facet finishes, one per packed plane.
    facet_finishes: Vec<u32>,
}

fn live_geometry_count(planes: usize, finishes: usize) -> Result<NonZeroU32, EwError> {
    let count = u32::try_from(planes).map_err(|_| GpuSceneDecline::GeometryBytes)?;
    let count = NonZeroU32::new(count).ok_or(GpuSceneDecline::EmptyGeometry)?;
    if finishes != planes {
        return Err(EwError::InvalidBufferSize {
            expected: planes,
            actual: finishes,
        });
    }
    Ok(count)
}

impl SceneBuffers {
    /// Creates the persistent scene buffers.
    ///
    /// # Errors
    ///
    /// [`EwError::UnsupportedEnvironment`] if an HDR environment map does not fit a storage
    /// binding of the device.
    pub fn new(
        ctx: &GpuContext,
        camera_params: &GpuCameraParams,
        params: &GpuTransportParams,
        material: &GpuGemMaterial,
        planes: &[GpuFacetPlane],
        facet_finishes: &[u32],
        environment: EnvironmentSource<'_>,
    ) -> Result<Self, EwError> {
        let planes_len = live_geometry_count(planes.len(), facet_finishes.len())?;
        let device = &ctx.device;
        let (hdr_env, hdr_env_identity) = ctx
            .hdr_env_cache
            .environment(device, environment)
            .map_err(|error| {
                error.classify(
                    ctx,
                    EwError::UnsupportedEnvironment,
                    EwError::Declined,
                    EwError::DeviceLost,
                )
            })?;

        Ok(Self {
            camera: compute::try_upload(
                device,
                "ew camera (persistent)",
                std::slice::from_ref(camera_params),
                BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            )
            .map_err(|error| error.classify(ctx, EwError::Declined, EwError::DeviceLost))?,
            params: compute::try_upload(
                device,
                "ew params (persistent)",
                std::slice::from_ref(params),
                BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            )
            .map_err(|error| error.classify(ctx, EwError::Declined, EwError::DeviceLost))?,
            material: compute::try_upload(
                device,
                "ew material (persistent)",
                std::slice::from_ref(material),
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            )
            .map_err(|error| error.classify(ctx, EwError::Declined, EwError::DeviceLost))?,
            planes: compute::try_upload(
                device,
                "ew planes (persistent)",
                planes,
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            )
            .map_err(|error| error.classify(ctx, EwError::Declined, EwError::DeviceLost))?,
            planes_capacity: planes.len(),
            planes_len,
            facet_finishes: compute::try_upload(
                device,
                "ew facet finishes (persistent)",
                facet_finishes,
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            )
            .map_err(|error| error.classify(ctx, EwError::Declined, EwError::DeviceLost))?,
            facet_finishes_capacity: facet_finishes.len(),
            hdr_env,
            hdr_env_identity,
            optics_tables: OpticsTablesGpu::default(),
            cie_tables: ctx.cie_tables.clone(),
            uploaded: UploadedScene {
                camera: bytemuck::bytes_of(camera_params).to_vec(),
                material: bytemuck::bytes_of(material).to_vec(),
                planes: planes.to_vec(),
                facet_finishes: facet_finishes.to_vec(),
            },
        })
    }

    /// Updates scene buffers in place, reallocating only if capacity must grow.
    ///
    /// The camera, material, planes and facet finishes are written only when they differ from
    /// what the buffers hold. The transport params buffer is not written here: every dispatch
    /// writes it before its first pass.
    ///
    /// # Errors
    ///
    /// [`EwError::UnsupportedEnvironment`] if an HDR environment map does not fit a storage
    /// binding of the device.
    pub fn update(
        &mut self,
        ctx: &GpuContext,
        inputs: &SceneBufferInputs<'_>,
    ) -> Result<(), EwError> {
        let (device, queue) = (&ctx.device, &ctx.queue);
        let SceneBufferInputs {
            camera_params,
            material,
            planes,
            facet_finishes,
            environment,
        } = *inputs;
        let planes_len = live_geometry_count(planes.len(), facet_finishes.len())?;
        let camera_bytes = bytemuck::bytes_of(camera_params);
        if camera_bytes != self.uploaded.camera.as_slice() {
            queue.write_buffer(&self.camera, 0, camera_bytes);
            self.uploaded.camera = camera_bytes.to_vec();
        }
        let material_bytes = bytemuck::bytes_of(material);
        if material_bytes != self.uploaded.material.as_slice() {
            queue.write_buffer(&self.material, 0, material_bytes);
            self.uploaded.material = material_bytes.to_vec();
        }

        if planes.len() > self.planes_capacity {
            self.planes = compute::try_upload(
                device,
                "ew planes (persistent, grown)",
                planes,
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            )
            .map_err(|error| error.classify(ctx, EwError::Declined, EwError::DeviceLost))?;
            self.planes_capacity = planes.len();
            self.uploaded.planes = planes.to_vec();
        } else if bytemuck::cast_slice::<_, u8>(planes)
            != bytemuck::cast_slice::<_, u8>(&self.uploaded.planes)
        {
            queue.write_buffer(&self.planes, 0, bytemuck::cast_slice(planes));
            self.uploaded.planes = planes.to_vec();
        }

        if facet_finishes.len() > self.facet_finishes_capacity {
            self.facet_finishes = compute::try_upload(
                device,
                "ew facet finishes (persistent, grown)",
                facet_finishes,
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            )
            .map_err(|error| error.classify(ctx, EwError::Declined, EwError::DeviceLost))?;
            self.facet_finishes_capacity = facet_finishes.len();
            self.uploaded.facet_finishes = facet_finishes.to_vec();
        } else if facet_finishes != self.uploaded.facet_finishes.as_slice() {
            queue.write_buffer(
                &self.facet_finishes,
                0,
                bytemuck::cast_slice(facet_finishes),
            );
            self.uploaded.facet_finishes = facet_finishes.to_vec();
        }

        let new_identity = match environment {
            EnvironmentSource::HdrMap { map, .. } => Some(hdr_env_key(map)),
            EnvironmentSource::Studio { .. } => None,
        };
        if new_identity != self.hdr_env_identity {
            let (hdr_env, hdr_env_identity) = ctx
                .hdr_env_cache
                .environment(device, environment)
                .map_err(|error| {
                    error.classify(
                        ctx,
                        EwError::UnsupportedEnvironment,
                        EwError::Declined,
                        EwError::DeviceLost,
                    )
                })?;
            self.hdr_env = hdr_env;
            self.hdr_env_identity = hdr_env_identity;
        }

        // Publish the binding length only when both plane and finish uploads succeeded.
        self.planes_len = planes_len;
        Ok(())
    }
}
