//! Durable server jobs: a still picture the server renders on its own schedule and keeps for
//! its owner to fetch later, from any later connection.
//!
//! The wire side is `pleochroma_net::messages::job` (read its module doc first); this module
//! is the server side:
//!
//! - `store`: the on-disk store -- one `*.job.json` per job (the desktop render queue's
//!   `RenderJobFile`), a state file with the owner and progress, the job's own copy of its
//!   HDR map, the result PNG and a checkpoint of a running job; start-up recovery, retention
//!   and the limits.
//! - `render`: the picture of one job, traced in slices of samples whose sum is saved as a
//!   checkpoint every few slices and when the executor is told to stop. The slices add up to
//!   the one-shot render only up to floating-point rounding (they sum in another order);
//!   pinned by `render_tests::slices_at_their_offsets_add_up_to_the_one_shot_trace`.
//! - `run`: the executor thread that takes the queued jobs one at a time (a second claim is
//!   refused while one runs; `store::lifecycle_tests::a_second_claim_is_refused_while_a_job_runs`) while the
//!   computer's own render lane is on, and records how each ends.
//! - this file: [`JobService`] (store, asset cache and executor together) and
//!   [`serve_job`], which answers one `JobRequest` on a viewer connection.
//!
//! # Who may ask
//!
//! The owner of a job is the viewer key of the connection that submitted it: the SHA-256
//! fingerprint of the client certificate (`certificate:<hex>`), or -- under
//! `--insecure-no-tls`, loopback only -- the peer address. Every request is checked against
//! the persisted owner; a job that is not the caller's answers `JOB_UNKNOWN`, exactly like a
//! job that does not exist.
//!
//! # Configuration
//!
//! The job directory is the first of: `$PLEOCHROMA_JOB_DIR` if set; the folder the coordinator
//! window's storage settings name (a build with the `gui` feature; the settings file); `jobs`
//! next to the served library database (the same anchor the HDR asset cache uses). A finished
//! job is kept for the first of `$PLEOCHROMA_JOB_RETENTION_HOURS` hours, the settings file's
//! value, 168 (one week). A set environment value that is not a positive whole number is
//! ignored with a warning in the log. Jobs need the own render lane (`serve --render`); a
//! server without one answers every job request `UNSUPPORTED_REQUEST`.
//!
//! The order is pinned by
//! `tests::the_job_folder_and_retention_come_from_the_environment_then_the_settings_then_the_default`;
//! the warning (one helper shared with the asset cache) by
//! `assets::location_tests::an_environment_number_that_does_not_parse_is_ignored_with_a_warning_not_silently`.

mod render;
mod run;
mod store;

#[cfg(test)]
mod reply_tests;
#[cfg(test)]
mod structure_tests;
#[cfg(test)]
mod tests;

pub use render::{Interruption, Outcome, RenderLane, ray_note};
pub use store::{
    ADMIN_CANCELLED_NOTE, CANCELLED_NOTE, CancelledBy, Claim, Ending, JobError, JobStore, Limits,
    MAX_JOB_PIXELS, RESTART_NOTE, RenderIdentity, unix_now,
};

use crate::{
    assets::{self, AssetCache},
    blocks::clock::{Clock, SystemClock},
    serve::ConnectionTimeouts,
    stream_emit::{TimeoutRead, TimeoutWrite},
    validate,
};
use pleochroma_net::{
    messages::{
        ContentHash, ErrorMsg, JobRequest, JobResponse, JobSubmit, NetError, envmap_asset,
        error_codes, write_job_response, write_job_result,
    },
    scene::HdrEnvironment,
};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Environment variable overriding the job directory.
pub const JOB_DIR_ENV: &str = "PLEOCHROMA_JOB_DIR";
/// Environment variable overriding the retention, in hours.
pub const JOB_RETENTION_HOURS_ENV: &str = "PLEOCHROMA_JOB_RETENTION_HOURS";
/// The directory name used next to the anchor path when [`JOB_DIR_ENV`] is unset.
pub const DEFAULT_DIR_NAME: &str = "jobs";

