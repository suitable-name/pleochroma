//! Rendering one durable job: the slice loop, its checkpoints and the picture it ends in.
//!
//! A job is traced in slices of a few million pixel-samples, summing the slices (sample
//! ranges are disjoint and additive, so the picture is the same as a one-shot trace of the
//! whole range up to the order the floating-point sums are added in; pinned by
//! `render_tests::slices_at_their_offsets_add_up_to_the_one_shot_trace`). Between slices the loop
//! reports progress and looks at two flags:
//!
//! - `cancel`, raised when the owner cancels the job: the job ends as cancelled;
//! - `stop`, raised when the executor is told to stop (a shutdown, a restart): the loop ends at
//!   once with [`Outcome::Interrupted`] and the sum so far is saved, so the job goes on from
//!   there after the restart instead of from sample 0.
//!
//! Only a save that succeeded counts: after a failed one the sum stays unsaved, the stop
//! boundary writes it once more, and an interrupted job claims no more samples than the last
//! successful save holds (`run::checkpoint_tests`).
//!
//! The sum is also saved every [`SAVE_EVERY_SLICES`] slices, so a crash costs at most that many
//! slices (`render_tests::a_stopped_render_saves_its_sum_and_the_next_run_goes_on_from_it`,
//! `render_tests::the_sum_is_saved_every_few_slices_while_the_render_runs`). The finished sum is tone-mapped and encoded exactly as the desktop's own still export
//! does it (`tonemap_accumulation`, then `encode_png_with_icc` for the job's color space), so a
//! server-rendered job and a local export of the same scene are the same picture.
//!
//! The zones of a job file's color zoning ride beside the scene in the file but are not merged
//! into it: a durable job is refused when its scene has zones (`JobSubmit::check_shape`), and the
//! submission carries none.

use super::store::{Checkpoint, is_later_format};
use crate::{
    assets::{self, AssetCache, Resolved},
    render_core::{self, whitted::TraceOutcome},
};
use glam::Vec3;
use pleochroma::{
    color::ColorSpace,
    optics::raytracer::FrameSolveReport,
    render_setup::encode_png_with_icc,
    renderer::{
        engine::EngineSpec,
        env_map::EnvironmentMap,
        gpu_backend::GpuBackend,
        tonemap::tonemap_accumulation,
        whitted::{approximation_notice, approximations},
    },
};
use pleochroma_net::{SceneState, scene::HdrEnvironment};
use pleochroma_render_jobs::{JobColorSpace, JobKind, RenderJobFile};
use std::{
    collections::BTreeSet,
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Pixel-samples per slice: a few seconds of work on a slow machine.
const SLICE_PIXEL_SAMPLES: u64 = 4_000_000;
/// The most samples per pixel in one slice.
const MAX_SLICE_SAMPLES: u64 = 64;
/// The sum is saved after this many slices (a slice is a few seconds, so a minute or so).
pub(super) const SAVE_EVERY_SLICES: u32 = 8;
/// What a job says whose map is nowhere on the server.
const MAP_GONE: &str =
    "The HDR map this job was lit with is no longer on the server; submit the job again.";

/// The render lane the executor traces on.
#[derive(Clone)]
pub struct RenderLane {
    /// The process's GPU backend (disabled when the server renders on the CPU only).
    pub gpu: Arc<GpuBackend>,
    /// CPU tracer threads (`0` = all cores).
    pub threads: usize,
    /// Small-kernel GPU intent, independent of spectral adapter admission.
    pub prefer_gpu: bool,
}

/// How one job ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Finished: the PNG, and the job note: what a Ray-Traced picture leaves out, or the
    /// pixels that lost light to failed field solves (empty when nothing).
    Done(Vec<u8>, String),
    /// The owner cancelled it.
    Cancelled,
    /// The render ended before the job did; the job waits and is rendered later.
    Interrupted(Interruption),
    /// It failed; the sentence says why.
    Failed(String),
}

