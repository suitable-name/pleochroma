//! The denoise half of a `RemoteOnly` redraw.
//!
//! [`redraw_from_epoch`](super::redraw::redraw_from_epoch) tonemaps the epoch's merged remote
//! sum. With denoising on it also shows a denoised picture, made off the UI thread. The picture
//! is bound to its [`PictureId`] (guide key plus scene generation) and to the accepted sample
//! count it ran over. Finished guides stay apart, shared by `Arc`: they depend on geometry
//! only, the pixels on the whole scene.

use super::state::{Orchestrator, lock};
use crate::bridge::{
    frame_cache::guide_pass::{GuideBuffers, GuideKey},
    pixel_buffer::Pixels,
    sample_cursor::{LiveEpoch, SumsCopy},
};
use std::sync::{Arc, Mutex};

use super::super::{
    denoise_worker::DenoiseWorker,
    generation::{PictureId, adopt_ready_denoise, adopt_ready_guides},
};

/// The epoch's merged remote sum with the sample count it represents, or `None` while no
/// sample has been accepted. A preview or a stream that has traced
/// nothing yet must leave the viewport as it is: tonemapping or denoising an empty sum
/// would show black as if it were a finished picture.
#[must_use]
pub(super) fn displayable_snapshot(epoch: &LiveEpoch) -> Option<(SumsCopy, u32)> {
    let (buffer, count) = epoch.copy_of_sums();
    (count > 0).then_some((buffer, count))
}

/// Adopts a finished background pass for `desired` and returns the freshest
/// denoised frame valid for it and for `samples` accepted samples. The lock is brief and ends
/// before the caller tonemaps or dispatches anything.
///
/// With denoising off every denoised result is dropped, so switching it on again starts from
/// the current samples. A pass in flight for another picture is cancelled; its result could
/// never be adopted.
pub(super) fn cached_denoised_frame(
    state: &Arc<Mutex<Orchestrator>>,
    desired: &PictureId,
    samples: u32,
    denoise_enabled: bool,
) -> Option<Pixels> {
    let mut orch = lock(state);
    if !denoise_enabled {
        orch.discard_denoised();
        // No thread while denoising is off; a new worker starts none until it is used.
        orch.denoise_worker = DenoiseWorker::new();
        return None;
    }
    if let Some(fresh) = adopt_ready_denoise(desired, orch.pending_denoise_gen.as_ref()) {
        orch.pending_denoise_gen = None;
        orch.last_denoised = Some(fresh);
    }
    if orch
        .pending_denoise_gen
        .as_ref()
        .is_some_and(|pending| pending.picture != *desired)
    {
        orch.denoise_worker.cancel();
        orch.pending_denoise_gen = None;
    }
    // A few-samples-stale denoised image of this picture beats flickering back to noise while
    // a newer pass cooks. Another picture, or more samples than the epoch holds, never shows.
    match orch.last_denoised.as_ref() {
        Some(frame) if frame.is_valid_for(desired, samples) => Some(frame.pixels.clone()),
        _ => {
            orch.last_denoised = None;
            None
        }
    }
}

/// The guides a fresh denoise pass for `desired_key` runs with, or `None` while the guide
/// prepass for this pose has not landed yet.
pub(super) fn guides_for_pass(
    orch: &mut Orchestrator,
    desired_key: &GuideKey,
) -> Option<Arc<GuideBuffers>> {
    let Orchestrator {
        ready_guides,
        pending_guide_gen,
        ..
    } = orch;
    adopt_ready_guides(desired_key, ready_guides, pending_guide_gen.as_ref())
}

#[cfg(test)]
mod tests;
