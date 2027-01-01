//! The body of a `RemoteOnly` redraw, run on the redraw worker (`redraw_from_epoch` hands it a
//! job). [`draw`] makes the picture, [`show`] puts it on screen on the window thread.
//!
//! The sum covers the finished chunks plus the in-flight one. The job reads it with its matching
//! sample count, then picks a cached denoised frame, a plain tonemap, or starts a fresh denoise.
//! While the epoch has no sample yet, the job's preview is shown instead. It is a no-op while
//! combining (the render thread owns the image then) or when no epoch is live.
//!
//! The sum is copied only when the redraw needs it: to tonemap samples not shown yet, or to
//! start a denoise pass. Otherwise the stored denoised picture, or the stored plain tonemap of
//! the same accepted samples, is shown again without touching the radiance, however long a
//! pass or its guides take. What is read of the scene is the epoch's [`LaneView`].
//!
//! The color is `remote_sum / remote_count`, with the count read under the same locks as the sum
//! (`LiveEpoch::remote_snapshot`). The background denoise gets that same count, so tone mapping
//! and denoising divide by the count matching the radiance.
//!
//! The multi-second denoise pass never runs here: it goes to the `DenoiseWorker`, and its
//! result is swapped in on a later redraw, once `adopt_ready_denoise` finds it valid for the pose
//! on screen. The orchestrator's lock is taken briefly and several times, never held across the
//! tonemap: `handle_remote_update`'s rate-limit check takes the same lock on the connection thread.

use super::{RedrawJob, deliverable, redraw_when_ready};
use crate::{
    bridge::{
        frame_cache::guide_pass::GuideBuffers,
        pixel_buffer::{Pixels, shared_pixels},
        render_thread::{RenderContext, tonemap_running_average},
        sample_cursor::{LiveEpoch, SumsCopy},
    },
    gui::remote::orchestrator::{
        denoise_worker::DenoiseGenerationJob,
        generation::{PictureId, denoise_pass_needed},
        tick::{
            denoise::{cached_denoised_frame, displayable_snapshot, guides_for_pass},
            lane_view::LaneView,
            preview::{preview_may_show, preview_picture},
            state::{DENOISE_RETRY, Orchestrator, PlainFrame, lock},
            ui::Tick,
            update::{is_combining, push_image, remote_frame_generation},
            wording::NOT_DENOISED,
        },
    },
};
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

/// A finished picture on its way from the redraw worker to the window thread.
pub(in crate::gui::remote::orchestrator::tick) struct Drawn {
    epoch: Arc<LiveEpoch>,
    seq: u64,
    pixels: Pixels,
}

/// Runs one redraw job; see the module doc comment.
pub(super) fn run_redraw(job: RedrawJob) {
    let Some(drawn) = draw(&job) else {
        return;
    };
    let RedrawJob {
        ui_weak,
        render_ctx,
        state,
        ..
    } = job;
    let _ = ui_weak.upgrade_in_event_loop(move |ui| {
        let tick = Tick {
            ui: &ui,
            render_ctx: &render_ctx,
            state: &state,
        };
        show(tick, drawn);
    });
}

/// All of the work of a redraw: the picture of the epoch, `None` when there is nothing to show.
pub(in crate::gui::remote::orchestrator::tick) fn draw(job: &RedrawJob) -> Option<Drawn> {
    let state = &job.state;
    if is_combining(&job.render_ctx) {
        return None;
    }
    let (epoch, view) = redraw_epoch(state, (job.width, job.height))?;
    let accepted = epoch.remote_done();
    // No accepted sample yet (a preview, or a stream that traced nothing): the preview, else
    // the viewport stays as it is instead of showing a black frame as finished work.
    let pixels = if preview_may_show(accepted) {
        preview_picture(&epoch, job.preview.as_ref()?)?
    } else {
        sum_picture(job, &epoch, view.as_deref(), accepted)?
    };
    // Stamps this redraw for the Frame/Preview rate limit in `handle_remote_update`.
    lock(state).last_redraw_at = Some(Instant::now());
    Some(Drawn {
        epoch,
        seq: job.seq,
        pixels,
    })
}

/// Shows `drawn` on the window thread, and only while it is still the newest result of the live
/// epoch (`deliverable`).
pub(in crate::gui::remote::orchestrator::tick) fn show(tick: Tick<'_>, drawn: Drawn) {
    let Drawn { epoch, seq, pixels } = drawn;
    if deliverable(tick.state, tick.render_ctx, &epoch, seq) {
        push_image(tick, remote_frame_generation(&epoch), pixels);
    }
}

/// The picture of the epoch's accepted samples: the denoised one when there is one, else the
/// plain tonemap. Starts the denoise pass that is due.
fn sum_picture(
    job: &RedrawJob,
    epoch: &Arc<LiveEpoch>,
    view: Option<&LaneView>,
    accepted: u32,
) -> Option<Pixels> {
    let (state, size) = (&job.state, (job.width, job.height));
    let (cached, guides) = view.map_or((None, None), |view| {
        // The one thing of the scene that can change while the epoch lives.
        let enabled = RenderContext::lock(&job.render_ctx)
            .switches
            .denoise_enabled;
        // Valid for the guide key AND the epoch's scene generation, so a lighting or
        // material change at fixed geometry never reuses the old pixels.
        let picture = view.picture();
        // Brief lock: adopt a finished background denoise and read a valid one.
        let cached = cached_denoised_frame(state, picture, accepted, enabled);
        // The guides of a pass that is due, `None` while none is due or its guides are not
        // ready.
        let guides = due_guides(state, picture, accepted, enabled, job.at)
            .map(|guides| (picture.clone(), guides));
        (cached, guides)
    });
    // What is on screen covers the accepted samples and no pass starts: nothing is copied.
    if guides.is_none()
        && let Some(pixels) = cached
            .clone()
            .or_else(|| plain_frame(state, epoch, accepted))
    {
        return Some(pixels);
    }
    let (buffer, samples_done) = displayable_snapshot(epoch)?;
    let pixels = match cached {
        Some(pixels) => pixels,
        None => plain_picture(state, epoch, size, &buffer, samples_done)?,
    };
    if let Some((picture, guides)) = guides {
        // The completion redraws on the UI thread, so the finished picture appears without a
        // timer or further movement.
        let on_ready = redraw_when_ready(
            job.ui_weak.clone(),
            Arc::clone(&job.render_ctx),
            Arc::clone(state),
            size,
        );
        let last = is_last(samples_done, epoch.target_samples());
        let sum = (buffer, samples_done, last);
        start_denoise_pass(state, on_ready, picture, guides, sum, size, job.at);
    }
    Some(pixels)
}