/// Why a render ended before its job did, and how many samples a later run can go on from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interruption {
    /// Nothing was traced (the render lane went off): the job keeps what it had.
    NotStarted,
    /// The executor was told to stop and the sum is saved.
    Saved {
        /// Samples per pixel in the checkpoint.
        saved: u32,
    },
    /// The executor was told to stop and the sum could not be saved.
    SaveFailed {
        /// Samples per pixel of the last successful save (or of the loaded checkpoint).
        saved: u32,
    },
    /// There is a checkpoint but it could not be read; it is left as it is.
    Unreadable,
    /// The checkpoint is in a later format; it is left as it is.
    LaterFormat,
}

/// Where a running job's sum is kept between runs.
pub(super) trait Checkpoints {
    /// The saved sum of a `size` picture of `samples_total` samples, if there is a usable one.
    ///
    /// # Errors
    ///
    /// A checkpoint that is there cannot be read.
    fn load(&self, size: (u32, u32), samples_total: u32) -> io::Result<Option<Checkpoint>>;
    /// Saves the sum of the first `done` samples per pixel and `lost`, the pixels that sum is
    /// missing light in (handed back by [`Self::load`]). A failure is the saver's to log:
    /// the job renders on and a later save tries again.
    ///
    /// # Errors
    ///
    /// The sum is not known to be saved.
    fn save(
        &self,
        size: (u32, u32),
        done: u32,
        sum: &[Vec3],
        lost: &BTreeSet<u32>,
    ) -> io::Result<()>;
}

/// What the slice loop asks of and reports to its caller.
pub(super) struct Hooks<'a> {
    /// Raised when the owner cancels the job.
    pub(super) cancel: &'a AtomicBool,
    /// Raised when the executor is told to stop.
    pub(super) stop: &'a AtomicBool,
    /// Told the samples per pixel traced so far after every slice.
    pub(super) progress: &'a dyn Fn(u32),
    /// Where the sum is saved.
    pub(super) checkpoints: &'a dyn Checkpoints,
    /// Slices between two saves.
    pub(super) save_every: u32,
}

/// Samples per pixel traced per slice for a picture of `width` x `height`.
pub(super) fn slice_samples(width: u32, height: u32) -> u32 {
    let pixels = (u64::from(width) * u64::from(height)).max(1);
    u32::try_from((SLICE_PIXEL_SAMPLES / pixels).clamp(1, MAX_SLICE_SAMPLES)).unwrap_or(1)
}

const fn color_space(wire: JobColorSpace) -> ColorSpace {
    match wire {
        JobColorSpace::Srgb => ColorSpace::Srgb,
        JobColorSpace::DisplayP3 => ColorSpace::DisplayP3,
        JobColorSpace::Rec2020 => ColorSpace::Rec2020,
    }
}

/// The decoded map a job's scene names, from the registry or decoded from the asset cache.
pub(super) fn resolve_hdr(
    cache: Option<&AssetCache>,
    environment: &HdrEnvironment,
) -> Result<Arc<EnvironmentMap>, String> {
    let loaded = || cache.and_then(|cache| cache.get(&environment.content_hash));
    match assets::resolve(environment, loaded)? {
        Resolved::Ready(map) => Ok(map),
        Resolved::Missing => Err(MAP_GONE.to_owned()),
    }
}

/// One slice of samples `(first, count)` of `scene`, summed per pixel into `out`; how the
/// trace ended (done, cancelled, or refused with the reason).
///
/// `out` is cleared first: both tracers add into it, and one buffer serves every slice. What
/// the slice loses to failed field solves is added to `lost`.
fn trace_slice(
    scene: &SceneState,
    tray: &assets::Tray,
    lane: &RenderLane,
    range: (u32, u32),
    cancel: &AtomicBool,
    (out, lost): (&mut [Vec3], &mut FrameSolveReport),
) -> TraceOutcome {
    out.fill(Vec3::ZERO);
    if scene.engine.is_ray() {
        return render_core::whitted::trace(
            scene,
            tray.view(),
            range,
            lane.threads,
            lane.prefer_gpu,
            cancel,
            out,
        );
    }
    render_core::trace_samples_with_gpu_into(
        &lane.gpu,
        scene,
        range,
        lane.threads,
        cancel,
        out,
        (tray.view(), lost),
    )
}

