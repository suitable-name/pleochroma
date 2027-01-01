//! A pause of the live viewport that ends when it is dropped.

use crate::bridge::render_thread::RenderContext;
use std::sync::{Arc, Mutex};

/// A pause of the live view: one count of [`RenderContext::export_active_count`], given back
/// when this is dropped.
///
/// It is a count, not a flag: batch preview and tilt jobs can run alongside an export queue,
/// so each holder releases only its own claim.
pub(in crate::gui) struct LiveViewHold {
    render_ctx: Arc<Mutex<RenderContext>>,
}

impl LiveViewHold {
    /// Pauses the live viewport of `render_ctx` until the hold is dropped.
    pub(in crate::gui) fn acquire(render_ctx: &Arc<Mutex<RenderContext>>) -> Self {
        RenderContext::lock(render_ctx).export_active_count += 1;
        Self {
            render_ctx: Arc::clone(render_ctx),
        }
    }
}

impl Drop for LiveViewHold {
    fn drop(&mut self) {
        RenderContext::lock(&self.render_ctx).export_active_count -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hold on the live view is one count, given back when it is dropped, and another
    /// holder's count stays. Fails when a dropped hold keeps its count or releases someone
    /// else's.
    #[test]
    fn the_live_view_hold_is_given_back_when_dropped() {
        let ctx = Arc::new(Mutex::new(RenderContext {
            export_active_count: 1,
            ..Default::default()
        }));
        let hold = LiveViewHold::acquire(&ctx);
        assert_eq!(RenderContext::lock(&ctx).export_active_count, 2);
        drop(hold);
        assert_eq!(RenderContext::lock(&ctx).export_active_count, 1);
    }
}
