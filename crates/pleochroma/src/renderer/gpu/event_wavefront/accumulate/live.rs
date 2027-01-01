//! Adaptive (live-tile) passes of the event wavefront renderer:
//! [`EventWavefrontRenderer::accumulate_live_with_tools`].
//!
//! The same pass contract as `GpuFrameRenderer::accumulate_live_turn` (`frame/live.rs`):
//! samples `sample_offset..sample_offset + spp` are added to every pixel of the live tiles,
//! into the summed accumulator and into half-buffer B, which receives only the samples with an
//! odd absolute index. Other pixels are neither traced nor touched.
//!
//! Only `ew_generate` differs: it is the one kernel that calls `transport_generate_ray`, and it
//! is compiled with the pixel lookup replaced by the live-list lookup (`frame::live_source`).
//! Every other kernel is the ordinary one, over the same ray slots. Each chunk's per-ray sums
//! are reduced by `reduce_xyz_live.wgsl` and collected per live pixel; the pass is added to the
//! caller's buffers at the real pixel indices once every chunk has finished, so a failed call
//! leaves both buffers as they were.

use glam::Vec3;
use wgpu::BufferUsages;

use super::{
    Cancellation, EventWavefrontRenderer, PreparedPass, chunk_transport_params, commit_live_pass,
    count_u32, next_chunk_pixels, pass_guard::PassGuard, tool_count_u32,
};
use crate::{
    diag::{self, Engine},
    geometry::tool::{ToolPrimitive, pack_planes_and_tools},
    optics::raytracer::FrameSolveReport,
    renderer::{
        adaptive::LiveTiles,
        frame_scene::FrameScene,
        gpu::{
            compute,
            event_wavefront::{
                EwError, EwKernel,
                chunk::{LiveChunkWork, bind_generate_live, dispatch_chunk_live},
                clock,
                diagnostics::{SampleRange, validate_chunk_samples},
                kernels::kernels_for_surface,
                readback::map_read_cancellable,
            },
            frame::{GpuReduceLiveParams, classify_material, try_live_pixel_indices},
            lost_light,
        },
    },
};

/// Floats of the summed XYZ and the odd-sample XYZ per live pixel.
const LIVE_FLOATS_PER_PIXEL: usize = 6;

/// Floats read back per live pixel: the sums of all pixels, then the lost-light values of all
/// pixels (`renderer::gpu::lost_light`).
const LIVE_OUTPUT_FLOATS: usize = LIVE_FLOATS_PER_PIXEL + lost_light::VALUES_PER_PIXEL;

/// A chunk's reduced output and the staging buffer it is read back through.
struct LiveEwOut {
    buffer: wgpu::Buffer,
    staging: wgpu::Buffer,
    capacity: usize,
}

/// What an [`EventWavefrontRenderer`] holds for live passes. All empty until the first one.
#[derive(Default)]
pub(super) struct LiveEwState {
    /// The persistent [`GpuReduceLiveParams`] uniform.
    reduce_params: Option<wgpu::Buffer>,
    /// The live pixel list buffer: the list of the pass in progress is in its front.
    list: Option<LiveEwList>,
    /// The reduced output of the chunk in flight.
    out: Option<LiveEwOut>,
    /// The live generate and reduce bind groups, kept while the buffers they bind stay the same.
    binds: Option<LiveBinds>,
    /// How many times the live bind groups were built (tests only).
    #[cfg(test)]
    bind_builds: u32,
}

impl LiveEwState {
    pub(super) fn clear_readback(&mut self) {
        self.out = None;
        self.binds = None;
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) const fn readback_state(&self) -> (bool, bool) {
        (self.out.is_some(), self.binds.is_some())
    }
}

/// The pixel-list buffer of live passes and how many `u32` elements it holds.
struct LiveEwList {
    buffer: wgpu::Buffer,
    capacity: usize,
}

