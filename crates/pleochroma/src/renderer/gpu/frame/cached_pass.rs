//! Phase B passes of the path cache: slab upload, the chunk loop and the fired-sample completion.
//!
//! This module is a child of `renderer::gpu::frame` (`frame/cached_pass.rs`): it needs the
//! renderer's private state (device, scene buffers, chunk sizing, poisoning) exactly as
//! `frame::live` does, and it is the cached twin of that module.
//!
//! # One slab, one turn sequence
//!
//! A pass with a cache runs one slab at a time
//! ([`GpuFrameRenderer::accumulate_cached_slab_turn`]). The slab's cached live pixels become a
//! flat list of real pixel indices (the virtual pixels), and the slab is processed in chunks
//! exactly like a live pass: `pcb_phase_b_main` writes one XYZ triple per (pixel, sample) tuple
//! into the transport output buffer, then (when the GPU completes the fired samples) the
//! completion pass traces each fired sample and adds its completion into the sample's own tuple
//! slot, `reduce_xyz_live_main` sums each pixel's samples (and the odd absolute samples into
//! half-buffer B), and the sums are read back and added to the caller's compact sums. Chunk
//! sizing, the turn budget, cancellation and poisoning are the live pass's.
//!
//! A renderer that cannot build or bind the completion pass (see [`Completion`]) skips it, reads
//! the fired list back and leaves the completion to the host (`GpuPathCache::complete_residuals`).
//!
//! # Double buffering
//!
//! After the first chunk of a slab is submitted (the GPU is busy), and before the host waits for
//! it, the next slab of the pass is staged: its words are copied into the creation mapping of a
//! fresh buffer (the unmap is ordered before every later submission) while the GPU shades the
//! current slab. The staged slab goes into the resident map,
//! so the next turn sequence finds it uploaded. The system-RAM tier drops a slab when its sequence
//! is done; the video-memory tier keeps it for the next pass.
//!
//! Which slab holds which tiles, and which pixels each chunk covers, are decided before any
//! upload, from tile sizes and the live set only; an upload's timing cannot change a result.

use std::{
    collections::{HashMap, hash_map::Entry},
    sync::atomic::Ordering,
};

use wgpu::BufferUsages;

use super::{
    ChunkCursor, ChunkFrameState, ChunkTurnOutcome, GpuFrameError, GpuPipelineKind, TurnRequest,
    TurnSetup,
    dispatch::count_u32,
    live::{GpuReduceLiveParams, LiveSums},
    live_source::{LIVE_REDUCE_ENTRY, LIVE_REDUCE_SHADER_SRC},
    renderer::GpuFrameRenderer,
    scene_buffers::FrameSceneBuffers,
};
use crate::renderer::{
    gpu::{
        compute,
        path_cache::{PHASE_B_ENTRY, phase_b_source},
    },
    gpu_backend::HostSlab,
};

mod completion;
mod submit;
mod upload;

use completion::Completion;
use upload::{DeviceTransfers, GpuSlab, upload_slab};

/// Binding of the slab words in `phase_b.wgsl`.
pub const BIND_WORDS: u32 = 180;
/// Binding of the tile word offsets.
pub const BIND_TILE_OFFSETS: u32 = 181;
/// Binding of the pass's real pixel indices.
pub const BIND_PIXELS: u32 = 182;
/// Binding of the pass parameters ([`GpuPhaseBParams`]).
pub const BIND_PARAMS: u32 = 183;
/// Binding of the fired-sample list.
pub const BIND_FIRED: u32 = 184;

/// Storage buffers phase B binds at once: material, output, HDR texels, slab words, tile offsets,
/// pixel list and fired list.
const PHASE_B_STORAGE_BUFFERS: u32 = 7;

/// Floats the reduce kernel writes per pixel: the summed XYZ, then the odd-sample XYZ.
const FLOATS_PER_PIXEL: usize = 6;

/// Floats of a chunk's reduced output per pixel: the sums of all pixels, then the lost-light
/// values of all pixels (`renderer::gpu::lost_light`).
const OUTPUT_FLOATS_PER_PIXEL: usize =
    FLOATS_PER_PIXEL + crate::renderer::gpu::lost_light::VALUES_PER_PIXEL;

/// The most fired-sample entries one chunk may need while the host completes them. A chunk's
/// tuples are capped to it while the residual is on, so the list never overflows and the readback
/// and the CPU work per chunk stay bounded. A GPU-completed chunk is capped by the storage
/// binding instead ([`GpuFrameRenderer::fired_entry_limit`]).
const FIRED_CAPACITY_MAX: usize = 1 << 20;

