//! Cooperative event-wavefront cancellation at submission boundaries.

use std::sync::atomic::{AtomicBool, Ordering};

use glam::Vec3;

use crate::{
    geometry::tool::ToolPrimitive,
    renderer::{
        frame_scene::FrameScene,
        gpu::{event_wavefront::EwError, frame::classify_material},
    },
};

use super::{EventWavefrontRenderer, LivePassRequest};

#[derive(Clone, Copy, Default)]
pub(in crate::renderer::gpu::event_wavefront) struct Cancellation<'a> {
    flag: Option<&'a AtomicBool>,
    #[cfg(test)]
    trigger_at_round: Option<u32>,
}

impl<'a> Cancellation<'a> {
    pub(in crate::renderer::gpu::event_wavefront) const fn watching(flag: &'a AtomicBool) -> Self {
        Self {
            flag: Some(flag),
            #[cfg(test)]
            trigger_at_round: None,
        }
    }

    #[cfg(any(test, target_arch = "wasm32"))]
    pub(in crate::renderer::gpu::event_wavefront) const fn can_cancel(self) -> bool {
        self.flag.is_some()
    }

    pub(in crate::renderer::gpu::event_wavefront) fn check(self) -> Result<(), EwError> {
        if self.flag.is_some_and(|flag| flag.load(Ordering::Acquire)) {
            return Err(EwError::Cancelled);
        }
        Ok(())
    }

    pub(in crate::renderer::gpu::event_wavefront) fn before_round(
        self,
        bounce: u32,
    ) -> Result<(), EwError> {
        #[cfg(not(test))]
        let _ = bounce;
        #[cfg(test)]
        if self.trigger_at_round == Some(bounce)
            && let Some(flag) = self.flag
        {
            flag.store(true, Ordering::Release);
        }
        self.check()
    }
}

impl EventWavefrontRenderer {
    /// Traces a pass whose cancellation flag is checked between rounds and before publishing sums.
    ///
    /// # Errors
    ///
    /// Returns [`EwError::Cancelled`] when the flag is observed, leaving `accum` unchanged.
    /// See [`Self::accumulate_with_tools`] for other errors.
    pub async fn accumulate_cancellable(
        &mut self,
        scene: &FrameScene<'_>,
        tools: &[ToolPrimitive],
        (sample_offset, spp): (u32, u32),
        accum: &mut [Vec3],
        flag: &AtomicBool,
    ) -> Result<(), EwError> {
        let cancel = Cancellation::watching(flag);
        #[cfg(test)]
        let cancel = Cancellation {
            trigger_at_round: self.test_cancel_at_round,
            ..cancel
        };
        self.accumulate_impl::<false>(
            scene,
            tools,
            classify_material(scene.material),
            (sample_offset, spp, cancel),
            accum,
        )
        .await
        .map(|_| ())
    }

    /// Traces a live pass with the same cooperative cancellation as [`Self::accumulate_cancellable`].
    ///
    /// # Errors
    ///
    /// Returns [`EwError::Cancelled`] when the flag is observed, leaving both sums unchanged.
    /// See [`Self::accumulate_live_with_tools`] for other errors.
    pub async fn accumulate_live_cancellable(
        &mut self,
        request: LivePassRequest<'_, '_>,
        sum: &mut [Vec3],
        half_b: &mut [Vec3],
        flag: &AtomicBool,
    ) -> Result<(), EwError> {
        let cancel = Cancellation::watching(flag);
        #[cfg(test)]
        let cancel = Cancellation {
            trigger_at_round: self.test_cancel_at_round,
            ..cancel
        };
        self.accumulate_live_impl(request, sum, half_b, cancel)
            .await
    }
}
