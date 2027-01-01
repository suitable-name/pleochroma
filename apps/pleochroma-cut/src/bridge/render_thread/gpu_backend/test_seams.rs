//! What the GPU tests of the viewport need from [`ViewportGpu`].

use super::{BackendFrame, FrameOutputs, ViewportGpu};
use pleochroma::renderer::gpu_backend::GpuAccumulate;
use std::sync::atomic::AtomicBool;

impl ViewportGpu {
    /// Whether a test has a GPU adapter. Without one the skip is reported, and with
    /// `PLEOCHROMA_REQUIRE_GPU=1` the test fails.
    pub(in crate::bridge::render_thread) fn adapter_or_skip(&self) -> bool {
        crate::bridge::gpu_test_support::adapter_or_skip(&self.gpu)
    }

    /// `GpuBackend::count_channel_three_as_failed` of the viewport's backend. Call it after the
    /// preparation, which may replace the backend.
    pub(in crate::bridge::render_thread) fn count_channel_three_as_failed(&self) -> bool {
        self.gpu.count_channel_three_as_failed()
    }

    /// One uncancelled GPU pass once the preparation is ready; whether the GPU did it.
    pub(super) fn try_accumulate(
        &mut self,
        frame: &BackendFrame<'_>,
        out: &mut FrameOutputs<'_>,
    ) -> bool {
        let cancel = AtomicBool::new(false);
        self.wait_preparation(frame, &cancel)
            && self.try_accumulate_cancellable(frame, out, &cancel) == GpuAccumulate::Done
    }
}
