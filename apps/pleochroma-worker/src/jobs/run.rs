//! The job executor: one thread renders the queued durable jobs one at a time on this
//! server's own render lane (`serve --render`).
//!
//! The picture itself is `render` (the slice loop and its checkpoints); this module is the
//! loop around it: claim a job while the render lane is on, render it, record how it ended.
//!
//! The executor never trusts the world to have stayed as the submission left it: the job
//! file is re-read and re-validated, and the job's HDR map is the one the job itself owns (see
//! the store's module docs); a map that is nowhere any more fails the job with a sentence
//! instead of lighting it with the studio rig.
//!
//! # The lane
//!
//! A job is claimed only while the render lane is on, and that is asked under the store's lock
//! ([`JobStore::claim_next_while`]), so no job starts after the lane was switched off and the
//! switch-off has returned (`run_tests::no_job_is_claimed_while_the_lane_is_off`). A job claimed
//! in the instant before is put back in the queue, not rendered
//! (`run_tests::a_job_claimed_just_before_the_lane_went_off_is_requeued_not_rendered`).
//!
//! # A stop ends a slice, not a job
//!
//! When the executor is told to stop (a shutdown) the job in hand ends at its next slice
//! boundary: its sum so far is saved and it goes back to the queue ([`Outcome::Interrupted`]),
//! so the next start goes on from there instead of from sample 0
//! (`run_tests::a_stop_puts_the_running_job_back_in_the_queue_with_its_progress`).
//!
//! # A panic ends a job, not the executor
//!
//! Everything a job does on the executor thread -- reading the job file, building the stone
//! and the tray from the peer's planes, tracing, encoding, writing the result and telling the
//! observer -- runs under one `catch_unwind` per job. A panic fails that job with a plain
//! sentence, is logged, and the loop goes on with the next job; the job never stays `Running`
//! (`run_tests::a_panicking_render_fails_that_job_and_the_executor_goes_on`).

use super::{
    render::{
        Checkpoints, Hooks, Interruption, Outcome, RenderLane, SAVE_EVERY_SLICES, render_job,
        resolve_hdr,
    },
    store::{Checkpoint, JobStore, RenderIdentity, unix_now},
};
use crate::assets::{self, AssetCache};
use glam::Vec3;
use pleochroma::renderer::env_map::EnvironmentMap;
use pleochroma_net::messages::{JobId, JobPhase, content_hash, job_id_hex};
use pleochroma_render_jobs::{RenderJobFile, codec::ReadNotes};
use std::{
    collections::BTreeSet,
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// How long the executor waits for work before it does its housekeeping, and how often it
/// looks again at a render lane that is off.
const TICK: Duration = Duration::from_secs(1);
/// How often a stopping executor tries to save an ending whose write failed.
const SHUTDOWN_ATTEMPTS: u32 = 3;
/// What a job that panicked says.
const PANIC_NOTE: &str = "The server hit an internal error while rendering this job, so the job stopped. Submit it again.";

/// The decoded map of job `id`'s scene, held by the caller for the whole render (the tracer
/// finds it in the registry), or `None` for a scene without an HDR map.
///
/// The job's own copy of the map comes first (see the store's module docs): the asset cache
/// may have evicted its copy while the job waited. A job stored before jobs kept their maps
/// has no copy and falls back to the cache.
fn pin_hdr(
    store: &JobStore,
    cache: Option<&AssetCache>,
    id: &JobId,
    job: &RenderJobFile,
) -> Result<Option<Arc<EnvironmentMap>>, String> {
    let Some(environment) = job.scene.hdr() else {
        return Ok(None);
    };
    match assets::resolve(environment, || {
        let bytes = store.load_asset(id)?;
        (content_hash(&bytes) == environment.content_hash).then_some(bytes)
    }) {
        Ok(assets::Resolved::Ready(map)) => return Ok(Some(map)),
        Ok(assets::Resolved::Missing) => {}
        Err(note) => return Err(note),
    }
    // Missing: no copy of its own, or one whose bytes are not the scene's hash.
    if store.load_asset(id).is_some() {
        return Err(
            "The HDR map stored with this job is damaged; submit the job again.".to_owned(),
        );
    }
    resolve_hdr(cache, environment).map(Some)
}

/// A job's checkpoints in the store.
struct StoreCheckpoints<'a> {
    store: &'a JobStore,
    id: JobId,
    /// What the job renders from: a saved sum is gone on from only for these.
    inputs: RenderIdentity,
}

