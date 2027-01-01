//! The wavefront pipeline's chunk dispatch: one chunk through `wavefront_generate`, the
//! bounce and compaction rounds, and `wavefront_finalize_survivors`, instead of the
//! megakernel. Native only. The rounds are encoded into one command buffer and the device
//! advances them itself (prefix sum, active count, indirect dispatch arguments), so the host
//! waits for nothing between the kernels of a chunk.

use super::{
    ChunkFrameState,
    bind_groups::{
        WavefrontPipelines, WavefrontRoundBindGroups, WavefrontRoundSources,
        build_wavefront_round_bind_groups, wavefront_generate_bindings,
    },
    dispatch::{count_u32, workgroups_for},
    renderer::GpuFrameRenderer,
    scene_buffers::{FrameSceneBuffers, TransportOutputs, WavefrontRayBuffers},
};
use crate::renderer::{buffers::GpuWavefrontParams, gpu::compute};

/// Test seam of the wavefront rounds: which round loop runs, and what the host did between the
/// kernels of a chunk. Carried by the renderer, so a test reads the counts of its own renderer.
#[cfg(test)]
#[derive(Default)]
pub(super) struct WavefrontSeam {
    /// Run the host-synced reference loop (a wait and a readback every round, the prefix sum on
    /// the CPU) instead of the device-driven one.
    pub(super) host_synced: bool,
    /// Waits and readbacks the host made for the rounds, summed over chunks.
    pub(super) host_waits: std::sync::atomic::AtomicUsize,
    /// Per device-driven chunk, the queue submissions from the first round to the survivor
    /// finalize, counted where `Queue::submit` is called (`bench_timing`); setup, the curve
    /// readback and the reduction are outside.
    pub(super) round_submissions: std::sync::Mutex<Vec<u64>>,
    /// The survival curve of every chunk, in order (rays alive after each round).
    pub(super) curves: std::sync::Mutex<Vec<Vec<u32>>>,
}

/// One dispatch of a round kernel: over the arguments the device keeps, or one invocation.
enum RoundDispatch<'a> {
    Indirect(&'a wgpu::Buffer),
    Single,
}

/// Records one compute pass of `pipeline` over `bind_group`.
fn encode_round_pass(
    encoder: &mut wgpu::CommandEncoder,
    (pipeline, bind_group): (&wgpu::ComputePipeline, &wgpu::BindGroup),
    dispatch: &RoundDispatch<'_>,
) {
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some("wavefront round pass"),
        timestamp_writes: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind_group, &[]);
    match dispatch {
        RoundDispatch::Indirect(arguments) => pass.dispatch_workgroups_indirect(arguments, 0),
        RoundDispatch::Single => pass.dispatch_workgroups(1, 1, 1),
    }
}

