//! Starting `serve` in the background and stopping it again.
//!
//! # Stopping
//!
//! [`ShutdownHandle::shutdown`] (also [`super::ServeHandle::shutdown`]) does, in this order:
//!
//! 1. raises every listener's [`ListenerStop`] (viewer, worker port and both enrollment
//!    listeners) so no new connection is accepted and the ports are freed, and closes the
//!    access switches (the announcement ends with its goodbye);
//! 2. removes every joined worker from the registry and closes every socket still in a
//!    handshake (worker side) or served (viewer side), which makes the threads blocked on
//!    them return;
//! 3. tells the certificate address watch to end (it is joined in step 6, so a check that
//!    hangs cannot hold the shutdown);
//! 4. asks the job executor to stop and cancels the shader warm-up after its current step
//!    (`worker` builds);
//! 5. stops the coordinator's batch router on a helper thread (`worker` builds): by then the
//!    sockets are closed, so the remote batch lanes end at once, and the own lane cancels
//!    within 10 s;
//! 6. waits, until the deadline, for the accept-loop threads, for the connection sets to
//!    empty, for the address watch, for the job executor, for the warm-up and for the batch
//!    router.
//!
//! # What survives a timeout
//!
//! The call returns when the deadline passes and names what had not ended
//! ([`ShutdownReport::unfinished`]); every wait in step 6 ends at the deadline, so the call
//! takes about the deadline at most, apart from the few steps before it that do not wait on
//! anything outside this process. Listeners were already told to stop in step 1, so they end
//! on their own. What can still run:
//!
//! - the address watch, while one certificate check is still running (it is detached and ends
//!   with that check);
//! - the shader warm-up, while one compile in the driver is still running (a start in the same
//!   process queues behind it);
//! - a connection thread in the middle of a render: its socket is closed, so it stops at
//!   its next write, but a trace that is already running finishes that batch first;
//! - the job executor, while it renders a job. The job is left `running` on disk and the
//!   next start puts it back in the queue with the restart note (see
//!   [`crate::jobs::JobService::shutdown`]); finished jobs and their pictures are
//!   untouched;
//!
//! The two enrollment listeners and the worker port belong to the access switches
//! ([`super::live_access`]), which close and open them while the coordinator runs. Shutdown stops
//! what runs at that moment, forbids later switch changes and waits for those accept threads like
//! for the others, so their ports are free when it returns.
//!
//! The process may exit while those run; nothing they hold needs saving.

use crate::{
    blocks::thread_start::{SystemThreads, ThreadStarter, spawn_named},
    cli::ServeArgs,
    control::shutdown::{ConnectionSet, Latch, ListenerStop},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};

use super::{ServeHandle, live_access::LiveAccess};

/// How long the headless command waits for a shutdown after Ctrl-C or SIGTERM.
pub const DEFAULT_SHUTDOWN_DEADLINE: Duration = Duration::from_secs(10);

/// How long a start that was cancelled (or whose receiver went away) waits for its own
/// shutdown.
const ABANDONED_START_DEADLINE: Duration = Duration::from_secs(5);

/// What [`ShutdownHandle::shutdown`] could not finish before its deadline. Empty when
/// everything ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShutdownReport {
    /// Names of the parts that were still running at the deadline, for the log.
    pub unfinished: Vec<&'static str>,
}

/// How [`ShutdownReport::unfinished`] names the job executor.
const JOB_EXECUTOR: &str = "job executor";

/// How [`ShutdownReport::unfinished`] names the certificate address watch, whose check (it may
/// reissue the certificate) was still running at the deadline.
const ADDRESS_WATCH: &str = "address watch";

/// How [`ShutdownReport::unfinished`] names the shader warm-up, which a compile in the driver
/// can keep busy past the deadline. A start in the same process queues behind it.
#[cfg(feature = "worker")]
const WARMUP: &str = "shader warm-up";

