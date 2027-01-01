//! Final-picture transfer for still and tilt exports: one `FinalImageRequest` per image,
//! answered by the remote with `PROGRESS` heartbeats, one tone-mapped picture and `DONE`.
//!
//! - [`plan_export_transfer`] decides, purely, whether an image uses it at all.
//! - [`run_final_image_request`] dispatches one request and waits for the picture.
//! - [`final_picture_follow_up`] decides, purely, what a non-picture outcome means:
//!   `UNSUPPORTED_REQUEST` falls back to full data and is remembered per remote
//!   ([`remember_final_picture_refused`]); a failure or a refusal falls back to full data under
//!   `Both` (which itself falls back to local) and fails under `RemoteOnly`.
//! - [`picture_with_retries`] sends a failed request of a `RemoteOnly` picture again.

mod attempts;
mod share;

pub(in crate::bridge::export_thread) use attempts::{cancellable_pause, picture_with_retries};

#[cfg(test)]
pub(in crate::bridge::export_thread) use share::share_limit;
pub(in crate::bridge::export_thread) use share::{
    MEASURED_SAMPLES, planned_viewer_share, record_share_arrival, record_split_rates, split_rates,
    wants_measuring,
};

use self::share::SplitRates;
use super::reply_watch::{Overdue, ReplyWatch, is_sign_of_life};
use crate::{
    bridge::{
        export_thread::{params::ComputeTarget, tonemap_png::tonemap_accumulation},
        remote::{
            frame_accumulator::remote_accumulator,
            remote_render::{self, ExportDispatch, RemoteFinalImageRequest, RemoteUpdate},
        },
    },
    settings::{ExportTransfer, WorkerSettings},
};
use glam::Vec3;
use pleochroma::color::ColorSpace;
use pleochroma_net::{
    SceneState,
    client::{Accumulator, PreviewSnapshot},
};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

/// Each final-picture request opens a connection of its own, so no reply of another request can
/// arrive on it, and one fixed id is enough.
const REQUEST_ID: u32 = 1;

/// Which transfer one image actually uses -- [`plan_export_transfer`]'s answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::bridge::export_thread) enum TransferPlan {
    /// One `FinalImageRequest`; the local lanes trace at most a reserved share of it.
    FinalPicture,
    /// The ordinary full-data path (`render_accumulation`).
    FullData,
    /// Full data because this remote already refused a final picture
    /// (`UNSUPPORTED_REQUEST`) earlier -- the caller notes it once.
    FullDataRefusedBefore,
}

/// Whether an image asked for with `requested` actually uses final-picture transfer:
/// only with a configured remote, a compute target that includes remote, and a scene
/// the remote may render at all. A remote that already refused (`refused_before`) is not
/// asked again.
///
/// `scene_refused`: the scene holds something that cannot be sent to any remote computer
/// (an HDR map without a file, oriented inclusions of a custom material). The full-data path
/// then renders here and says so. Whether this coordinator renders HDR maps is checked when
/// the request is sent.
#[must_use]
pub(in crate::bridge::export_thread) const fn plan_export_transfer(
    requested: ExportTransfer,
    compute_target: ComputeTarget,
    remote_configured: bool,
    scene_refused: bool,
    refused_before: bool,
) -> TransferPlan {
    let wanted = matches!(requested, ExportTransfer::FinalPicture)
        && !matches!(compute_target, ComputeTarget::LocalOnly)
        && remote_configured
        && !scene_refused;
    match (wanted, refused_before) {
        (false, _) => TransferPlan::FullData,
        (true, true) => TransferPlan::FullDataRefusedBefore,
        (true, false) => TransferPlan::FinalPicture,
    }
}

