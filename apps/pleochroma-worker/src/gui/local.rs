//! The coordinator that runs inside this process, as a [`CoordinatorBackend`], and the
//! folder it keeps its files in.
//!
//! [`LocalBackend`] owns the `serve` start-up, run and shutdown. The window creates it before
//! the coordinator exists (the first-run wizard runs first), starts it with
//! [`LocalBackend::start`], and polls it: while `serve` is still starting, [`status`] reports
//! `Starting` and [`StartingServe::poll`] is checked on every call. Pages see one
//! [`CoordinatorBackend`] and never care which phase it is in.
//!
//! Events: the backend keeps its own subscriber list, so [`events`] works from the first
//! moment and survives a restart. While a `serve` runs, a thread forwards its events here.
//!
//! The backend and its threads belong to the program, not to the window that shows it: a
//! window closing leaves the coordinator running. The program's quit path stops it
//! ([`LocalBackend::shutdown_blocking`], called by `gui::app::session_end::shut_down`).
//!
//! [`status`]: CoordinatorBackend::status
//! [`events`]: CoordinatorBackend::events

use crate::{
    blocks::thread_start::{SystemThreads, ThreadStarter, spawn_named},
    cli::ServeArgs,
    control::{
        backend::{
            Capabilities, CoordinatorBackend, CoordinatorEvent, CoordinatorState,
            CoordinatorStatus, EventReceiver, Fingerprint, IssuedToken, JobId, LogLine, PeerRole,
            SettingsPatch, TokenId,
        },
        events::EventHub,
        status as control_status,
    },
    gui::util::lock,
    serve::{
        DEFAULT_SHUTDOWN_DEADLINE, ServeHandle, ShutdownReport, StartingServe, start_background,
    },
};
use pleochroma_net::messages::PROTOCOL_VERSION;
use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::RecvTimeoutError,
    },
    time::{Duration, Instant},
};

/// What a method answers while the coordinator is not running.
const NOT_RUNNING: &str = "The coordinator is not running. Start it first.";

/// What a restart answers while the coordinator folder is not open (the first-run wizard).
const NO_FOLDER: &str = "The coordinator has no folder yet. Finish the setup first.";

/// How long one wait for a job executor that is still rendering lasts before the stop looks
/// again (and says in the log that it is still waiting).
const EXECUTOR_SLICE: Duration = Duration::from_secs(5);

// The folder the coordinator keeps its files in (settings file, data, certificates).
mod coordinator_folder;
#[cfg(test)]
use coordinator_folder::windows_folder;
pub use coordinator_folder::{CoordinatorFolder, SETTINGS_FILE, folder, set_folder};

/// Where the coordinator is in its life.
enum Phase {
    /// Never started in this run (the first-run wizard is open).
    Idle,
    /// `serve` is starting on its own thread.
    Starting(StartingServe),
    /// `serve` is running.
    Running(Arc<ServeHandle>),
    /// A shutdown is in progress.
    Stopping,
    /// Shut down; it can be started again.
    Stopped,
    /// The last start failed, with the reason in plain words.
    Failed(String),
}

/// A held sleep blocker: the computer may sleep again when it is dropped.
type AwakeGuard = Box<dyn Send>;

/// How a sleep blocker is taken: the operating system's ([`acquire_awake`]), or a stand-in in
/// the tests.
type Acquirer = Arc<dyn Fn() -> Option<AwakeGuard> + Send + Sync>;

/// How long a failed attempt to take the sleep blocker is remembered before the next one.
const KEEP_AWAKE_RETRY: Duration = Duration::from_secs(60);

/// The sleep blocker and what is known about taking it.
#[derive(Default)]
struct AwakeState {
    /// The blocker, held while the keep-awake setting is on and the coordinator is busy.
    guard: Option<AwakeGuard>,
    /// True while a thread is taking the blocker (it can take a moment), so only one does.
    acquiring: bool,
    /// When the last attempt failed (no `systemd-inhibit`, logind refused): no new attempt for
    /// [`KEEP_AWAKE_RETRY`].
    failed_at: Option<Instant>,
}

