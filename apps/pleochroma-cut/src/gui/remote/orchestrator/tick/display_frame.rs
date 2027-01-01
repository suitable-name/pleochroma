//! The final-picture live transfer's frame to image path: a short snapshot of the accumulator's
//! latest display frame, then the decode with no lock held.
//!
//! A `DisplayFrame` event only submits a [`DisplayJob`] to a `LatestWorker`: the PNG decode of a
//! full frame, up to 30 times a second, runs there and not on the UI thread, a burst replaces the
//! waiting job, and a result is shown only while it is the newest one of the live epoch
//! (`redraw::deliverable`). The epoch's `DONE` submits one more job whose verdict the lane waits
//! for ([`land_picture`]).

use super::{
    redraw::deliverable,
    settle::WayBack,
    state::{Orchestrator, lock},
    ui::Tick,
    update::{on_chunk_done, on_chunk_failed, push_image, remote_frame_generation},
    wording::NOT_DRAWN,
};
use crate::{
    bridge::{
        pixel_buffer::{Pixels, shared_pixels},
        remote::remote_render::{Down, FailureCause},
        sample_cursor::LiveEpoch,
    },
    gui::latest_worker::{LatestWorker, Refused, Turn},
};
use pleochroma_net::{client::Accumulator, messages::DisplayEncoding};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Instant,
};

/// The encoded latest display frame, copied out of the accumulator.
pub(super) struct DisplayFrameCopy {
    encoding: DisplayEncoding,
    bytes: Vec<u8>,
}

/// A short immutable snapshot of the accumulator's latest display frame: only the encoded bytes
/// are copied, so the accumulator lock is held for a memcpy and never for the decode, and the
/// connection thread applying the next frame is not blocked by it. `Ok(None)` before the first
/// frame.
///
/// # Errors
///
/// A message when the frame's size is not the epoch's `width x height`.
pub(super) fn display_frame_copy(
    accumulator: &Accumulator,
    width: u32,
    height: u32,
) -> Result<Option<DisplayFrameCopy>, String> {
    let Some(frame) = accumulator.last_display_frame() else {
        return Ok(None);
    };
    if (frame.width, frame.height) != (width, height) {
        return Err(format!(
            "a {}x{} display frame for a {width}x{height} view",
            frame.width, frame.height
        ));
    }
    Ok(Some(DisplayFrameCopy {
        encoding: frame.encoding,
        bytes: frame.bytes.clone(),
    }))
}

/// Decodes a copied frame with no lock held (`decode_rgba8_cow`'s bounded checks).
///
/// # Errors
///
/// A message when the frame does not decode.
pub(super) fn decode_display_frame(
    copy: &DisplayFrameCopy,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    pleochroma_net::display::decode_rgba8_cow(copy.encoding, width, height, &copy.bytes)
        .map(std::borrow::Cow::into_owned)
        .map_err(|e| e.to_string())
}

/// The decoded RGBA8 of the chunk accumulator's latest display frame: the copy under a short
/// lock, then the decode with none. `Ok(None)` before the first frame.
///
/// # Errors
///
/// A message when the frame's size is not the epoch's `width x height` or it does not decode.
pub(super) fn decode_latest_display_frame(
    accumulator: &Mutex<Accumulator>,
    width: u32,
    height: u32,
) -> Result<Option<Vec<u8>>, String> {
    let copy = display_frame_copy(
        &accumulator.lock().unwrap_or_else(PoisonError::into_inner),
        width,
        height,
    )?;
    copy.map(|copy| decode_display_frame(&copy, width, height))
        .transpose()
}

/// What a decode job found as its picture.
#[derive(Debug)]
pub(super) enum DisplayDone {
    /// A valid decoded picture.
    Shown(Pixels),
    /// No valid picture (none arrived, a mis-sized or a corrupt one, or the decoder failed),
    /// with the reason. For the last picture the chunk counts as a failed attempt.
    Failed(String),
}