/// The bind groups of the live `ew_generate` and the live reduce, and what they were built from.
struct LiveBinds {
    /// The material class of the live generate pipeline.
    class: u32,
    /// Every buffer either bind group binds, in a fixed order.
    buffers: Vec<wgpu::Buffer>,
    /// The bind group of the live `ew_generate`.
    generate: wgpu::BindGroup,
    /// The bind group of the live reduce.
    reduce: wgpu::BindGroup,
}

/// What one adaptive sampling pass traces: `accumulate_with_tools`' scene, tools and sample
/// range, plus the live tiles it is restricted to.
#[derive(Clone, Copy)]
pub struct LivePassRequest<'a, 'scene> {
    /// The frame to trace.
    pub scene: &'a FrameScene<'scene>,
    /// The stone's carving tools (`&[]` for a convex one).
    pub tools: &'a [ToolPrimitive],
    /// The live tiles the pass is restricted to.
    pub live: &'a LiveTiles,
    /// The first absolute sample index of the pass.
    pub sample_offset: u32,
    /// The number of samples per pixel.
    pub spp: u32,
}

impl EventWavefrontRenderer {
    /// [`Self::accumulate_with_tools`] restricted to the live tiles of `live`, with the
    /// odd-sample half-buffer: one adaptive sampling pass.
    ///
    /// Adds the samples `sample_offset..sample_offset + spp` (absolute indices) to `sum` at
    /// every pixel of every live tile, and the samples with an ODD absolute index only to
    /// `half_b` at the same pixels. A pixel draws exactly the samples it would in an ordinary
    /// pass, so `LiveTiles::all` equals [`Self::accumulate_with_tools`] over the same range.
    ///
    /// # Errors
    ///
    /// [`EwError::InvalidBufferSize`] if `sum` or `half_b` does not hold one entry per pixel,
    /// `live` describes another frame size or `spp` is more than one chunk can hold; [`EwError::LivePassUnavailable`] if the live pixel
    /// list does not fit one storage binding of the device; otherwise the errors of
    /// [`Self::accumulate_via_class_with_tools`].
    pub async fn accumulate_live_with_tools(
        &mut self,
        request: LivePassRequest<'_, '_>,
        sum: &mut [Vec3],
        half_b: &mut [Vec3],
    ) -> Result<(), EwError> {
        self.accumulate_live_impl(request, sum, half_b, Cancellation::default())
            .await
    }

    pub(super) async fn accumulate_live_impl(
        &mut self,
        request: LivePassRequest<'_, '_>,
        sum: &mut [Vec3],
        half_b: &mut [Vec3],
        cancel: Cancellation<'_>,
    ) -> Result<(), EwError> {
        cancel.check()?;
        let LivePassRequest {
            scene,
            tools,
            live,
            sample_offset,
            spp,
        } = request;
        let num_pixels = super::FrameLayout::new(scene.width, scene.height)
            .map_err(super::GpuSceneDecline::Invalid)?
            .pixels();
        for actual in [sum.len(), half_b.len()] {
            if actual != num_pixels {
                return Err(EwError::InvalidBufferSize {
                    expected: num_pixels,
                    actual,
                });
            }
        }
        if live.width() != scene.width || live.height() != scene.height {
            return Err(EwError::InvalidBufferSize {
                expected: num_pixels,
                actual: super::FrameLayout::new(live.width(), live.height())
                    .map_err(super::GpuSceneDecline::Invalid)?
                    .pixels(),
            });
        }
        if spp == 0 || live.is_empty() {
            return Ok(());
        }
        if scene.environment.tray_shadow().is_some() || scene.environment.tray_mirror().is_some() {
            return Err(EwError::TrayVariant);
        }
        let bounce_budget = self.admit_scene(scene, tools, sample_offset, spp)?;

        let material_class = self.supported_class(classify_material(scene.material));
        let packed = pack_planes_and_tools(scene.planes, tools);
        let surface = self.prepare_surface(scene, tools.len(), packed.len())?;
        let kernels = kernels_for_surface(material_class, scene, surface.needs_ground_arm);
        let pass = PreparedPass {
            packed: &packed,
            surface: &surface,
            kernels: &kernels,
            tool_count: tool_count_u32(tools),
            material_class,
            bounce_budget,
            cancel,
        };
        self.reset_timing_for(scene, pass);
        self.check_uncaptured_error()?;

        let limits = self.ctx.device.limits();
        let binding = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        let pixels = try_live_pixel_indices(live, binding)
            .map_err(|error| EwError::LivePassUnavailable(error.to_string()))?;
        let guard = PassGuard::new(self, true);
        let result = guard
            .renderer
            .accumulate_live_prepared(scene, pass, (&pixels, sample_offset, spp), (sum, half_b))
            .await;
        guard.finish(&result);
        result
    }