/// The job directory and limits from the environment (see the module doc comment).
#[must_use]
pub fn configured_location(anchor: &Path) -> (PathBuf, Limits) {
    #[cfg(feature = "gui")]
    let (stored_dir, stored_hours) = crate::settings::storage_overrides()
        .map_or((None, None), |s| {
            (Some(s.job_dir.clone()), Some(s.job_retention_hours))
        });
    #[cfg(not(feature = "gui"))]
    let (stored_dir, stored_hours): (Option<PathBuf>, Option<u64>) = (None, None);
    location_from(
        (
            std::env::var_os(JOB_DIR_ENV),
            std::env::var(JOB_RETENTION_HOURS_ENV).ok(),
        ),
        (stored_dir, stored_hours),
        anchor,
    )
}

/// [`configured_location`] with the environment's values and the settings file's passed in:
/// `(directory, retention hours)` of each.
fn location_from(
    environment: (Option<std::ffi::OsString>, Option<String>),
    stored: (Option<PathBuf>, Option<u64>),
    anchor: &Path,
) -> (PathBuf, Limits) {
    let dir = assets::storage_dir(environment.0, stored.0, anchor, DEFAULT_DIR_NAME);
    let hours = assets::whole_number_from_env(JOB_RETENTION_HOURS_ENV, environment.1, false)
        .or_else(|| stored.1.filter(|hours| *hours > 0));
    let mut limits = Limits::default();
    if let Some(hours) = hours.and_then(|hours| i64::try_from(hours).ok()) {
        limits.retention_secs = hours.saturating_mul(3600);
    }
    (dir, limits)
}

/// The warning the status shows when the store in `dir` cannot be opened for `error`.
#[must_use]
pub fn unavailable_line(dir: &Path, error: &std::io::Error) -> String {
    format!(
        "durable jobs unavailable: the job folder {} cannot be used ({error}); set {JOB_DIR_ENV} \
         to a writable folder",
        dir.display()
    )
}

/// What happened to a job, as [`JobService::set_observer`]'s function is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobChange {
    /// A new job was stored.
    Submitted,
    /// A job started running, or ended (done, failed or cancelled).
    Changed,
}

/// The function told about every job change: the job's owner key, how the job stands now, and
/// what happened. It runs on the thread that made the change and must not block.
pub type JobObserver =
    Arc<dyn Fn(&str, &pleochroma_net::messages::JobInfo, JobChange) + Send + Sync>;

/// The job store, the asset cache jobs' HDR maps live in, the executor's stop flag and, once
/// [`JobService::start_executor`] ran, the executor thread.
pub struct JobService {
    store: JobStore,
    assets: Option<Arc<AssetCache>>,
    stop: AtomicBool,
    /// The executor thread started by [`Self::start_executor`], taken by [`Self::shutdown`].
    executor: Mutex<Option<JoinHandle<()>>>,
    /// Told about every submit and every start or end of a job.
    observer: RwLock<Option<JobObserver>>,
}

impl JobService {
    /// A service over `store`; `assets` is where HDR jobs' maps are found and uploaded.
    #[must_use]
    pub const fn new(store: JobStore, assets: Option<Arc<AssetCache>>) -> Self {
        Self {
            store,
            assets,
            stop: AtomicBool::new(false),
            executor: Mutex::new(None),
            observer: RwLock::new(None),
        }
    }

    /// Registers the function told about job changes (the coordinator's activity feed). A
    /// second call replaces the first.
    pub fn set_observer(
        &self,
        observer: impl Fn(&str, &pleochroma_net::messages::JobInfo, JobChange) + Send + Sync + 'static,
    ) {
        *crate::blocks::lock::write(&self.observer) = Some(Arc::new(observer));
    }

    /// Records that job `id` changed: tells the observer.
    fn changed(&self, id: &pleochroma_net::messages::JobId, change: JobChange) {
        let observer = crate::blocks::lock::read(&self.observer).clone();
        if let Some(observer) = observer
            && let Some((owner, info)) = self.store.describe(id)
        {
            observer(&owner, &info, change);
        }
    }