impl GpuFrameRenderer {
    /// Runs one chunk through the wavefront pipeline instead of the megakernel.
    ///
    /// `wavefront_generate` runs first, then `wavefront_bounce` and the compaction kernels once
    /// per bounce round until every ray has died or `state.scene.max_bounces` rounds have run.
    /// `wavefront_finalize_survivors` handles whatever remains. Fills `outputs.xyz()` as the
    /// megakernel would for the same chunk.
    ///
    /// Allocates new ray-state buffers on every call, sized to `tuples`, unlike the persistent
    /// `outputs` and staging buffers. The wavefront pipeline is opt-in, so it skips the
    /// megakernel's persistent growth and double buffering.
    ///
    /// The rounds are one command buffer: the compaction's prefix sum, the active count, the
    /// bounce index and the indirect dispatch arguments are all advanced by kernels
    /// (`wavefront_compact_offsets`, `wavefront_round_advance` in `wavefront_transport.wgsl`), so
    /// the host neither waits nor reads back between the kernels. The order-preserving compaction
    /// is kept. The lack of overlap with `dispatch_chunk`'s pipeline is why the wavefront stays
    /// opt-in.
    ///
    /// # Errors
    ///
    /// [`super::GpuFrameError::DeviceLost`] when a submission is not started;
    /// [`super::GpuFrameError::Declined`] when the device rejected a submission.
    ///
    /// Native only.
    pub(super) fn dispatch_chunk_wavefront(
        &self,
        state: &ChunkFrameState<'_>,
        frame_buffers: &FrameSceneBuffers,
        params_buf: &wgpu::Buffer,
        planes_len: usize,
        outputs: &TransportOutputs,
        tuples: usize,
    ) -> Result<(), super::GpuFrameError> {
        let pipelines = self
            .wavefront_pipelines
            .get(&state.pipeline_class)
            .ok_or_else(|| {
                super::GpuFrameError::InvalidRequest(
                    "the prepared wavefront pipeline is unavailable".to_owned(),
                )
            })?;
        let device = &self.ctx.device;
        let queue = &self.ctx.queue;

        let max_bounces =
            crate::renderer::scene_admission::effective_bounces(state.scene.max_bounces);
        let rays = WavefrontRayBuffers::new(device, tuples, max_bounces as usize);
        queue.write_buffer(
            &rays.indirect,
            0,
            bytemuck::cast_slice(&Self::first_round_arguments(tuples)),
        );
        let wf_params_buf = compute::try_upload(
            device,
            "wavefront params",
            &[GpuWavefrontParams {
                chunk_rays: count_u32(tuples),
                active_count: count_u32(tuples),
                bounce: 0,
                workgroup_count: workgroups_for(tuples),
            }],
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        )
        .map_err(|error| {
            error.classify(
                &self.ctx,
                super::GpuFrameError::Declined,
                super::GpuFrameError::DeviceLost,
            )
        })?;

        // 1. wavefront_generate -- see `wavefront_transport.wgsl`'s header comment,
        // kernel sequence step 1. Needs only `camera`/`params` from the shared scene
        // bindings (camera-ray generation) plus its own ray-state/active-list buffers.
        let generate_bind_group = compute::bind_buffers(
            device,
            "wavefront generate bind group",
            &pipelines.generate,
            &wavefront_generate_bindings(&frame_buffers.camera, params_buf, &wf_params_buf, &rays),
        );
        let generate_workgroups = workgroups_for(tuples);
        compute::dispatch_detached(
            device,
            queue,
            &pipelines.generate,
            &generate_bind_group,
            (generate_workgroups, 1, 1),
        )
        .map_err(|e| self.operation_failed(&e))?;

        let bind_groups = build_wavefront_round_bind_groups(WavefrontRoundSources {
            device,
            pipelines,
            frame_buffers,
            params_buf,
            planes_len,
            outputs,
            wf_params_buf: &wf_params_buf,
            rays: &rays,
        });

        // 2-5. Bounce rounds, order-preserving compaction and the survivors' finalize -- see
        // `wavefront_transport.wgsl`'s header comment, kernel sequence steps 2-5.
        self.run_wavefront_rounds(
            pipelines,
            max_bounces,
            (&rays, &wf_params_buf, &bind_groups),
        )?;
        self.check_device_error()
    }

    /// The first round's indirect arguments: every ray of the chunk is live.
    fn first_round_arguments(tuples: usize) -> [u32; 4] {
        [workgroups_for(tuples), 1, 1, 0]
    }

    /// The host-synced reference of the rounds (tests only): submits one kernel of a bounce round
    /// and waits until it has finished (a round that outruns
    /// [`compute::GPU_WAIT_TIMEOUT`] is waited for once more, see `super::readback::wait_slow_chunk`).
    ///
    /// # Errors
    ///
    /// [`super::GpuFrameError::DeviceLost`] when the wait fails or times out;
    /// [`super::GpuFrameError::Declined`] when the device rejected the submission.
    ///
    /// Native only: the browser has no blocking wait.
    #[cfg(test)]
    pub(super) fn dispatch_round_and_wait(
        &self,
        pipeline: &wgpu::ComputePipeline,
        bind_group: &wgpu::BindGroup,
        workgroups: u32,
    ) -> Result<(), super::GpuFrameError> {
        self.wavefront_seam
            .host_waits
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let index = compute::dispatch(
            &self.ctx.device,
            &self.ctx.queue,
            pipeline,
            bind_group,
            (workgroups, 1, 1),
        )
        .map_err(|e| self.operation_failed(&e))?;
        super::readback::wait_slow_chunk(&self.slow_chunk, |timeout| {
            compute::wait_for_submission(&self.ctx.device, index.clone(), timeout)
        })
        .map_err(|e| self.operation_failed(&e))?;
        self.check_device_error()
    }

