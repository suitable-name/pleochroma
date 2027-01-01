//! The seam where a test makes a GPU pass fail at a chosen stage.
//!
//! The production path calls [`pass_checkpoint`] at each stage of a pass. In a release build the
//! call is an empty function and [`PassSeam`] has no data; only a test build carries a stage to
//! fail at, so no test hook is compiled into production.

/// A point of a GPU pass the seam can fail at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::bridge::render_thread) enum PassStage {
    /// In the GPU turn, before it wrote any radiance. A panic here retires the GPU backend.
    BeforeRadiance,
    /// In the GPU turn, after the radiance reached the sum. A panic here retires the GPU
    /// backend.
    AfterRadiance,
    /// Inside the guide work whose join the pass waits for. A panic here only discards the
    /// pass; the GPU backend stays in use.
    GuideJoin,
}

/// Where a test build fails the next passes of one viewport; empty in production.
#[derive(Clone, Copy, Default)]
pub(super) struct PassSeam {
    /// The stage that fails, if any.
    #[cfg(test)]
    fail_at: Option<PassStage>,
}

#[cfg(test)]
impl PassSeam {
    /// A seam that fails every pass at `stage`.
    pub(super) const fn failing_at(stage: PassStage) -> Self {
        Self {
            fail_at: Some(stage),
        }
    }
}

#[cfg(test)]
impl super::ViewportGpu {
    /// A viewport on a computer without a graphics card: no test that uses it opens a device.
    pub(in crate::bridge::render_thread) fn without_card() -> Self {
        Self::from_backend(
            pleochroma::renderer::gpu_backend::GpuBackend::disabled(),
            true,
            std::sync::Arc::default(),
        )
    }

    /// Makes every later pass fail at `stage` (`None`: no failure).
    pub(in crate::bridge::render_thread) fn fail_passes_at(&mut self, stage: Option<PassStage>) {
        self.seam = stage.map_or_else(PassSeam::default, PassSeam::failing_at);
    }
}

/// Reports that the pass reached `stage`; a test build fails here when the seam says so.
#[cfg(test)]
pub(super) fn pass_checkpoint(seam: PassSeam, stage: PassStage) {
    if seam.fail_at == Some(stage) {
        std::panic::resume_unwind(Box::new(format!("injected failure at {stage:?}")));
    }
}

/// Reports that the pass reached a stage; nothing in production.
#[cfg(not(test))]
pub(super) const fn pass_checkpoint(_seam: PassSeam, _stage: PassStage) {}
