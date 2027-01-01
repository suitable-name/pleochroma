//! The remote lane of the catalogue previews: the scene a worker traces for a view, the single
//! dispatch with its deadlines and the batch item.
//!
//! A child of `preview_render.rs`, so that both files stay within 800 lines.

use super::{PREVIEW_YAW, PreviewJob, PreviewView, pose_scene_of, studio_scene};
use crate::{
    bridge::{
        export_thread::{SceneSnapshot, scene_state_for_job},
        preview_wait::{
            PREVIEW_CANCEL_ACK_WAIT, PREVIEW_PROGRESS_STALL, PREVIEW_REMOTE_MAX_WALL,
            ProgressWatch, RemoteShortfall,
        },
        remote::{
            RemoteRefusal,
            frame_accumulator::remote_accumulator,
            inclusions_refusal, remote_can_render,
            remote_render::{self, RemoteRenderRequest, RemoteUpdate},
        },
    },
    settings::WorkerSettings,
};
use pleochroma::optics::raytracer::FrameSolveReport;
use pleochroma_net::{SceneState, scene::material_inclusions::MaterialInclusions};
use image::ImageDecoder;
use std::{
    io::Cursor,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

/// The request id of every preview remote dispatch. Each dispatch opens its own one-shot
/// connection ([`remote_render::spawn_remote_render`]), so no request is pipelined behind
/// another on the same socket.
const PREVIEW_REQUEST_ID: u32 = 1;

/// How long the wait sleeps on the update channel before it looks at the cancel and the
/// deadlines again.
const POLL: Duration = Duration::from_millis(100);

/// The limits of the wait for one remote preview.
struct WaitLimits {
    stall: Duration,
    wall: Duration,
    cancel_answer: Duration,
}

impl WaitLimits {
    /// The limits of a catalogue preview.
    const PREVIEW: Self = Self {
        stall: PREVIEW_PROGRESS_STALL,
        wall: PREVIEW_REMOTE_MAX_WALL,
        cancel_answer: PREVIEW_CANCEL_ACK_WAIT,
    };
}

/// What the wait works with; a test plays its own.
struct RemoteWait<'a> {
    /// The next update, waiting at most the given time for it.
    next: &'a mut dyn FnMut(Duration) -> Result<RemoteUpdate, RecvTimeoutError>,
    /// The clock.
    now: &'a dyn Fn() -> Instant,
    /// Sends the `CANCEL`.
    cancel_remote: &'a dyn Fn(),
    limits: WaitLimits,
}

/// The remote counterpart of [`super::render_view`]: dispatches `job`'s view as one
/// `RenderRequest` covering the whole `job.spp` budget in a single request (a preview
/// is small enough to never need an export's batched-request chunking) against
/// `worker`, blocking until it finishes, fails, or `cancel` is observed.
///
/// Returns an error on any kind of shortfall -- connection failure, worker rejection,
/// cancellation, a missed progress/wall deadline, or fewer samples than asked for -- so
/// `gui::batch::preview`'s remote lane can decide what's next: under
/// `LiveComputeTarget::Both` it requeues the item for a guaranteed local retry via
/// [`super::render_view`]; under `RemoteOnly` the failure is final and surfaced. A partial remote
/// result is discarded and the whole image retraced locally: a preview is cheap to redo,
/// unlike an export, which keeps the worker's partial samples.
///
/// Beside the PNG comes what the worker's samples lost to failed crystal boundary solves.
///
/// Every shortfall comes back as a [`RemoteShortfall`] naming the reason. Deadlines: the wait
/// gives up (after sending a `CANCEL` and allowing [`PREVIEW_CANCEL_ACK_WAIT`] for its
/// acknowledgement) when the reported `samples_done` has not advanced for
/// [`PREVIEW_PROGRESS_STALL`], or the request has run past
/// [`PREVIEW_REMOTE_MAX_WALL`].
///
/// Deadlines are needed because the transport's own liveness rule is silence-based and a
/// coordinator heartbeats every couple of seconds whether or not its tracer advances: a
/// wedged remote would otherwise park the batch's remote lane on one item forever, and a
/// Cancel could never complete either.
///
/// # Errors
///
/// A [`RemoteShortfall`] naming why no image was produced: a refused, failed or
/// unsupported request, a cancel, a missed deadline, a disconnected update channel, a
/// short sample count, or a PNG encode failure.
pub fn render_view_remote_checked(
    job: &PreviewJob<'_>,
    view: PreviewView,
    worker: &WorkerSettings,
    cancel: &AtomicBool,
) -> Result<(Vec<u8>, FrameSolveReport), RemoteShortfall> {
    let scene = checked_remote_scene(job, view).map_err(RemoteShortfall::Refused)?;
    let accumulator = remote_accumulator(job.size, job.size).map_err(RemoteShortfall::Failed)?;
    let (tx, rx) = mpsc::channel::<RemoteUpdate>();
    let handle = remote_render::spawn_remote_render(
        RemoteRenderRequest {
            worker: worker.clone(),
            request_id: PREVIEW_REQUEST_ID,
            scene: Arc::new(scene),
            first_sample: 0,
            samples: job.spp,
            width: job.size,
            height: job.size,
            intent: pleochroma_net::messages::RequestIntent::Batch,
            display_only: false,
        },
        Arc::clone(&accumulator),
        move |update| {
            let _ = tx.send(update);
        },
    );

    let mut wait = RemoteWait {
        next: &mut |timeout| rx.recv_timeout(timeout),
        now: &Instant::now,
        cancel_remote: &|| handle.cancel(),
        limits: WaitLimits::PREVIEW,
    };
    wait_for_remote(&mut wait, cancel)?;

    let acc = accumulator
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let done = acc.samples_done();
    if done < job.spp {
        return Err(RemoteShortfall::ShortSamples {
            done,
            wanted: job.spp,
        });
    }
    let png =
        pleochroma::render_setup::encode_preview_png(job.size, job.size, acc.buffer(), job.spp);
    let mut lost = FrameSolveReport::default();
    acc.lost_light().add_to(&mut lost);
    drop(acc);
    png.map(|png| (png, lost))
        .ok_or_else(|| RemoteShortfall::Failed("could not encode the preview PNG".to_owned()))
}

