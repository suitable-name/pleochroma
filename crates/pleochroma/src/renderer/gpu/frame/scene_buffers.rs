//! The persistent scene/output GPU buffers [`super::GpuFrameRenderer`] holds across
//! calls: [`TransportOutputs`] (the megakernel's four output buffers),
//! [`FrameSceneBuffers`] (the four persistent scene-input buffers plus the HDR
//! environment), and [`WavefrontRayBuffers`] (one chunk's wavefront ray-state
//! struct-of-arrays). See the parent module's doc comment, "Per-frame uploads,
//! persistent staging" and "Wavefront pipeline" sections.

use std::sync::Arc;

use wgpu::BufferUsages;

use crate::{
    geometry::GpuFacetPlane,
    optics::raytracer::EnvironmentSource,
    renderer::{
        buffers::{GpuCameraParams, GpuGemMaterial},
        env_map::EnvironmentMap,
        env_map_gpu::HdrEnvGpuData,
        gpu::{GpuContext, compute},
    },
};

use super::{DEBUG_BUFFER_FLOATS, GpuFrameError};

/// A zero-filled buffer of `count` `T`s. `create_buffer` zero-initialises the allocation, so
/// no host-side vector of zeros is built and copied.
fn zeroed_gpu_buffer<T: bytemuck::Pod>(
    device: &wgpu::Device,
    label: &str,
    count: usize,
    usage: BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (count * size_of::<T>()) as wgpu::BufferAddress,
        usage,
        mapped_at_creation: false,
    })
}

/// The four `transport_main` output buffers, sized for `capacity` (pixel, sample)
/// tuples.
///
/// Held across dispatches by [`super::GpuFrameRenderer`] and reallocated only when a frame
/// needs more capacity than the last one did -- the buffers are large (see the parent
/// module's doc comment) and a progressive render re-dispatches the same geometry many
/// times per second, so recreating them every frame would dominate the frame's own cost.
pub struct TransportOutputs {
    xyz: wgpu::Buffer,
    radiance: wgpu::Buffer,
    lambdas: wgpu::Buffer,
    path_pdf: wgpu::Buffer,
    /// `out_compat`'s backing buffer -- see that binding's own doc comment in
    /// `spectral_transport.wgsl`. Same `write_debug_buffers`-gated, self-test-only
    /// contract as `radiance`/`lambdas`/`path_pdf` above.
    compat: wgpu::Buffer,
    /// Accessed directly (not via an accessor) by [`super::renderer`]'s capacity
    /// bookkeeping and [`super::accumulate`]'s per-chunk resource resolution -- both
    /// siblings of this module.
    pub(super) capacity: usize,
}