/// The plain picture of `sum`: the stored one when it shows exactly these samples, else a new
/// one, which is stored.
fn plain_picture(
    state: &Arc<Mutex<Orchestrator>>,
    epoch: &Arc<LiveEpoch>,
    (width, height): (u32, u32),
    sum: &SumsCopy,
    samples: u32,
) -> Option<Pixels> {
    if let Some(pixels) = plain_frame(state, epoch, samples) {
        return Some(pixels);
    }
    // The plain tonemap runs with no lock held.
    let rgba = tonemap_running_average(width, height, samples, sum);
    let pixels = shared_pixels(&rgba, width, height)?;
    lock(state).last_plain = Some(PlainFrame {
        epoch: Arc::downgrade(epoch),
        samples,
        pixels: pixels.clone(),
    });
    Some(pixels)
}

/// The live epoch of a color lane of this size and the lane's view, read together. A
/// final-picture epoch sums no radiance: its image is the remote's display frames, never a
/// tonemap of the (empty) epoch sums.
fn redraw_epoch(
    state: &Arc<Mutex<Orchestrator>>,
    size: (u32, u32),
) -> Option<(Arc<LiveEpoch>, Option<Arc<LaneView>>)> {
    let orch = lock(state);
    let epoch = orch
        .live_lane
        .as_ref()
        .filter(|lane| !lane.is_display_only())
        .map(|lane| Arc::clone(lane.epoch()))?;
    let view = orch.lane_view.clone();
    drop(orch);
    (epoch.dimensions() == size).then_some((epoch, view))
}

/// Whether a new denoise pass is due for `picture` over `samples` accepted samples.
fn pass_due(orch: &Orchestrator, denoise_enabled: bool, picture: &PictureId, samples: u32) -> bool {
    denoise_enabled
        && denoise_pass_needed(
            orch.last_denoised.as_ref(),
            orch.pending_denoise_gen.as_ref(),
            picture,
            samples,
        )
}

/// The guides for the pass that is due over `samples` accepted samples.
///
/// One generation is in flight per picture, due only while the frame shown holds fewer samples
/// than accepted (`denoise_pass_needed`): so the final pass runs after an older one, and an
/// unchanged picture is never denoised again. It needs this pose's guides ready; otherwise a
/// later redraw starts it once they land (the guide prepass requests that redraw). After a
/// refused thread none is due before `denoise_after`, seen from `at`.
fn due_guides(
    state: &Arc<Mutex<Orchestrator>>,
    picture: &PictureId,
    samples: u32,
    denoise_enabled: bool,
    at: Instant,
) -> Option<Arc<GuideBuffers>> {
    let mut orch = lock(state);
    if orch.denoise_after.is_some_and(|after| at < after)
        || !pass_due(&orch, denoise_enabled, picture, samples)
    {
        return None;
    }
    let guides = guides_for_pass(&mut orch, &picture.key);
    drop(orch);
    guides
}

/// The stored plain tonemap of exactly `samples` accepted samples of `epoch`.
fn plain_frame(
    state: &Arc<Mutex<Orchestrator>>,
    epoch: &Arc<LiveEpoch>,
    samples: u32,
) -> Option<Pixels> {
    let orch = lock(state);
    let frame = orch.last_plain.as_ref()?;
    let pixels = (frame.samples == samples
        && std::ptr::eq(frame.epoch.as_ptr(), Arc::as_ptr(epoch)))
    .then(|| frame.pixels.clone());
    drop(orch);
    pixels
}

/// Whether a pass over `samples` of `target` accepted samples is the last one of its picture.
const fn is_last(samples: u32, target: u32) -> bool {
    samples >= target
}

/// Starts the background denoise generation over `sum`.
fn start_denoise_pass(
    state: &Arc<Mutex<Orchestrator>>,
    on_ready: impl FnOnce() + Send + 'static,
    picture: PictureId,
    guides: Arc<GuideBuffers>,
    (buffer, samples_done, last): (SumsCopy, u32, bool),
    (width, height): (u32, u32),
    at: Instant,
) {
    let mut orch = lock(state);
    let job = DenoiseGenerationJob {
        width,
        height,
        samples_done,
        last,
        buffer,
        #[cfg(test)]
        hold: orch.denoise_hold.take(),
        guides,
    };
    match orch.denoise_worker.start(picture, job, on_ready) {
        Ok(pending) => orch.pending_denoise_gen = Some(pending),
        Err(error) => {
            tracing::warn!("the remote picture could not be denoised: {error}");
            orch.denoise_after = Some(at + DENOISE_RETRY);
            orch.note_refused(NOT_DENOISED, &error);
        }
    }
}

#[cfg(test)]
mod tests;