/// The scene a job's picture is traced from: the job's scene, posed.
fn scene_of(job: &RenderJobFile) -> SceneState {
    let mut scene = job.scene.clone();
    render_core::pose::apply_pose(&mut scene);
    scene
}

/// Traces the slices of `scene` up to `samples_total` samples per pixel and returns their sum,
/// going on from a checkpoint when there is one.
///
/// `lost` collects the pixels of the sum that are missing light because a field solve failed:
/// those the checkpoint names and those this run traced.
///
/// # Errors
///
/// The outcome the job ends in when the loop does not reach the end: cancelled, interrupted
/// (the sum is saved first, see [`Interruption`]) or failed.
pub(super) fn accumulate(
    scene: &SceneState,
    tray: &assets::Tray,
    lane: &RenderLane,
    samples_total: u32,
    (hooks, lost): (&Hooks<'_>, &mut BTreeSet<u32>),
) -> Result<Vec<Vec3>, Outcome> {
    accumulate_with(
        (scene.width, scene.height),
        samples_total,
        (hooks, lost),
        &mut |range, part, lost| {
            let mut report = FrameSolveReport::default();
            let outcome = trace_slice(scene, tray, lane, range, hooks.cancel, (part, &mut report));
            lost.extend(report.pixels().map(|(pixel, _)| pixel));
            outcome
        },
    )
}

/// The slice of samples `(first, count)` a tracer sums into the buffer it is given; it adds the
/// pixels that slice lost light in to the set.
pub(super) type SliceTracer<'a> =
    dyn FnMut((u32, u32), &mut [Vec3], &mut BTreeSet<u32>) -> TraceOutcome + 'a;

/// [`accumulate`] with the tracer of one slice passed in. One buffer serves every slice: the
/// tracer gets the same `&mut [Vec3]` for each and clears it itself ([`trace_slice`]).
pub(super) fn accumulate_with(
    size: (u32, u32),
    samples_total: u32,
    (hooks, lost): (&Hooks<'_>, &mut BTreeSet<u32>),
    trace: &mut SliceTracer<'_>,
) -> Result<Vec<Vec3>, Outcome> {
    let pixels = size.0 as usize * size.1 as usize;
    let kept = match hooks.checkpoints.load(size, samples_total) {
        Ok(kept) => kept,
        // Rendering from the start would write over samples that may still be good.
        Err(_) if hooks.cancel.load(Ordering::Acquire) => return Err(Outcome::Cancelled),
        Err(error) if is_later_format(&error) => {
            return Err(Outcome::Interrupted(Interruption::LaterFormat));
        }
        Err(_) => return Err(Outcome::Interrupted(Interruption::Unreadable)),
    };
    let (mut done, mut sum) = kept.map_or_else(
        || (0, vec![Vec3::ZERO; pixels]),
        |kept| {
            lost.extend(kept.lost);
            (kept.done, kept.sum)
        },
    );
    let mut part = vec![Vec3::ZERO; pixels];
    let step = slice_samples(size.0, size.1);
    // The samples known to be in the checkpoint; `done` beyond it is unsaved.
    let mut saved = done;
    // Slices since the last save was tried.
    let mut slices = 0_u32;
    while done < samples_total {
        if hooks.cancel.load(Ordering::Acquire) {
            return Err(Outcome::Cancelled);
        }
        if hooks.stop.load(Ordering::Acquire) {
            return Err(stop_here(hooks, size, (done, saved), (&sum, lost)));
        }
        let count = step.min(samples_total - done);
        match trace((done, count), &mut part, lost) {
            TraceOutcome::Done => {}
            TraceOutcome::Cancelled => return Err(Outcome::Cancelled),
            TraceOutcome::Refused(why) => return Err(Outcome::Failed(why)),
        }
        for (total, piece) in sum.iter_mut().zip(&part) {
            *total += *piece;
        }
        done += count;
        slices += 1;
        (hooks.progress)(done);
        if slices >= hooks.save_every && done < samples_total {
            if hooks.checkpoints.save(size, done, &sum, lost).is_ok() {
                saved = done;
            }
            slices = 0;
        }
    }
    Ok(sum)
}

/// How the loop ends on a stop, with `done` samples traced of which `saved` are in the
/// checkpoint: the rest is written once (never in a retry loop, which would hold up the
/// shutdown). A cancel that arrived while it was written still wins.
fn stop_here(
    hooks: &Hooks<'_>,
    size: (u32, u32),
    (done, saved): (u32, u32),
    (sum, lost): (&[Vec3], &BTreeSet<u32>),
) -> Outcome {
    let failed = done > saved && hooks.checkpoints.save(size, done, sum, lost).is_err();
    if hooks.cancel.load(Ordering::Acquire) {
        return Outcome::Cancelled;
    }
    Outcome::Interrupted(if failed {
        Interruption::SaveFailed { saved }
    } else {
        Interruption::Saved { saved: done }
    })
}

/// Renders `job` to a PNG. `cache` is where a map the registry lacks is looked for.
pub(super) fn render_job(
    job: &RenderJobFile,
    lane: &RenderLane,
    cache: Option<&AssetCache>,
    hooks: &Hooks<'_>,
) -> Outcome {
    let JobKind::Still(still) = &job.kind else {
        return Outcome::Failed("This server renders still pictures only.".to_owned());
    };
    // `RenderJobFile::validate` guarantees the job's engine and its scene's engine agree.
    if job.scene.engine.is_ray()
        && let Err(note) = crate::validate::validate_request(&job.scene, 0, still.samples_per_pixel)
    {
        return Outcome::Failed(note);
    }
    // Validated when the job was submitted: the picture is traced from the posed scene.
    let scene = &scene_of(job);
    // Held for the whole render: the tracer finds the decoded map in the registry.
    let _pin = match scene.hdr() {
        None => None,
        Some(environment) => match resolve_hdr(cache, environment) {
            Ok(map) => Some(map),
            Err(note) => return Outcome::Failed(note),
        },
    };
    // The stone shadow and the tray reflection are resolved once and held for every slice: a
    // job is a finished picture. A shadow or mirror that cannot be built fails the job with
    // the reason.
    let tray = match assets::resolve_tray(scene, None, hooks.cancel) {
        Ok(tray) => tray,
        Err(assets::TrayStop::Cancelled) => return Outcome::Cancelled,
        Err(assets::TrayStop::Refused(note)) => return Outcome::Failed(note.to_owned()),
    };
    let mut lost = BTreeSet::new();
    let collect = (hooks, &mut lost);
    let sum = match accumulate(scene, &tray, lane, still.samples_per_pixel, collect) {
        Ok(sum) => sum,
        Err(outcome) => return outcome,
    };
    let (width, height) = (scene.width, scene.height);
    let space = color_space(still.color_space);
    let rgba = tonemap_accumulation(width, height, still.samples_per_pixel, &sum, space);
    match encode_png_with_icc(&rgba, width, height, space) {
        // Only the Ray-Traced engine leaves things out, and only the path tracer solves
        // fields, so at most one of the two notes exists.
        Ok(png) => Outcome::Done(
            png,
            ray_note(job.engine, scene)
                .or_else(|| solve_note(&lost))
                .unwrap_or_default(),
        ),
        Err(error) => Outcome::Failed(format!("The picture could not be encoded: {error}")),
    }
}

/// The job note of a picture that lost light to failed field solves; `None` for a clean one.
fn solve_note(lost: &BTreeSet<u32>) -> Option<String> {
    (!lost.is_empty()).then(|| {
        format!(
            "{} pixel(s) are missing light because a crystal boundary solve failed.",
            lost.len()
        )
    })
}

/// The one-sentence notice of what the Ray-Traced engine leaves out of `scene`; `None` for the
/// Path-Traced engine or when nothing is left out.
///
/// It reads the traced material (the effects applied) and the requested surface scene, as every
/// front end does.
pub fn ray_note(engine: EngineSpec, scene: &SceneState) -> Option<String> {
    if !engine.is_ray() {
        return None;
    }
    let words = scene.effects.surfaces();
    let traced = scene.traced_material();
    approximation_notice(&approximations(
        &traced,
        &scene.effects.surface_scene(&words),
    ))
}

#[cfg(test)]
mod tests;