impl TransportOutputs {
    /// Allocates all five output buffers at `capacity` tuples (the self-test layout, where
    /// `write_debug_buffers` is on and the shader fills the debug buffers too). Present in the
    /// unit tests and with the `gpu-self-test` feature.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub(crate) fn new(device: &wgpu::Device, capacity: usize) -> Self {
        let usage = BufferUsages::STORAGE | BufferUsages::COPY_SRC;
        Self {
            xyz: compute::zeroed_buffer::<f32>(device, "transport out xyz", capacity * 4, usage),
            radiance: compute::zeroed_buffer::<f32>(
                device,
                "transport out radiance",
                capacity * 8,
                usage,
            ),
            lambdas: compute::zeroed_buffer::<f32>(
                device,
                "transport out lambdas",
                capacity * 8,
                usage,
            ),
            path_pdf: compute::zeroed_buffer::<f32>(
                device,
                "transport out path_pdf",
                capacity * 8,
                usage,
            ),
            compat: compute::zeroed_buffer::<u32>(
                device,
                "transport out compat",
                capacity * 8,
                usage,
            ),
            capacity,
        }
    }

    /// Like the self-test layout of `Self::new`, but for `renderer::gpu::frame`'s production dispatch only --
    /// `xyz` is sized for `capacity` tuples, while the three debug buffers are fixed at
    /// [`DEBUG_BUFFER_FLOATS`] regardless of `capacity`, since a production dispatch's
    /// debug-write bit (bit 0 of `write_debug_buffers`) is always clear and the shader never
    /// writes them.
    pub(crate) fn new_production(device: &wgpu::Device, capacity: usize) -> Self {
        let usage = BufferUsages::STORAGE | BufferUsages::COPY_SRC;
        Self {
            xyz: zeroed_gpu_buffer::<f32>(
                device,
                "transport out xyz (production)",
                capacity * 4,
                usage,
            ),
            radiance: compute::zeroed_buffer::<f32>(
                device,
                "transport out radiance (production, debug writes off, unused)",
                DEBUG_BUFFER_FLOATS,
                usage,
            ),
            lambdas: compute::zeroed_buffer::<f32>(
                device,
                "transport out lambdas (production, debug writes off, unused)",
                DEBUG_BUFFER_FLOATS,
                usage,
            ),
            path_pdf: compute::zeroed_buffer::<f32>(
                device,
                "transport out path_pdf (production, debug writes off, unused)",
                DEBUG_BUFFER_FLOATS,
                usage,
            ),
            compat: compute::zeroed_buffer::<u32>(
                device,
                "transport out compat (production, debug writes off, unused)",
                DEBUG_BUFFER_FLOATS,
                usage,
            ),
            capacity,
        }
    }

    /// The per-tuple result buffer (`capacity * 4` floats: the XYZ triples, then the lost word
    /// of every tuple) the chunk's reduce reads.
    pub(crate) const fn xyz(&self) -> &wgpu::Buffer {
        &self.xyz
    }

    /// The per-channel radiance debug buffer (`out_radiance`); self-test dispatches only.
    pub(crate) const fn radiance(&self) -> &wgpu::Buffer {
        &self.radiance
    }

    /// The per-channel wavelength debug buffer (`out_lambdas`); self-test dispatches only.
    pub(crate) const fn lambdas(&self) -> &wgpu::Buffer {
        &self.lambdas
    }

    /// The per-channel path-density debug buffer (`out_path_pdf`); self-test dispatches only.
    pub(crate) const fn path_pdf(&self) -> &wgpu::Buffer {
        &self.path_pdf
    }

    /// The per-channel MIS-family mask debug buffer (`out_compat`); self-test dispatches only.
    pub(crate) const fn compat(&self) -> &wgpu::Buffer {
        &self.compat
    }
}