impl ShutdownReport {
    /// Whether everything ended before the deadline.
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.unfinished.is_empty()
    }

    /// Whether the job executor was still rendering at the deadline. The job is then left
    /// `running` on disk, so a second `serve` on the same job folder must wait for the executor
    /// ([`ShutdownHandle::wait_job_executor`]) before it opens that folder.
    #[must_use]
    pub fn job_executor_unfinished(&self) -> bool {
        self.unfinished.contains(&JOB_EXECUTOR)
    }
}

/// Everything shutdown has to stop, collected by [`super::start`] while it brings the
/// listeners up.
pub(super) struct Lifecycle {
    /// The viewer listener's stop.
    listeners: Vec<ListenerStop>,
    /// The enrollment listeners and the worker port, which the access switches close and open
    /// while the coordinator runs; shutdown stops what runs then.
    access: Arc<LiveAccess>,
    /// The accept-loop threads whose end is waited for, by name.
    loops: Vec<(&'static str, Latch)>,
    /// The sockets that are closed at shutdown, by name.
    connections: Vec<(&'static str, ConnectionSet)>,
    /// The joined workers, removed at shutdown.
    #[cfg(feature = "worker")]
    registry: Option<Arc<crate::coordinator::Registry>>,
    /// The job service and the warm-up of the own lane (opened when the lane is first on),
    /// stopped at shutdown.
    #[cfg(feature = "worker")]
    render: Option<Arc<super::live_render::LiveRender>>,
    /// The coordinator's batch router, stopped at shutdown.
    #[cfg(feature = "worker")]
    router: Option<Arc<crate::coordinator::Router>>,
    /// The server-certificate address watch, stopped at shutdown (`None` without TLS).
    watch: Mutex<Option<crate::certs::AddressWatch>>,
    /// Set by the first shutdown call.
    started: AtomicBool,
    /// Raised when that call has finished (clean or at its deadline).
    finished: Latch,
    /// What the first call reported, for a second caller.
    report: Mutex<Option<ShutdownReport>>,
}

impl Lifecycle {
    /// An empty lifecycle.
    pub(super) fn new() -> Self {
        Self {
            listeners: Vec::new(),
            access: Arc::new(LiveAccess::default()),
            loops: Vec::new(),
            connections: Vec::new(),
            #[cfg(feature = "worker")]
            registry: None,
            #[cfg(feature = "worker")]
            render: None,
            #[cfg(feature = "worker")]
            router: None,
            watch: Mutex::new(None),
            started: AtomicBool::new(false),
            finished: Latch::new(),
            report: Mutex::new(None),
        }
    }

    /// Records a listener that has an accept-loop thread signalling `exited`.
    pub(super) fn add_loop(&mut self, name: &'static str, stop: ListenerStop, exited: Latch) {
        self.listeners.push(stop);
        self.loops.push((name, exited));
    }

    /// The access switches, which own the enrollment listeners and the worker port.
    pub(super) const fn access(&self) -> &Arc<LiveAccess> {
        &self.access
    }

    /// Records the running certificate address watch.
    pub(super) fn set_watch(&self, watch: crate::certs::AddressWatch) {
        *crate::blocks::lock::lock(&self.watch) = Some(watch);
    }

    /// Records a set of sockets to close at shutdown.
    pub(super) fn add_connections(&mut self, name: &'static str, set: ConnectionSet) {
        self.connections.push((name, set));
    }

    /// Records the joined-worker registry.
    #[cfg(feature = "worker")]
    pub(super) fn set_registry(&mut self, registry: Option<Arc<crate::coordinator::Registry>>) {
        self.registry = registry;
    }

    /// Records the own lane's job service and warm-up.
    #[cfg(feature = "worker")]
    pub(super) fn set_render(&mut self, render: Arc<super::live_render::LiveRender>) {
        self.render = Some(render);
    }

    /// Records the coordinator's batch router.
    #[cfg(feature = "worker")]
    pub(super) fn set_router(&mut self, router: Option<Arc<crate::coordinator::Router>>) {
        self.router = router;
    }

    /// Whether a shutdown has begun.
    fn is_started(&self) -> bool {
        self.started.load(Ordering::Acquire)
    }

    /// Removes every joined worker from the registry, which closes the idle ones.
    #[cfg(feature = "worker")]
    fn drop_joined_workers(&self) {
        if let Some(registry) = &self.registry {
            for (info, _idle) in registry.workers() {
                registry.remove(info.worker_id, "the coordinator is shutting down");
            }
        }
    }

    /// Tells the job executor to stop after its current job and the warm-up after its current
    /// step; nothing of the own lane opens after this.
    #[cfg(feature = "worker")]
    fn request_job_stop(&self) {
        if let Some(render) = &self.render {
            render.close();
        }
    }

    /// Stops the batch router on a helper thread named `batch-router-stop` and returns the
    /// latch raised when it has stopped (raised at once when there is no router).
    #[cfg(feature = "worker")]
    fn start_router_stop(&self) -> Latch {
        let stopped = Latch::new();
        let Some(router) = self.router.clone() else {
            stopped.set();
            return stopped;
        };
        let guard = stopped.exit_guard();
        let spawned = spawn_named("batch-router-stop", move || {
            let _exit = guard;
            router.stop();
        });
        if let Err(error) = spawned {
            tracing::warn!(
                "pleochroma-worker serve: the batch router stop did not start ({error})"
            );
        }
        stopped
    }

    /// Waits for the job executor until `end`; `true` when it ended (or there is none).
    #[cfg(feature = "worker")]
    fn job_executor_ended(&self, end: Instant) -> bool {
        self.render
            .as_ref()
            .is_none_or(|render| render.jobs_ended(end))
    }

    /// Waits for the shader warm-up thread until `end`; `true` when it ended (or there is none).
    #[cfg(feature = "worker")]
    fn warmup_ended(&self, end: Instant) -> bool {
        self.render
            .as_ref()
            .is_none_or(|render| render.warmup_ended(end))
    }

    /// Waits up to `deadline` for the job executor; `true` when it ended (or there is none).
    /// For a caller whose shutdown reported `"job executor"` unfinished and that must not go on
    /// (start a second `serve` on the same job folder) while a job still renders.
    ///
    /// Only a `worker` build has a job executor, so only it has this call.
    #[cfg(feature = "worker")]
    pub(super) fn wait_job_executor(&self, deadline: Duration) -> bool {
        let now = Instant::now();
        let end = now
            .checked_add(deadline)
            .unwrap_or_else(|| now + Duration::from_hours(365 * 24));
        self.job_executor_ended(end)
    }

    pub(super) fn shutdown(&self, deadline: Duration) -> ShutdownReport {
        let now = Instant::now();
        let end = now
            .checked_add(deadline)
            .unwrap_or_else(|| now + Duration::from_hours(365 * 24));
        if self.started.swap(true, Ordering::AcqRel) {
            // Another caller is shutting down (or already did): wait for it, no more.
            // The report below says whether the other call finished, so the flag is not needed.
            let _ = self.finished.wait_until(end);
            return crate::blocks::lock::lock(&self.report)
                .clone()
                .unwrap_or_else(|| ShutdownReport {
                    unfinished: vec!["shutdown (still running in another call)"],
                });
        }
        tracing::info!("pleochroma-worker serve: shutting down");

        for stop in &self.listeners {
            stop.stop();
        }
        // The enrollment listeners and the worker port; no switch can open one again after this.
        let stopped = self.access.stop_all();
        #[cfg(feature = "worker")]
        self.drop_joined_workers();
        for (_, set) in &self.connections {
            set.close_all();
        }
        // The address watch ends once the sockets are closed; its join is bounded by the
        // deadline below, so a certificate check that hangs cannot hold the shutdown.
        let mut watch = crate::blocks::lock::lock(&self.watch).take();
        if let Some(watch) = &mut watch {
            watch.signal_stop();
        }
        #[cfg(feature = "worker")]
        self.request_job_stop();
        #[cfg(feature = "worker")]
        let router_stopped = self.start_router_stop();

        let mut unfinished = Vec::new();
        for (name, exited) in self.loops.iter().chain(&stopped.loops) {
            if !exited.wait_until(end) {
                unfinished.push(*name);
            }
        }
        for (name, set) in self.connections.iter().chain(&stopped.connections) {
            if !set.wait_empty(end) {
                unfinished.push(*name);
            }
        }
        if let Some(watch) = &mut watch
            && !watch.wait_ended(end)
        {
            unfinished.push(ADDRESS_WATCH);
        }
        #[cfg(feature = "worker")]
        if !self.job_executor_ended(end) {
            unfinished.push(JOB_EXECUTOR);
        }
        #[cfg(feature = "worker")]
        if !self.warmup_ended(end) {
            unfinished.push(WARMUP);
        }
        #[cfg(feature = "worker")]
        if !router_stopped.wait_until(end) {
            unfinished.push("batch router");
        }

        let report = ShutdownReport { unfinished };
        if report.is_clean() {
            tracing::info!("pleochroma-worker serve: shut down");
        } else {
            tracing::warn!(
                "pleochroma-worker serve: shutdown deadline passed with {:?} still running",
                report.unfinished
            );
        }
        *crate::blocks::lock::lock(&self.report) = Some(report.clone());
        self.finished.set();
        report
    }
}

/// A cheap, cloneable, thread-safe way to shut a running `serve` down, for a thread that
/// does not own the [`ServeHandle`] (the headless signal thread, a window's close button).
#[derive(Clone)]
pub struct ShutdownHandle {
    lifecycle: Arc<Lifecycle>,
}

impl ShutdownHandle {
    pub(super) const fn new(lifecycle: Arc<Lifecycle>) -> Self {
        Self { lifecycle }
    }

    /// Shuts `serve` down and waits up to `deadline` (see the module doc comment for the order and
    /// for what survives a timeout).
    ///
    /// Calling it again, from any clone, waits for the first call and returns its report.
    #[must_use]
    pub fn shutdown(&self, deadline: Duration) -> ShutdownReport {
        self.lifecycle.shutdown(deadline)
    }

    /// Waits up to `deadline` for the job executor to end, after a [`Self::shutdown`] that named
    /// `"job executor"` in [`ShutdownReport::unfinished`]. `true` when it ended (or there is none).
    ///
    /// A window that goes on to start another `serve` on the same job folder waits for this
    /// first, so one job is never rendered by two executors.
    #[cfg(feature = "worker")]
    #[must_use]
    pub fn wait_job_executor(&self, deadline: Duration) -> bool {
        self.lifecycle.wait_job_executor(deadline)
    }

    /// Whether a shutdown has begun.
    #[must_use]
    pub fn is_shutting_down(&self) -> bool {
        self.lifecycle.is_started()
    }

    /// Blocks until the shutdown that has begun is finished (it is bounded by that call's
    /// own deadline). Returns at once when none has begun.
    pub fn wait_finished(&self) {
        if self.is_shutting_down() {
            self.lifecycle.finished.wait();
        }
    }
}

/// A `serve` that is still starting, returned at once by [`start_background`].
///
/// Starting can take seconds (the GPU is acquired and a render split is calibrated before
/// the listeners open), so a window shows "Starting..." and polls this.
pub struct StartingServe {
    rx: Receiver<Result<ServeHandle, String>>,
    cancelled: Arc<AtomicBool>,
    undone: UndoneStart,
    taken: bool,
}

/// What a start that was cancelled left behind once it was shut down again: the address its
/// viewer listener had bound and what the shutdown reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancelledStart {
    /// The viewer address that was bound (and must refuse connections now).
    pub addr: std::net::SocketAddr,
    /// What the undoing shutdown reported; clean when nothing is left running.
    pub report: ShutdownReport,
}

/// Where the start-up thread and [`StartingServe::settle`] leave the [`CancelledStart`].
type UndoneStart = Arc<Mutex<Option<CancelledStart>>>;

/// Shuts a started `handle` down because its start was cancelled, and records what that left.
fn undo_start(handle: &ServeHandle, undone: &UndoneStart) {
    let addr = handle.viewer_addr;
    let report = handle.shutdown(ABANDONED_START_DEADLINE);
    *crate::blocks::lock::lock(undone) = Some(CancelledStart { addr, report });
}

impl StartingServe {
    /// The typed outcome of a cancelled start, once it has been undone: the address that was
    /// bound and the [`ShutdownReport`] of undoing it. `None` before that, or when the start
    /// failed or was never cancelled. Take it after [`Self::wait`]/[`Self::poll`] reported the
    /// cancellation.
    #[must_use]
    pub fn cancelled_start(&self) -> Option<CancelledStart> {
        crate::blocks::lock::lock(&self.undone).clone()
    }