/// The verdict on the result of [`decode_latest_display_frame`]: a sample count the remote
/// reported is not a picture, so only a decoded frame of `width` x `height` is a success.
#[must_use]
pub(super) fn display_done_outcome(
    decoded: Result<Option<Vec<u8>>, String>,
    width: u32,
    height: u32,
) -> DisplayDone {
    match decoded {
        Ok(Some(rgba)) => shared_pixels(&rgba, width, height).map_or_else(
            || DisplayDone::Failed("the picture has the wrong length".to_owned()),
            DisplayDone::Shown,
        ),
        Ok(None) => DisplayDone::Failed("no display frame arrived".to_owned()),
        Err(message) => DisplayDone::Failed(message),
    }
}

/// One display frame to decode and show, with everything the worker needs.
pub(super) struct DisplayJob {
    back: WayBack,
    accumulator: Arc<Mutex<Accumulator>>,
    /// The epoch the frame belongs to, taken at submission.
    epoch: Arc<LiveEpoch>,
    width: u32,
    height: u32,
    /// The submission number shared with the redraw jobs ([`Orchestrator::redraw_seq`]).
    pub(super) seq: u64,
    /// The request whose `DONE` waits for this picture's verdict.
    pub(super) last: Option<u32>,
}

impl DisplayJob {
    /// A job of 4 x 4 pixels with nothing to decode and no window to answer.
    #[cfg(test)]
    pub(super) fn idle(
        render_ctx: &Arc<Mutex<crate::bridge::render_thread::RenderContext>>,
        state: &Arc<Mutex<Orchestrator>>,
        seq: u64,
    ) -> Self {
        Self {
            back: WayBack {
                ui: slint::Weak::default(),
                render_ctx: Arc::clone(render_ctx),
                state: Arc::clone(state),
            },
            accumulator: Arc::new(Mutex::new(Accumulator::new(4, 4))),
            epoch: Arc::new(LiveEpoch::new(4, 4, 8)),
            width: 4,
            height: 4,
            seq,
            last: None,
        }
    }

    /// What comes back to the window thread once the job's picture is `outcome`.
    pub(super) fn into_decoded(self, outcome: DisplayDone) -> Decoded {
        Decoded {
            epoch: self.epoch,
            seq: self.seq,
            last: self.last,
            outcome,
        }
    }
}

/// A decoded picture, or why there is none, on its way to the window thread.
pub(super) struct Decoded {
    pub(super) epoch: Arc<LiveEpoch>,
    pub(super) seq: u64,
    pub(super) last: Option<u32>,
    pub(super) outcome: DisplayDone,
}

/// Hands the chunk's latest display frame to the display worker: a burst of `DisplayFrame`
/// events leaves one job waiting, and the UI thread never decodes. `last` is the request whose
/// `DONE` waits for the verdict. Does nothing without a lane.
pub(super) fn submit_display_frame(
    tick: Tick<'_>,
    accumulator: &Arc<Mutex<Accumulator>>,
    (width, height): (u32, u32),
    last: Option<u32>,
) {
    let job = {
        let mut orch = lock(tick.state);
        let Some(epoch) = orch.live_lane.as_ref().map(|lane| Arc::clone(lane.epoch())) else {
            return;
        };
        orch.redraw_seq += 1;
        // This job replaces one that was refused a thread.
        orch.owed_decode = None;
        DisplayJob {
            back: WayBack {
                ui: tick.ui.handle(),
                render_ctx: Arc::clone(tick.render_ctx),
                state: Arc::clone(tick.state),
            },
            accumulator: Arc::clone(accumulator),
            epoch,
            width,
            height,
            seq: orch.redraw_seq,
            last,
        }
    };
    hand_decode(tick, job);
}

/// Hands `job` to its door. A refused job is kept for the next tick and the refusal noted.
pub(super) fn hand_decode(tick: Tick<'_>, job: DisplayJob) {
    if let Err(refused) = tick.ui.decode(tick, job) {
        tracing::warn!(
            error = %refused.error,
            "Could not start the thread that decodes the coordinator's picture."
        );
        let mut orch = lock(tick.state);
        orch.note_refused(NOT_DRAWN, &refused.error);
        orch.owed_decode = Some(*refused.request);
    }
}

/// What a panic in the decoder still answers.
#[derive(Clone)]
struct DisplayKey {
    back: WayBack,
    epoch: Arc<LiveEpoch>,
    seq: u64,
    last: Option<u32>,
}