/// The four scene-input buffers (camera, material, facet geometry, facet finishes), persistent
/// across every `accumulate` call, not merely within one -- see [`Self::ensure`].
///
/// Held as [`super::GpuFrameRenderer::scene_buffers`] and updated in place via `queue.write_buffer`
/// (camera/material every call; `planes`/`facet_finishes` too, UNLESS the new scene needs more
/// capacity than the buffer already has, in which case it is recreated -- grown, never shrunk,
/// mirroring [`super::GpuFrameRenderer::ensure_capacity`]'s policy for `outputs`). Avoids the
/// four-fresh-buffers-per-call cost a naive implementation would pay: a desktop viewport calling
/// `accumulate` every ~16ms would otherwise recreate all four wgpu buffers that often. None of
/// these four differ between CHUNKS of one frame either -- only `GpuTransportParams` does, itself
/// also a persistent per-slot buffer (see [`super::GpuFrameRenderer::params_buffers`]) rather than
/// a fresh upload in [`super::bind_groups::build_chunk_bind_group`]. See the parent module's doc
/// comment's "Per-frame uploads, persistent staging" section.
pub struct FrameSceneBuffers {
    pub(super) camera: wgpu::Buffer,
    pub(super) material: wgpu::Buffer,
    pub(super) planes: wgpu::Buffer,
    /// `planes`'s allocated capacity, in [`GpuFacetPlane`]s -- may exceed the CURRENT
    /// scene's live plane count when a smaller scene follows a larger one. The live
    /// count is never stored here (it is passed fresh into
    /// [`super::bind_groups::build_chunk_bind_group`] from `state.scene.planes.len()`),
    /// only the buffer's own high-water capacity.
    planes_capacity: usize,
    pub(super) facet_finishes: wgpu::Buffer,
    facet_finishes_capacity: usize,
    /// Bindings 10-14's backing data -- see [`HdrEnvGpuData`]'s doc comment.
    /// Unlike `camera`/`material`/`planes`/`facet_finishes` above, this is REBUILT (never
    /// `queue.write_buffer`d in place) whenever it changes, since a texel buffer's very
    /// SIZE depends on the map's resolution -- there is no fixed-capacity "grow, never
    /// shrink" policy to apply here, just "take the new map's upload on identity change" (see
    /// [`Self::update`]). The upload is the device's shared one
    /// ([`HdrEnvCache`](crate::renderer::gpu::hdr_env_cache::HdrEnvCache)): the event wavefront
    /// binds the same buffers, so a map is on the GPU once, and the cache keeps the
    /// most recently used maps, so scenes taking turns upload each panorama once.
    pub(super) hdr_env: Arc<HdrEnvGpuData>,
    /// The identity of [`Self::hdr_env`]: [`hdr_env_key`] of the `EnvironmentMap` it was uploaded
    /// from (its process-unique id plus its dimensions), or `None` for the placeholder of a studio
    /// environment. [`Self::update`] compares it with the new environment's identity.
    hdr_key: Option<HdrEnvKey>,
    /// The device's CIE tables buffer (`GpuContext::cie_tables`), bound at `CIE_TABLES_BINDING`
    /// by every pipeline that reaches `cie_1931_cmf` or `d65_relative_spectral_power`.
    pub(crate) cie_tables: wgpu::Buffer,
}

/// What identifies an uploaded HDR map: [`EnvironmentMap::id`], width and height.
pub type HdrEnvKey = (u64, usize, usize);

/// The [`HdrEnvKey`] of `map`.
pub const fn hdr_env_key(map: &EnvironmentMap) -> HdrEnvKey {
    (map.id(), map.width(), map.height())
}

/// Builds a fresh, unshared [`HdrEnvGpuData`] for `environment`, for self-test dispatches that
/// want an upload of their own. Every renderer takes its upload from the device's
/// [`HdrEnvCache`](crate::renderer::gpu::hdr_env_cache::HdrEnvCache) instead.
///
/// It is the real upload for `HdrMap`, or
/// [`HdrEnvGpuData::dummy`] for `Studio` (bindings 10-14 must hold something either way).
/// Returns the key the map is identified by (`None` for the dummy).
///
/// Declines an HDR map too large for one storage binding (see
/// [`HdrEnvGpuData::fits_storage_binding`]) before calling [`HdrEnvGpuData::upload`]. The device
/// cache (`HdrEnvCache::map`) makes the same check for every production path.
///
/// # Errors
///
/// [`GpuFrameError::UnsupportedEnvironment`] if `map`'s texel buffer would exceed the
/// device's storage-binding limit; [`GpuFrameError::Declined`] if the device cannot map a buffer
/// for the upload (`HdrEnvGpuData::upload` / `dummy` return the typed error instead of
/// unwinding).
#[cfg(test)]
pub fn build_hdr_env(
    device: &wgpu::Device,
    environment: EnvironmentSource<'_>,
) -> Result<(HdrEnvGpuData, Option<HdrEnvKey>), GpuFrameError> {
    match environment {
        EnvironmentSource::HdrMap { map, .. } => {
            if !HdrEnvGpuData::fits_storage_binding(device, map) {
                return Err(GpuFrameError::UnsupportedEnvironment);
            }
            let data = HdrEnvGpuData::upload(device, map)
                .map_err(|error| GpuFrameError::Declined(error.to_string()))?;
            Ok((data, Some(hdr_env_key(map))))
        }
        EnvironmentSource::Studio { .. } => {
            let data = HdrEnvGpuData::dummy(device)
                .map_err(|error| GpuFrameError::Declined(error.to_string()))?;
            Ok((data, None))
        }
    }
}