/// The scene of `job`'s `view` as a worker is to draw it, before it is put into wire form:
/// the same lighting, camera and backdrop [`super::render_view`] uses locally.
pub(super) fn remote_snapshot(job: &PreviewJob<'_>, view: PreviewView) -> SceneSnapshot {
    let pose = (PREVIEW_YAW, view.pitch(), job.distance, 0.0);
    let mut scene = studio_scene(&pose_scene_of(job), pose, job.max_bounces, job.optics);
    scene.engine = job.engine;
    // The material's own inclusions are not in its serde bytes; they ride in the record, as
    // `scene_snapshot` sends them. The Ray-Traced engine draws the ground facets of the record
    // and leaves out the inclusions.
    if !job.engine.is_ray() {
        scene.effects.material_inclusions = MaterialInclusions::of_material(job.material);
    }
    scene
}

/// Whether a worker draws `state`, the wire form of `snapshot`, exactly as this computer does.
///
/// # Errors
///
/// The [`RemoteRefusal`] of the light, or of inclusions the wire cannot carry.
pub(super) fn picture_refusal(
    snapshot: &SceneSnapshot,
    state: &SceneState,
) -> Result<(), RemoteRefusal> {
    // Previews are lit by the studio rig, so the first rule never refuses one; it is asked of
    // the scene itself, so a preview with a map could not mix two lightings in one batch.
    remote_can_render(snapshot.env_map.as_ref(), false)?;
    inclusions_refusal(snapshot.engine.is_ray(), &state.material, &state.effects)
}

/// The scene a worker may draw for `job`'s `view`, after every rule that keeps a picture
/// local.
fn checked_remote_scene(
    job: &PreviewJob<'_>,
    view: PreviewView,
) -> Result<SceneState, RemoteRefusal> {
    let snapshot = remote_snapshot(job, view);
    let state = scene_state_for_job(&snapshot, job.size, job.size);
    picture_refusal(&snapshot, &state)?;
    Ok(state)
}

/// One picture of a `BatchRenderRequest`: `job`'s `view` over the whole
/// `job.spp` budget, answered by the worker with a finished PNG. `item_id` is the item's
/// index within its batch.
///
/// # Errors
///
/// [`RemoteShortfall::Refused`] for a stone whose inclusions the wire cannot carry.
pub fn remote_batch_item(
    item_id: u32,
    job: &PreviewJob<'_>,
    view: PreviewView,
) -> Result<pleochroma_net::messages::BatchItem, RemoteShortfall> {
    let scene = checked_remote_scene(job, view).map_err(RemoteShortfall::Refused)?;
    Ok(pleochroma_net::messages::BatchItem {
        item_id,
        scene,
        first_sample: 0,
        samples: job.spp,
        width: job.size,
        height: job.size,
    })
}

/// `png` when it is a readable PNG picture of `size` x `size` pixels.
///
/// # Errors
/// A sentence saying what is wrong: empty, too long, not a PNG, another size, damaged.
pub fn checked_preview_png(png: Vec<u8>, size: u32) -> Result<Vec<u8>, String> {
    if png.is_empty() {
        return Err("it is empty".to_owned());
    }
    // Twice what an uncompressed RGBA picture of this size needs, and room for the chunks.
    let limit = u64::from(size)
        .saturating_mul(u64::from(size))
        .saturating_mul(8)
        .saturating_add(65_536);
    let len = png.len();
    if u64::try_from(len).unwrap_or(u64::MAX) > limit {
        return Err(format!(
            "it has {len} bytes, too many for a picture of {size} x {size} pixels"
        ));
    }
    let decoder = image::ImageReader::with_format(Cursor::new(&png), image::ImageFormat::Png)
        .into_decoder()
        .map_err(|error| format!("it is not a PNG picture: {error}"))?;
    // Asked before anything is unpacked.
    let (width, height) = decoder.dimensions();
    if (width, height) != (size, size) {
        return Err(format!(
            "it has {width} x {height} pixels, not {size} x {size}"
        ));
    }
    image::DynamicImage::from_decoder(decoder)
        .map_err(|error| format!("it is damaged: {error}"))?;
    Ok(png)
}