    /// Opens the configured store (see [`configured_location`]) and recovers it.
    ///
    /// # Errors
    ///
    /// The status warning line ([`unavailable_line`]) when the store cannot be opened: durable
    /// jobs are then unavailable, never half-working, and the line says why (a folder that is
    /// not writable, a store written by a newer build).
    pub fn open_configured(
        anchor: &Path,
        assets: Option<Arc<AssetCache>>,
    ) -> Result<Arc<Self>, String> {
        let (dir, limits) = configured_location(anchor);
        Self::open_at(&dir, limits, assets)
    }

    /// [`Self::open_configured`] on the folder `dir` and `limits`.
    ///
    /// # Errors
    ///
    /// As [`Self::open_configured`].
    fn open_at(
        dir: &Path,
        limits: Limits,
        assets: Option<Arc<AssetCache>>,
    ) -> Result<Arc<Self>, String> {
        match JobStore::open(dir, limits, unix_now()) {
            Ok(store) => {
                tracing::info!(
                    "pleochroma-worker: durable jobs at {} (kept {} h after they finish)",
                    dir.display(),
                    limits.retention_secs / 3600
                );
                Ok(Arc::new(Self::new(store, assets)))
            }
            Err(error) => {
                let line = unavailable_line(dir, &error);
                tracing::warn!("pleochroma-worker: {line}");
                Err(line)
            }
        }
    }

    /// The store.
    #[must_use]
    pub const fn store(&self) -> &JobStore {
        &self.store
    }

    /// Starts the executor thread on `lane`.
    ///
    /// # Errors
    ///
    /// The I/O error if the thread cannot be spawned.
    pub fn spawn_executor(self: &Arc<Self>, lane: RenderLane) -> std::io::Result<JoinHandle<()>> {
        self.spawn_executor_following(move || Some(lane.clone()))
    }

    /// Starts the executor thread on the lane `lane` answers before every job: `None` while the
    /// computer's own lane is switched off, when the executor takes no job.
    ///
    /// # Errors
    ///
    /// The I/O error if the thread cannot be spawned.
    pub fn spawn_executor_following(
        self: &Arc<Self>,
        lane: impl Fn() -> Option<RenderLane> + Send + 'static,
    ) -> std::io::Result<JoinHandle<()>> {
        let service = Arc::clone(self);
        crate::blocks::thread_start::spawn_named("job-executor", move || {
            run::run(
                &service.store,
                &lane,
                service.assets.as_deref(),
                &service.stop,
                &|id| service.changed(id, JobChange::Changed),
            );
        })
    }

    /// Starts the executor thread on `lane` and keeps its handle, so [`Self::shutdown`] can
    /// wait for it. [`Self::spawn_executor`] hands the handle to the caller instead.
    ///
    /// # Errors
    ///
    /// The I/O error if the thread cannot be spawned.
    pub fn start_executor(self: &Arc<Self>, lane: RenderLane) -> std::io::Result<()> {
        self.start_executor_following(move || Some(lane.clone()))
    }

    /// [`Self::start_executor`] on the lane `lane` answers before every job (see
    /// [`Self::spawn_executor_following`]).
    ///
    /// # Errors
    ///
    /// The I/O error if the thread cannot be spawned.
    pub fn start_executor_following(
        self: &Arc<Self>,
        lane: impl Fn() -> Option<RenderLane> + Send + 'static,
    ) -> std::io::Result<()> {
        let handle = self.spawn_executor_following(lane)?;
        *crate::blocks::lock::lock(&self.executor) = Some(handle);
        Ok(())
    }