/// Bytes of the fired list's count header (`PcbFired::count`, padded to 16-byte alignment).
const FIRED_HEADER_BYTES: u64 = 16;

/// Bytes of one fired-list entry (`vec4<u32>`).
const FIRED_ENTRY_BYTES: u64 = 16;

/// `PcbParams` of `phase_b.wgsl` (binding [`BIND_PARAMS`]): 32 bytes.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuPhaseBParams {
    /// Tile edge in pixels.
    pub(crate) tile: u32,
    /// Tiles per frame row.
    pub(crate) tiles_x: u32,
    /// Frame width in pixels.
    pub(crate) width: u32,
    /// Row-major index of the slab's first tile.
    pub(crate) first_tile: u32,
    /// 1 when samples may be appended to the fired list.
    pub(crate) fire_enabled: u32,
    /// Entries the fired list can hold.
    pub(crate) fired_capacity: u32,
    /// Pads the struct to 32 bytes.
    pub(crate) _pad0: u32,
    /// Pads the struct to 32 bytes.
    pub(crate) _pad1: u32,
}

/// How the cache's tiles tile the frame, as phase B reads them.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SlabGeometry {
    /// Tile edge in pixels.
    pub tile: u32,
    /// Tiles per frame row.
    pub tiles_x: u32,
    /// Frame width in pixels.
    pub width: u32,
}

/// One slab of a pass: what to shade, what to stage next, and how to treat the slab afterwards.
pub struct CachedSlabJob<'a, 'f> {
    /// The id of the cache the slab belongs to.
    pub cache_id: u64,
    /// Keep the slab on the GPU after its turns (the video-memory tier).
    pub resident: bool,
    /// The slab to shade.
    pub slab: &'a HostSlab<'f>,
    /// The slab to stage while this one shades, if any.
    pub next: Option<&'a HostSlab<'f>>,
    /// The tile geometry of the cache.
    pub geometry: SlabGeometry,
    /// Whether the kernel appends the samples whose residual is completed (on the GPU, or on the
    /// host where the GPU cannot).
    pub fire: bool,
    /// Sleep before an upload (a test hook: the output must not depend on upload timing).
    pub stage_delay: std::time::Duration,
    /// Complete the fired samples on the host even where the GPU could
    /// (`GpuPathCache::with_cpu_completion`, a test and diagnostics hook).
    pub cpu_completion: bool,
}

/// What a slab's turns carry from one turn to the next.
#[derive(Default)]
pub struct CachedSlabProgress {
    /// The slab's pixel list on the GPU, uploaded on the first turn.
    list: Option<wgpu::Buffer>,
    /// Whether the next slab has been staged.
    next_staged: bool,
    /// The fired samples read back for the host completion: `[virtual pixel, absolute sample,
    /// position, tuple]`; empty when the GPU completes them.
    pub(crate) fired: Vec<[u32; 4]>,
    /// Whether the GPU completes this slab's fired samples. Every turn assigns it before its
    /// first chunk; that turn's chunk cap, completion pass and fired readback read it.
    completed_on_gpu: bool,
}

/// What a [`GpuFrameRenderer`] holds for cached passes. All empty until the first one.
#[derive(Default)]
pub(super) struct CachedState {
    /// The completion decision and pipeline by class value, made on the first fired slab of the
    /// class. Looked up, never iterated.
    completions: HashMap<u32, Completion>,
    /// The phase B pipelines by class value, built lazily. Looked up, never iterated.
    pipelines: HashMap<u32, wgpu::ComputePipeline>,
    /// `reduce_xyz_live_main`.
    reduce: Option<wgpu::ComputePipeline>,
    /// The persistent [`GpuReduceLiveParams`] uniform.
    reduce_params: Option<wgpu::Buffer>,
    /// The persistent [`GpuPhaseBParams`] uniform.
    phase_params: Option<wgpu::Buffer>,
    /// The reduced output of the chunk in flight and the pixels it holds.
    out: Option<(wgpu::Buffer, usize)>,
    /// The fired-sample list and the entries it holds.
    fired: Option<(wgpu::Buffer, usize)>,
    /// Uploaded slabs by (cache id, slab index). Looked up and filtered, never iterated for a
    /// decision.
    resident: HashMap<(u64, usize), GpuSlab>,
    /// Test seam: every transfer of every slab upload.
    #[cfg(test)]
    transfers: Vec<upload::Transfer>,
}

