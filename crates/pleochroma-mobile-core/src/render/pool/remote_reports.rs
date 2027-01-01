//! What a Remote computer's session puts into the pool, and what the epoch says about light
//! that was lost, whether this device or that computer traced it.

use pleochroma_web_core::render::LOST_LIGHT_WARNING;

use super::{Phase, Shared, relock};
use crate::render::RenderFrame;

impl Shared {
    /// Remote display images are published independently of the local radiance ledger.
    pub(in crate::render) fn remote_frame(
        &self,
        id: u64,
        width: u32,
        height: u32,
        target: u32,
        update: crate::remote::rendering::FrameUpdate,
    ) {
        if !self.is_current(id) || update.samples > target {
            return;
        }
        {
            let mut inner = relock(&self.inner);
            if !self.is_current(id) {
                return;
            }
            inner.samples = inner.samples.max(update.samples);
            inner.remote_lost |= update.lost_light;
            if update.done {
                inner.phase = Phase::Done;
            }
        }
        if let Some(rgba) = update.rgba {
            if rgba.len() != width as usize * height as usize * 4 {
                return;
            }
            self.publish(
                RenderFrame {
                    epoch: id,
                    width,
                    height,
                    rgba,
                    samples: update.samples,
                    target,
                    denoised: update.denoised,
                },
                false,
            );
        }
    }

    /// A reconnecting remote session renders from sample zero: the sample count and frame order
    /// are reset so the restarted render is shown from its first picture. The previous
    /// picture stays visible until then. What the dropped session lost is forgotten with it.
    pub(in crate::render) fn remote_restarted(&self, id: u64) {
        if !self.is_current(id) {
            return;
        }
        {
            let mut inner = relock(&self.inner);
            inner.samples = 0;
            inner.remote_lost = false;
        }
        relock(&self.frames).last = None;
    }

    /// Counts the failed boundary solves of a chunk of epoch `id` on that epoch's sum.
    pub(in crate::render) fn note_failed_solves(&self, id: u64, solves: u64) {
        if let Some(epoch) = relock(&self.inner).epoch.as_mut() {
            epoch.acc.add_failed_solves(id, solves);
        }
    }

    /// The current epoch's warning about light lost to failed boundary solves.
    pub(in crate::render) fn solve_warning(&self) -> Option<String> {
        let inner = relock(&self.inner);
        if inner.remote_lost {
            return Some(LOST_LIGHT_WARNING.to_owned());
        }
        inner.epoch.as_ref()?.acc.solve_warning()
    }
}