    /// The device-driven rounds (steps 2-5 of `wavefront_transport.wgsl`'s kernel sequence):
    /// `max_bounces` rounds of bounce, scan, offsets, scatter and advance with the active list
    /// copied back between them, then the survivors' finalize, all in one command buffer. A round
    /// with no live ray dispatches zero workgroups (the indirect arguments the previous round left),
    /// so running every round costs nothing once the rays are dead. The active list is copied back
    /// by a buffer copy rather than by swapping bind groups (bind groups are immutable in `wgpu`),
    /// so every bind group built for the chunk stays valid for every round.
    ///
    /// # Errors
    ///
    /// [`super::GpuFrameError::DeviceLost`] when the queue did not start the submission.
    fn run_wavefront_rounds(
        &self,
        pipelines: &WavefrontPipelines,
        max_bounces: u32,
        (rays, wf_params_buf, bind_groups): (
            &WavefrontRayBuffers,
            &wgpu::Buffer,
            &WavefrontRoundBindGroups,
        ),
    ) -> Result<(), super::GpuFrameError> {
        #[cfg(test)]
        if self.wavefront_seam.host_synced {
            return self.run_wavefront_rounds_host_synced(
                pipelines,
                max_bounces,
                (rays, wf_params_buf, bind_groups),
            );
        }
        #[cfg(test)]
        {
            let (submitted, host) = crate::renderer::gpu::bench_timing::capture(|| {
                self.submit_wavefront_rounds(pipelines, max_bounces, rays, bind_groups)
            });
            submitted?;
            self.keep_chunk_submissions(host.submissions);
        }
        #[cfg(not(test))]
        {
            let _ = wf_params_buf;
            self.submit_wavefront_rounds(pipelines, max_bounces, rays, bind_groups)?;
        }
        self.report_survival_curve(rays, max_bounces)
    }

