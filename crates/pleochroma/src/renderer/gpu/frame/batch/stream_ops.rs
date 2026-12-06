//! The renderer half of a stream: binding one prepared picture and queueing its chunks one at a
//! time.
//!
//! The stream feeder (`renderer::gpu_backend`'s `stream` module) owns the chunk queue and decides
//! when to dispatch and when to read back; these methods are the renderer calls it makes, each
//! wrapped in the same poisoning bookkeeping [`GpuFrameRenderer::batch_step`] applies to a step.
//! Bits are the batch's: a chunk's slot, size and order change only wall-clock behaviour.

use glam::Vec3;

use super::super::{
    ChunkCursor, ChunkFrameState, GpuFrameError, GpuFrameScene, PendingChunk, PreparedPicture,
    TurnRequest, TurnSetup, accumulate::check_dispatch_bounds, renderer::GpuFrameRenderer,
};

/// One picture bound to the renderer, ready to have its chunks queued one by one.
///
/// Valid until another picture is bound or another request takes the renderer's turn; the stream
/// binds the picture again after giving its turn up.
pub struct StreamBound<'a> {
    state: ChunkFrameState<'a>,
    byte_budget_pixels: usize,
    num_pixels: usize,
    spp: u32,
}

impl GpuFrameRenderer {
    /// The ring depth a stream uses when nothing overrides it: three on a discrete or virtual
    /// adapter, two on an integrated one (which shares memory with the host).
    #[must_use]
    pub(crate) fn stream_default_ring(&self) -> u8 {
        if self.ctx.adapter.get_info().device_type == wgpu::DeviceType::IntegratedGpu {
            2
        } else {
            3
        }
    }

    /// Runs `body` with the checks and the poisoning bookkeeping of a batch step: a poisoned
    /// renderer or an unwound previous call fails at once, a device error flagged since the last
    /// call is reported, and an error from `body` settles the renderer like any failed turn.
    fn stream_guard<T>(
        &mut self,
        body: impl FnOnce(&mut Self) -> Result<T, GpuFrameError>,
    ) -> Result<T, GpuFrameError> {
        if self.poisoned {
            return Err(GpuFrameError::DeviceLost(
                "GPU renderer poisoned by a previous failed chunk readback".to_string(),
            ));
        }
        if self.turn_in_progress {
            self.abandon_in_flight();
            return Err(GpuFrameError::DeviceLost(
                "GPU renderer poisoned: a previous call unwound without completing".to_string(),
            ));
        }
        self.check_uncaptured_error()?;
        self.turn_in_progress = true;
        let result = body(self);
        self.turn_in_progress = false;
        if let Err(error) = &result {
            self.settle_after_error(error);
        }
        result
    }

    /// Binds `prepared` for the sample range `first_sample..first_sample + spp`: uploads its scene
    /// and sizes the buffers (see `bind_prepared`). `scene` must be `prepared.scene()`.
    ///
    /// Chunks of earlier pictures may still be queued: the ring must already hold this picture
    /// (see [`Self::ring_holds`]), so no slot buffer is replaced.
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::DeviceLost`] and [`GpuFrameError::Declined`] as for a step (the device
    /// failed or rejected the work), [`GpuFrameError::InvalidRequest`] for more samples per pixel
    /// than one dispatch holds, and the per-picture refusals of `prepare_turn`
    /// ([`GpuFrameError::UnsupportedEnvironment`], [`GpuFrameError::TrayVariant`],
    /// [`GpuFrameError::LegacyWavefrontCollect`]).
    pub(crate) fn stream_bind<'a>(
        &mut self,
        prepared: &'a PreparedPicture,
        scene: &'a GpuFrameScene<'a>,
        first_sample: u32,
        spp: u32,
    ) -> Result<StreamBound<'a>, GpuFrameError> {
        self.stream_guard(|renderer| {
            let request = TurnRequest {
                scene,
                tools: prepared.tools(),
                pipeline_class: prepared.pipeline_class(),
                sample_offset: first_sample,
                spp,
                cancel: None,
                max_chunks: usize::MAX,
                surface: None,
                estimator: prepared.estimator(),
            };
            check_dispatch_bounds(&request)?;
            let TurnSetup {
                state,
                frame_buffers,
                byte_budget_pixels,
            } = renderer.bind_prepared(prepared, scene, first_sample, spp)?;
            renderer.scene_buffers = Some(frame_buffers);
            Ok(StreamBound {
                state,
                byte_budget_pixels,
                num_pixels: prepared.num_pixels(),
                spp,
            })
        })
    }

    /// Queues the chunk of `bound` at `cursor` into ring slot `global_chunk % ring`, advances
    /// `cursor`, and reports whether it was the picture's last chunk.
    ///
    /// The caller guarantees the slot is idle: at most `ring - 1` chunks are queued before this
    /// call.
    ///
    /// # Errors
    ///
    /// As [`Self::stream_bind`] for the device errors.
    pub(crate) fn stream_dispatch(
        &mut self,
        bound: &StreamBound<'_>,
        cursor: &mut ChunkCursor,
        global_chunk: usize,
    ) -> Result<(PendingChunk, bool), GpuFrameError> {
        self.stream_guard(|renderer| {
            let first_pixel = cursor.first_pixel;
            let chunk_pixels = Self::next_chunk_pixels(
                renderer.ns_per_tuple_ema,
                renderer.growth_limited_pixels(bound.spp, bound.byte_budget_pixels),
                bound.spp,
                bound.num_pixels,
            );
            let pixels_this_chunk = chunk_pixels.min(bound.num_pixels.saturating_sub(first_pixel));
            renderer.ensure_chunk_engine(&bound.state, pixels_this_chunk);
            let Some(frame_buffers) = renderer.scene_buffers.as_ref() else {
                return Err(GpuFrameError::InvalidRequest(
                    "the stream picture has no scene buffers".to_string(),
                ));
            };
            let chunk = renderer.dispatch_chunk(
                &bound.state,
                frame_buffers,
                first_pixel,
                pixels_this_chunk,
                global_chunk,
            )?;
            let next_first_pixel = first_pixel + pixels_this_chunk;
            let last = next_first_pixel >= bound.num_pixels;
            if last {
                *cursor = ChunkCursor::default();
            } else {
                cursor.first_pixel = next_first_pixel;
                cursor.chunk_index += 1;
            }
            renderer.check_uncaptured_error()?;
            Ok((chunk, last))
        })
    }

    /// Waits for `chunk` and reads it back, adding its pixels into `accum` when that is `Some`
    /// (`None` waits and discards: the cancelled picture's chunk).
    ///
    /// # Errors
    ///
    /// [`GpuFrameError::DeviceLost`] when the wait times out or the readback fails (the renderer
    /// is then abandoned), [`GpuFrameError::Declined`] when the device rejected the work.
    pub(crate) fn stream_drain(
        &mut self,
        chunk: &PendingChunk,
        spp: u32,
        accum: Option<&mut [Vec3]>,
    ) -> Result<(), GpuFrameError> {
        self.stream_guard(|renderer| {
            renderer.drain_pending_chunk(chunk, spp, accum)?;
            renderer.check_uncaptured_error()
        })
    }
}
