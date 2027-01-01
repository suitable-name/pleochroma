//! The scope in which a renderer books its probes to one request's timing counters.

use std::ops::{Deref, DerefMut};

use crate::renderer::gpu::{GpuFrameRenderer, timing::PassTiming};

/// A renderer that books every probe of the turn it runs to one request, and to nothing else once
/// the scope ends.
///
/// Dropping the scope (a normal end, an early return or an unwind out of the turn) takes the
/// request's counters off the renderer again, so a later request on the same renderer can never
/// book into a finished one. It derefs to the renderer.
pub(super) struct PassTimingScope<'a> {
    renderer: &'a mut GpuFrameRenderer,
}

impl<'a> PassTimingScope<'a> {
    /// Hands `renderer` the counters of `pass` (none when timing is off) for the scope.
    pub(super) fn begin(renderer: &'a mut GpuFrameRenderer, pass: Option<&PassTiming>) -> Self {
        renderer.set_pass_timing(pass.cloned());
        Self { renderer }
    }
}

impl Deref for PassTimingScope<'_> {
    type Target = GpuFrameRenderer;

    fn deref(&self) -> &GpuFrameRenderer {
        self.renderer
    }
}

impl DerefMut for PassTimingScope<'_> {
    fn deref_mut(&mut self) -> &mut GpuFrameRenderer {
        self.renderer
    }
}

impl Drop for PassTimingScope<'_> {
    fn drop(&mut self) {
        self.renderer.set_pass_timing(None);
    }
}

#[cfg(test)]
mod tests;