/// The worker that decodes display frames, the newest job first. Its thread starts with the
/// first job, and a job whose decoder panics is answered as failed.
pub(super) fn display_worker() -> LatestWorker<DisplayJob> {
    LatestWorker::new(
        "remote-display",
        |job: &DisplayJob| DisplayKey {
            back: job.back.clone(),
            epoch: Arc::clone(&job.epoch),
            seq: job.seq,
            last: job.last,
        },
        |job: DisplayJob, _turn: &Turn| run_display_job(job),
        |key: DisplayKey, text: &str| {
            post(
                &key.back,
                Decoded {
                    epoch: key.epoch,
                    seq: key.seq,
                    last: key.last,
                    outcome: DisplayDone::Failed(text.to_owned()),
                },
            );
        },
    )
}

/// Hands `job` to the display worker, never running it on the calling thread.
///
/// # Errors
///
/// The job back when the operating system refused the worker thread.
pub(super) fn submit_decode(
    state: &Arc<Mutex<Orchestrator>>,
    job: DisplayJob,
) -> Result<(), Refused<DisplayJob>> {
    let replaced = lock(state).display_worker.submit(job)?;
    // Dropped after the lock: an old job holds the state.
    drop(replaced);
    Ok(())
}

/// The work of a decode job.
#[must_use]
pub(super) fn decode(job: &DisplayJob) -> DisplayDone {
    let decoded = decode_latest_display_frame(&job.accumulator, job.width, job.height);
    display_done_outcome(decoded, job.width, job.height)
}

/// Decodes the job's frame and posts the result to the window thread.
fn run_display_job(job: DisplayJob) {
    let outcome = decode(&job);
    let back = job.back.clone();
    post(&back, job.into_decoded(outcome));
}

/// Lands `decoded` on the window thread.
fn post(back: &WayBack, decoded: Decoded) {
    let render_ctx = Arc::clone(&back.render_ctx);
    let state = Arc::clone(&back.state);
    // A window that is gone takes no picture.
    let _posted = back.ui.upgrade_in_event_loop(move |ui| {
        let tick = Tick {
            ui: &ui,
            render_ctx: &render_ctx,
            state: &state,
        };
        land_picture(tick, decoded, Instant::now());
    });
}

/// The window half of a decode job: shows a valid picture while it is deliverable. The last
/// picture of a chunk also ends it, well or as a failed attempt; nothing happens to a lane that
/// no longer has that chunk.
pub(super) fn land_picture(tick: Tick<'_>, picture: Decoded, now: Instant) {
    let Decoded {
        epoch,
        seq,
        last,
        outcome,
    } = picture;
    let valid = match outcome {
        DisplayDone::Shown(pixels) => {
            if deliverable(tick.state, tick.render_ctx, &epoch, seq) {
                lock(tick.state).last_redraw_at = Some(now);
                push_image(tick, remote_frame_generation(&epoch), pixels);
            }
            true
        }
        DisplayDone::Failed(message) => {
            tracing::warn!("a remote display frame could not be shown: {message}");
            false
        }
    };
    let Some(request_id) = last else {
        return;
    };
    let same_lane = lock(tick.state)
        .live_lane
        .as_ref()
        .is_some_and(|lane| Arc::ptr_eq(lane.epoch(), &epoch));
    if !same_lane {
        return;
    }
    if valid {
        on_chunk_done(tick, request_id, now);
    } else {
        on_chunk_failed(
            tick,
            request_id,
            FailureCause::Down(Down::Request),
            "the remote finished without a valid picture",
            now,
        );
    }
}

/// The decoded RGBA8 of `accumulator`'s latest display frame, `None` before the first one
/// arrived: the copy and the decode in one step, for the tests of the whole path.
///
/// # Errors
///
/// A message when the frame's size is not the epoch's `width x height` or it does not decode.
#[cfg(test)]
pub(super) fn display_frame_rgba(
    accumulator: &Accumulator,
    width: u32,
    height: u32,
) -> Result<Option<Vec<u8>>, String> {
    display_frame_copy(accumulator, width, height)?
        .map(|copy| decode_display_frame(&copy, width, height))
        .transpose()
}