/// How one [`run_final_image_request`] ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::bridge::export_thread) enum FinalPictureOutcome {
    /// The decoded picture: exactly `width * height * 4` RGBA8 bytes.
    Completed {
        rgba: Vec<u8>,
        /// Viewer samples the coordinator rendered itself because the [`LocalShare`]
        /// contribution was late or invalid. `0` without a local share. Mirrors
        /// `Stats.reclaimed_samples`.
        reclaimed_samples: u32,
        /// Whether the samples the server traced lost light to failed crystal boundary
        /// solves.
        lost_light: bool,
    },
    /// `cancel` was observed; the remote confirmed (or never answered within
    /// [`CANCEL_WAIT_TIMEOUT`](super::reply_watch::CANCEL_WAIT_TIMEOUT)).
    Cancelled,
    /// The remote answered `UNSUPPORTED_REQUEST` -- a plain worker.
    Unsupported(String),
    /// Anything else went wrong (unreachable, error, silence, a bad picture).
    Failed(String),
    /// The coordinator cannot do this request, now or later.
    Refused(String),
}

/// A failure that asking again cannot change (`refused`) is a refusal.
#[must_use]
fn judged_picture(outcome: FinalPictureOutcome, refused: bool) -> FinalPictureOutcome {
    match outcome {
        FinalPictureOutcome::Failed(message) if refused => FinalPictureOutcome::Refused(message),
        other => other,
    }
}

/// What the caller does after a [`FinalPictureOutcome`] -- [`final_picture_follow_up`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::bridge::export_thread) enum FinalPictureFollowUp {
    /// Write this picture.
    Use(Vec<u8>),
    /// Stop: the user cancelled.
    Cancelled,
    /// Render this image through the full-data path instead, showing `note`; `decline`
    /// says what this means for the next pictures.
    FallBackToFullData { note: String, decline: Decline },
    /// Fail the image: `RemoteOnly` has no other lane to fall back to.
    Fail(String),
}

/// What a picture that did not come says about the next ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::bridge::export_thread) enum Decline {
    /// One request failed; the next picture may ask again.
    Once,
    /// The coordinator refused this scene; no later picture of the sweep asks.
    Sweep,
    /// The coordinator does not support the transfer; no export asks until its settings change.
    Session,
}

/// The fallback rule for a final-picture attempt -- see the module doc comment.
#[must_use]
pub(in crate::bridge::export_thread) fn final_picture_follow_up(
    outcome: FinalPictureOutcome,
    compute_target: ComputeTarget,
) -> FinalPictureFollowUp {
    match outcome {
        FinalPictureOutcome::Completed { rgba, .. } => FinalPictureFollowUp::Use(rgba),
        FinalPictureOutcome::Cancelled => FinalPictureFollowUp::Cancelled,
        FinalPictureOutcome::Unsupported(message) => FinalPictureFollowUp::FallBackToFullData {
            note: format!(
                "The coordinator does not support Final Picture Only ({message}); \
                 using Full Data instead."
            ),
            decline: Decline::Session,
        },
        FinalPictureOutcome::Failed(message) => {
            if matches!(compute_target, ComputeTarget::RemoteOnly) {
                FinalPictureFollowUp::Fail(format!("The final picture failed: {message}"))
            } else {
                full_data_after_failure(&message, Decline::Once)
            }
        }
        FinalPictureOutcome::Refused(message) => {
            if matches!(compute_target, ComputeTarget::RemoteOnly) {
                FinalPictureFollowUp::Fail(format!(
                    "The coordinator cannot render this ({message})."
                ))
            } else {
                full_data_after_failure(&message, Decline::Sweep)
            }
        }
    }
}

/// The fallback of a picture that did not come, while this computer can render it.
fn full_data_after_failure(message: &str, decline: Decline) -> FinalPictureFollowUp {
    FinalPictureFollowUp::FallBackToFullData {
        note: format!("The final picture failed ({message}); continuing with Full Data."),
        decline,
    }
}

/// Certificate directory and address together identify the worker's TLS endpoint.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct WorkerIdentity {
    address: String,
    cert_dir: String,
}

impl From<&WorkerSettings> for WorkerIdentity {
    fn from(worker: &WorkerSettings) -> Self {
        Self {
            address: worker.address.clone(),
            cert_dir: worker.cert_dir.clone(),
        }
    }
}