    /// A start whose outcome arrives on `rx` (the serve tests send it by hand; they need the
    /// `worker` feature).
    #[cfg(all(test, feature = "worker"))]
    pub(super) fn from_channel(rx: Receiver<Result<ServeHandle, String>>) -> Self {
        Self {
            rx,
            cancelled: Arc::new(AtomicBool::new(false)),
            undone: Arc::new(Mutex::new(None)),
            taken: false,
        }
    }

    /// The outcome as the caller must see it: a start that finished before [`Self::cancel`] was
    /// seen by the start-up thread arrives as a running coordinator, which is shut down here
    /// and reported as cancelled, as the documentation of [`Self::cancel`] promises.
    fn settle(&self, result: Result<ServeHandle, String>) -> Result<ServeHandle, String> {
        match result {
            Ok(handle) if self.cancelled.load(Ordering::Acquire) => {
                undo_start(&handle, &self.undone);
                Err("starting was cancelled".to_owned())
            }
            other => other,
        }
    }

    /// `None` while it is still starting; then, exactly once, the outcome. Never blocks.
    pub fn poll(&mut self) -> Option<Result<ServeHandle, String>> {
        if self.taken {
            return None;
        }
        match self.rx.try_recv() {
            Ok(result) => {
                self.taken = true;
                Some(self.settle(result))
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.taken = true;
                Some(Err("the start-up thread ended without a result".to_owned()))
            }
        }
    }

