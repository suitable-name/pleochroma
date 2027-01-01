//! The fault seam of the graphics-card side for tests of the solve report, the counterpart of
//! `InjectedFieldSolveFailure` on the processor.
//!
//! Compiled for unit tests and with the `field-solve-injection` feature, which only
//! dev-dependencies turn on. Nothing of it ships.

use super::GpuBackend;

impl GpuBackend {
    /// From now on this backend's kernels count a failed crystal boundary solve of channel 3 at
    /// every crystal bounce and keep the solution, so the picture is the clean one and only the
    /// report differs. `false` without a usable renderer.
    #[must_use]
    pub fn count_channel_three_as_failed(&self) -> bool {
        let Some(mutex) = &self.renderer else {
            return false;
        };
        let Some(mut renderer) = self.lock_renderer(mutex) else {
            return false;
        };
        renderer.count_channel_three_as_failed();
        true
    }
}