impl Checkpoints for StoreCheckpoints<'_> {
    fn load(&self, size: (u32, u32), samples_total: u32) -> io::Result<Option<Checkpoint>> {
        self.store
            .load_checkpoint(&self.id, &self.inputs, size, samples_total)
            .inspect_err(|error| {
                tracing::warn!(
                    "jobs: could not read the checkpoint of job {}: {error}",
                    job_id_hex(&self.id)
                );
            })
    }

    fn save(
        &self,
        size: (u32, u32),
        done: u32,
        sum: &[Vec3],
        lost: &BTreeSet<u32>,
    ) -> io::Result<()> {
        self.store
            .save_checkpoint_losses(&self.id, done, lost)
            .and_then(|()| {
                self.store
                    .save_checkpoint(&self.id, &self.inputs, size, done, sum)
            })
            .inspect_err(|error| {
                tracing::warn!(
                    "jobs: could not save the checkpoint of job {}: {error}",
                    job_id_hex(&self.id)
                );
            })
    }
}

/// What renders one claimed job: the job's id, its file and what the render asks of its
/// caller. The executor's seam; [`run`] passes the real renderer.
type Render<'a> = &'a dyn Fn(&JobId, &RenderJobFile, &Hooks<'_>) -> Outcome;

/// The job file of `id` as it renders, what reading it switched off and what a checkpoint of it
/// belongs to.
fn prepare(
    store: &JobStore,
    id: &JobId,
) -> Result<(RenderJobFile, ReadNotes, RenderIdentity), String> {
    let (job, read) = store.load_job(id)?;
    let inputs = RenderIdentity::of(&job)
        .map_err(|error| format!("the job could not be identified: {error}"))?;
    Ok((job, read, inputs))
}

/// Reads, renders and records one claimed job, and tells the observer that it started; `true`
/// when its checkpoint cannot be used now, so the executor waits before it takes a job again.
/// May panic; [`run_one`] guards it.
fn execute(
    store: &JobStore,
    id: &JobId,
    cancel: &AtomicBool,
    stop: &AtomicBool,
    on_change: &dyn Fn(&JobId),
    render: Render<'_>,
) -> bool {
    let prepared = prepare(store, id);
    // Settled before the observer is told, so nobody reads the progress of a discarded sum.
    let blocked = prepared
        .as_ref()
        .ok()
        .and_then(|(_, _, inputs)| store.settle_checkpoint(id, inputs));
    // The job is running now (the store marked it when it handed it over).
    notify(on_change, id);
    let (job, read, inputs) = match prepared {
        Ok(prepared) => prepared,
        Err(note) => {
            store.finish_failed(id, &note, unix_now());
            return false;
        }
    };
    if let Some(how) = blocked {
        store.finish_interrupted(id, how);
        return true;
    }
    let checkpoints = StoreCheckpoints {
        store,
        id: *id,
        inputs,
    };
    let progress = |done| store.set_progress(id, done);
    let hooks = Hooks {
        cancel,
        stop,
        progress: &progress,
        checkpoints: &checkpoints,
        save_every: SAVE_EVERY_SLICES,
    };
    let outcome = render(id, &job, &hooks);
    let now = unix_now();
    match outcome {
        // An `Ok` picture is kept, also when its ending still has to be saved: only an error,
        // which means nothing was published, fails the job.
        Outcome::Done(png, note) => {
            let note = with_tray_note(note, read);
            if let Err(error) = store.finish_done(id, &png, note, now) {
                store.finish_failed(id, &error.to_string(), now);
            }
        }
        Outcome::Cancelled => store.finish_cancelled(id, now),
        Outcome::Interrupted(how) => {
            store.finish_interrupted(id, how);
            return matches!(how, Interruption::Unreadable | Interruption::LaterFormat);
        }
        Outcome::Failed(note) => store.finish_failed(id, &note, now),
    }
    false
}

/// `note`, followed by the sentence for a stored tray option the picture was rendered
/// without: the owner reads it with the finished job.
fn with_tray_note(note: String, read: ReadNotes) -> String {
    let options = match (read.shadow_dropped, read.reflection_dropped) {
        (true, true) => {
            "Stone Shadow and Tray Reflection were switched off: the Grading tray does not take them."
        }
        (true, false) => "Stone Shadow was switched off: the Grading tray does not take it.",
        (false, true) => "Tray Reflection was switched off: the Grading tray does not take it.",
        (false, false) => return note,
    };
    if note.is_empty() {
        options.to_owned()
    } else {
        format!("{note} {options}")
    }
}

/// Tells the observer about job `id`; a panic of the observer is logged and goes no further.
fn notify(on_change: &dyn Fn(&JobId), id: &JobId) {
    if catch_unwind(AssertUnwindSafe(|| on_change(id))).is_err() {
        tracing::error!(
            "jobs: the job observer panicked on job {}; the executor goes on",
            job_id_hex(id)
        );
    }
}

/// Renders one claimed job and records how it ended, whatever happens on the way; the answer
/// of [`execute`].
fn run_one(
    store: &JobStore,
    id: &JobId,
    flags: (&AtomicBool, &AtomicBool),
    on_change: &dyn Fn(&JobId),
    render: Render<'_>,
) -> bool {
    let ended = catch_unwind(AssertUnwindSafe(|| {
        execute(store, id, flags.0, flags.1, on_change, render)
    }));
    if ended.is_err() {
        tracing::error!(
            "jobs: rendering job {} panicked; the job is failed and the executor goes on",
            job_id_hex(id)
        );
        let still_running = store
            .describe(id)
            .is_some_and(|(_, info)| info.phase == JobPhase::Running);
        if still_running {
            store.finish_failed(id, PANIC_NOTE, unix_now());
        }
    }
    notify(on_change, id);
    ended.unwrap_or(false)
}

/// Runs the executor until `stop` is raised. Blocks; the service runs it on a thread.
///
/// `lane` answers the render lane the executor may use now, `None` while the computer's own
/// lane is switched off (then no job is taken). `on_change` is called with a job's id when it
/// starts running and again when it ends, however it ends (the service tells its observer and
/// drops the cached job list).
pub fn run(
    store: &JobStore,
    lane: &dyn Fn() -> Option<RenderLane>,
    cache: Option<&AssetCache>,
    stop: &AtomicBool,
    on_change: &dyn Fn(&JobId),
) {
    let lane_on = || lane().is_some();
    run_with(store, stop, on_change, &lane_on, &|id, job, hooks| {
        let Some(lane) = lane() else {
            // The lane went off after the claim: the job goes back, it is not rendered.
            return Outcome::Interrupted(Interruption::NotStarted);
        };
        // Held until the render ends: the tracer finds the map in the registry.
        let _pin = match pin_hdr(store, cache, id, job) {
            Ok(pin) => pin,
            Err(note) => return Outcome::Failed(note),
        };
        render_job(job, &lane, cache, hooks)
    });
}

/// Retries the endings and removals that failed, and tells the observer about the jobs that
/// ended now.
fn settle(store: &JobStore, on_change: &dyn Fn(&JobId)) {
    for id in store.retry_unsaved() {
        notify(on_change, &id);
    }
    store.retry_cleanup();
}

/// [`run`] with the lane's state and the renderer passed in.
fn run_with(
    store: &JobStore,
    stop: &AtomicBool,
    on_change: &dyn Fn(&JobId),
    lane_on: &dyn Fn() -> bool,
    render: Render<'_>,
) {
    while !stop.load(Ordering::Acquire) {
        settle(store, on_change);
        if let Some(claim) = store.claim_next_while(stop, TICK, lane_on) {
            // The lane may have gone off between the claim and now: nothing starts then.
            if lane_on() {
                let unreadable = run_one(
                    store,
                    &claim.id,
                    (claim.cancel.as_ref(), stop),
                    on_change,
                    render,
                );
                // The job waits again; claiming it at once would only spin.
                if unreadable && !stop.load(Ordering::Acquire) {
                    std::thread::sleep(TICK);
                }
            } else {
                store.finish_interrupted(&claim.id, Interruption::NotStarted);
                notify(on_change, &claim.id);
            }
        } else {
            let removed = store.purge_expired(unix_now());
            if removed > 0 {
                tracing::info!("jobs: deleted {removed} expired job(s)");
            }
            assets::release_idle_maps();
        }
    }
    for _ in 0..SHUTDOWN_ATTEMPTS {
        settle(store, on_change);
    }
}

#[cfg(test)]
mod checkpoint_tests;
#[cfg(test)]
mod commit_tests;
#[cfg(test)]
mod lost_light_tests;
#[cfg(test)]
mod resume_tests;
#[cfg(test)]
mod tests;