    /// Blocks until the start has finished.
    ///
    /// # Errors
    ///
    /// What [`super::start`] returns, or a message if the start was cancelled or its thread
    /// ended without a result.
    pub fn wait(self) -> Result<ServeHandle, String> {
        let result = self
            .rx
            .recv()
            .unwrap_or_else(|_| Err("the start-up thread ended without a result".to_owned()));
        self.settle(result)
    }

    /// [`Self::wait`] for at most `limit`. `None` when the start is still going (it goes on and
    /// undoes itself when it was cancelled, see [`Self::cancel`]) or the outcome was taken.
    pub fn wait_timeout(&mut self, limit: Duration) -> Option<Result<ServeHandle, String>> {
        if self.taken {
            return None;
        }
        match self.rx.recv_timeout(limit) {
            Ok(result) => {
                self.taken = true;
                Some(self.settle(result))
            }
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.taken = true;
                Some(Err("the start-up thread ended without a result".to_owned()))
            }
        }
    }

    /// Asks the start to be undone: when it has finished, whatever it started is shut down
    /// again and [`Self::poll`] reports an error, also when the start finished before this call
    /// and its result is still waiting to be received. Does nothing after the outcome was taken.
    /// A `StartingServe` dropped unreceived leaves nothing running either: the result is dropped
    /// with the channel, and a [`ServeHandle`] shuts down when dropped.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

/// Starts `serve` on a thread of its own and returns at once, so the caller can show "Starting..."
/// and poll [`StartingServe::poll`].
///
/// [`super::start`] does the same work on the calling thread.
#[must_use]
pub fn start_background(args: ServeArgs) -> StartingServe {
    spawn_start(args, || {})
}

/// [`start_background`] where `before` runs on the start-up thread first (tests hold the
/// start there).
pub fn spawn_start(args: ServeArgs, before: impl FnOnce() + Send + 'static) -> StartingServe {
    spawn_start_with(&SystemThreads, args, before)
}

/// [`spawn_start`] with the step that starts the thread given. A refused start is the answer
/// of the returned [`StartingServe`]: its error says the start-up thread did not start.
pub(super) fn spawn_start_with(
    starter: &impl ThreadStarter,
    args: ServeArgs,
    before: impl FnOnce() + Send + 'static,
) -> StartingServe {
    let (tx, rx) = mpsc::channel();
    let cancelled = Arc::new(AtomicBool::new(false));
    let thread_cancelled = Arc::clone(&cancelled);
    let thread_tx = tx.clone();
    let undone: UndoneStart = Arc::new(Mutex::new(None));
    let thread_undone = Arc::clone(&undone);
    let spawned = starter.start("serve-start", move || {
        before();
        let result = match super::start(&args) {
            Ok(handle) if thread_cancelled.load(Ordering::Acquire) => {
                undo_start(&handle, &thread_undone);
                Err("starting was cancelled".to_owned())
            }
            other => other,
        };
        if let Err(unreceived) = thread_tx.send(result)
            && let Ok(handle) = unreceived.0
        {
            // Nobody is waiting any more: do not leave a coordinator running unseen.
            let _ = handle.shutdown(ABANDONED_START_DEADLINE);
        }
    });
    if let Err(error) = spawned {
        let _ = tx.send(Err(format!("could not start the start-up thread: {error}")));
    }
    StartingServe {
        rx,
        cancelled,
        undone,
        taken: false,
    }
}

/// The headless run.
///
/// Starts `serve`, serves until `until` returns (Ctrl-C or SIGTERM in the command line program),
/// then shuts down within [`DEFAULT_SHUTDOWN_DEADLINE`] and returns, so the process exits with
/// status 0.
///
/// `until` runs on a thread of its own and blocks until a stop is wanted.
///
/// # Errors
///
/// What [`super::start`] returns, or a message if the viewer accept loop ended without a
/// shutdown having been asked for.
pub fn run_until(args: &ServeArgs, until: impl FnOnce() + Send + 'static) -> Result<(), String> {
    let handle = start_background(args.clone()).wait()?;
    let stopper = handle.shutdown_handle();
    let signal_stopper = stopper.clone();
    spawn_named("serve-stop", move || {
        until();
        tracing::info!("pleochroma-worker serve: stop requested");
        let _ = signal_stopper.shutdown(DEFAULT_SHUTDOWN_DEADLINE);
    })
    .map_err(|e| format!("could not start the shutdown thread: {e}"))?;
    handle.wait();
    if !stopper.is_shutting_down() {
        return Err("the viewer accept loop ended unexpectedly".to_owned());
    }
    // The viewer loop is the first thing shutdown ends; the rest is still being stopped.
    stopper.wait_finished();
    Ok(())
}

#[cfg(all(test, feature = "worker"))]
mod tests {
    use crate::test_support::{
        TempDir,
        args::{empty_library, insecure_args},
    };

