//! The renderer half of a stream: binding one prepared picture and queueing its chunks one at a
//! time.
//!
//! The stream feeder (`renderer::gpu_backend`'s `stream` module) owns the chunk queue and decides
//! when to dispatch and when to read back; these methods are the renderer calls it makes, each
//! wrapped in the same poisoning bookkeeping [`GpuFrameRenderer::batch_step`] applies to a step.
//! Bits are the batch's: a chunk's slot, size and order change only wall-clock behaviour.

use glam::Vec3;
use std::sync::Arc;

use crate::optics::raytracer::{Estimator, FrameSolveReport};

use super::super::{
    ChunkCursor, ChunkFrameState, GpuFrameError, GpuPipelineKind, PendingChunk, PreparedPicture,
    TurnRequest, TurnSetup, accumulate::check_dispatch_bounds, renderer::GpuFrameRenderer,
};

/// One picture bound to the renderer, ready to have its chunks queued one by one.
///
/// The binding is valid for one renderer configuration and scene upload. A later turn binds
/// the prepared picture again before dispatch.
pub struct StreamBound<'a> {
    requested_estimator: Option<Estimator>,
    resolved_estimator: Estimator,
    ring: usize,
    chunk_budget_bytes: usize,
    source: Arc<()>,
    pipeline: GpuPipelineKind,
    pipeline_revision: Option<u64>,
    uses_tables: bool,
    state: ChunkFrameState<'a>,
    byte_budget_pixels: usize,
    num_pixels: usize,
    spp: u32,
}

impl StreamBound<'_> {
    /// A backend picture retains the generation used to prepare and dispatch this binding.
    pub(crate) const fn retain_generation(&mut self) {
        self.pipeline_revision = None;
    }

    #[cfg(test)]
    pub(crate) const fn effective_pipeline(&self) -> GpuPipelineKind {
        self.pipeline
    }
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
    /// and sizes the buffers (see `bind_prepared`).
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
        first_sample: u32,
        spp: u32,
    ) -> Result<StreamBound<'a>, GpuFrameError> {
        self.stream_guard(|renderer| {
            let scene = prepared.scene();
            let request = TurnRequest {
                scene: &scene,
                tools: prepared.tools(),
                pipeline_class: prepared.pipeline_class(),
                sample_offset: first_sample,
                spp,
                cancel: None,
                max_chunks: usize::MAX,
                surface: None,
                estimator: prepared.estimator(),
                interior_extent: prepared.interior_extent(),
            };
            check_dispatch_bounds(&request)?;
            let TurnSetup {
                state,
                frame_buffers,
                byte_budget_pixels,
            } = renderer.bind_prepared(prepared, first_sample, spp)?;
            renderer.scene_buffers = Some(frame_buffers);
            let source = Arc::new(());
            renderer.stream_source = Some(Arc::clone(&source));
            Ok(StreamBound {
                requested_estimator: prepared.estimator(),
                resolved_estimator: renderer.frame_estimator_for(prepared.estimator()),
                ring: renderer.ring(),
                chunk_budget_bytes: renderer.chunk_budget_bytes,
                source,
                pipeline: renderer.pipeline_kind(),
                pipeline_revision: Some(renderer.stream_pipeline_revision),
                uses_tables: renderer.optics_tables_in_use(),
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
    /// As [`Self::stream_bind`] for device errors. A stale binding returns
    /// [`GpuFrameError::InvalidRequest`] before advancing the cursor or using a ring slot.
    pub(crate) fn stream_dispatch(
        &mut self,
        bound: &StreamBound<'_>,
        cursor: &mut ChunkCursor,
        global_chunk: usize,
    ) -> Result<(PendingChunk, bool), GpuFrameError> {
        if self.pipeline_kind() != bound.pipeline
            || bound
                .pipeline_revision
                .is_some_and(|revision| revision != self.stream_pipeline_revision)
            || self.ring() != bound.ring
            || self.chunk_budget_bytes != bound.chunk_budget_bytes
            || self.optics_tables_in_use() != bound.uses_tables
            || self.frame_estimator_for(bound.requested_estimator) != bound.resolved_estimator
            || self
                .stream_source
                .as_ref()
                .is_none_or(|source| !Arc::ptr_eq(source, &bound.source))
        {
            return Err(GpuFrameError::InvalidRequest(
                "the stream picture binding belongs to an earlier renderer configuration"
                    .to_owned(),
            ));
        }
        self.stream_guard(|renderer| {
            let first_pixel = cursor.first_pixel;
            let chunk_pixels = Self::next_chunk_pixels(
                renderer.ns_per_tuple_ema,
                renderer.growth_limited_pixels(bound.spp, bound.byte_budget_pixels),
                bound.spp,
                bound.num_pixels,
            );
            let pixels_this_chunk =
                super::super::dispatch::chunk_len(chunk_pixels, first_pixel, bound.num_pixels);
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
    /// (`None` waits and discards: the cancelled picture's chunk). Returns what the chunk lost to
    /// crystal boundary solves.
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
    ) -> Result<FrameSolveReport, GpuFrameError> {
        self.stream_guard(|renderer| {
            let lost = renderer.drain_chunk_reported(chunk, spp, accum)?;
            renderer.check_uncaptured_error()?;
            Ok(lost)
        })
    }
}
