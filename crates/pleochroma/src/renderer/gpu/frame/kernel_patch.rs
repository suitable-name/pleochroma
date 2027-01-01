//! The seam through which a test compiles the transport kernels with one line replaced, to
//! inject a failing crystal boundary solve.
//!
//! Nothing of it ships: without `cfg(test)` and without the `field-solve-injection` feature
//! (which only dev-dependencies turn on) the value is empty and [`KernelPatch::apply`] hands
//! the source back.

use std::borrow::Cow;

/// The counting line of `08e2_crystal_bounce.wgsl`.
#[cfg(all(
    any(test, feature = "field-solve-injection"),
    not(target_arch = "wasm32")
))]
pub(super) const COUNTED: &str = "crystal_note_lost(k, solution.outcome);";

/// Counts channel 3 as failed and keeps its solution, so the picture is the clean one.
#[cfg(all(
    any(test, feature = "field-solve-injection"),
    not(target_arch = "wasm32")
))]
pub(super) const COUNT_CHANNEL_THREE_FAILED: &str =
    "crystal_note_lost(k, select(solution.outcome, CRYSTAL_SOLVE_FAILED, k == 3u));";

/// The line a [`super::GpuFrameRenderer`] replaces in every transport kernel it compiles.
#[derive(Clone, Copy, Default)]
pub(super) struct KernelPatch {
    #[cfg(any(test, feature = "field-solve-injection"))]
    line: Option<(&'static str, &'static str)>,
}

impl KernelPatch {
    /// Replaces `line` by `replacement` in the kernels compiled from now on.
    #[cfg(any(test, feature = "field-solve-injection"))]
    pub(super) const fn replacing(line: &'static str, replacement: &'static str) -> Self {
        Self {
            line: Some((line, replacement)),
        }
    }

    /// The source to compile.
    #[cfg(any(test, feature = "field-solve-injection"))]
    pub(super) fn apply(self, source: &str) -> Cow<'_, str> {
        match self.line {
            Some((line, replacement)) => Cow::Owned(source.replace(line, replacement)),
            None => Cow::Borrowed(source),
        }
    }

    /// The source to compile.
    #[cfg(not(any(test, feature = "field-solve-injection")))]
    pub(super) const fn apply(self, source: &str) -> Cow<'_, str> {
        let Self {} = self;
        Cow::Borrowed(source)
    }
}

#[cfg(all(
    any(test, feature = "field-solve-injection"),
    not(target_arch = "wasm32")
))]
impl super::GpuFrameRenderer {
    /// From now on the kernels count channel 3's solve as failed at every crystal bounce;
    /// every pipeline already built is dropped, so the next frame compiles the patched one.
    pub(in crate::renderer) fn count_channel_three_as_failed(&mut self) {
        self.kernel_patch = KernelPatch::replacing(COUNTED, COUNT_CHANNEL_THREE_FAILED);
        self.forget_pipelines_after_decline();
    }
}
