//! The chunk loop of live passes: dispatch, reduce and (for host sums) read back one chunk of
//! virtual pixels at a time, waiting for each chunk before the next starts.

use std::{sync::atomic::Ordering, time::Instant};

use glam::Vec3;

use super::{
    super::{
        ChunkCursor, ChunkFrameState, ChunkSlotResources, GpuFrameError, TurnRequest,
        dispatch::{build_chunk_params, chunk_len, count_u32, sync_clock, workgroups_for},
        readback::{copy_to_existing_staging, wait_slow_chunk},
        renderer::GpuFrameRenderer,
        resident::GpuReduceResidentParams,
        scene_buffers::FrameSceneBuffers,
    },
    GpuReduceLiveParams, LIVE_FLOATS_PER_PIXEL, LIVE_OUTPUT_FLOATS, LivePass, LiveSink,
    build_live_chunk_bind_group,
};
use crate::renderer::gpu::{compute, lost_light};

impl GpuFrameRenderer {
    /// The chunk loop of one turn; returns whether `request.cancel` fired.
    pub(super) fn run_live_chunks(
        &mut self,
        request: &TurnRequest<'_>,
        (state, frame_buffers, byte_budget_pixels): (
            &ChunkFrameState<'_>,
            &FrameSceneBuffers,
            usize,
        ),
        pass: &LivePass,
        sink: &mut LiveSink<'_, '_>,
        cursor: &mut ChunkCursor,
    ) -> Result<bool, GpuFrameError> {
        let live_count = pass.pixels.len();
        let mut first = cursor.first_pixel;
        let mut chunk_index = cursor.chunk_index;
        let mut chunks_this_turn = 0usize;
        let mut cancelled = false;
        while first < live_count {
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
            let chunk_pixels = Self::next_chunk_pixels(
                self.ns_per_tuple_ema,
                self.growth_limited_pixels(state.spp, byte_budget_pixels),
                state.spp,
                live_count,
            );
            let pixels_this_chunk = chunk_len(chunk_pixels, first, live_count);
            self.run_live_chunk(state, frame_buffers, pass, (first, pixels_this_chunk), sink)?;
            first += pixels_this_chunk;
            chunk_index += 1;
            chunks_this_turn += 1;
        }
        cursor.first_pixel = first;
        cursor.chunk_index = chunk_index;
        Ok(cancelled)
    }

    /// Traces, reduces and reads back the virtual pixels `first..first + pixels_this_chunk` of
    /// `pass`, waits for the result, and adds it to `sums` at the real pixel indices.
    fn run_live_chunk(
        &mut self,
        state: &ChunkFrameState<'_>,
        frame_buffers: &FrameSceneBuffers,
        pass: &LivePass,
        (first, pixels_this_chunk): (usize, usize),
        sink: &mut LiveSink<'_, '_>,
    ) -> Result<(), GpuFrameError> {
        let LiveSink::Host(sums) = sink else {
            return self.run_resident_chunk(state, frame_buffers, pass, (first, pixels_this_chunk));
        };
        self.check_device_error()?;
        let started = sync_clock()?;
        let tuples = pixels_this_chunk * state.spp as usize;
        self.dispatch_live_chunk(state, frame_buffers, pass, (first, pixels_this_chunk))?;
        let data = self.read_live_chunk(pixels_this_chunk)?;

        let (values, tail) = data.split_at(pixels_this_chunk * LIVE_FLOATS_PER_PIXEL);
        lost_light::record_tail(&mut self.lost, tail, |local| pass.pixels[first + local]);
        for (local, floats) in values
            .as_chunks::<LIVE_FLOATS_PER_PIXEL>()
            .0
            .iter()
            .enumerate()
        {
            let virtual_pixel = first + local;
            sums.sum[virtual_pixel] += Vec3::new(floats[0], floats[1], floats[2]);
            sums.half_b[virtual_pixel] += Vec3::new(floats[3], floats[4], floats[5]);
        }
        // Kept for the next chunk's readback; on an error path it is simply lost.
        self.live.read_scratch = data;

        self.record_live_chunk_timing(started, tuples);
        Ok(())
    }