    /// Encodes every round and the survivors' finalize and submits them.
    ///
    /// # Errors
    ///
    /// [`super::GpuFrameError::DeviceLost`] when the queue did not start the submission.
    fn submit_wavefront_rounds(
        &self,
        pipelines: &WavefrontPipelines,
        max_bounces: u32,
        rays: &WavefrontRayBuffers,
        bind_groups: &WavefrontRoundBindGroups,
    ) -> Result<(), super::GpuFrameError> {
        let mut encoder = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("wavefront rounds encoder"),
            });
        let arguments = RoundDispatch::Indirect(&rays.indirect);
        let copy_bytes = rays.active_in.size().min(rays.active_out.size());
        for _ in 0..max_bounces {
            encode_round_pass(
                &mut encoder,
                (&pipelines.bounce, &bind_groups.bounce),
                &arguments,
            );
            encode_round_pass(
                &mut encoder,
                (&pipelines.compact_scan, &bind_groups.compact_scan),
                &arguments,
            );
            encode_round_pass(
                &mut encoder,
                (&pipelines.compact_offsets, &bind_groups.compact_offsets),
                &RoundDispatch::Single,
            );
            encode_round_pass(
                &mut encoder,
                (&pipelines.compact_scatter, &bind_groups.compact_scatter),
                &arguments,
            );
            encode_round_pass(
                &mut encoder,
                (&pipelines.round_advance, &bind_groups.round_advance),
                &RoundDispatch::Single,
            );
            encoder.copy_buffer_to_buffer(&rays.active_out, 0, &rays.active_in, 0, copy_bytes);
        }
        // Survivors of the bounce budget; zero workgroups when every ray died.
        encode_round_pass(
            &mut encoder,
            (&pipelines.finalize_survivors, &bind_groups.finalize),
            &arguments,
        );
        compute::submit_detached(&self.ctx.queue, Some(encoder.finish()))
            .map_err(|e| self.operation_failed(&e))
    }

    /// Keeps a chunk's round submission count for the tests.
    #[cfg(test)]
    fn keep_chunk_submissions(&self, submissions: u64) {
        if let Ok(mut counts) = self.wavefront_seam.round_submissions.lock() {
            counts.push(submissions);
        }
    }

    /// The survival curve of a device-driven chunk: the rays alive after each round, as the
    /// host-synced loop logged it. Read once, after the single submission (the log is written by
    /// `wavefront_round_advance`), and only when `PLEOCHROMA_GPU_TIMING` is set or a test asks;
    /// the rounds themselves never wait for it.
    ///
    /// # Errors
    ///
    /// [`super::GpuFrameError::DeviceLost`] when the readback fails or times out.
    fn report_survival_curve(
        &self,
        rays: &WavefrontRayBuffers,
        max_bounces: u32,
    ) -> Result<(), super::GpuFrameError> {
        #[cfg(test)]
        let wanted = true;
        #[cfg(not(test))]
        let wanted = crate::renderer::gpu::timing::enabled();
        if !wanted {
            return Ok(());
        }
        let words = 4 + max_bounces as usize;
        let (staging, copy_index) = compute::copy_to_staging::<u32>(
            &self.ctx.device,
            &self.ctx.queue,
            &rays.indirect,
            words,
            "wavefront survival curve staging",
        )
        .map_err(|e| self.operation_failed(&e))?;
        let curve_rx = compute::begin_map_read(&staging);
        let log = super::readback::wait_slow_chunk(&self.slow_chunk, |timeout| {
            compute::finish_map_read_within::<u32>(
                &self.ctx.device,
                &staging,
                copy_index.clone(),
                &curve_rx,
                timeout,
            )
        })
        .map_err(|e| self.operation_failed(&e))?;
        // Rounds after the last live one log zeros; the reference stops after its first zero.
        let mut alive_after_round: Vec<u32> = Vec::new();
        for &alive in &log[4..] {
            alive_after_round.push(alive);
            if alive == 0 {
                break;
            }
        }
        Self::log_survival_curve(rays, &alive_after_round);
        #[cfg(test)]
        self.keep_survival_curve(alive_after_round);
        self.check_device_error()
    }

    /// Logs a chunk's survival curve (under `PLEOCHROMA_GPU_TIMING`).
    fn log_survival_curve(rays: &WavefrontRayBuffers, alive_after_round: &[u32]) {
        if crate::renderer::gpu::timing::enabled() {
            let chunk_rays = rays.flags.size() / 4;
            tracing::info!(
                target: "pleochroma_cut::render_bench",
                "gpu_timing wavefront_chunk rays={chunk_rays} \
                 alive_after_round={alive_after_round:?}"
            );
        }
    }

    /// Keeps a chunk's survival curve for the tests.
    #[cfg(test)]
    fn keep_survival_curve(&self, alive_after_round: Vec<u32>) {
        if let Ok(mut curves) = self.wavefront_seam.curves.lock() {
            curves.push(alive_after_round);
        }
    }

    /// The host-synced reference of [`Self::run_wavefront_rounds`] (tests only): every round waits
    /// for its kernels and reads the block counts back, the prefix sum runs on the CPU, and the
    /// survivors' finalize follows with host-written params.
    ///
    /// # Errors
    ///
    /// As [`Self::dispatch_round_and_wait`].
    #[cfg(test)]
    fn run_wavefront_rounds_host_synced(
        &self,
        pipelines: &WavefrontPipelines,
        max_bounces: u32,
        (rays, wf_params_buf, bind_groups): (
            &WavefrontRayBuffers,
            &wgpu::Buffer,
            &WavefrontRoundBindGroups,
        ),
    ) -> Result<(), super::GpuFrameError> {
        let chunk_rays = u32::try_from(rays.flags.size() / 4).expect("a chunk fits u32 rays");
        let (active_count, bounce) = self.run_wavefront_bounce_rounds(
            pipelines,
            max_bounces,
            chunk_rays,
            rays,
            wf_params_buf,
            bind_groups,
        )?;
        if active_count > 0 {
            let workgroups = super::dispatch::workgroups_for_u32(active_count);
            self.ctx.queue.write_buffer(
                wf_params_buf,
                0,
                bytemuck::bytes_of(&GpuWavefrontParams {
                    chunk_rays,
                    active_count,
                    bounce,
                    workgroup_count: workgroups,
                }),
            );
            compute::dispatch_detached(
                &self.ctx.device,
                &self.ctx.queue,
                &pipelines.finalize_survivors,
                &bind_groups.finalize,
                (workgroups, 1, 1),
            )
            .map_err(|e| self.operation_failed(&e))?;
        }
        Ok(())
    }

    /// The host-synced bounce and compaction loop (tests only): until no ray is alive or
    /// `max_bounces` rounds have run. Returns the final `(active_count, bounce)`.
    ///
    /// # Errors
    ///
    /// As [`Self::dispatch_round_and_wait`]; every round checks the device failure flag.
    #[cfg(test)]
    fn run_wavefront_bounce_rounds(
        &self,
        pipelines: &WavefrontPipelines,
        max_bounces: u32,
        chunk_rays: u32,
        rays: &WavefrontRayBuffers,
        wf_params_buf: &wgpu::Buffer,
        bind_groups: &WavefrontRoundBindGroups,
    ) -> Result<(u32, u32), super::GpuFrameError> {
        use super::{bind_groups::exclusive_prefix_sum, dispatch::workgroups_for_u32};
        let device = &self.ctx.device;
        let queue = &self.ctx.queue;
        let mut active_count = chunk_rays;
        let mut bounce = 0u32;
        // Rays alive after each round, for the survival curve; the compaction reads the count
        // back anyway.
        let mut alive_after_round: Vec<u32> = Vec::new();
        while active_count > 0 && bounce < max_bounces {
            let workgroup_count = workgroups_for_u32(active_count);
            queue.write_buffer(
                wf_params_buf,
                0,
                bytemuck::bytes_of(&GpuWavefrontParams {
                    chunk_rays,
                    active_count,
                    bounce,
                    workgroup_count,
                }),
            );

            self.dispatch_round_and_wait(&pipelines.bounce, &bind_groups.bounce, workgroup_count)?;
            self.dispatch_round_and_wait(
                &pipelines.compact_scan,
                &bind_groups.compact_scan,
                workgroup_count,
            )?;

            // Deterministic CPU-side exclusive prefix sum over this round's per-workgroup
            // alive counts -- see `wavefront_compact_scan`'s own doc comment
            // (`wavefront_transport.wgsl`) for why this stays a synchronous host
            // round-trip rather than a GPU-side atomic counter.
            let (staging, copy_index) = compute::copy_to_staging::<u32>(
                device,
                queue,
                &rays.block_alive_count,
                workgroup_count as usize,
                "wavefront block counts staging",
            )
            .map_err(|e| self.operation_failed(&e))?;
            self.wavefront_seam
                .host_waits
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let counts_rx = compute::begin_map_read(&staging);
            let block_counts = super::readback::wait_slow_chunk(&self.slow_chunk, |timeout| {
                compute::finish_map_read_within::<u32>(
                    device,
                    &staging,
                    copy_index.clone(),
                    &counts_rx,
                    timeout,
                )
            })
            .map_err(|e| self.operation_failed(&e))?;
            self.check_device_error()?;
            let (block_offsets, new_active_count) = exclusive_prefix_sum(&block_counts);
            queue.write_buffer(&rays.block_offset, 0, bytemuck::cast_slice(&block_offsets));

            self.dispatch_round_and_wait(
                &pipelines.compact_scatter,
                &bind_groups.compact_scatter,
                workgroup_count,
            )?;

            // `active_ray_indices_next` becomes the next round's `active_ray_indices` --
            // a plain buffer-to-buffer copy rather than swapping which buffer each bind
            // group references (bind groups are immutable once created in `wgpu`), so
            // every bind group built above stays valid for every round.
            if new_active_count > 0 {
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("wavefront active-list copy encoder"),
                });
                encoder.copy_buffer_to_buffer(
                    &rays.active_out,
                    0,
                    &rays.active_in,
                    0,
                    u64::from(new_active_count) * size_of::<u32>() as u64,
                );
                compute::submit_detached(queue, Some(encoder.finish()))
                    .map_err(|e| self.operation_failed(&e))?;
            }

            active_count = new_active_count;
            bounce += 1;
            alive_after_round.push(new_active_count);
        }
        Self::log_survival_curve(rays, &alive_after_round);
        self.keep_survival_curve(alive_after_round);
        Ok((active_count, bounce))
    }
}