/// What one [`RemoteUpdate`] means for the wait in [`wait_for_remote`].
pub(super) enum Step {
    /// The request ended: `Ok` for a completed `Done`, `Err` for everything else terminal.
    Terminal(Result<(), RemoteShortfall>),
    /// A report of samples and image rows to feed the [`ProgressWatch`].
    Progress { samples: u32, rows: u64 },
    /// The remote is building its shader cache; the [`ProgressWatch`] decides whether that
    /// still buys time.
    Preparing,
    /// Nothing the wait acts on (connection notices, preview frames, capability news).
    Ignore,
}

/// Sorts one update into a [`Step`]. Only `Progress` and `Frame` carry a `samples_done`
/// worth watching: a `DisplayFrame` repeats a count the preceding `Frame` already
/// reported, and a `Preview` carries none. A `Frame` has no row count: it gives 0 rows,
/// which never counts as growth.
pub(super) fn classify(update: RemoteUpdate) -> Step {
    match update {
        RemoteUpdate::Done {
            cancelled: true, ..
        } => Step::Terminal(Err(RemoteShortfall::Cancelled)),
        RemoteUpdate::Done {
            cancelled: false, ..
        } => Step::Terminal(Ok(())),
        RemoteUpdate::Failed { message, .. } => {
            Step::Terminal(Err(RemoteShortfall::Failed(message)))
        }
        RemoteUpdate::Unsupported { message, .. } => {
            Step::Terminal(Err(RemoteShortfall::Unsupported(message)))
        }
        RemoteUpdate::Progress {
            samples_done,
            rows_done,
            ..
        } => Step::Progress {
            samples: samples_done,
            rows: rows_done,
        },
        RemoteUpdate::Frame { samples_done, .. } => Step::Progress {
            samples: samples_done,
            rows: 0,
        },
        RemoteUpdate::Preparing { .. } => Step::Preparing,
        RemoteUpdate::Connected { .. }
        | RemoteUpdate::Preview { .. }
        | RemoteUpdate::DisplayFrame { .. }
        | RemoteUpdate::FinalImage { .. }
        | RemoteUpdate::CapabilityChanged { .. } => Step::Ignore,
    }
}

/// Blocks until the remote request reaches a terminal update, forwarding `cancel` as a
/// `CANCEL` and enforcing the progress-stall and wall-clock deadlines. On a deadline the
/// request is cancelled and given [`PREVIEW_CANCEL_ACK_WAIT`] to acknowledge before the
/// shortfall is returned; a batch Cancel gets the same bound, so a wedged remote cannot
/// keep Cancel from completing.
fn wait_for_remote(
    wait: &mut RemoteWait<'_>,
    cancel: &AtomicBool,
) -> Result<(), RemoteShortfall> {
    let mut watch = ProgressWatch::new((wait.now)());
    let mut cancelled_at: Option<Instant> = None;
    loop {
        if cancelled_at.is_none() && cancel.load(Ordering::Relaxed) {
            (wait.cancel_remote)();
            cancelled_at = Some((wait.now)());
        }
        match (wait.next)(POLL) {
            Ok(update) => match classify(update) {
                Step::Terminal(outcome) => return outcome,
                Step::Progress { samples, rows } => watch.observe(samples, rows, (wait.now)()),
                Step::Preparing => watch.preparing((wait.now)()),
                Step::Ignore => {}
            },
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(RemoteShortfall::Disconnected),
        }
        let now = (wait.now)();
        if cancelled_at.is_some_and(|at| now.duration_since(at) > wait.limits.cancel_answer) {
            return Err(RemoteShortfall::Cancelled);
        }
        if let Some(shortfall) = watch.verdict(now, wait.limits.stall, wait.limits.wall) {
            (wait.cancel_remote)();
            await_cancel_ack(wait);
            return Err(shortfall);
        }
    }
}

/// Waits at most [`PREVIEW_CANCEL_ACK_WAIT`] for any terminal update after a `CANCEL`
/// was sent, discarding it -- the caller already knows why it gave up. Returns early when
/// the update channel closes, which means the one-shot thread has ended too.
fn await_cancel_ack(wait: &mut RemoteWait<'_>) {
    let deadline = (wait.now)() + wait.limits.cancel_answer;
    loop {
        let remaining = deadline.saturating_duration_since((wait.now)());
        if remaining.is_zero() {
            return;
        }
        match (wait.next)(remaining) {
            Ok(update) => {
                if matches!(classify(update), Step::Terminal(_)) {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests;
