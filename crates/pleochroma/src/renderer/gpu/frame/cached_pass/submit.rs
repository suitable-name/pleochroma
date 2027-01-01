//! Chunk submission and readback of the path cache's cached pass: phase B, the completion, the
//! reduce and the readback copy of one chunk, and the wait that adds its pixels to the sums.
//!
//! A child module of `pass`; see there for the pass as a whole.

use glam::Vec3;

use super::{
    super::{
        ChunkFrameState, ChunkSlotResources, GpuFrameError,
        dispatch::{build_chunk_params, count_u32, workgroups_for},
        live::{GpuReduceLiveParams, LiveSums},
        readback::wait_slow_chunk,
        renderer::GpuFrameRenderer,
        scene_buffers::FrameSceneBuffers,
    },
    BIND_FIRED, BIND_PARAMS, BIND_PIXELS, BIND_TILE_OFFSETS, BIND_WORDS, CachedSlabJob,
    CachedSlabProgress, FLOATS_PER_PIXEL, OUTPUT_FLOATS_PER_PIXEL, checked_fired_count,
};
use crate::renderer::gpu::{cie_tables::CIE_TABLES_BINDING, compute, lost_light};

/// One chunk submitted and not yet read.
pub(super) struct SubmittedChunk {
    staging: wgpu::Buffer,
    copy_index: wgpu::SubmissionIndex,
    rx: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
}

impl GpuFrameRenderer {
    /// Submits phase B, the completion, the reduce and the readback copy of the virtual pixels
    /// `first..first + pixels_this_chunk`; nothing is waited for.
    pub(super) fn submit_cached_chunk(
        &mut self,
        state: &ChunkFrameState<'_>,
        frame_buffers: &FrameSceneBuffers,
        job: &CachedSlabJob<'_, '_>,
        progress: &CachedSlabProgress,
        (first, pixels_this_chunk): (usize, usize),
    ) -> Result<SubmittedChunk, GpuFrameError> {
        self.check_device_error()?;
        let tuples = pixels_this_chunk * state.spp as usize;
        if job.fire {
            self.ensure_fired_capacity(tuples);
        } else {
            self.ensure_fired_capacity(1);
        }
        // The cache's records and its CPU twin (the attributed entry) are branching paths, so
        // phase B and the completion always run the branching estimator.
        let params = build_chunk_params(state, first, pixels_this_chunk)
            .with_estimator(crate::optics::raytracer::Estimator::Branching, false);
        let device = &self.ctx.device;
        let queue = &self.ctx.queue;
        let ChunkSlotResources {
            outputs,
            params_buf,
            ..
        } = self.resolve_chunk_slot_resources(0, tuples, pixels_this_chunk);
        let cached = &self.live.cached;
        let (
            Some(pipeline),
            Some(reduce),
            Some(reduce_params),
            Some(phase_params),
            Some((out, _)),
            Some((fired, fired_capacity)),
            Some(slab),
            Some(list),
        ) = (
            cached.pipelines.get(&state.pipeline_class),
            cached.reduce.as_ref(),
            cached.reduce_params.as_ref(),
            cached.phase_params.as_ref(),
            cached.out.as_ref(),
            cached.fired.as_ref(),
            cached.resident.get(&(job.cache_id, job.slab.index)),
            progress.list.as_ref(),
        )
        else {
            return Err(GpuFrameError::LivePassUnavailable(
                "the path cache pipelines or buffers were not prepared".to_string(),
            ));
        };

        queue.write_buffer(params_buf, 0, bytemuck::bytes_of(&params));
        Self::write_phase_params(queue, (phase_params, fired), job, (tuples, *fired_capacity));
        let bind_group = compute::bind_buffers_sized(
            device,
            "path cache phase B bind group",
            pipeline,
            &[
                (0, &frame_buffers.camera, None),
                (1, params_buf, None),
                (2, &frame_buffers.material, None),
                (4, outputs.xyz(), None),
                (10, &frame_buffers.hdr_env.texels, None),
                (11, &frame_buffers.hdr_env.dims, None),
                (BIND_WORDS, &slab.words, None),
                (BIND_TILE_OFFSETS, &slab.tile_offsets, None),
                (BIND_PIXELS, list, None),
                (BIND_PARAMS, phase_params, None),
                (BIND_FIRED, fired, None),
                (CIE_TABLES_BINDING, &frame_buffers.cie_tables, None),
            ],
        );
        compute::dispatch_detached(
            device,
            queue,
            pipeline,
            &bind_group,
            (workgroups_for(tuples), 1, 1),
        )
        .map_err(|e| self.operation_failed(&e))?;
        self.check_device_error()?;

        if progress.completed_on_gpu {
            self.submit_completion(
                state,
                frame_buffers,
                (job, progress),
                (outputs, params_buf, tuples),
            )?;
        }

        self.submit_cached_reduce(
            state,
            (reduce, reduce_params),
            (outputs.xyz(), out),
            pixels_this_chunk,
        )
    }