    /// Dispatches the megakernel over the virtual pixels `first..first + pixels_this_chunk` of
    /// `pass` and reduces them into the compact output buffer, waiting for neither.
    fn dispatch_live_chunk(
        &self,
        state: &ChunkFrameState<'_>,
        frame_buffers: &FrameSceneBuffers,
        pass: &LivePass,
        (first, pixels_this_chunk): (usize, usize),
    ) -> Result<(), GpuFrameError> {
        let tuples = pixels_this_chunk * state.spp as usize;
        let params = build_chunk_params(state, first, pixels_this_chunk);

        let device = &self.ctx.device;
        let queue = &self.ctx.queue;
        let ChunkSlotResources {
            outputs,
            params_buf,
            ..
        } = self.resolve_chunk_slot_resources(0, tuples, pixels_this_chunk);
        let (Some(pipeline), Some(reduce), Some(reduce_params), Some(out)) = (
            self.live.pipeline_for(state.pipeline_class),
            self.live.reduce_pipeline.as_ref(),
            self.live.reduce_params.as_ref(),
            self.live.out.as_ref(),
        ) else {
            return Err(GpuFrameError::LivePassUnavailable(
                "live pipelines were not prepared".to_string(),
            ));
        };

        queue.write_buffer(params_buf, 0, bytemuck::bytes_of(&params));
        let bind_group = build_live_chunk_bind_group(
            &self.ctx,
            pipeline,
            frame_buffers,
            params_buf,
            (state.packed_len, outputs),
            &pass.list,
            (
                self.optics_tables_for(state.pipeline_class),
                self.tray_shadow_for(state.pipeline_class),
            ),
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
            "adaptive live reduce bind group",
            reduce,
            &[(0, reduce_params), (1, outputs.xyz()), (2, &out.buffer)],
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
        Ok(())
    }

    /// Reads the reduced output of a chunk of `pixels` pixels back through the staging buffer
    /// and waits for it.
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::LivePassUnavailable`] when the live buffers were not prepared, and
    /// [`GpuFrameError::DeviceLost`] when the wait or the mapping fails.
    fn read_live_chunk(&mut self, pixels: usize) -> Result<Vec<f32>, GpuFrameError> {
        self.ensure_live_staging(pixels);
        let (Some(out), Some(staging)) = (self.live.out.as_ref(), self.live.staging.as_ref())
        else {
            return Err(GpuFrameError::LivePassUnavailable(
                "live pipelines were not prepared".to_string(),
            ));
        };
        let device = &self.ctx.device;
        let floats = pixels * LIVE_OUTPUT_FLOATS;
        let copy_index = copy_to_existing_staging::<f32>(
            device,
            &self.ctx.queue,
            &out.buffer,
            &staging.buffer,
            floats,
        )
        .map_err(|e| self.operation_failed(&e))?;
        let rx = compute::begin_map_read(&staging.buffer);
        let mut data = std::mem::take(&mut self.live.read_scratch);
        let read = wait_slow_chunk(&self.slow_chunk, |timeout| {
            compute::finish_map_read_into_within::<f32>(
                device,
                &staging.buffer,
                copy_index.clone(),
                &rx,
                &mut data,
                floats,
                timeout,
            )
        });
        if let Err(error) = read {
            // The map may still be pending, and a buffer in that state must not take the next
            // chunk's copy. It is dropped, as the frame engine drops its staging slots.
            self.live.staging = None;
            return Err(self.operation_failed(&error));
        }
        Ok(data)
    }

    /// Feeds one finished chunk's wall time into the chunk-size estimate. The live and path-cache
    /// passes wait for each chunk of the scene prepared last, so the chunk always belongs to the
    /// live estimate; the queued frame chunks book theirs with `Self::record_chunk_timing`.
    ///
    /// The measurement takes the same route as a frame chunk's, so an estimate inherited from
    /// another picture is replaced by it, not blended.
    pub(in super::super) fn record_live_chunk_timing(&mut self, started: Instant, tuples: usize) {
        let measured_ns_per_tuple = started.elapsed().as_nanos() as f64 / tuples.max(1) as f64;
        self.record_chunk_timing(
            self.last_scene_key,
            self.timing_owner,
            tuples,
            measured_ns_per_tuple,
        );
    }

    /// Traces the virtual pixels `first..first + pixels_this_chunk` of `pass` and adds their
    /// totals into the GPU-resident frame, waiting for the GPU to finish the chunk; nothing is
    /// read back. The chunk loop is [`Self::run_live_chunk`]'s, with the readback replaced by
    /// the in-place reduce of `reduce_xyz_resident.wgsl`.
    fn run_resident_chunk(
        &mut self,
        state: &ChunkFrameState<'_>,
        frame_buffers: &FrameSceneBuffers,
        pass: &LivePass,
        (first, pixels_this_chunk): (usize, usize),
    ) -> Result<(), GpuFrameError> {
        self.check_device_error()?;
        let started = sync_clock()?;
        let tuples = pixels_this_chunk * state.spp as usize;
        let params = build_chunk_params(state, first, pixels_this_chunk);

        let submission = {
            let device = &self.ctx.device;
            let queue = &self.ctx.queue;
            let ChunkSlotResources {
                outputs,
                params_buf,
                ..
            } = self.resolve_chunk_slot_resources(0, tuples, pixels_this_chunk);
            let resident = &self.live.resident;
            let (Some(pipeline), Some(reduce), Some(reduce_params), Some(frame)) = (
                self.live.pipeline_for(state.pipeline_class),
                resident.reduce.as_ref(),
                resident.reduce_params.as_ref(),
                resident.frame.as_ref(),
            ) else {
                return Err(GpuFrameError::LivePassUnavailable(
                    "resident live pipelines were not prepared".to_string(),
                ));
            };

            queue.write_buffer(params_buf, 0, bytemuck::bytes_of(&params));
            let bind_group = build_live_chunk_bind_group(
                &self.ctx,
                pipeline,
                frame_buffers,
                params_buf,
                (state.packed_len, outputs),
                &pass.list,
                (
                    self.optics_tables_for(state.pipeline_class),
                    self.tray_shadow_for(state.pipeline_class),
                ),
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

            queue.write_buffer(
                reduce_params,
                0,
                bytemuck::bytes_of(&GpuReduceResidentParams {
                    num_pixels: count_u32(pixels_this_chunk),
                    num_samples: state.spp,
                    sample_offset: state.sample_offset,
                    first_virtual: count_u32(first),
                }),
            );
            let reduce_bind_group = compute::bind_buffers(
                device,
                "adaptive resident reduce bind group",
                reduce,
                &[
                    (0, reduce_params),
                    (1, outputs.xyz()),
                    (2, &pass.list),
                    (3, &frame.sum),
                    (4, &frame.half_b),
                    (5, &frame.lost),
                ],
            );
            compute::dispatch(
                device,
                queue,
                reduce,
                &reduce_bind_group,
                (workgroups_for(pixels_this_chunk), 1, 1),
            )
            .map_err(|e| self.operation_failed(&e))?
        };
        self.check_device_error()?;

        // The wait that keeps the chunk loop synchronous (the chunk-size estimate and the
        // watchdog bound rely on one chunk in flight); the host reads nothing.
        wait_slow_chunk(&self.slow_chunk, |timeout| {
            compute::wait_for_submission(&self.ctx.device, submission.clone(), timeout)
        })
        .map_err(|e| self.operation_failed(&e))?;
        self.check_device_error()?;

        self.record_live_chunk_timing(started, tuples);
        Ok(())
    }
}