    /// A viewer address that is taken still fails the start itself, with the address and the
    /// bind error, although the listeners are served and announced only at the end of the
    /// start. Fails when the bind moves to the accept thread.
    #[test]
    fn the_shutdown_ends_the_watch_after_the_sockets_and_waits_for_it_only_until_the_deadline() {
        let source = include_str!("lifecycle.rs").replace('\r', "");
        let production = source
            .split("#[cfg(all(test, feature = \"worker\"))]\nmod tests")
            .next()
            .expect("the code before the tests");
        let at = |needle: &str| production.find(needle).expect("the shutdown step");
        let closed = at("set.close_all();");
        let signalled = at("watch.signal_stop();");
        let joined = at("!watch.wait_ended(end)");
        assert!(closed < signalled && signalled < joined);
        assert!(
            !production.contains("watch.stop()"),
            "the unbounded join of the watch is back"
        );
    }

    #[test]
    fn an_address_already_in_use_fails_the_start_with_the_bind_error() {
        let _no_store = crate::settings::absent_for_test();
        let taken = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        let address = taken.local_addr().expect("its address").to_string();
        let dir = TempDir::new("viewer-port-taken");
        let mut args = insecure_args(empty_library(&dir, "library.sqlite"));
        args.bind.clone_from(&address);

        let Err(message) = crate::serve::start(&args) else {
            panic!("a taken port must fail the start");
        };

        let expected = format!("failed to bind {address}: ");
        assert!(message.starts_with(&expected), "{message}");
    }
}