/// The device's shared upload for `environment` (see
/// [`HdrEnvCache`](crate::renderer::gpu::hdr_env_cache::HdrEnvCache)) and the identity
/// [`FrameSceneBuffers::hdr_key`] should record it under.
///
/// # Errors
///
/// [`GpuFrameError::UnsupportedEnvironment`] if an HDR map does not fit one storage binding of
/// the device (see [`HdrEnvGpuData::fits_storage_binding`]).
fn shared_hdr_env(
    ctx: &GpuContext,
    environment: EnvironmentSource<'_>,
) -> Result<(Arc<HdrEnvGpuData>, Option<HdrEnvKey>), GpuFrameError> {
    ctx.hdr_env_cache
        .environment(&ctx.device, environment)
        .map_err(|error| {
            error.classify(
                ctx,
                GpuFrameError::UnsupportedEnvironment,
                GpuFrameError::Declined,
                GpuFrameError::DeviceLost,
            )
        })
}

/// Bundles the per-call scene inputs [`FrameSceneBuffers::new`]/[`FrameSceneBuffers::update`]/
/// [`FrameSceneBuffers::ensure`] need, keeping their argument counts within clippy's
/// `too_many_arguments` limit -- the same reason [`super::ChunkFrameState`]/
/// `TransportDispatchArgs`/[`super::TurnSetup`] exist elsewhere in
/// this module tree.
#[derive(Clone, Copy)]
pub struct SceneBufferInputs<'a> {
    pub(crate) camera_params: &'a GpuCameraParams,
    pub(crate) material: &'a GpuGemMaterial,
    pub(crate) planes: &'a [GpuFacetPlane],
    pub(crate) facet_finishes: &'a [u32],
    pub(crate) environment: EnvironmentSource<'a>,
}