    /// The second half of [`Self::submit_cached_chunk`]: submits the reduce of the phase B output
    /// `xyz` into the reduced output `out`, and the readback copy of `out`; nothing is waited for.
    fn submit_cached_reduce(
        &self,
        state: &ChunkFrameState<'_>,
        (reduce, reduce_params): (&wgpu::ComputePipeline, &wgpu::Buffer),
        (xyz, out): (&wgpu::Buffer, &wgpu::Buffer),
        pixels_this_chunk: usize,
    ) -> Result<SubmittedChunk, GpuFrameError> {
        let device = &self.ctx.device;
        let queue = &self.ctx.queue;
        queue.write_buffer(
            reduce_params,
            0,
            bytemuck::bytes_of(&GpuReduceLiveParams {
                num_pixels: count_u32(pixels_this_chunk),
                num_samples: state.spp,
                sample_offset: state.sample_offset,
                lost_tail: 1,
            }),
        );
        let reduce_bind_group = compute::bind_buffers(
            device,
            "path cache reduce bind group",
            reduce,
            &[(0, reduce_params), (1, xyz), (2, out)],
        );
        compute::dispatch_detached(
            device,
            queue,
            reduce,
            &reduce_bind_group,
            (workgroups_for(pixels_this_chunk), 1, 1),
        )
        .map_err(|e| self.operation_failed(&e))?;
        self.check_device_error()?;

        let (staging, copy_index) = compute::copy_to_staging::<f32>(
            device,
            queue,
            out,
            pixels_this_chunk * OUTPUT_FLOATS_PER_PIXEL,
            "path cache readback staging",
        )
        .map_err(|e| self.operation_failed(&e))?;
        let rx = compute::begin_map_read(&staging);
        Ok(SubmittedChunk {
            staging,
            copy_index,
            rx,
        })
    }

    /// Waits for a submitted chunk, adds its pixels to `sums`, and collects its fired samples.
    pub(super) fn finish_cached_chunk(
        &mut self,
        submitted: SubmittedChunk,
        job: &CachedSlabJob<'_, '_>,
        progress: &mut CachedSlabProgress,
        (first, pixels_this_chunk): (usize, usize),
        sums: &mut LiveSums<'_>,
    ) -> Result<(), GpuFrameError> {
        let SubmittedChunk {
            staging,
            copy_index,
            rx,
        } = submitted;
        let device = &self.ctx.device;
        let failed = |e: compute::ComputeWaitError| self.operation_failed(&e);
        let data = wait_slow_chunk(&self.slow_chunk, |timeout| {
            compute::finish_map_read_within::<f32>(
                device,
                &staging,
                copy_index.clone(),
                &rx,
                timeout,
            )
        })
        .map_err(failed)?;
        let (values, tail) = data.split_at(pixels_this_chunk * FLOATS_PER_PIXEL);
        lost_light::record_tail(&mut self.lost, tail, |local| job.slab.pixels[first + local]);
        for (local, floats) in values.as_chunks::<FLOATS_PER_PIXEL>().0.iter().enumerate() {
            let virtual_pixel = first + local;
            sums.sum[virtual_pixel] += Vec3::new(floats[0], floats[1], floats[2]);
            sums.half_b[virtual_pixel] += Vec3::new(floats[3], floats[4], floats[5]);
        }
        if job.fire && !progress.completed_on_gpu {
            self.read_fired(progress)?;
        }
        self.check_device_error()
    }

    /// Reads the fired list of the chunk just finished into `progress.fired`.
    fn read_fired(&self, progress: &mut CachedSlabProgress) -> Result<(), GpuFrameError> {
        let Some((fired, capacity)) = self.live.cached.fired.as_ref() else {
            return Ok(());
        };
        let device = &self.ctx.device;
        let queue = &self.ctx.queue;
        let failed = |e: compute::ComputeWaitError| self.operation_failed(&e);
        let (staging, index) =
            compute::copy_to_staging::<u32>(device, queue, fired, 1, "path cache fired count")
                .map_err(failed)?;
        let rx = compute::begin_map_read(&staging);
        let counts = wait_slow_chunk(&self.slow_chunk, |timeout| {
            compute::finish_map_read_within::<u32>(device, &staging, index.clone(), &rx, timeout)
        })
        .map_err(failed)?;
        let fired_count = counts.first().copied().unwrap_or(0) as usize;
        if fired_count == 0 {
            return Ok(());
        }
        checked_fired_count(fired_count, *capacity)?;
        let (staging, index) = compute::copy_to_staging::<u32>(
            device,
            queue,
            fired,
            4 + 4 * fired_count,
            "path cache fired samples readback",
        )
        .map_err(failed)?;
        let rx = compute::begin_map_read(&staging);
        let words = wait_slow_chunk(&self.slow_chunk, |timeout| {
            compute::finish_map_read_within::<u32>(device, &staging, index.clone(), &rx, timeout)
        })
        .map_err(failed)?;
        let (entries, _) = words.get(4..).unwrap_or(&[]).as_chunks::<4>();
        progress.fired.extend_from_slice(entries);
        Ok(())
    }
}