    /// Asks the executor to stop (for tests and shutdown).
    ///
    /// A job that is rendering ends at its next slice boundary: its sum so far is saved as its
    /// checkpoint and the job goes back to the queue, to go on from there after the next start.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        // The stop is also recorded in the store, under its lock: an executor that is between
        // looking for a job and waiting for one cannot miss it.
        self.store.request_stop();
    }

    /// Stops the executor (see [`Self::stop`]) and waits for its thread until `deadline`.
    ///
    /// Returns whether the thread ended in time. Without a [`Self::start_executor`] thread there is
    /// nothing to wait for and the answer is `true`.
    ///
    /// Nothing needs saving here: the store writes a job's state file when the job is
    /// submitted, claimed and finished, and a result file before its job is marked done. An
    /// ending that could not be written is tried again by the executor before it returns.
    /// What a timeout leaves behind is therefore exactly what a crash leaves, and the
    /// store's start-up recovery handles it: the job that was rendering is still `running`
    /// on disk and comes back queued with [`RESTART_NOTE`]; every finished job, its picture
    /// and every waiting job stay as they were. A job whose checkpoint was saved goes on from
    /// it after the next start; one without a checkpoint renders from the start.
    pub fn shutdown(&self, deadline: Instant) -> bool {
        self.stop();
        let handle = crate::blocks::lock::lock(&self.executor).take();
        let Some(handle) = handle else {
            return true;
        };
        while !handle.is_finished() {
            if Instant::now() >= deadline {
                tracing::warn!(
                    "jobs: the job executor is still rendering; the job is left running on disk and goes \
                     on from its checkpoint after the next start (from the start when none was saved)"
                );
                *crate::blocks::lock::lock(&self.executor) = Some(handle);
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if handle.join().is_err() {
            tracing::error!("jobs: the job executor panicked");
        }
        true
    }
}

fn error_response(code: u32, message: impl Into<String>) -> JobResponse {
    JobResponse::Error(ErrorMsg {
        code,
        message: message.into(),
        request_id: None,
    })
}

/// The reply a failed store call owes.
fn job_error_response(error: JobError) -> JobResponse {
    match error {
        JobError::Unknown => error_response(error_codes::JOB_UNKNOWN, "no such job"),
        JobError::State(message) => error_response(error_codes::JOB_STATE, message),
        JobError::Invalid(message) => error_response(error_codes::VALIDATION_FAILED, message),
        JobError::Limit(message) => error_response(error_codes::JOB_LIMIT, message),
        JobError::Io(message) => {
            tracing::warn!("jobs: {message}");
            error_response(
                error_codes::JOB_STORE_FAILED,
                "the server could not read or write its job store",
            )
        }
    }
}

/// Consumes the payload frame a `PutAsset` carries, if `request` is one.
fn discard_payload<S: Read + TimeoutRead, C: Clock>(
    stream: &mut S,
    request: &JobRequest,
    clock: &C,
) -> Result<(), NetError> {
    if let JobRequest::PutAsset(header) = request {
        assets::discard_asset(stream, header, clock)?;
    }
    Ok(())
}

/// The answers of one job request, each written under one absolute deadline for the whole
/// answer: the connection's standing write bound plus the time the answer's payload needs at
/// the slowest accepted rate. A peer that takes one byte per bound does not keep a result
/// picture (megabytes) alive: the write ends `TimedOut` at the deadline and the connection
/// ends with it.
struct Replies<'a, C> {
    timeouts: &'a ConnectionTimeouts,
    clock: &'a C,
}

impl<C: Clock> Replies<'_, C> {
    fn write<S: Write + TimeoutWrite>(
        &self,
        stream: &mut S,
        payload_len: usize,
        write: impl FnOnce(&mut dyn Write) -> Result<(), NetError>,
    ) -> Result<(), NetError> {
        self.timeouts
            .write_reply_on(stream, payload_len, self.clock, "job reply", write)
    }

    fn response<S: Write + TimeoutWrite>(
        &self,
        stream: &mut S,
        response: &JobResponse,
    ) -> Result<(), NetError> {
        self.write(stream, 0, |mut out| write_job_response(&mut out, response))
    }

    fn result<S: Write + TimeoutWrite>(
        &self,
        stream: &mut S,
        info: &pleochroma_net::messages::JobInfo,
        png: &[u8],
    ) -> Result<(), NetError> {
        self.write(stream, png.len(), |mut out| {
            write_job_result(&mut out, info, png)
        })
    }
}

/// Answers one job request with `UNSUPPORTED_REQUEST` or another refusal, consuming a
/// `PutAsset`'s payload frame first.
fn refuse<S: Read + Write + TimeoutRead + TimeoutWrite, C: Clock>(
    stream: &mut S,
    replies: &Replies<'_, C>,
    request: &JobRequest,
    code: u32,
    message: &str,
) -> Result<(), NetError> {
    discard_payload(stream, request, replies.clock)?;
    replies.response(stream, &error_response(code, message))
}