impl CachedState {
    /// Drops the compiled phase B, completion and reduce pipelines; the buffers and the uploaded
    /// slabs stay. The next cached pass builds the pipelines again.
    pub(super) fn forget_pipelines(&mut self) {
        self.pipelines.clear();
        self.reduce = None;
        self.completions.clear();
    }

    /// The pipelines held: phase B and completion by class, and the reduce pipeline (the tests
    /// count them).
    #[cfg(test)]
    pub(super) fn pipeline_count(&self) -> usize {
        self.pipelines.len() + self.completions.len() + usize::from(self.reduce.is_some())
    }
}

impl GpuFrameRenderer {
    /// Drops every slab of the cache `cache_id` from the GPU.
    pub(crate) fn release_cached_slabs(&mut self, cache_id: u64) {
        self.live
            .cached
            .resident
            .retain(|(id, _), _| *id != cache_id);
    }

    /// The largest slab, in bytes, this device can bind.
    #[must_use]
    pub(crate) fn storage_binding_limit(&self) -> u64 {
        let limits = self.ctx.device.limits();
        limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size)
    }

    /// Whether this device takes its video memory from system RAM: an integrated GPU or a software
    /// adapter. Both copies of a video-memory cache then come out of one pool.
    #[must_use]
    pub(crate) fn shares_system_memory(&self) -> bool {
        matches!(
            self.adapter_device_type(),
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::Cpu
        )
    }

    /// The kind of the adapter this renderer runs on.
    #[must_use]
    pub(crate) fn adapter_device_type(&self) -> wgpu::DeviceType {
        self.ctx.adapter.get_info().device_type
    }

    /// Slabs of any cache currently held on the GPU.
    #[cfg(test)]
    pub(crate) fn cached_slab_count(&self) -> usize {
        self.live.cached.resident.len()
    }

    /// Runs one fairness turn of the slab `job`: at most `request.max_chunks` chunks starting at
    /// `cursor` (counted in virtual pixels of the slab), nothing left in flight when it returns,
    /// and the renderer poisoned on a device loss -- the cached twin of
    /// [`Self::accumulate_live_turn`].
    ///
    /// `sums` are compact: entry `v` belongs to the real pixel `job.slab.pixels[v]`.
    ///
    /// # Errors
    ///
    /// The conditions of [`Self::accumulate`], plus [`GpuFrameError::LivePassUnavailable`] for the
    /// legacy wavefront kernels, a slab the device cannot bind, or sums of the wrong length, and
    /// [`GpuFrameError::DeviceLimits`] for a device with too few storage buffers.
    pub(crate) fn accumulate_cached_slab_turn(
        &mut self,
        request: &TurnRequest<'_>,
        job: &CachedSlabJob<'_, '_>,
        progress: &mut CachedSlabProgress,
        sums: &mut LiveSums<'_>,
        cursor: &mut ChunkCursor,
    ) -> Result<ChunkTurnOutcome, GpuFrameError> {
        if self.poisoned {
            return Err(GpuFrameError::DeviceLost(
                "GPU renderer poisoned by a previous failed chunk readback".to_string(),
            ));
        }
        if self.turn_in_progress {
            self.abandon_in_flight();
            return Err(GpuFrameError::DeviceLost(
                "GPU renderer poisoned: a previous turn unwound without completing".to_string(),
            ));
        }
        self.check_uncaptured_error()?;
        self.turn_in_progress = true;
        let result = self.accumulate_cached_slab_body(request, job, progress, sums, cursor);
        self.turn_in_progress = false;
        if let Err(error) = &result {
            self.settle_after_error(error);
        }
        result
    }

    /// The body [`Self::accumulate_cached_slab_turn`] wraps with the poisoning checks.
    fn accumulate_cached_slab_body(
        &mut self,
        request: &TurnRequest<'_>,
        job: &CachedSlabJob<'_, '_>,
        progress: &mut CachedSlabProgress,
        sums: &mut LiveSums<'_>,
        cursor: &mut ChunkCursor,
    ) -> Result<ChunkTurnOutcome, GpuFrameError> {
        let scene = request.scene;
        let count = job.slab.pixels.len();
        if sums.sum.len() != count || sums.half_b.len() != count {
            return Err(GpuFrameError::LivePassUnavailable(
                "the cached sums must have one entry per cached pixel of the slab".to_string(),
            ));
        }
        if request.spp == 0 || count == 0 {
            return Ok(ChunkTurnOutcome::Done);
        }
        if !scene.material.gpu_supported() {
            return Err(GpuFrameError::UnsupportedMaterial(
                scene.material.name.clone(),
            ));
        }
        if self.pipeline_kind != GpuPipelineKind::Megakernel {
            return Err(GpuFrameError::LivePassUnavailable(
                "cached passes run on the megakernel, not the legacy wavefront".to_string(),
            ));
        }
        let limits = self.ctx.device.limits();
        if limits.max_storage_buffers_per_shader_stage < PHASE_B_STORAGE_BUFFERS {
            return Err(GpuFrameError::DeviceLimits {
                needed: PHASE_B_STORAGE_BUFFERS,
                available: limits.max_storage_buffers_per_shader_stage,
            });
        }
        let slab_bytes = job.slab.bytes();
        if slab_bytes > limits.max_storage_buffer_binding_size
            || slab_bytes > limits.max_buffer_size
        {
            return Err(GpuFrameError::LivePassUnavailable(format!(
                "a path cache slab of {slab_bytes} bytes does not fit one storage binding of this \
                 device"
            )));
        }

        let TurnSetup {
            state,
            frame_buffers,
            byte_budget_pixels,
        } = self.prepare_turn(request)?;
        self.ensure_cached_pipelines(state.pipeline_class);
        progress.completed_on_gpu =
            job.fire && !job.cpu_completion && self.ensure_completion(state.pipeline_class);
        self.ensure_cached_buffers(byte_budget_pixels.min(count));
        self.ensure_slab_resident(job)?;
        if progress.list.is_none() {
            let upload: &[u32] = &job.slab.pixels;
            progress.list = Some(compute::upload(
                &self.ctx.device,
                "path cache slab pixel list",
                upload,
                BufferUsages::STORAGE,
            ));
        }

        let cancelled = self.run_cached_chunks(
            request,
            (&state, &frame_buffers, byte_budget_pixels),
            job,
            progress,
            (&mut *sums, &mut *cursor),
        )?;
        self.scene_buffers = Some(frame_buffers);
        self.check_uncaptured_error()?;

        if cancelled {
            // Neither the slab of this turn nor one staged for a turn that will not come
            // stays on the system-RAM tier after the pass.
            if !job.resident {
                let cached = &mut self.live.cached;
                cached.resident.remove(&(job.cache_id, job.slab.index));
                if progress.next_staged
                    && let Some(next) = job.next
                {
                    cached.resident.remove(&(job.cache_id, next.index));
                }
            }
            return Ok(ChunkTurnOutcome::Cancelled);
        }
        if cursor.first_pixel >= count {
            if !job.resident {
                self.live
                    .cached
                    .resident
                    .remove(&(job.cache_id, job.slab.index));
            }
            return Ok(ChunkTurnOutcome::Done);
        }
        Ok(ChunkTurnOutcome::MoreWork)
    }

    /// Builds the phase B pipeline of `class` and the reduce pipeline, if not built yet.
    fn ensure_cached_pipelines(&mut self, class: u32) {
        let info = self.ctx.adapter.get_info();
        if self.live.cached.reduce.is_none() {
            self.live.cached.reduce = Some(compute::create_persisted_compute_pipeline(
                &self.ctx.device,
                &info,
                LIVE_REDUCE_ENTRY,
                LIVE_REDUCE_SHADER_SRC,
                LIVE_REDUCE_ENTRY,
                &[],
            ));
        }
        if !self.live.cached.pipelines.contains_key(&class) {
            let label = format!(
                "path cache phase B (MATERIAL_CLASS={}, features {:#x})",
                class & super::material_class::KIND_MASK,
                class & super::material_class::FEATURE_MASK
            );
            let pipeline = compute::create_persisted_compute_pipeline(
                &self.ctx.device,
                &info,
                &label,
                phase_b_source(),
                PHASE_B_ENTRY,
                &super::material_class::pipeline_constants(class),
            );
            self.live.cached.pipelines.insert(class, pipeline);
        }
    }

    /// Builds the phase B, completion and reduce pipelines of `class` for a shader warm-up when
    /// this renderer runs cached passes (the checks of [`Self::accumulate_cached_slab_body`]);
    /// else nothing.
    pub(super) fn warm_cached_pipelines(&mut self, class: u32) {
        let runs_cached = self.pipeline_kind == GpuPipelineKind::Megakernel
            && self
                .ctx
                .device
                .limits()
                .max_storage_buffers_per_shader_stage
                >= PHASE_B_STORAGE_BUFFERS;
        if !runs_cached {
            return;
        }
        self.ensure_cached_pipelines(class);
        self.ensure_completion(class);
    }

    /// Creates the uniforms and grows the reduced-output buffer to `pixels` pixels.
    fn ensure_cached_buffers(&mut self, pixels: usize) {
        let device = &self.ctx.device;
        let cached = &mut self.live.cached;
        if cached.reduce_params.is_none() {
            cached.reduce_params = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("path cache reduce params"),
                size: size_of::<GpuReduceLiveParams>() as wgpu::BufferAddress,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if cached.phase_params.is_none() {
            cached.phase_params = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("path cache phase B params"),
                size: size_of::<GpuPhaseBParams>() as wgpu::BufferAddress,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if cached.out.as_ref().is_none_or(|(_, cap)| *cap < pixels) {
            cached.out = Some((
                compute::zeroed_buffer::<f32>(
                    device,
                    "path cache reduced output",
                    pixels * OUTPUT_FLOATS_PER_PIXEL,
                    BufferUsages::STORAGE | BufferUsages::COPY_SRC,
                ),
                pixels,
            ));
        }
    }

    /// Grows the fired-sample list to `entries` entries (at least one: a storage binding cannot be
    /// empty).
    fn ensure_fired_capacity(&mut self, entries: usize) {
        let wanted = entries.max(1);
        if self
            .live
            .cached
            .fired
            .as_ref()
            .is_some_and(|(_, cap)| *cap >= wanted)
        {
            return;
        }
        let bytes = FIRED_HEADER_BYTES + FIRED_ENTRY_BYTES * wanted as wgpu::BufferAddress;
        self.live.cached.fired = Some((
            self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("path cache fired samples"),
                size: bytes,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_SRC | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            wanted,
        ));
    }

    /// Makes sure the slab of `job` is on the GPU, dropping the slabs of every other cache.
    ///
    /// # Errors
    ///
    /// A slab that cannot be written is classified by what the device recorded: a refused
    /// request is [`GpuFrameError::Declined`], else [`GpuFrameError::DeviceLost`].
    pub(super) fn ensure_slab_resident(
        &mut self,
        job: &CachedSlabJob<'_, '_>,
    ) -> Result<(), GpuFrameError> {
        let key = (job.cache_id, job.slab.index);
        #[cfg(all(test, not(target_arch = "wasm32")))]
        let unmappable = !self.live.cached.resident.contains_key(&key)
            && self
                .faulted(super::failure::FaultedExit::SlabMap, Ok(()))
                .is_err();
        let cached = &mut self.live.cached;
        cached.resident.retain(|(id, _), _| *id == job.cache_id);
        if let Entry::Vacant(slot) = cached.resident.entry(key) {
            if !job.stage_delay.is_zero() {
                std::thread::sleep(job.stage_delay);
            }
            let mut transfers = DeviceTransfers {
                device: &self.ctx.device,
                #[cfg(test)]
                log: &mut cached.transfers,
                #[cfg(all(test, not(target_arch = "wasm32")))]
                unmappable,
            };
            let slab = upload_slab(&mut transfers, job.slab).map_err(|symptom| {
                super::failure::frame_error(self.ctx.classify_failed_operation(&symptom))
            })?;
            slot.insert(slab);
        }
        Ok(())
    }

    /// Stages the next slab of the pass while the GPU is busy with the current one.
    pub(super) fn stage_next_slab(
        &mut self,
        job: &CachedSlabJob<'_, '_>,
        progress: &mut CachedSlabProgress,
    ) {
        if progress.next_staged {
            return;
        }
        progress.next_staged = true;
        let Some(next) = job.next else {
            return;
        };
        let key = (job.cache_id, next.index);
        if self.live.cached.resident.contains_key(&key) {
            return;
        }
        if !job.stage_delay.is_zero() {
            std::thread::sleep(job.stage_delay);
        }
        // A failed staging upload is retried, with the error reported, by the turn that needs
        // the slab. Its symptom is not classified here: that would take a recorded refusal, which
        // may belong to the chunk in flight, and nothing would report it.
        #[cfg(all(test, not(target_arch = "wasm32")))]
        let unmappable = self
            .faulted(super::failure::FaultedExit::SlabMap, Ok(()))
            .is_err();
        let mut transfers = DeviceTransfers {
            device: &self.ctx.device,
            #[cfg(test)]
            log: &mut self.live.cached.transfers,
            #[cfg(all(test, not(target_arch = "wasm32")))]
            unmappable,
        };
        if let Ok(slab) = upload_slab(&mut transfers, next) {
            self.live.cached.resident.insert(key, slab);
        }
    }

    /// The chunk loop of one turn; returns whether `request.cancel` fired.
    fn run_cached_chunks(
        &mut self,
        request: &TurnRequest<'_>,
        (state, frame_buffers, byte_budget_pixels): (
            &ChunkFrameState<'_>,
            &FrameSceneBuffers,
            usize,
        ),
        job: &CachedSlabJob<'_, '_>,
        progress: &mut CachedSlabProgress,
        (sums, cursor): (&mut LiveSums<'_>, &mut ChunkCursor),
    ) -> Result<bool, GpuFrameError> {
        let count = job.slab.pixels.len();
        let mut first = cursor.first_pixel;
        let mut chunk_index = cursor.chunk_index;
        let mut chunks_this_turn = 0_usize;
        let mut cancelled = false;
        while first < count {
            self.check_uncaptured_error()?;
            if request
                .cancel
                .is_some_and(|flag| flag.load(Ordering::Relaxed))
            {
                cancelled = true;
                break;
            }
            if chunks_this_turn >= request.max_chunks {
                break;
            }
            let mut chunk_pixels = Self::next_chunk_pixels(
                self.ns_per_tuple_ema,
                self.growth_limited_pixels(state.spp, byte_budget_pixels),
                state.spp,
                count,
            );
            if job.fire {
                let entries = if progress.completed_on_gpu {
                    self.fired_entry_limit()
                } else {
                    FIRED_CAPACITY_MAX
                };
                chunk_pixels = fire_limited_pixels(chunk_pixels, entries, state.spp);
            }
            let pixels_this_chunk = super::dispatch::chunk_len(chunk_pixels, first, count);
            let started = super::dispatch::sync_clock()?;
            let submitted = self.submit_cached_chunk(
                state,
                frame_buffers,
                job,
                progress,
                (first, pixels_this_chunk),
            )?;
            // The GPU is busy with this chunk: stage the next slab now.
            self.stage_next_slab(job, progress);
            self.finish_cached_chunk(submitted, job, progress, (first, pixels_this_chunk), sums)?;
            // A chunk cut short by the end of the slab says nothing about the next slab's size.
            if pixels_this_chunk == chunk_pixels {
                self.record_live_chunk_timing(started, pixels_this_chunk * state.spp as usize);
            }
            first += pixels_this_chunk;
            chunk_index += 1;
            chunks_this_turn += 1;
        }
        cursor.first_pixel = first;
        cursor.chunk_index = chunk_index;
        Ok(cancelled)
    }

    /// Writes phase B's pass parameters and resets the fired list's count for a chunk of `tuples`
    /// tuples.
    fn write_phase_params(
        queue: &wgpu::Queue,
        (phase_params, fired): (&wgpu::Buffer, &wgpu::Buffer),
        job: &CachedSlabJob<'_, '_>,
        (tuples, fired_capacity): (usize, usize),
    ) {
        queue.write_buffer(
            phase_params,
            0,
            bytemuck::bytes_of(&GpuPhaseBParams {
                tile: job.geometry.tile,
                tiles_x: job.geometry.tiles_x,
                width: job.geometry.width,
                first_tile: job.slab.span.first_tile,
                fire_enabled: u32::from(job.fire),
                fired_capacity: count_u32(tuples.min(fired_capacity)),
                _pad0: 0,
                _pad1: 0,
            }),
        );
        if job.fire {
            queue.write_buffer(fired, 0, bytemuck::bytes_of(&0_u32));
        }
    }
}

/// The pixels of a chunk that may fire: `chunk_pixels`, cut so the chunk's `spp` samples per
/// pixel fit `entries` fired-list entries; at least one pixel.
fn fire_limited_pixels(chunk_pixels: usize, entries: usize, spp: u32) -> usize {
    chunk_pixels.min((entries / spp as usize).max(1))
}

/// The fired count the shader reported, when the list of `capacity` entries holds it.
///
/// # Errors
///
/// [`GpuFrameError::LivePassUnavailable`] when `count` exceeds `capacity`.
fn checked_fired_count(count: usize, capacity: usize) -> Result<usize, GpuFrameError> {
    if count > capacity {
        return Err(GpuFrameError::LivePassUnavailable(format!(
            "{count} fired samples overflow a list of {capacity}"
        )));
    }
    Ok(count)
}

#[cfg(test)]
mod upload_tests;

#[cfg(test)]
mod tests;