    /// Builds the live `ew_generate` pipeline of `material_class`, the live reduce pipeline and
    /// the reduce uniform, if not built yet.
    async fn ensure_live_pipelines(&mut self, material_class: u32) -> Result<(), EwError> {
        // The live chunk's ordinary bind groups (`ensure_binds`) include the reduction's, so the
        // ordinary reduce pipeline must exist on a fresh renderer's first live pass too.
        self.pipelines.ensure_reduce(&self.ctx).await?;
        self.pipelines
            .ensure_live(&self.ctx, material_class)
            .await?;
        if self.live.reduce_params.is_none() {
            self.live.reduce_params =
                Some(self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("ew live reduce params"),
                    size: size_of::<GpuReduceLiveParams>() as wgpu::BufferAddress,
                    usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
        }
        Ok(())
    }

    /// Uploads the pass's pixel list and sizes the reduced-output buffers for `pixels` pixels.
    pub(in crate::renderer::gpu::event_wavefront) fn ensure_live_buffers(
        &mut self,
        list: &[u32],
        pixels: usize,
    ) -> Result<(), EwError> {
        let limits = self.ctx.device.limits();
        let binding = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        let capacity = live_list_capacity(list.len(), binding).ok_or_else(|| {
            EwError::LivePassUnavailable(format!(
                "{} live pixels do not fit one storage binding of this device",
                list.len()
            ))
        })?;
        self.write_live_list(list, capacity);
        let big_enough = self.live.out.as_ref().is_some_and(|o| o.capacity >= pixels);
        if !big_enough {
            let bytes = (pixels * LIVE_OUTPUT_FLOATS * size_of::<f32>()) as wgpu::BufferAddress;
            self.live.out = Some(LiveEwOut {
                buffer: compute::zeroed_buffer::<f32>(
                    &self.ctx.device,
                    "ew live reduced output",
                    pixels * LIVE_OUTPUT_FLOATS,
                    BufferUsages::STORAGE | BufferUsages::COPY_SRC,
                ),
                staging: self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("ew live staging buffer"),
                    size: bytes,
                    usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
                capacity: pixels,
            });
        }
        Ok(())
    }

    /// Writes the pass's pixel list into the front of the list buffer. The buffer only grows:
    /// it is replaced, by one of `capacity` elements ([`live_list_capacity`]), when the list
    /// does not fit, so the bind groups that bind it stay valid across passes. The buffer is
    /// bound whole, so no allocation exceeds the binding limit. The shader indexes the list and
    /// never asks for its length, so the stale tail of a larger buffer is never read.
    fn write_live_list(&mut self, list: &[u32], capacity: usize) {
        let needed = list.len().max(1);
        let fits = self
            .live
            .list
            .as_ref()
            .is_some_and(|held| held.capacity >= needed);
        if !fits {
            self.live.list = Some(LiveEwList {
                buffer: self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("ew live pixel list"),
                    size: (capacity * size_of::<u32>()) as u64,
                    usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                capacity,
            });
        }
        let held = self.live.list.as_ref().filter(|_| !list.is_empty());
        if let Some(held) = held {
            self.ctx
                .queue
                .write_buffer(&held.buffer, 0, bytemuck::cast_slice(list));
        }
    }

    /// The live pixel-list buffer and its capacity in elements (tests only).
    #[cfg(test)]
    pub(in crate::renderer::gpu::event_wavefront) fn live_list(
        &self,
    ) -> Option<(wgpu::Buffer, usize)> {
        self.live
            .list
            .as_ref()
            .map(|held| (held.buffer.clone(), held.capacity))
    }

    /// How many times the live bind groups were built since the renderer was made (tests only).
    #[cfg(test)]
    pub(in crate::renderer::gpu::event_wavefront) const fn live_bind_builds(&self) -> u32 {
        self.live.bind_builds
    }

    /// The chunk loop of a live pass. `pixels` is the live pixel list (real pixel indices in
    /// virtual order), `(sample_offset, spp)` the sample range, `(sum, half_b)` the caller's
    /// full-frame accumulators.
    async fn accumulate_live_prepared(
        &mut self,
        scene: &FrameScene<'_>,
        pass: PreparedPass<'_>,
        (pixels, sample_offset, spp): (&[u32], u32, u32),
        (sum, half_b): (&mut [Vec3], &mut [Vec3]),
    ) -> Result<(), EwError> {
        let PreparedPass {
            kernels,
            material_class,
            ..
        } = pass;
        let live_count = pixels.len();
        #[cfg(test)]
        self.test_chunk_pixels.clear();
        self.upload_scene(scene, pass, spp)?;
        // A kernel the driver rejects is named, as in an ordinary pass; the preparation
        // step of a live pass ends with the build.
        self.compile_kernels(kernels, material_class).await?;
        diag::clear_prepare(Engine::PathTraced);
        self.ensure_live_pipelines(material_class).await?;

        let byte_budget_pixels = super::sizing::chunk_pixels_with_ray_limit(
            self.chunk_budget_bytes,
            spp,
            live_count,
            self.chunk_ray_limit(),
        );
        self.ensure_live_buffers(pixels, byte_budget_pixels.min(live_count))?;

        // The pass is collected per live pixel and added to the caller's buffers once every chunk
        // has finished, so an error in a later chunk leaves both buffers as they were.
        let (pass_sum, pass_half, lost) = self
            .run_live_chunks(
                scene,
                pass,
                (pixels, sample_offset, spp),
                byte_budget_pixels,
            )
            .await?;
        pass.cancel.check()?;
        commit_live_pass((sum, half_b), pixels, (&pass_sum, &pass_half));
        self.lost.merge(lost);
        Ok(())
    }

    /// Runs every chunk of a live pass and returns the pass's sums and odd-sample sums per live
    /// pixel (in the order of `pixels`) and what it lost, by frame pixel. The caller's buffers
    /// are not involved.
    async fn run_live_chunks(
        &mut self,
        scene: &FrameScene<'_>,
        pass: PreparedPass<'_>,
        (pixels, sample_offset, spp): (&[u32], u32, u32),
        byte_budget_pixels: usize,
    ) -> Result<(Vec<Vec3>, Vec<Vec3>, FrameSolveReport), EwError> {
        let PreparedPass {
            kernels,
            tool_count,
            material_class,
            ..
        } = pass;
        let live_count = pixels.len();
        let estimator = self.frame_estimator();
        let ideal_surface = pass.surface.ideal;
        let mut pass_sum = Vec::new();
        let mut pass_half = Vec::new();
        let mut lost = FrameSolveReport::default();
        for sums in [&mut pass_sum, &mut pass_half] {
            crate::renderer::scene_admission::resize_sums(sums, live_count)
                .map_err(|reason| EwError::LivePassUnavailable(reason.into()))?;
        }
        let mut first = 0usize;
        while first < live_count {
            pass.cancel.check()?;
            self.check_uncaptured_error()?;
            let remaining = live_count - first;
            let pixels_this_chunk =
                next_chunk_pixels(self.ns_per_tuple_ema, byte_budget_pixels, spp, remaining)
                    .min(remaining);
            let chunk_rays = pixels_this_chunk * spp as usize;
            self.ensure_chunk_buffers(pixels_this_chunk, chunk_rays);
            let chunk_params = chunk_transport_params(
                scene,
                tool_count,
                pass.bounce_budget,
                sample_offset,
                pixels_this_chunk,
                first,
            )
            .with_estimator(estimator, ideal_surface);

            let deadline = self.read_deadline(chunk_rays);
            let start = clock::Instant::now();
            let first_of_session = !self.traced_once;

            #[cfg(test)]
            let injected = self.test_inject_timeout(pixels_this_chunk);
            #[cfg(not(test))]
            let injected: Option<f64> = None;
            let outcome = if injected.is_some() {
                Err(EwError::ChunkTimeout)
            } else {
                self.run_live_chunk(
                    scene,
                    (material_class, kernels),
                    (&chunk_params, chunk_rays, &deadline),
                    (first, pixels_this_chunk, spp, sample_offset),
                    pass.cancel,
                )
                .await
                .map_err(|error| {
                    self.device_error(Some(&error.to_string()))
                        .unwrap_or_else(|| live_error_pixel(error, pixels))
                })
            };
            let data = self.note_outcome(outcome, (start, injected), chunk_rays)?;
            // A validation error never fails the dispatch call itself: the pass is skipped and
            // the readback returns zeros or the previous chunk. Never accept that.
            self.check_uncaptured_error()?;

            // The first chunk of a session does not seed the estimate.
            self.traced_once = true;
            self.ns_per_tuple_ema = clock::ema_after_chunk(
                self.ns_per_tuple_ema,
                first_of_session,
                start.elapsed().as_nanos() as f64,
                chunk_rays,
            );

            if data.len() != pixels_this_chunk * LIVE_OUTPUT_FLOATS {
                return Err(EwError::InvalidBufferSize {
                    expected: pixels_this_chunk,
                    actual: data.len() / LIVE_OUTPUT_FLOATS,
                });
            }
            let (sums, tail) = data.split_at(pixels_this_chunk * LIVE_FLOATS_PER_PIXEL);
            lost_light::record_tail(&mut lost, tail, |local| pixels[first + local]);
            for (local, floats) in sums
                .as_chunks::<LIVE_FLOATS_PER_PIXEL>()
                .0
                .iter()
                .enumerate()
            {
                pass_sum[first + local] = Vec3::new(floats[0], floats[1], floats[2]);
                pass_half[first + local] = Vec3::new(floats[3], floats[4], floats[5]);
            }
            first += pixels_this_chunk;
        }
        Ok((pass_sum, pass_half, lost))
    }

    /// Dispatches one live chunk (generate through the live kernel, the bounce rounds, the
    /// finalize), reduces it with the live reduce kernel and reads the result back.
    async fn run_live_chunk(
        &mut self,
        scene: &FrameScene<'_>,
        (material_class, kernels): (u32, &[EwKernel]),
        (chunk_params, chunk_rays, deadline): (
            &crate::renderer::buffers::GpuTransportParams,
            usize,
            &clock::ReadDeadline,
        ),
        (first, pixels_this_chunk, spp, sample_offset): (usize, usize, u32, u32),
        cancel: Cancellation<'_>,
    ) -> Result<Vec<f32>, EwError> {
        self.ensure_live_binds(material_class)?;
        let unavailable = |what: &str| EwError::LivePassUnavailable(format!("{what} not prepared"));
        let device = &self.ctx.device;
        let queue = &self.ctx.queue;
        let (
            Some(scene_buffers),
            Some(chunk_buffers),
            Some(generate),
            Some(reduce),
            Some(reduce_params),
            Some(out),
            Some(live_binds),
        ) = (
            self.scene_buffers.as_ref(),
            self.chunk_buffers.as_ref(),
            self.pipelines.live_generate(material_class),
            self.pipelines.live_reduce(),
            self.live.reduce_params.as_ref(),
            self.live.out.as_ref(),
            self.live.binds.as_ref(),
        )
        else {
            return Err(unavailable("live buffers, pipelines or bind groups"));
        };
        dispatch_chunk_live(
            &self.ctx,
            (&self.pipelines, &mut self.binds),
            (scene_buffers, chunk_buffers),
            scene,
            LiveChunkWork {
                material_class,
                kernels,
                params: chunk_params,
                total_rays: chunk_rays,
                live_generate: (generate, &live_binds.generate),
                cancel,
            },
        )?;

        // The diagnostic renderer checks the finalized per-ray values before the reduction
        // drops the nonfinite ones, as the ordinary chunk does. The pixel of an error
        // is its place in the live list; the caller maps it to the frame pixel.
        if self.validate_raw_samples {
            validate_chunk_samples(
                device,
                queue,
                &chunk_buffers.out_xyz,
                chunk_rays,
                SampleRange {
                    pixel_offset: first,
                    sample_offset,
                    spp,
                },
                deadline,
            )
            .await?;
        }

        reduce_live_to_staging(
            device,
            queue,
            (reduce, &live_binds.reduce),
            reduce_params,
            (&out.buffer, &out.staging),
            (pixels_this_chunk, spp, sample_offset),
        )?;

        map_read_cancellable(
            device,
            queue,
            &out.staging,
            pixels_this_chunk * LIVE_OUTPUT_FLOATS,
            cancel,
            deadline,
        )
        .await
    }

    /// Rebuilds the live `ew_generate` and reduce bind groups when the buffers they bind or the
    /// material class changed since they were built.
    fn ensure_live_binds(&mut self, material_class: u32) -> Result<(), EwError> {
        let unavailable = |what: &str| EwError::LivePassUnavailable(format!("{what} not prepared"));
        let device = &self.ctx.device;
        let (
            Some(scene_buffers),
            Some(chunk_buffers),
            Some(generate),
            Some(reduce),
            Some(reduce_params),
            Some(list),
            Some(out),
        ) = (
            self.scene_buffers.as_ref(),
            self.chunk_buffers.as_ref(),
            self.pipelines.live_generate(material_class),
            self.pipelines.live_reduce(),
            self.live.reduce_params.as_ref(),
            self.live.list.as_ref().map(|held| &held.buffer),
            self.live.out.as_ref(),
        )
        else {
            return Err(unavailable("live buffers or pipelines"));
        };

        let mut buffers = vec![
            scene_buffers.camera.clone(),
            scene_buffers.params.clone(),
            chunk_buffers.ew_params.clone(),
            chunk_buffers.ray_core.clone(),
            chunk_buffers.ray_chan.clone(),
            chunk_buffers.out_xyz.clone(),
            list.clone(),
            reduce_params.clone(),
            out.buffer.clone(),
        ];
        buffers.extend(scene_buffers.optics_tables.buffer().cloned());
        let stale = self
            .live
            .binds
            .as_ref()
            .is_none_or(|bound| bound.class != material_class || bound.buffers != buffers);
        if stale {
            #[cfg(test)]
            {
                self.live.bind_builds += 1;
            }
            self.live.binds = Some(LiveBinds {
                class: material_class,
                generate: bind_generate_live(
                    device,
                    generate,
                    (scene_buffers, chunk_buffers),
                    list,
                    material_class,
                ),
                reduce: compute::bind_buffers(
                    device,
                    "ew live reduce bind group",
                    reduce,
                    &[
                        (0, reduce_params),
                        (1, &chunk_buffers.out_xyz),
                        (2, &out.buffer),
                    ],
                ),
                buffers,
            });
        }
        Ok(())
    }
}

/// How many `u32` elements the pixel-list buffer for `needed` entries holds, on a device that
/// binds `binding_limit` bytes.
///
/// The next power of two, or exactly `needed` when that would exceed the limit; `None` when the
/// list itself does not fit one binding.
fn live_list_capacity(needed: usize, binding_limit: u64) -> Option<usize> {
    let needed = needed.max(1);
    let fits = |elements: usize| {
        elements
            .checked_mul(size_of::<u32>())
            .and_then(|bytes| u64::try_from(bytes).ok())
            .is_some_and(|bytes| bytes <= binding_limit)
    };
    fits(needed).then(|| {
        needed
            .checked_next_power_of_two()
            .filter(|&rounded| fits(rounded))
            .unwrap_or(needed)
    })
}

/// Maps the pixel of a [`EwError::NonFiniteSample`] from its place in the live list (what
/// `validate_chunk_samples` counts) to the pixel of the frame; other errors pass unchanged.
fn live_error_pixel(error: EwError, live_pixels: &[u32]) -> EwError {
    match error {
        EwError::NonFiniteSample {
            pixel,
            sample,
            component,
            bits,
        } => EwError::NonFiniteSample {
            pixel: live_pixels
                .get(pixel)
                .and_then(|&real| usize::try_from(real).ok())
                .unwrap_or(pixel),
            sample,
            component,
            bits,
        },
        other => other,
    }
}

/// Submits the live reduction of a chunk and the copy of its result into the staging buffer.
///
/// `reduce` is the live reduce pipeline with its bind group, `output` the live output buffer and
/// its staging buffer, `chunk` the chunk's pixel count, samples per pixel and sample offset.
///
/// # Errors
///
/// [`EwError::DeviceLost`] if the queue did not start the submission: the read-back would hold
/// a buffer nobody filled.
fn reduce_live_to_staging(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    (pipeline, bind_group): (&wgpu::ComputePipeline, &wgpu::BindGroup),
    reduce_params: &wgpu::Buffer,
    (output, staging): (&wgpu::Buffer, &wgpu::Buffer),
    (pixels_this_chunk, spp, sample_offset): (usize, u32, u32),
) -> Result<(), EwError> {
    queue.write_buffer(
        reduce_params,
        0,
        bytemuck::bytes_of(&GpuReduceLiveParams {
            num_pixels: count_u32(pixels_this_chunk),
            num_samples: spp,
            sample_offset,
            lost_tail: 1,
        }),
    );
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("ew live reduce and copy encoder"),
    });
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("ew live reduce pass"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.dispatch_workgroups(count_u32(pixels_this_chunk).div_ceil(64), 1, 1);
    }
    let copy_bytes =
        (pixels_this_chunk * LIVE_OUTPUT_FLOATS * size_of::<f32>()) as wgpu::BufferAddress;
    encoder.copy_buffer_to_buffer(output, 0, staging, 0, copy_bytes);
    compute::submit_detached(queue, Some(encoder.finish()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{EwError, live_error_pixel, live_list_capacity};

    /// A list rounded up to a power of two never exceeds the binding limit. Rounding
    /// against the buffer limit alone gives 4096 elements (16384 bytes) for 2304 entries under
    /// a 12288 byte binding.
    #[test]
    fn the_live_list_capacity_stays_inside_the_binding_limit() {
        assert_eq!(live_list_capacity(2304, 12_288), Some(2304));
        assert_eq!(live_list_capacity(3072, 12_288), Some(3072), "exact fit");
        assert_eq!(live_list_capacity(3073, 12_288), None, "one entry too many");
        assert_eq!(live_list_capacity(2048, 12_288), Some(2048));
        assert_eq!(
            live_list_capacity(1025, 12_288),
            Some(2048),
            "legal rounding"
        );
        assert_eq!(live_list_capacity(2304, 256 << 20), Some(4096), "control");
        assert_eq!(live_list_capacity(0, 12_288), Some(1));
        assert_eq!(live_list_capacity(usize::MAX, u64::MAX), None);
    }

    /// A nonfinite sample found in a live chunk names the frame pixel of the live list
    /// entry, with its sample, component and bits kept; other errors pass unchanged.
    #[test]
    fn a_live_validation_error_names_the_frame_pixel() {
        let live_pixels = [900_u32, 17, 4];
        let found = EwError::NonFiniteSample {
            pixel: 1,
            sample: 9,
            component: 2,
            bits: 0x7fc0_1234,
        };
        assert!(matches!(
            live_error_pixel(found, &live_pixels),
            EwError::NonFiniteSample {
                pixel: 17,
                sample: 9,
                component: 2,
                bits: 0x7fc0_1234,
            }
        ));
        assert!(matches!(
            live_error_pixel(EwError::ChunkTimeout, &live_pixels),
            EwError::ChunkTimeout
        ));
    }
}
