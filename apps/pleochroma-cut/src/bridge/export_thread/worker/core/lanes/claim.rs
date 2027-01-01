//! What the local lane takes: the size of its next claim and the buffer for a card's sums.

use super::RenderJob;
use crate::{
    bridge::export_thread::{
        batch::{ClaimSize, ExportCtx, MAX_LOCAL_CHUNK},
        params::ComputeTarget,
        worker::taps::snapshot_claim_cap,
    },
    settings::LocalComputeTarget,
};
use glam::Vec3;

impl RenderJob<'_> {
    /// Whether a lane of this computer traces: `false` only for `RemoteOnly`.
    pub(super) const fn runs_local(&self) -> bool {
        !matches!(self.compute_target, ComputeTarget::RemoteOnly)
    }

    /// The buffer for the card's sums; `None` without a local lane or a card for it.
    pub(super) fn card_buffer(
        &self,
        ctx: &ExportCtx<'_>,
        local_compute: LocalComputeTarget,
        pixels: usize,
    ) -> Option<Vec<Vec3>> {
        self.runs_local()
            .then(|| ctx.card_buffer(local_compute, pixels))
            .flatten()
    }
}

/// The claim of a lane with chunks of `chunk` samples that has traced `traced` of them.
///
/// With a `snapshot_base` (the samples done before the lane started) neither the claim nor what a
/// split may make of it runs past the next snapshot point.
pub(super) fn claim_size_of(chunk: u32, snapshot_base: Option<u32>, traced: u32) -> ClaimSize {
    let cap = snapshot_base.map_or(u32::MAX, |base| {
        snapshot_claim_cap(base.saturating_add(traced))
    });
    ClaimSize {
        samples: chunk.min(cap),
        limit: MAX_LOCAL_CHUNK.min(cap),
    }
}