/// Takes the operating system's sleep blocker; `None` when it cannot be had. It can take a
/// moment (Linux starts a helper process), so never call it on the UI thread.
fn acquire_awake() -> Option<AwakeGuard> {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    {
        crate::platform::KeepAwake::acquire("The coordinator is serving devices")
            .map(|guard| Box::new(guard) as AwakeGuard)
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

/// The pieces the stop thread and the event thread share with the backend.
struct Shared {
    phase: Mutex<Phase>,
    /// Notified whenever the phase is set, so a restart can wait for a stop that is going.
    changed: Condvar,
    /// The window's own event fan-out; a subscriber that falls behind is told how many events
    /// it missed (see [`EventHub`]).
    events: EventHub,
    /// Raised each time a `serve` stops being the current one, so its event thread ends.
    generation: AtomicU64,
    /// The sleep blocker, held while the keep-awake setting is on and the coordinator is busy.
    awake: Mutex<AwakeState>,
    /// Takes the sleep blocker.
    acquirer: Acquirer,
}

impl Shared {
    /// The running `serve`, if there is one.
    fn running_handle(&self) -> Option<Arc<ServeHandle>> {
        let phase = lock(&self.phase);
        let handle = if let Phase::Running(handle) = &*phase {
            Some(Arc::clone(handle))
        } else {
            None
        };
        drop(phase);
        handle
    }

    /// Whether the coordinator was never started in this run.
    fn is_idle(&self) -> bool {
        let phase = lock(&self.phase);
        let idle = matches!(*phase, Phase::Idle);
        drop(phase);
        idle
    }

    /// Waits until no shutdown is going on. A stop that waits for a job to end (see
    /// [`ExecutorWait`]) can take a while; a restart must not start before it has ended.
    fn wait_while_stopping(&self) {
        let mut phase = lock(&self.phase);
        while matches!(*phase, Phase::Stopping) {
            phase = crate::blocks::lock::wait(&self.changed, phase);
        }
        drop(phase);
    }

    /// [`Self::wait_while_stopping`], but for at most `limit`.
    fn wait_while_stopping_for(&self, limit: Duration) {
        let waited = crate::blocks::lock::wait_timeout_while(
            &self.changed,
            lock(&self.phase),
            limit,
            |phase| matches!(phase, Phase::Stopping),
        );
        drop(waited);
    }

    /// Whether a shutdown is going on.
    #[cfg(test)]
    fn is_stopping(&self) -> bool {
        let phase = lock(&self.phase);
        let stopping = matches!(*phase, Phase::Stopping);
        drop(phase);
        stopping
    }

    /// Moves to `next()` when `allowed` accepts the phase it finds, checking and moving under
    /// one hold of the lock, and announces the new state. Returns whether it moved.
    fn transition(
        &self,
        allowed: impl FnOnce(&Phase) -> bool,
        next: impl FnOnce() -> Phase,
    ) -> bool {
        let mut phase = lock(&self.phase);
        if !allowed(&phase) {
            return false;
        }
        let next = next();
        let state = state_of(&next);
        *phase = next;
        drop(phase);
        self.changed.notify_all();
        self.broadcast(&CoordinatorEvent::StateChanged(state));
        true
    }

    /// Sends `event` to every subscriber and forgets the ones that went away.
    fn broadcast(&self, event: &CoordinatorEvent) {
        self.events.publish(event);
    }

    /// Records what taking the sleep blocker came to: the blocker, or the time of the failure.
    fn finish_acquire(&self, taken: Option<AwakeGuard>) {
        let mut state = lock(&self.awake);
        state.acquiring = false;
        if taken.is_some() {
            state.failed_at = None;
            state.guard = taken;
        } else {
            state.failed_at = Some(Instant::now());
        }
    }

    /// Sets the phase and announces the new state.
    fn set_phase(&self, phase: Phase) {
        let state = state_of(&phase);
        *lock(&self.phase) = phase;
        self.changed.notify_all();
        self.broadcast(&CoordinatorEvent::StateChanged(state));
    }
}

/// How many times a remote administrator's restart tries the start again after it failed.
const RESTART_RETRIES: u32 = 3;

/// How long a restart waits before it tries a failed start again.
const RESTART_RETRY_WAIT: Duration = Duration::from_secs(2);

/// Whether a start may begin in `phase`: not while one is starting or running, or a stop goes.
const fn can_begin_start(phase: &Phase) -> bool {
    !matches!(
        phase,
        Phase::Starting(_) | Phase::Running(_) | Phase::Stopping
    )
}

/// The public state of a phase.
fn state_of(phase: &Phase) -> CoordinatorState {
    match phase {
        Phase::Idle | Phase::Stopped => CoordinatorState::Stopped,
        Phase::Starting(_) => CoordinatorState::Starting,
        Phase::Running(_) => CoordinatorState::Running,
        Phase::Stopping => CoordinatorState::Stopping,
        Phase::Failed(reason) => CoordinatorState::Error(reason.clone()),
    }
}

/// The coordinator of this process.
pub struct LocalBackend {
    shared: Arc<Shared>,
}

impl LocalBackend {
    /// A backend with nothing running: state `Stopped` until [`Self::start`].
    #[must_use]
    pub fn new() -> Arc<Self> {
        Self::with_acquirer(Arc::new(acquire_awake))
    }

    /// [`Self::new`] with the way the sleep blocker is taken given, so a test can count the
    /// blockers taken and released.
    pub(crate) fn with_acquirer(acquirer: Acquirer) -> Arc<Self> {
        let backend = Arc::new(Self {
            shared: Arc::new(Shared {
                phase: Mutex::new(Phase::Idle),
                changed: Condvar::new(),
                events: EventHub::new(),
                generation: AtomicU64::new(0),
                awake: Mutex::new(AwakeState::default()),
                acquirer,
            }),
        });
        // Every saved change of the settings (from this window or a remote administrator) is
        // announced as a `SettingsChanged` event. While `serve` runs it goes into its event
        // hub, so remote administrators see it and the forwarding thread hands it to the local
        // subscribers; otherwise the local subscribers get it directly. A weak handle, so the
        // hook never keeps the backend alive.
        let announcer = Arc::downgrade(&backend.shared);
        crate::settings::set_change_hook(move |_, summary| {
            let Some(shared) = announcer.upgrade() else {
                return;
            };
            let event = CoordinatorEvent::SettingsChanged {
                summary: summary.to_owned(),
            };
            shared.running_handle().map_or_else(
                || shared.broadcast(&event),
                |handle| handle.control.hub().publish(&event),
            );
        });
        // A remote administrator's Restart is carried out by this window's backend, which
        // owns stopping and starting `serve`. A weak handle, so the hook never keeps it alive.
        let restarter = Arc::downgrade(&backend);
        crate::admin::restart::set_hook(move || {
            restarter.upgrade().map_or_else(
                || Err("This computer's coordinator window is closed.".to_string()),
                |local| local.prepare_restart(),
            )
        });
        backend
    }

    /// Starts `serve` with `args` on its own thread and returns at once: the state becomes
    /// `Starting`, then `Running` or `Error`. Does nothing while it is starting or running.
    ///
    /// The phase is checked and set under one hold of the lock, so two callers that arrive
    /// together (a restart and the Start button) start one `serve`, not two.
    pub fn start(&self, args: ServeArgs) {
        self.shared
            .transition(can_begin_start, || Phase::Starting(start_background(args)));
    }

    /// Calls `launch`, which starts the coordinator, once no stop is going on: at once, or on a
    /// thread that waits for the stop to end ([`Self::start`] does nothing during one).
    pub fn launch_once_stopped(self: &Arc<Self>, launch: impl FnOnce(&Arc<Self>) + Send + 'static) {
        if self.state() != CoordinatorState::Stopping {
            launch(self);
            return;
        }
        let local = Arc::clone(self);
        let spawned = spawn_named("coordinator-start-wait", move || {
            local.shared.wait_while_stopping();
            launch(&local);
        });
        if let Err(e) = spawned {
            tracing::warn!("could not wait for the coordinator to stop before starting it: {e}");
        }
    }

    /// Records that the coordinator could not be started because its arguments could not be
    /// built (settings that start no coordinator): the state becomes `Error(reason)`, so the
    /// window's banner says why. Does nothing while it is starting, running or stopping.
    pub fn fail_start(&self, reason: String) {
        self.shared
            .transition(can_begin_start, || Phase::Failed(reason));
    }

    /// Stops the coordinator on a thread of its own: the state becomes `Stopping`, then
    /// `Stopped`. A start that is still going is cancelled. Does nothing when stopped.
    ///
    /// A job that is rendering ends at its next slice boundary and the state stays `Stopping`
    /// until the job executor has ended ([`ExecutorWait::Forever`]), so a start after the stop
    /// never finds a job that is still being rendered.
    pub fn stop(&self) {
        self.stop_with(&SystemThreads);
    }

    /// [`Self::stop`] with the thread start injected. When the thread cannot start, the stop
    /// runs on the calling thread, so the state is `Stopped` only after `serve` is down.
    fn stop_with(&self, starter: &impl ThreadStarter) {
        let Some(previous) = self.begin_stop() else {
            return;
        };
        // The phase being stopped waits in a slot both sides can reach: a refused start drops
        // the thread's body unrun, and the caller then takes it back.
        let slot = Arc::new(Mutex::new(Some(previous)));
        let shared = Arc::clone(&self.shared);
        let thread_slot = Arc::clone(&slot);
        let spawned = starter.start("coordinator-stop", move || {
            if let Some(previous) = take_slot(&thread_slot) {
                finish_stop(&shared, previous, ExecutorWait::Forever);
            }
        });
        if let Err(e) = spawned {
            tracing::warn!("could not start the shutdown thread, stopping on this thread: {e}");
            if let Some(previous) = take_slot(&slot) {
                finish_stop(&self.shared, previous, ExecutorWait::Forever);
            }
        }
    }

    /// Stops the coordinator and waits (at most [`DEFAULT_SHUTDOWN_DEADLINE`], and the same
    /// again for a job executor that is still rendering) for it: the last thing the window does
    /// before the process exits. The process ends anyway, so a job that has not ended by then
    /// is left to its checkpoint.
    pub fn shutdown_blocking(&self) {
        if let Some(previous) = self.begin_stop() {
            finish_stop(
                &self.shared,
                previous,
                ExecutorWait::UpTo(DEFAULT_SHUTDOWN_DEADLINE),
            );
        } else {
            // A stop that is already going (the Stop button, a restart) is waited for, within
            // the same limits, so the process does not exit in the middle of it.
            self.shared
                .wait_while_stopping_for(DEFAULT_SHUTDOWN_DEADLINE * 2);
        }
    }

    /// Moves a starting or running coordinator to `Stopping` and returns what it was;
    /// `None` when there is nothing to stop.
    fn begin_stop(&self) -> Option<Phase> {
        let mut phase = lock(&self.shared.phase);
        if !matches!(*phase, Phase::Running(_) | Phase::Starting(_)) {
            return None;
        }
        let previous = std::mem::replace(&mut *phase, Phase::Stopping);
        drop(phase);
        self.shared
            .broadcast(&CoordinatorEvent::StateChanged(CoordinatorState::Stopping));
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
        Some(previous)
    }

    /// The current state; also moves a finished start on to `Running` or `Error`.
    #[must_use]
    pub fn state(&self) -> CoordinatorState {
        let mut phase = lock(&self.shared.phase);
        let changed = if let Phase::Starting(starting) = &mut *phase {
            match starting.poll() {
                None => return CoordinatorState::Starting,
                Some(Ok(handle)) => {
                    let handle = Arc::new(handle);
                    self.forward_events(&handle);
                    *phase = Phase::Running(handle);
                }
                Some(Err(reason)) => {
                    tracing::warn!("the coordinator could not start: {reason}");
                    *phase = Phase::Failed(reason);
                }
            }
            true
        } else {
            false
        };
        let state = state_of(&phase);
        drop(phase);
        if changed {
            self.shared
                .broadcast(&CoordinatorEvent::StateChanged(state.clone()));
        }
        state
    }

    /// Starts the thread that hands a running `serve`'s events to the subscribers.
    fn forward_events(&self, handle: &ServeHandle) {
        let events = handle.events();
        let shared = Arc::clone(&self.shared);
        let generation = shared.generation.load(Ordering::Acquire);
        let spawned = spawn_named("coordinator-events", move || {
            while shared.generation.load(Ordering::Acquire) == generation {
                let received = events.recv_timeout(Duration::from_millis(500));
                // The coordinator's hub may have skipped events for this thread: the
                // window's subscribers are told before the next event they get.
                if let Some(missed) = events.take_lagged() {
                    shared.events.note_missed(missed);
                }
                match received {
                    Ok(event) => shared.broadcast(&event),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        if let Err(e) = spawned {
            tracing::warn!("could not start the event thread: {e}");
        }
    }

    /// Lets the sleep blocker follow `status`, this coordinator's own snapshot. The shell calls
    /// it with every snapshot it takes of this computer's coordinator (also while another
    /// coordinator is shown, and while the window is hidden); reading the status does not.
    pub fn follow_status(&self, status: &CoordinatorStatus) {
        self.update_keep_awake(status);
    }

    /// Holds the sleep blocker while the keep-awake setting is on and devices are connected
    /// or jobs run, and lets go of it otherwise. Called on the UI thread, so taking the blocker
    /// (which can start a helper process) runs on a thread of its own, and a failed attempt is
    /// remembered for [`KEEP_AWAKE_RETRY`].
    fn update_keep_awake(&self, status: &CoordinatorStatus) {
        let keep_awake = crate::settings::with_current(|s| s.wizard.keep_awake);
        self.follow_awake(keep_awake, status, &SystemThreads);
    }

    /// [`Self::update_keep_awake`] with the setting's value and the thread start given.
    fn follow_awake(
        &self,
        keep_awake: bool,
        status: &CoordinatorStatus,
        starter: &impl ThreadStarter,
    ) {
        let wanted = wants_awake(keep_awake, status);
        let mut state = lock(&self.shared.awake);
        if !wanted {
            let released = state.guard.take();
            drop(state);
            drop(released);
            return;
        }
        let waiting = state
            .failed_at
            .is_some_and(|failed| failed.elapsed() < KEEP_AWAKE_RETRY);
        if state.guard.is_some() || state.acquiring || waiting {
            return;
        }
        state.acquiring = true;
        drop(state);
        let shared = Arc::clone(&self.shared);
        let spawned = starter.start("keep-awake", move || {
            let taken = (shared.acquirer)();
            shared.finish_acquire(taken);
        });
        if let Err(e) = spawned {
            tracing::warn!("could not start the keep-awake thread: {e}");
            self.shared.finish_acquire(None);
        }
    }

    /// Whether the coordinator was never started in this run (the first-run wizard is open).
    fn never_started(&self) -> bool {
        self.shared.is_idle()
    }

    /// The restart itself, on the calling thread: waits out a shutdown that is going, stops
    /// the coordinator (waiting for it to be down, so its ports are free, and for a job
    /// executor to have ended, so no job is rendered twice) and only then starts it with
    /// `args`. The state goes `Stopping`, `Stopped`, `Starting`, `Running`.
    fn restart_with(&self, args: ServeArgs) {
        self.shared.wait_while_stopping();
        if let Some(previous) = self.begin_stop() {
            finish_stop(&self.shared, previous, ExecutorWait::Forever);
        }
        self.start(args);
    }

    /// [`Self::restart_with`] for a restart nobody is watching (a remote administrator's): a
    /// start that fails (a port that is not free yet) is tried again, at most
    /// [`RESTART_RETRIES`] more times with the same arguments, so the administrator is not left
    /// locked out until someone presses Start on this computer.
    fn restart_unattended(&self, args: &ServeArgs) {
        self.restart_with(args.clone());
        let mut first = true;
        let outcome =
            crate::admin::restart::with_retries(RESTART_RETRIES, RESTART_RETRY_WAIT, || {
                // The first try is the start `restart_with` made; each retry starts again.
                if !std::mem::take(&mut first) {
                    self.start(args.clone());
                }
                while matches!(self.state(), CoordinatorState::Starting) {
                    std::thread::sleep(Duration::from_millis(100));
                }
                match self.state() {
                    CoordinatorState::Error(reason) => Err(reason),
                    _ => Ok(()),
                }
            });
        if let Err(reason) = outcome {
            tracing::warn!("admin restart: the coordinator could not be started again ({reason})");
        }
    }

    /// Builds the arguments from the settings as they are now and hands back the restart to run.
    /// The arguments are built first, so settings that cannot start a coordinator, or a
    /// coordinator that never started, are refused here and the coordinator keeps running.
    fn prepare_restart(&self) -> Result<crate::admin::restart::Restart, String> {
        if self.never_started() {
            return Err(NOT_RUNNING.to_owned());
        }
        let folder = folder().ok_or_else(|| NO_FOLDER.to_owned())?;
        let args = crate::settings::current().serve_args(folder.data_dir())?;
        let this = Self {
            shared: Arc::clone(&self.shared),
        };
        Ok(Box::new(move || this.restart_unattended(&args)))
    }

    /// Restarts on a thread of its own (the window's own request).
    fn spawn_restart(&self) -> Result<(), String> {
        // The one pending restart, like a remote administrator's: while one runs, this is
        // refused (the window shows the answer) instead of stopping the coordinator under it.
        crate::admin::restart::run_exclusive("coordinator-restart", Duration::ZERO, || {
            self.prepare_restart()
        })
    }

    /// The running `serve`, or the plain-words refusal.
    fn running(&self) -> Result<Arc<ServeHandle>, String> {
        let _ = self.state();
        self.shared
            .running_handle()
            .ok_or_else(|| NOT_RUNNING.to_owned())
    }
}

/// Takes the phase out of a slot shared by a stop thread and its starter.
fn take_slot(slot: &Mutex<Option<Phase>>) -> Option<Phase> {
    lock(slot).take()
}

/// Whether the computer should stay awake: the setting is on and the coordinator runs with a
/// device connected or a job waiting or rendering.
fn wants_awake(keep_awake: bool, status: &CoordinatorStatus) -> bool {
    keep_awake
        && status.state.is_running()
        && (status.devices.iter().any(|device| device.online)
            || status.jobs_running() + status.jobs_queued() > 0)
}

/// What a stop does about a job executor that is still rendering when the shutdown deadline
/// passes. The job is left `running` on disk, and the next `serve` on the same job folder queues
/// it again, so that `serve` must not start while the old executor still works on the job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExecutorWait {
    /// Stay in `Stopping` until the executor has ended (Stop, Restart: the job ends at its
    /// next slice boundary with its checkpoint written, and goes on after the start).
    Forever,
    /// Wait at most this long (Quit: the process ends in any case).
    UpTo(Duration),
}

/// What a stop needs of a running `serve`: [`ServeHandle`], and a stand-in in the tests.
trait Stoppable {
    /// Shuts `serve` down within `deadline` and says what had not ended.
    fn stop_within(&self, deadline: Duration) -> ShutdownReport;
    /// Waits up to `deadline` for the job executor; true when it ended.
    fn executor_ended_within(&self, deadline: Duration) -> bool;
}

impl Stoppable for ServeHandle {
    fn stop_within(&self, deadline: Duration) -> ShutdownReport {
        self.shutdown(deadline)
    }

    fn executor_ended_within(&self, deadline: Duration) -> bool {
        self.shutdown_handle().wait_job_executor(deadline)
    }
}

/// Shuts a running `serve` down, then acts on the report: a job executor that is still
/// rendering is waited for as `wait` says. Returns whether the executor had ended (true when
/// the report named no unfinished executor).
fn stop_serve(serve: &dyn Stoppable, wait: ExecutorWait) -> bool {
    let report = serve.stop_within(DEFAULT_SHUTDOWN_DEADLINE);
    if !report.job_executor_unfinished() {
        return true;
    }
    match wait {
        ExecutorWait::UpTo(limit) => {
            tracing::warn!("the job executor is still rendering; the stop waits for it");
            serve.executor_ended_within(limit)
        }
        ExecutorWait::Forever => {
            tracing::info!(
                "the job executor is still rendering; the stop waits for its job to end"
            );
            while !serve.executor_ended_within(EXECUTOR_SLICE) {
                tracing::info!("still waiting for the job executor to end");
            }
            true
        }
    }
}

/// Ends what [`LocalBackend::begin_stop`] took out of the phase, then reports `Stopped`. The
/// state stays `Stopping` until the job executor has ended, as `wait` says.
fn finish_stop(shared: &Shared, previous: Phase, wait: ExecutorWait) {
    let serve = match previous {
        Phase::Running(handle) => Some(handle),
        Phase::Starting(mut starting) => {
            starting.cancel();
            // A start that finished just before the cancel arrived still has to be stopped.
            let finished = match wait {
                ExecutorWait::Forever => Some(starting.wait()),
                ExecutorWait::UpTo(limit) => starting.wait_timeout(limit),
            };
            finished.and_then(Result::ok).map(Arc::new)
        }
        Phase::Idle | Phase::Stopping | Phase::Stopped | Phase::Failed(_) => None,
    };
    stop_then_report(
        shared,
        serve.as_deref().map(|serve| serve as &dyn Stoppable),
        wait,
    );
}

/// Stops `serve`, if there is one, and only then reports `Stopped`.
fn stop_then_report(shared: &Shared, serve: Option<&dyn Stoppable>, wait: ExecutorWait) {
    if let Some(serve) = serve {
        stop_serve(serve, wait);
    }
    shared.set_phase(Phase::Stopped);
}

impl CoordinatorBackend for LocalBackend {
    fn status(&self) -> CoordinatorStatus {
        let state = self.state();
        let handle = self.shared.running_handle();
        handle.map_or_else(
            || {
                CoordinatorStatus::minimal(
                    control_status::configured_display_name(),
                    env!("CARGO_PKG_VERSION"),
                    PROTOCOL_VERSION,
                    state,
                )
            },
            |handle| control_status::latest(&handle),
        )
    }

    fn events(&self) -> EventReceiver {
        self.shared.events.subscribe()
    }

    fn logs(&self, min: tracing::Level, limit: usize) -> Vec<LogLine> {
        crate::settings::log::recent(min, limit)
    }

    fn issue_token(&self, role: PeerRole, default_name: &str) -> Result<IssuedToken, String> {
        self.running()?.issue_token(role, default_name)
    }

    fn cancel_token(&self, id: TokenId) -> Result<(), String> {
        self.running()?.cancel_token(id);
        Ok(())
    }

    fn revoke(&self, fp: &Fingerprint) -> Result<(), String> {
        self.running()?.revoke(fp)
    }

    fn rename(&self, fp: &Fingerprint, name: &str) -> Result<(), String> {
        self.running()?.rename(fp, name)
    }

    fn cancel_job(&self, id: JobId) -> Result<(), String> {
        self.running()?.cancel_job(id)
    }

    fn delete_job(&self, id: JobId) -> Result<(), String> {
        self.running()?.delete_job(id)
    }

    fn disconnect_worker(&self, fp: &Fingerprint) -> Result<(), String> {
        self.running()?.disconnect_worker(fp)
    }

    /// Validates and saves through `crate::settings::apply_patch` (which announces the change
    /// as a `SettingsChanged` event; it works while the coordinator is stopped too), then
    /// applies live what is cheap: the whole-image knobs and the jobs per device. The rest
    /// waits for a restart.
    fn apply_settings(&self, patch: &SettingsPatch) -> Result<(), String> {
        // What a running coordinator can take without a restart is applied under the same lock
        // as the save, from the saved values (`ServeCore::apply_settings`).
        self.running().map_or_else(
            |_| crate::settings::apply_patch(patch),
            |handle| handle.apply_settings(patch),
        )
    }

    /// Stops the coordinator and starts it again with the settings as they are now
    /// (`crate::settings::current().serve_args(data_dir)`). Returns at once: the stop and the
    /// start run on a thread of their own and show as the state changes. The arguments are
    /// built first, so settings that cannot start a coordinator are refused here and the
    /// coordinator keeps running.
    fn restart(&self) -> Result<(), String> {
        let outcome = self.spawn_restart();
        if let Some(handle) = self.shared.running_handle() {
            handle.audit(
                crate::control::audit::LOCAL_ADMIN,
                crate::control::audit::AdminActionKind::Restart,
                "the coordinator",
                &outcome,
            );
        }
        outcome
    }

    /// Applies "accept any client certificate" to the running `serve` at once (a stopped
    /// coordinator reads the saved setting when it starts).
    fn set_accept_any_certificate(&self, on: bool) -> Result<bool, String> {
        self.shared
            .running_handle()
            .map_or(Ok(false), |handle| handle.set_accept_any_certificate(on))
    }

    /// What the running `serve` was started with that only a restart changes.
    fn start_values(&self) -> Option<crate::control::status::StartValues> {
        self.shared
            .running_handle()
            .map(|handle| handle.info.running.start.clone())
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::local()
    }
}

#[cfg(test)]
mod tests;