/// A render's membership in the cache generation recorded before dispatch.
pub(in crate::bridge::export_thread) struct FinalPictureStamp {
    identity: WorkerIdentity,
    generation: u64,
}

impl FinalPictureStamp {
    pub(in crate::bridge::export_thread) fn matches(&self, worker: &WorkerSettings) -> bool {
        self.identity.address == worker.address && self.identity.cert_dir == worker.cert_dir
    }
}

#[derive(Default)]
struct FinalPictureHistory {
    generation: u64,
    refused: bool,
    rates: SplitRates,
}

static FINAL_PICTURE_HISTORY: Mutex<BTreeMap<WorkerIdentity, FinalPictureHistory>> =
    Mutex::new(BTreeMap::new());

pub(in crate::bridge::export_thread) fn stamp_final_picture(
    worker: &WorkerSettings,
) -> FinalPictureStamp {
    let identity = WorkerIdentity::from(worker);
    let generation =
        with_history(|history| history.get(&identity).map_or(0, |entry| entry.generation));
    FinalPictureStamp {
        identity,
        generation,
    }
}

/// Runs `f` on the history under its lock; the guard lives exactly as long as `f`.
fn with_history<R>(f: impl FnOnce(&mut BTreeMap<WorkerIdentity, FinalPictureHistory>) -> R) -> R {
    f(&mut FINAL_PICTURE_HISTORY
        .lock()
        .unwrap_or_else(PoisonError::into_inner))
}

fn update_history(stamp: &FinalPictureStamp, update: impl FnOnce(&mut FinalPictureHistory)) {
    with_history(|history| {
        let entry = history.entry(stamp.identity.clone()).or_default();
        if entry.generation == stamp.generation {
            update(entry);
        }
    });
}

/// Records a refusal only if the endpoint has not been replaced since dispatch.
pub(in crate::bridge::export_thread) fn remember_final_picture_refused(stamp: &FinalPictureStamp) {
    update_history(stamp, |entry| entry.refused = true);
}

#[must_use]
pub(in crate::bridge::export_thread) fn final_picture_refused(stamp: &FinalPictureStamp) -> bool {
    FINAL_PICTURE_HISTORY
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&stamp.identity)
        .is_some_and(|entry| entry.generation == stamp.generation && entry.refused)
}

/// Invalidates both identities at endpoint commit, including a re-save of the same identity.
/// Other endpoints (such as independent export inputs) keep their measurements.
pub fn forget_final_picture_refusals(old: Option<&WorkerSettings>, next: Option<&WorkerSettings>) {
    let old = old.map(WorkerIdentity::from);
    let next = next
        .map(WorkerIdentity::from)
        .filter(|next| old.as_ref() != Some(next));
    with_history(|history| {
        for identity in old.into_iter().chain(next) {
            let entry = history.entry(identity).or_default();
            *entry = FinalPictureHistory {
                generation: entry.generation + 1,
                ..FinalPictureHistory::default()
            };
        }
    });
}

// ---- Viewer contribution: share sizing, rate book, local render handle ----

/// The viewer's own contribution to a final-picture export that reserved a tail for it.
/// Rendered by [`super::super::worker::core::render_local_share`]; built by
/// `worker::final_picture` and consumed in [`run_final_image_request`]'s loop.
pub(in crate::bridge::export_thread) struct LocalShare<'a> {
    /// How many samples the viewer's own render is worth -- `== viewer_samples`.
    pub samples: u32,
    /// The local render loop's own running total (relative to `first_sample`: `0` at
    /// the start, `samples` once finished), read every poll for combined progress.
    pub done: &'a AtomicU32,
    /// Yields the finished radiance sum (and how long it took) once the local render
    /// thread completes normally; never yields at all if it was stopped early.
    pub result: mpsc::Receiver<(Vec<Vec3>, Duration)>,
    /// Set to stop the local render loop early: a user cancel, or the remote's own
    /// `DONE` arriving first (this contribution is no longer needed).
    pub stop: &'a AtomicBool,
}