/// Answers one `JobRequest` for `owner`.
///
/// `service` is `None` on a server without durable jobs and `owner` is `None` on a connection
/// that has no viewer identity; both are refused with `UNSUPPORTED_REQUEST`.
///
/// # Errors
///
/// [`NetError`] for a transport failure (including an asset payload that cannot be read in
/// sync). Every other failure is a `JobResponse::Error` and the connection stays usable.
pub fn serve_job<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: JobRequest,
    service: Option<&JobService>,
    owner: Option<&str>,
    timeouts: &ConnectionTimeouts,
) -> Result<(), NetError> {
    serve_job_on(stream, request, service, owner, timeouts, &SystemClock)
}

/// [`serve_job`] with the clock the answer's deadline is read from passed in.
fn serve_job_on<S: Read + Write + TimeoutRead + TimeoutWrite, C: Clock>(
    stream: &mut S,
    request: JobRequest,
    service: Option<&JobService>,
    owner: Option<&str>,
    timeouts: &ConnectionTimeouts,
    clock: &C,
) -> Result<(), NetError> {
    let replies = Replies { timeouts, clock };
    // Every job request is a moment the process is not rendering for a viewer: let go of the
    // decoded maps nobody used for a while.
    assets::release_idle_maps();
    let (Some(service), Some(owner)) = (service, owner) else {
        return refuse(
            stream,
            &replies,
            &request,
            error_codes::UNSUPPORTED_REQUEST,
            "this server does not keep durable jobs (it needs `serve --render`)",
        );
    };
    let store = service.store();
    let response = match request {
        JobRequest::Submit(submit) => submit_job(service, owner, &submit),
        JobRequest::PutAsset(header) => put_asset(stream, service, &header, clock)?,
        JobRequest::Status { job_id } => match store.status(owner, &job_id) {
            Ok(info) => JobResponse::Info(Box::new(info)),
            Err(error) => job_error_response(error),
        },
        JobRequest::Fetch { job_id } => {
            return match store.result(owner, &job_id) {
                Ok((info, png)) => replies.result(stream, &info, &png),
                Err(error) => replies.response(stream, &job_error_response(error)),
            };
        }
        JobRequest::Cancel { job_id } => match store.cancel(owner, &job_id, unix_now()) {
            Ok(info) => {
                // A queued job ends here; a running one is stopped by the executor, which
                // reports it when it has stopped.
                if info.phase.is_terminal() {
                    service.changed(&job_id, JobChange::Changed);
                }
                JobResponse::Info(Box::new(info))
            }
            Err(error) => job_error_response(error),
        },
        JobRequest::Delete { job_id } => match store.delete(owner, &job_id) {
            Ok(()) => JobResponse::Deleted { job_id },
            Err(error) => job_error_response(error),
        },
        JobRequest::List => JobResponse::List(store.list(owner)),
    };
    replies.response(stream, &response)
}

/// Checks that the asset `environment` names decodes to the declared size, decoding it into
/// the process-wide registry so the executor finds it there.
///
/// Three answers: the map is ready (`Ok(true)`), it is nowhere any more -- the cache dropped it
/// since [`AssetCache::contains`] said yes -- so the client is asked for it again
/// (`Ok(false)`), or it is there and wrong (`Err`, a sentence).
fn check_asset(cache: &AssetCache, environment: &HdrEnvironment) -> Result<bool, String> {
    match assets::resolve(environment, || cache.get(&environment.content_hash))? {
        assets::Resolved::Ready(_) => Ok(true),
        assets::Resolved::Missing => Ok(false),
    }
}