impl FrameSceneBuffers {
    /// Creates all four persistent scene buffers plus the HDR environment buffers for the
    /// very first time, sized exactly to the live data. `COPY_DST` is added to every
    /// scene-buffer usage (unlike the self-test-only `build_bind_group_with_tables`'s
    /// one-shot uploads) since [`Self::update`] writes into these same buffers on every
    /// later call -- `hdr_env` has no such in-place-write path (see its own field doc
    /// comment).
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::UnsupportedEnvironment`] if `inputs.environment` is
    /// an HDR map that does not fit one storage binding of the device.
    fn new(ctx: &GpuContext, inputs: &SceneBufferInputs<'_>) -> Result<Self, GpuFrameError> {
        let device = &ctx.device;
        let (hdr_env, hdr_key) = shared_hdr_env(ctx, inputs.environment)?;
        Ok(Self {
            camera: compute::try_upload(
                device,
                "transport camera (persistent)",
                std::slice::from_ref(inputs.camera_params),
                BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            )
            .map_err(|error| {
                error.classify(ctx, GpuFrameError::Declined, GpuFrameError::DeviceLost)
            })?,
            material: compute::try_upload(
                device,
                "transport material (persistent)",
                std::slice::from_ref(inputs.material),
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            )
            .map_err(|error| {
                error.classify(ctx, GpuFrameError::Declined, GpuFrameError::DeviceLost)
            })?,
            planes: compute::try_upload(
                device,
                "transport planes (persistent)",
                inputs.planes,
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            )
            .map_err(|error| {
                error.classify(ctx, GpuFrameError::Declined, GpuFrameError::DeviceLost)
            })?,
            planes_capacity: inputs.planes.len(),
            facet_finishes: compute::try_upload(
                device,
                "transport facet finishes (persistent)",
                inputs.facet_finishes,
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            )
            .map_err(|error| {
                error.classify(ctx, GpuFrameError::Declined, GpuFrameError::DeviceLost)
            })?,
            facet_finishes_capacity: inputs.facet_finishes.len(),
            hdr_env,
            hdr_key,
            cie_tables: ctx.cie_tables.clone(),
        })
    }

    /// Updates all four persistent scene buffers in place for a new `accumulate` call, in
    /// lieu of recreating them -- see this struct's own doc comment. `hdr_env` is instead
    /// taken from the device's cache again whenever `inputs.environment`'s identity has changed since the
    /// last call (a different `EnvironmentMap`, or a switch to/from `HdrMap` entirely) --
    /// see [`HdrEnvCache`](crate::renderer::gpu::hdr_env_cache::HdrEnvCache).
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::UnsupportedEnvironment`] if the identity change above
    /// requires a new upload of `hdr_env` and the map does not fit one storage binding. `self.camera`/`self.material`/`self.planes`/
    /// `self.facet_finishes` are already written by the time this can happen (they come
    /// first, above), so they stay valid regardless of whether this returns `Err`.
    fn update(
        &mut self,
        ctx: &GpuContext,
        inputs: &SceneBufferInputs<'_>,
    ) -> Result<(), GpuFrameError> {
        let (device, queue) = (&ctx.device, &ctx.queue);
        let SceneBufferInputs {
            camera_params,
            material,
            planes,
            facet_finishes,
            environment,
        } = *inputs;

        // Fixed-size every call -- always a write, never a resize.
        queue.write_buffer(&self.camera, 0, bytemuck::bytes_of(camera_params));
        queue.write_buffer(&self.material, 0, bytemuck::bytes_of(material));

        if planes.len() > self.planes_capacity {
            self.planes = compute::try_upload(
                device,
                "transport planes (persistent, grown)",
                planes,
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            )
            .map_err(|error| {
                error.classify(ctx, GpuFrameError::Declined, GpuFrameError::DeviceLost)
            })?;
            self.planes_capacity = planes.len();
        } else {
            queue.write_buffer(&self.planes, 0, bytemuck::cast_slice(planes));
        }

        if facet_finishes.len() > self.facet_finishes_capacity {
            self.facet_finishes = compute::try_upload(
                device,
                "transport facet finishes (persistent, grown)",
                facet_finishes,
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            )
            .map_err(|error| {
                error.classify(ctx, GpuFrameError::Declined, GpuFrameError::DeviceLost)
            })?;
            self.facet_finishes_capacity = facet_finishes.len();
        } else {
            queue.write_buffer(
                &self.facet_finishes,
                0,
                bytemuck::cast_slice(facet_finishes),
            );
        }

        let new_identity = match environment {
            EnvironmentSource::HdrMap { map, .. } => Some(hdr_env_key(map)),
            EnvironmentSource::Studio { .. } => None,
        };
        if self.hdr_key != new_identity {
            // The device cache finds a map among the most recently used ones, or one another
            // renderer still binds, without an upload.
            let (data, key) = shared_hdr_env(ctx, environment)?;
            self.hdr_env = data;
            self.hdr_key = key;
        }
        Ok(())
    }

    /// Create-or-update entry point every caller in this module uses: `existing` comes
    /// from `self.scene_buffers.take()`, `None` only before this renderer's very first
    /// `accumulate` call. Taking `self.scene_buffers` out and returning an OWNED `Self`
    /// (rather than binding a `&FrameSceneBuffers` borrowed from `self`) deliberately
    /// keeps the returned value independent of `self` for the rest of the caller's
    /// dispatch loop, which still needs `self.dispatch_chunk`/`self.drain_pending_chunk`
    /// (`&self`/`&mut self`) alongside it -- the caller is responsible for putting it
    /// back via `self.scene_buffers = Some(..)` once done.
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::UnsupportedEnvironment`] if `inputs.environment` is
    /// an HDR map whose texel buffer would exceed the device's storage-binding limit --
    /// the same condition as [`Self::update`]. On the `existing.update` branch,
    /// an `Err` here still leaves every OTHER buffer (`camera`/`material`/`planes`/
    /// `facet_finishes`) freshly written -- only the HDR rebuild itself is abandoned, so
    /// `existing` is dropped along with this call rather than partially reused.
    pub(crate) fn ensure(
        existing: Option<Self>,
        ctx: &GpuContext,
        inputs: &SceneBufferInputs<'_>,
    ) -> Result<Self, GpuFrameError> {
        existing.map_or_else(
            || Self::new(ctx, inputs),
            |mut existing| {
                existing.update(ctx, inputs)?;
                Ok(existing)
            },
        )
    }
}

/// One chunk's wavefront ray-state struct-of-arrays buffers.
///
/// They mirror
/// `wavefront_transport.wgsl`'s bindings 16-35 exactly (binding 15,
/// `GpuWavefrontParams`, is uploaded separately since it's rewritten every bounce
/// round, unlike these, which are allocated once per chunk -- see
/// [`super::GpuFrameRenderer::dispatch_chunk_wavefront`]). Every per-ray array is flat,
/// sized to `tuples` rays (an 8-channel field to `tuples * 8`); `block_alive_count`/
/// `block_offset` are sized to `tuples.div_ceil(64)` workgroups. See
/// `wavefront_transport.wgsl`'s own module doc comment for what each binding holds.
///
/// Native only: the web build runs no legacy wavefront.
#[cfg(not(target_arch = "wasm32"))]
pub struct WavefrontRayBuffers {
    pub(super) origin: wgpu::Buffer,
    pub(super) dir: wgpu::Buffer,
    pub(super) k: wgpu::Buffer,
    pub(super) prev_plane_normal: wgpu::Buffer,
    pub(super) flags: wgpu::Buffer,
    pub(super) stokes: wgpu::Buffer,
    pub(super) radiance: wgpu::Buffer,
    pub(super) path_pdf: wgpu::Buffer,
    pub(super) split_radiance: wgpu::Buffer,
    pub(super) compat: wgpu::Buffer,
    pub(super) pending_light_mis: wgpu::Buffer,
    /// `ray_pending_light_mis_dir` (binding 34) -- see that WGSL binding's own doc
    /// comment (`wavefront_transport.wgsl`) for what it holds (the light-MIS interior
    /// pre-refraction direction, carried alongside `pending_light_mis` itself).
    /// Allocated/reset exactly like `pending_light_mis`, just `[f32; 4]` instead of
    /// `f32` (`.w` unused, matching `origin`/`dir`/`k`/`prev_plane_normal` above).
    pub(super) pending_light_mis_dir: wgpu::Buffer,
    /// `ray_nee_xyz` (binding 35) -- see that WGSL binding's own doc comment
    /// (`wavefront_transport.wgsl`) for what it holds (the running total of every
    /// Henyey-Greenstein scattering-point NEE deposit for this ray so far, each already
    /// integrated to XYZ). Allocated/reset exactly like `pending_light_mis_dir`, same
    /// `[f32; 4]` shape (`.w` unused).
    pub(super) nee_xyz: wgpu::Buffer,
    pub(super) lambdas: wgpu::Buffer,
    pub(super) seed: wgpu::Buffer,
    /// `active_ray_indices` (binding 29): the CURRENT bounce round's live ray indices.
    pub(super) active_in: wgpu::Buffer,
    /// `active_ray_indices_next` (binding 30): `wavefront_compact_scatter`'s
    /// destination, copied back into `active_in` before the next round -- see
    /// `dispatch_chunk_wavefront`'s own comment on why a copy, not a bind-group swap.
    pub(super) active_out: wgpu::Buffer,
    /// `compact_local_offset` (binding 31).
    pub(super) local_offset: wgpu::Buffer,
    /// `compact_block_alive_count` (binding 32) -- summed on the device every round.
    pub(super) block_alive_count: wgpu::Buffer,
    /// `compact_block_offset` (binding 33) -- written on the device every round, as the
    /// exclusive prefix sum of `block_alive_count` (`wavefront_compact_offsets`).
    pub(super) block_offset: wgpu::Buffer,
    /// `wf_indirect` (binding 36): the indirect dispatch arguments of the coming round in words
    /// 0-2 and the survivor count of the round just compacted in word 3, then one word per round:
    /// the survivors after it (the survival curve). The host writes the first round's arguments
    /// once; the round kernels keep it after that.
    pub(super) indirect: wgpu::Buffer,
}

#[cfg(not(target_arch = "wasm32"))]
impl WavefrontRayBuffers {
    /// Allocates (zeroed) every per-ray wavefront buffer for `tuples` rays, plus the
    /// per-workgroup compaction buffers sized to `tuples.div_ceil(WORKGROUP_SIZE)`, and the
    /// `indirect` buffer with a survival-curve word for each of `rounds` bounce rounds.
    pub(crate) fn new(device: &wgpu::Device, tuples: usize, rounds: usize) -> Self {
        use self::zeroed_gpu_buffer as zeroed;

        let storage_rw = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        // `block_alive_count` additionally needs `COPY_SRC`: the host-synced reference path of
        // the tests reads it back every bounce round (see `dispatch_chunk_wavefront`).
        let storage_rw_src = storage_rw | wgpu::BufferUsages::COPY_SRC;

        let workgroups = tuples.div_ceil(super::WORKGROUP_SIZE);
        Self {
            origin: zeroed::<[f32; 4]>(device, "wf ray_origin", tuples, storage_rw),
            dir: zeroed::<[f32; 4]>(device, "wf ray_dir", tuples, storage_rw),
            k: zeroed::<[f32; 4]>(device, "wf ray_k", tuples, storage_rw),
            prev_plane_normal: zeroed::<[f32; 4]>(
                device,
                "wf ray_prev_plane_normal",
                tuples,
                storage_rw,
            ),
            flags: zeroed::<u32>(device, "wf ray_flags", tuples, storage_rw),
            stokes: zeroed::<[f32; 4]>(device, "wf ray_stokes", tuples * 8, storage_rw),
            radiance: zeroed::<f32>(device, "wf ray_radiance", tuples * 8, storage_rw),
            path_pdf: zeroed::<f32>(device, "wf ray_path_pdf", tuples * 8, storage_rw),
            split_radiance: zeroed::<f32>(device, "wf ray_split_radiance", tuples * 8, storage_rw),
            compat: zeroed::<u32>(device, "wf ray_compat", tuples * 8, storage_rw),
            pending_light_mis: zeroed::<f32>(
                device,
                "wf ray_pending_light_mis",
                tuples,
                storage_rw,
            ),
            pending_light_mis_dir: zeroed::<[f32; 4]>(
                device,
                "wf ray_pending_light_mis_dir",
                tuples,
                storage_rw,
            ),
            nee_xyz: zeroed::<[f32; 4]>(device, "wf ray_nee_xyz", tuples, storage_rw),
            lambdas: zeroed::<f32>(device, "wf ray_lambdas", tuples * 8, storage_rw),
            seed: zeroed::<u32>(device, "wf ray_seed", tuples, storage_rw),
            active_in: zeroed::<u32>(device, "wf active_ray_indices", tuples, storage_rw),
            // Needs `COPY_SRC`: `dispatch_chunk_wavefront` copies it back into `active_in`
            // after `wavefront_compact_scatter` fills it, and only `COPY_SRC` buffers can be
            // copy sources.
            active_out: zeroed::<u32>(device, "wf active_ray_indices_next", tuples, storage_rw_src),
            local_offset: zeroed::<u32>(device, "wf compact_local_offset", tuples, storage_rw),
            block_alive_count: zeroed::<u32>(
                device,
                "wf compact_block_alive_count",
                workgroups.max(1),
                storage_rw_src,
            ),
            block_offset: zeroed::<u32>(
                device,
                "wf compact_block_offset",
                workgroups.max(1),
                storage_rw,
            ),
            indirect: zeroed::<u32>(
                device,
                "wf indirect",
                4 + rounds,
                storage_rw_src | wgpu::BufferUsages::INDIRECT,
            ),
        }
    }
}