/// Decodes the accumulator's `FINAL_IMAGE` into RGBA8 of exactly `width x height`.
///
/// # Errors
///
/// A human-readable message when no picture arrived, its size differs from the
/// request, or the payload does not decode (`pleochroma_net::display::decode_rgba8_cow`'s
/// bounded checks).
pub(in crate::bridge::export_thread) fn decode_final_picture(
    accumulator: &Accumulator,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    let picture = accumulator
        .final_image()
        .ok_or_else(|| "the coordinator finished without sending a picture".to_string())?;
    if (picture.width, picture.height) != (width, height) {
        return Err(format!(
            "the coordinator sent a {}x{} picture for a {width}x{height} request",
            picture.width, picture.height
        ));
    }
    pleochroma_net::display::decode_rgba8_cow(picture.encoding, width, height, &picture.bytes)
        .map(std::borrow::Cow::into_owned)
        .map_err(|e| format!("the coordinator's picture did not decode: {e}"))
}

/// Tone-maps a `PREVIEW` snapshot into the sRGB thumbnail shown as
/// [`TracingTick::preview`](crate::bridge::export_thread::TracingTick). Always the
/// `Srgb` path: it is a live on-screen thumbnail, never written to disk.
fn preview_image(snapshot: &PreviewSnapshot) -> SharedPixelBuffer<Rgba8Pixel> {
    let rgba = tonemap_accumulation(
        snapshot.width,
        snapshot.height,
        snapshot.samples_done.max(1),
        &snapshot.buffer,
        ColorSpace::Srgb,
    );
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(snapshot.width, snapshot.height);
    // Zero-copy reinterpret RGBA8 bytes into `Rgba8Pixel` -- same idiom as
    // `export_thread::preview::ThumbSums`.
    let dst = buffer.make_mut_slice();
    let src: &[Rgba8Pixel] = bytemuck::cast_slice(&rgba);
    dst.copy_from_slice(src);
    buffer
}

/// Dispatches one `FinalImageRequest` for `[0, samples)` of `scene` against `worker` and
/// blocks until the picture arrives, the request fails, or `cancel` is observed. On cancel,
/// `CANCEL` is sent and the remote's `DONE { cancelled }` awaited, bounded by
/// [`CANCEL_WAIT_TIMEOUT`](super::reply_watch::CANCEL_WAIT_TIMEOUT).
///
/// `local` is the viewer's concurrent contribution to a reserved tail (see [`LocalShare`]);
/// `None` sends `viewer_samples: 0`. Each poll also uploads `local.result` as soon as it is
/// ready. The upload resets the liveness clock, because the server sends nothing while it
/// reads the upload.
///
/// `on_progress(remote_done, local_done, preview)` fires for each `PROGRESS` (`preview:
/// None`) and each `PREVIEW` (`preview: Some`, see [`preview_image`]). The coordinator
/// always sends one for a `FinalImageRequest`. The two lane totals are reported separately;
/// the caller combines and caps them (`worker::final_picture::report_combined_progress`).
///
/// Liveness is that of the full-data wait ([`ReplyWatch`]): the first event gets the long
/// grace, later waits the heartbeat-derived deadline. Bytes of a picture or an upload that
/// move are a sign of life (`ExportDispatch::last_transfer`), so a slow line is not silence.
pub(in crate::bridge::export_thread) fn run_final_image_request(
    worker: &WorkerSettings,
    scene: SceneState,
    samples: u32,
    color_space: ColorSpace,
    cancel: &AtomicBool,
    local: Option<&LocalShare<'_>>,
    mut on_progress: impl FnMut(u32, u32, Option<SharedPixelBuffer<Rgba8Pixel>>),
) -> FinalPictureOutcome {
    let (width, height) = (scene.width, scene.height);
    let accumulator = match remote_accumulator(width, height) {
        Ok(accumulator) => accumulator,
        // A picture too large to travel stays too large.
        Err(message) => return FinalPictureOutcome::Refused(message),
    };
    let (tx, rx) = mpsc::channel::<RemoteUpdate>();
    let viewer_samples = local.map_or(0, |share| share.samples);
    let dispatch = Arc::new(ExportDispatch::for_final_image());
    let started = Instant::now();
    let handle = remote_render::spawn_final_image_request(
        RemoteFinalImageRequest {
            worker: worker.clone(),
            request_id: REQUEST_ID,
            scene,
            first_sample: 0,
            samples,
            color_space,
            viewer_samples,
        },
        Arc::clone(&accumulator),
        Arc::clone(&dispatch),
        move |update| {
            let _ = tx.send(update);
        },
    );

    let outcome = await_final_reply(
        &FinalReply {
            handle: &handle,
            updates: &rx,
            dispatch: &dispatch,
            accumulator: &accumulator,
            size: (width, height),
            samples,
        },
        started,
        cancel,
        local,
        &mut on_progress,
    );
    stop_local(local);
    dispatch.seal(&accumulator, |_| ());
    let outcome = judged_picture(outcome, dispatch.refused());
    if cancel.load(Ordering::Acquire) {
        FinalPictureOutcome::Cancelled
    } else {
        outcome
    }
}