fn submit_job(service: &JobService, owner: &str, submit: &JobSubmit) -> JobResponse {
    // A repeated submission finds its job before anything else is looked at, so a client
    // that lost the answer can always ask again.
    let pending = match service.store().begin_submission(owner, submit) {
        Ok(store::Start::Existing(info)) => return JobResponse::Accepted(info),
        Ok(store::Start::New(pending)) => pending,
        Err(error) => return job_error_response(error),
    };
    if let Err(message) = submit.check_shape().and_then(|()| {
        if submit.scene.engine.is_ray() {
            validate::validate_request(&submit.scene, 0, submit.samples)
        } else {
            validate::validate_scene(&submit.scene)
        }
    }) {
        return error_response(error_codes::VALIDATION_FAILED, message);
    }
    // A submission the store would refuse is refused before the client uploads a map for it.
    if let Err(error) = service.store().check_room(owner, unix_now()) {
        return job_error_response(error);
    }
    if let Some(environment) = submit.scene.hdr() {
        let Some(cache) = service.assets.as_deref() else {
            return error_response(
                error_codes::UNSUPPORTED_REQUEST,
                "this server has no HDR asset cache, so it cannot keep a job lit by an HDR map",
            );
        };
        if !cache.contains(&environment.content_hash) {
            return JobResponse::NeedAsset {
                content_hash: environment.content_hash,
            };
        }
        match check_asset(cache, environment) {
            Ok(true) => {}
            Ok(false) => {
                return JobResponse::NeedAsset {
                    content_hash: environment.content_hash,
                };
            }
            Err(message) => return error_response(error_codes::ASSET_FAILED, message),
        }
    }
    // A job lit by an HDR map keeps its own name for the map's file from now on (see the
    // store's module docs), so the cache evicting its copy cannot fail the job later.
    let asset = submit
        .scene
        .hdr()
        .zip(service.assets.as_deref())
        .map(|(environment, cache)| (environment.content_hash, cache));
    let source = asset.map(|(hash, cache)| cache.path_for(&hash));
    match pending.submit(source.as_deref(), unix_now()) {
        Ok(info) => {
            service.changed(&info.job_id, JobChange::Submitted);
            JobResponse::Accepted(Box::new(info))
        }
        Err(error) => match asset {
            Some((content_hash, cache)) if map_left_the_cache(&error, &content_hash, cache) => {
                JobResponse::NeedAsset { content_hash }
            }
            _ => job_error_response(error),
        },
    }
}

/// Whether `error` is the store failing to take its copy of the HDR map `hash` because the map
/// left `cache` between the check of the submission and the copy: the client is then asked for
/// the map again instead of the submission failing.
fn map_left_the_cache(error: &JobError, hash: &ContentHash, cache: &AssetCache) -> bool {
    matches!(error, JobError::Io(_)) && !cache.contains(hash)
}

fn put_asset<S: Read + TimeoutRead, C: Clock>(
    stream: &mut S,
    service: &JobService,
    header: &pleochroma_net::messages::AssetHeader,
    clock: &C,
) -> Result<JobResponse, NetError> {
    let Some(cache) = service.assets.as_deref() else {
        assets::discard_asset(stream, header, clock)?;
        return Ok(error_response(
            error_codes::UNSUPPORTED_REQUEST,
            "this server has no HDR asset cache",
        ));
    };
    // The whole payload gets one deadline (base plus length at a floor rate), however the bytes
    // trickle in.
    // The job port is not a viewer connection: its idle bound stays the framing constant.
    let bytes = match assets::read_verified_asset(
        stream,
        header,
        pleochroma_net::framing::IDLE_READ_TIMEOUT,
    )? {
        Ok(bytes) => bytes,
        Err(message) => return Ok(error_response(error_codes::ASSET_FAILED, message)),
    };
    // A float asset is checked structurally before it is kept; a Radiance file is decoded
    // (and its size checked against the scene's declaration) when a job names it.
    if envmap_asset::is_envmap_asset(&bytes)
        && let Err(error) = envmap_asset::envmap_asset_header(&bytes)
    {
        return Ok(error_response(error_codes::ASSET_FAILED, error.to_string()));
    }
    Ok(match cache.put(&header.content_hash, &bytes) {
        Ok(()) => JobResponse::AssetStored {
            content_hash: header.content_hash,
        },
        Err(error) => error_response(
            error_codes::ASSET_FAILED,
            format!("the server could not store the asset: {error}"),
        ),
    })
}
