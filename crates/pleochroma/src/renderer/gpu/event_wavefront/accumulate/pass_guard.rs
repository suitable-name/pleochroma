//! Retirement of a partially prepared or submitted event wavefront pass.

use crate::diag::{self, Engine};

use super::{EventWavefrontRenderer, EwError};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

pub(super) struct PassGuard<'a> {
    pub(super) renderer: &'a mut EventWavefrontRenderer,
    live: bool,
    completed: bool,
    invalidate_buffers: bool,
}

impl<'a> PassGuard<'a> {
    pub(super) const fn new(renderer: &'a mut EventWavefrontRenderer, live: bool) -> Self {
        Self {
            renderer,
            live,
            completed: false,
            invalidate_buffers: true,
        }
    }

    pub(super) fn finish<T>(mut self, result: &Result<T, EwError>) {
        self.completed = result.is_ok();
        self.invalidate_buffers = result
            .as_ref()
            .is_err_and(|error| !matches!(error, EwError::Cancelled));
    }
}

impl Drop for PassGuard<'_> {
    fn drop(&mut self) {
        if self.completed {
            return;
        }
        // A dropped pass may have been awaiting a map or an error scope. Do not retain any
        // bind groups that could still reference a staging or chunk buffer from that pass.
        if self.invalidate_buffers {
            self.renderer.chunk_buffers = None;
            self.renderer.binds = None;
            if self.live {
                self.renderer.live.clear_readback();
            }
        }
        diag::clear_prepare(Engine::PathTraced);
    }
}
