//! The notes a render queues ahead of its own: why the GPU declined a tray shadow or mirror.

use crate::bridge::export_thread::{ExportProgress, batch::ExportCtx};
use pleochroma::renderer::gpu_backend::GpuRouteDecline;

/// Sends [`ExportProgress::LostLight`] once after `ctx` recorded its first loss of light.
pub(super) fn send_lost_light(ctx: &ExportCtx<'_>, report: &mut impl FnMut(ExportProgress)) {
    if ctx.take_lost_light() {
        report(ExportProgress::LostLight);
    }
}

/// The tray declines worth telling: a device exists, and it would trace the scene without them.
#[must_use]
pub(super) fn told_tray_declines(
    has_device: bool,
    routes_otherwise: bool,
    declines: [Option<GpuRouteDecline>; 2],
) -> Vec<GpuRouteDecline> {
    if has_device && routes_otherwise {
        declines.into_iter().flatten().collect()
    } else {
        Vec::new()
    }
}

/// Puts the sentences of `declines` in front of any waiting note of `ctx`, in their order.
pub(super) fn queue_tray_declines(ctx: &ExportCtx<'_>, declines: &[GpuRouteDecline]) {
    for decline in declines.iter().rev() {
        ctx.queue_note_first(&decline.to_string());
    }
}
