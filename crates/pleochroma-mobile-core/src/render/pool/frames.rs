//! The frame slot: tone-mapping, denoising and publishing the pictures of the pool.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::atomic::Ordering,
};

use glam::Vec3;
use pleochroma::renderer::tonemap::tonemap_to_rgba_with_threads;
use pleochroma_web_core::display::DenoiseFrame;

use super::{Follow, Phase, Shared, relock};
use crate::render::RenderFrame;

/// The newest frame and what was published last, for the "never go backwards" rule.
#[derive(Default)]
pub(super) struct FrameSlot {
    latest: Option<RenderFrame>,
    /// `(epoch, samples, denoised)` of the newest frame ever published.
    pub(super) last: Option<(u64, u32, bool)>,
}

impl Shared {
    pub(super) fn clear_frames(&self) {
        *relock(&self.frames) = FrameSlot::default();
    }

    /// The newest frame of the current epoch, once.
    pub(in crate::render) fn take_frame(&self) -> Option<RenderFrame> {
        let current = self.current_epoch.load(Ordering::Acquire);
        relock(&self.frames)
            .latest
            .take()
            .filter(|frame| frame.epoch == current)
    }

    /// Switches denoise. Returns the settled frame to re-show when the epoch is done.
    pub(in crate::render) fn set_denoise(&self, on: bool) -> Option<Follow> {
        let mut inner = relock(&self.inner);
        inner.control.denoise = on;
        if inner.phase == Phase::Done {
            inner.snapshot()
        } else {
            None
        }
    }

    /// Shows the settled picture of `follow`, denoised or plain, whatever was shown.
    pub(in crate::render) fn show_settled(&self, follow: &Follow, denoised: bool) {
        if denoised && follow.scene.engine().denoises() {
            self.show_denoised(follow, true);
        } else {
            self.publish(plain_frame(follow), true);
        }
    }

    /// Publishes `frame` unless a newer picture of its epoch was published before.
    pub(super) fn publish(&self, frame: RenderFrame, force: bool) {
        let mut slots = relock(&self.frames);
        if self.current_epoch.load(Ordering::Acquire) != frame.epoch {
            return;
        }
        if !force
            && let Some((epoch, samples, denoised)) = slots.last
            && epoch == frame.epoch
            && (samples > frame.samples
                || (samples == frame.samples && denoised && !frame.denoised))
        {
            return;
        }
        slots.last = Some((frame.epoch, frame.samples, frame.denoised));
        slots.latest = Some(frame);
    }

    /// Denoises and publishes the settled picture of `follow`, unless its epoch ended.
    ///
    /// The epoch's `obsolete` flag is checked while waiting for the permit, again after
    /// the `denoiser` lock is won (a newer request therefore never works for an obsolete
    /// one), and inside the denoise itself: the owner of an obsolete epoch lets go of the
    /// permit and the lock within one guide row or one filter block, and publishes nothing.
    pub(super) fn show_denoised(&self, follow: &Follow, force: bool) {
        let obsolete =
            || follow.obsolete.load(Ordering::Acquire) || !self.is_current(follow.epoch_id);
        let Some(_permit) = self.policy.acquire(&obsolete) else {
            return;
        };
        let picture = catch_unwind(AssertUnwindSafe(|| {
            let mut denoiser = relock(&self.denoiser);
            if obsolete() {
                return None;
            }
            #[cfg(test)]
            self.denoise_calls.fetch_add(1, Ordering::Relaxed);
            denoiser.denoised_rgba_cancellable(
                &DenoiseFrame {
                    guide_key: follow.epoch_id,
                    width: follow.width,
                    height: follow.height,
                    camera: follow.scene.camera(),
                    planes: follow.scene.planes(),
                    tools: follow.scene.tools(),
                    n_d: follow.scene.material().dispersion.n_d(),
                    sample_count: follow.samples,
                    sum: &follow.sum,
                },
                &follow.obsolete,
            )
        }));
        match picture {
            Ok(Some(rgba)) => self.publish(
                RenderFrame {
                    rgba,
                    denoised: true,
                    ..plain_frame_without_pixels(follow)
                },
                force,
            ),
            // Cancelled: the epoch is over, there is nothing to publish.
            Ok(None) => {}
            Err(_) => tracing::warn!("the denoiser panicked; the plain picture stays"),
        }
    }

    /// Shows a merged pass: the plain picture, then the denoised one when it is the last.
    pub(super) fn show(&self, follow: &Follow) {
        self.publish(plain_frame(follow), false);
        if follow.last && follow.denoise {
            self.show_denoised(follow, false);
        }
    }
}

/// The tone-mapped mean of the merged sum.
fn mean_rgba(sum: &[Vec3], samples: u32) -> Vec<u8> {
    // One thread: the pool's own threads are what the governor budgets.
    tonemap_to_rgba_with_threads(sum, 1.0 / samples.max(1) as f32, 1)
}

/// The plain picture of `follow`.
fn plain_frame(follow: &Follow) -> RenderFrame {
    RenderFrame {
        rgba: mean_rgba(&follow.sum, follow.samples),
        ..plain_frame_without_pixels(follow)
    }
}

/// A frame record of `follow` with no pixels yet.
const fn plain_frame_without_pixels(follow: &Follow) -> RenderFrame {
    RenderFrame {
        epoch: follow.epoch_id,
        width: follow.width,
        height: follow.height,
        rgba: Vec::new(),
        samples: follow.samples,
        target: follow.target,
        denoised: false,
    }
}