struct FinalReply<'a> {
    handle: &'a remote_render::RemoteRenderHandle,
    updates: &'a mpsc::Receiver<RemoteUpdate>,
    dispatch: &'a ExportDispatch,
    accumulator: &'a Mutex<Accumulator>,
    size: (u32, u32),
    samples: u32,
}

fn await_final_reply(
    reply: &FinalReply<'_>,
    started: Instant,
    cancel: &AtomicBool,
    local: Option<&LocalShare<'_>>,
    on_progress: &mut impl FnMut(u32, u32, Option<SharedPixelBuffer<Rgba8Pixel>>),
) -> FinalPictureOutcome {
    let (width, height) = reply.size;
    let mut watch = ReplyWatch::new(started);
    let mut uploaded = false;
    loop {
        if cancel.load(Ordering::Relaxed) && watch.cancel_once(Instant::now()) {
            reply.handle.cancel();
            stop_local(local);
        }
        // The coordinator says nothing while it reads the share, so the wait starts again.
        if !watch.cancelled()
            && !uploaded
            && let Some(share) = local
            && let Ok((sum, _elapsed)) = share.result.try_recv()
            && reply.handle.contribute(sum)
        {
            uploaded = true;
            watch.sent_more(Instant::now());
        }
        match reply.updates.recv_timeout(Duration::from_millis(100)) {
            Ok(update) if cancel.load(Ordering::Relaxed) => {
                if matches!(
                    update,
                    RemoteUpdate::Done { .. }
                        | RemoteUpdate::Failed { .. }
                        | RemoteUpdate::Unsupported { .. }
                ) {
                    return FinalPictureOutcome::Cancelled;
                }
            }
            Ok(update) => {
                if is_sign_of_life(&update) {
                    watch.sign_of_life(Instant::now());
                }
                if matches!(
                    update,
                    RemoteUpdate::Done {
                        cancelled: false,
                        ..
                    }
                ) && !verified_final_coverage(reply.accumulator, reply.samples)
                {
                    return FinalPictureOutcome::Failed(
                        "the coordinator's picture does not cover all samples".to_owned(),
                    );
                }
                let local_done = local.map_or(0, |share| share.done.load(Ordering::Relaxed));
                if let Some(outcome) = on_update(
                    update,
                    reply.accumulator,
                    width,
                    height,
                    local_done,
                    on_progress,
                ) {
                    return outcome;
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                return FinalPictureOutcome::Failed(
                    "the connection to the coordinator ended unexpectedly".to_string(),
                );
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        // Asked after the message, so that one of this pass still counts.
        let (sent, moved) = (
            reply.dispatch.dispatched_at(),
            reply.dispatch.last_transfer(),
        );
        if let Some(overdue) = watch.overdue(sent, moved, Instant::now()) {
            return overdue_picture(overdue);
        }
    }
}

/// How a picture ends whose request has passed a deadline.
fn overdue_picture(overdue: Overdue) -> FinalPictureOutcome {
    match overdue {
        Overdue::CancelUnanswered => FinalPictureOutcome::Cancelled,
        Overdue::NotSent(waited) | Overdue::Silent(waited) => {
            FinalPictureOutcome::Failed(format!("the coordinator was silent for {waited:.0?}"))
        }
    }
}

fn verified_final_coverage(accumulator: &Mutex<Accumulator>, samples: u32) -> bool {
    let acc = accumulator.lock().unwrap_or_else(PoisonError::into_inner);
    acc.done_stats()
        .is_some_and(|stats| stats.samples_done == samples)
        && acc
            .final_image()
            .is_some_and(|image| image.samples_done == samples)
}

/// Raises `local.stop` if there is a local share. Every exit of [`run_final_image_request`]
/// calls this, so the local render stops once nobody uses its samples.
fn stop_local(local: Option<&LocalShare<'_>>) {
    if let Some(share) = local {
        share.stop.store(true, Ordering::Relaxed);
    }
}

/// One update of [`run_final_image_request`]'s loop: `Some` ends the request.
fn on_update(
    update: RemoteUpdate,
    accumulator: &Mutex<Accumulator>,
    width: u32,
    height: u32,
    local_done: u32,
    on_progress: &mut impl FnMut(u32, u32, Option<SharedPixelBuffer<Rgba8Pixel>>),
) -> Option<FinalPictureOutcome> {
    match update {
        RemoteUpdate::Progress { samples_done, .. } => {
            on_progress(samples_done, local_done, None);
            None
        }
        // The accumulator already holds the applied snapshot (see `to_remote_update`),
        // so read and tone-map it.
        RemoteUpdate::Preview { .. } => {
            let guard = accumulator.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(snapshot) = guard.last_preview() {
                let samples_done = snapshot.samples_done;
                let image = preview_image(snapshot);
                drop(guard);
                on_progress(samples_done, local_done, Some(image));
            }
            None
        }
        RemoteUpdate::Done {
            cancelled: true, ..
        } => Some(FinalPictureOutcome::Failed(
            "the coordinator cancelled the render without being asked".to_owned(),
        )),
        RemoteUpdate::Done {
            cancelled: false, ..
        } => {
            let guard = accumulator.lock().unwrap_or_else(PoisonError::into_inner);
            // Viewer samples the coordinator rendered itself; `0` if none were reclaimed.
            let reclaimed_samples = guard
                .done_stats()
                .map_or(0, |stats| stats.reclaimed_samples);
            let lost_light = !guard.lost_light().is_none();
            let decoded = decode_final_picture(&guard, width, height);
            drop(guard);
            Some(match decoded {
                Ok(rgba) => FinalPictureOutcome::Completed {
                    rgba,
                    reclaimed_samples,
                    lost_light,
                },
                Err(message) => FinalPictureOutcome::Failed(message),
            })
        }
        RemoteUpdate::Unsupported { message, .. } => {
            Some(FinalPictureOutcome::Unsupported(message))
        }
        RemoteUpdate::Failed { message, .. } => Some(FinalPictureOutcome::Failed(message)),
        // The picture itself is read on `Done`; nothing else answers this request.
        RemoteUpdate::Connected { .. }
        | RemoteUpdate::FinalImage { .. }
        | RemoteUpdate::Frame { .. }
        // Alive, no samples yet; the watch has counted it already.
        | RemoteUpdate::Preparing { .. }
        | RemoteUpdate::DisplayFrame { .. }
        | RemoteUpdate::CapabilityChanged { .. } => None,
    }
}

#[cfg(test)]
mod tests;
