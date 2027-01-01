//! The router: the one object the viewer sessions and the lane threads share.
//!
//! [`Router`] keeps all batch state in one [`RouterState`] behind a mutex and a condition
//! variable. A manager thread named `batch-router` starts lanes on demand (a checkout of a joined
//! computer's connection, or the coordinator's own lane), runs the state's timers and joins the
//! lane threads that ended. The state mutex is never held while the registry is asked, a lane is
//! started or a thread is joined.

use super::{
    lane::{LaneEvent, LaneSink, LaneThreads, PendingLane},
    own::prepare_own,
    remote::prepare_remote,
    state::RouterState,
};
use crate::{
    blocks::{lock::lock, thread_start::SystemThreads},
    coordinator::{
        LaneKey, LaneTimeouts, Registry,
        job::{LoadBook, OwnLaneSlot},
    },
    serve::{Outgoing, PipelineEnv, QueuedBatch, local_render_capability, stream_hub::BatchSetup},
};
use std::{
    collections::BTreeMap,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// A started lane thread, with the machine and the generation of the lane it serves.
struct RunningLane {
    /// The machine.
    key: LaneKey,
    /// The generation the state gave the lane (see `RouterState::add_lane`).
    generation: u64,
    /// The thread.
    handle: JoinHandle<()>,
}

/// The coordinator's own lane setting: what `serve --render` gives the in-process pipeline.
struct OwnSetting {
    /// The coordinator's own lane, which can be switched while it runs; read each time the
    /// lane is opened.
    slot: Arc<OwnLaneSlot>,
    /// The coordinator's stream hub.
    setup: Arc<BatchSetup>,
}

/// The batch credits a viewer connection was granted at its handshake. The connection holds it
/// until it ends: dropping it gives the connection's place in the credit share back.
pub struct CreditGrant {
    credits: u16,
    router: Arc<Router>,
}

impl CreditGrant {
    /// The credits granted.
    #[must_use]
    pub const fn credits(&self) -> u16 {
        self.credits
    }
}

impl Drop for CreditGrant {
    fn drop(&mut self) {
        self.router.with_state(RouterState::release_grant);
    }
}

/// The coordinator's batch router.
///
/// Viewer sessions submit batches into it and receive the answers over a channel; lane threads
/// report their events into it. See the module documentation of `batch` for the design.
pub struct Router {
    /// All router state; see [`RouterState`].
    state: Mutex<RouterState>,
    /// Wakes the manager thread when something changed.
    wake: Condvar,
    /// The joined computers, when the coordinator has a registry.
    registry: Option<Arc<Registry>>,
    /// The own lane, when the coordinator renders itself or can be switched to.
    own: Option<OwnSetting>,
    /// The generation of the own lane's setting the open own lane was started from; the lane
    /// is retired when the setting has moved on.
    own_started: Mutex<Option<u64>>,
    /// Deadlines of a remote lane.
    timeouts: LaneTimeouts,
    /// The manager thread, until `stop` takes it.
    manager: Mutex<Option<JoinHandle<()>>>,
    /// The threads of the started lanes, until the manager joins them.
    lanes: Mutex<Vec<RunningLane>>,
    /// Set once by `stop`.
    stopping: AtomicBool,
    /// How often [`Self::wake_manager`] ran, for a test that has to tell its notification
    /// from a spurious wake.
    #[cfg(test)]
    notified: std::sync::atomic::AtomicUsize,
    /// Starts the manager and the lane threads.
    threads: Arc<dyn LaneThreads>,
}

impl Router {
    /// Starts the router and its manager thread.
    ///
    /// # Errors
    ///
    /// The reason when the operating system refuses the manager thread: a router without its
    /// manager starts no lane and fails no waiting picture, so the coordinator must not run
    /// with one.
    pub(in crate::coordinator) fn new(
        registry: Option<Arc<Registry>>,
        own: Option<(Arc<OwnLaneSlot>, Arc<BatchSetup>)>,
        load: Arc<LoadBook>,
        timeouts: LaneTimeouts,
    ) -> Result<Arc<Self>, String> {
        Self::start(registry, own, load, timeouts, Arc::new(SystemThreads))
    }

    /// [`Self::new`] with the starter of the manager and lane threads given.
    pub(super) fn start(
        registry: Option<Arc<Registry>>,
        own: Option<(Arc<OwnLaneSlot>, Arc<BatchSetup>)>,
        load: Arc<LoadBook>,
        timeouts: LaneTimeouts,
        threads: Arc<dyn LaneThreads>,
    ) -> Result<Arc<Self>, String> {
        let router = Self::build(registry, own, load, timeouts, threads);
        let weak = Arc::downgrade(&router);
        let handle = router
            .threads
            .start("batch-router", Box::new(move || manager_loop(&weak)))
            .map_err(|error| format!("the batch router thread did not start: {error}"))?;
        *lock(&router.manager) = Some(handle);
        Ok(router)
    }

    /// A router with no manager thread yet.
    pub(super) fn build(
        registry: Option<Arc<Registry>>,
        own: Option<(Arc<OwnLaneSlot>, Arc<BatchSetup>)>,
        load: Arc<LoadBook>,
        timeouts: LaneTimeouts,
        threads: Arc<dyn LaneThreads>,
    ) -> Arc<Self> {
        let own = own.map(|(slot, setup)| OwnSetting { slot, setup });
        Arc::new(Self {
            state: Mutex::new(RouterState::new(load)),
            wake: Condvar::new(),
            registry,
            own,
            own_started: Mutex::new(None),
            timeouts,
            manager: Mutex::new(None),
            lanes: Mutex::new(Vec::new()),
            stopping: AtomicBool::new(false),
            #[cfg(test)]
            notified: std::sync::atomic::AtomicUsize::new(0),
            threads,
        })
    }

    /// How long a viewer connection's batch session stays up with nothing in flight: the own
    /// lane's setting, the default where the router has none.
    pub fn linger(&self) -> Duration {
        self.own
            .as_ref()
            .map_or(crate::serve::stream_hub::DEFAULT_LINGER, |own| {
                own.setup.linger()
            })
    }

    /// Registers a viewer connection; its events arrive on the returned channel.
    pub(super) fn open_session(&self) -> (u64, mpsc::Receiver<Outgoing>) {
        let (tx, rx) = mpsc::channel();
        let conn = self.with_state(|state| state.open_session(tx));
        (conn, rx)
    }

    /// Queues one admitted viewer batch.
    pub(super) fn submit(&self, conn: u64, batch: QueuedBatch) {
        self.with_state(|state| state.submit(conn, batch, Instant::now()));
        self.wake_manager();
    }

    /// A viewer cancelled the batch `request_id`.
    pub(super) fn cancel(&self, conn: u64, request_id: u32) {
        self.with_state(|state| state.cancel(conn, request_id, Instant::now()));
        self.wake_manager();
    }

    /// A viewer connection ended; its queued items are dropped and its lane requests cancelled.
    pub(super) fn close_session(&self, conn: u64) {
        self.with_state(|state| state.close_session(conn, Instant::now()));
        self.wake_manager();
    }

    /// The router-wide traced sample total; it never falls.
    pub(super) fn traced_total(&self) -> u32 {
        self.with_state(|state| state.traced_total())
    }

    /// The router-wide traced row total; it never falls.
    pub(super) fn traced_rows(&self) -> u64 {
        self.with_state(|state| state.traced_rows())
    }

    /// The samples of the answered items of `conn`.
    pub(super) fn session_samples(&self, conn: u64) -> u32 {
        self.with_state(|state| state.session_samples(conn))
    }

    /// Grants the credits to a viewer connection starting now and counts the connection as a
    /// holder of a grant until the returned [`CreditGrant`] is dropped (when the connection
    /// ends), so the next connection's share is divided among the connections that really hold
    /// one.
    ///
    /// A share of every lane window the coordinator has or can open, never fewer than four.
    #[must_use]
    pub fn grant_credits(self: &Arc<Self>) -> CreditGrant {
        let candidates = self.machines();
        let credits = self.with_state(|state| {
            let mut pending: u32 = candidates
                .iter()
                .filter(|(key, _)| !state.has_lane(key))
                .map(|(_, credits)| u32::from(*credits))
                .sum();
            if let Some(own) = &self.own
                && own.slot.current().is_some()
                && !state.has_lane(&LaneKey::Own)
            {
                pending += u32::from(own.setup.credits_for_new_connection());
            }
            let credits = state.credits_for_new_connection(pending);
            state.add_grant();
            credits
        });
        CreditGrant {
            credits,
            router: Arc::clone(self),
        }
    }

    /// Stops every lane, closes every session and joins every thread.
    ///
    /// Idempotent: only the first call does the work. No lock is held while joining, because a
    /// lane thread may be waiting for the state mutex inside its event call.
    pub fn stop(&self) {
        if self.stopping.swap(true, Ordering::AcqRel) {
            return;
        }
        self.with_state(RouterState::stop_all);
        self.wake_manager();
        let manager = lock(&self.manager).take();
        if let Some(handle) = manager
            && handle.thread().id() != thread::current().id()
        {
            let _ = handle.join();
        }
        let lanes = std::mem::take(&mut *lock(&self.lanes));
        for lane in lanes {
            if lane.handle.join().is_err() {
                tracing::warn!(
                    "coordinator: the batch lane thread of {} panicked",
                    lane.key
                );
            }
        }
    }

    /// Runs `f` on the state under its mutex.
    pub(super) fn with_state<R>(&self, f: impl FnOnce(&mut RouterState) -> R) -> R {
        f(&mut lock(&self.state))
    }

    /// The joined machines that can take batches, with their largest credit grant.
    fn machines(&self) -> BTreeMap<LaneKey, u16> {
        let mut machines = BTreeMap::new();
        let Some(registry) = &self.registry else {
            return machines;
        };
        for (info, _idle) in registry.workers() {
            if info.batch_credits == 0 {
                continue;
            }
            let credits = machines.entry(LaneKey::for_worker(&info)).or_insert(0);
            *credits = (*credits).max(info.batch_credits);
        }
        machines
    }

    /// One manager pass: start lanes the queue needs, reap ended threads, run the state's timers.
    pub(super) fn pass(self: &Arc<Self>) {
        let machines = self.machines();
        self.reap();
        let (queued, wanting, own_open) = self.with_state(|state| {
            let wanting: Vec<LaneKey> = machines
                .keys()
                .filter(|key| !state.has_lane(key))
                .cloned()
                .collect();
            (state.queued(), wanting, state.has_lane(&LaneKey::Own))
        });
        if own_open {
            self.retire_stale_own_lane();
        }
        if queued > 0 {
            self.start_lanes(&wanting, own_open);
        }
        // Query the registry outside the state lock. A submission or requeue during
        // the query invalidates this snapshot and leaves refusal to the next pass.
        let generation = self.with_state(|state| state.waiting_generation());
        let capacity = generation.map(|generation| (generation, self.largest_machine_pixels()));
        let can_batch = capacity.map_or_else(
            || !machines.is_empty() || self.own_enabled(),
            |(_, max_pixels)| max_pixels > 0,
        ) || !lock(&self.lanes).is_empty();
        self.with_state(|state| state.tick(Instant::now(), can_batch, capacity));
    }

    /// The largest picture, in pixels, any machine that can take batches accepts: the joined
    /// computers with batch credits and the own lane when it is on, open lane or not. A picture
    /// is too large only when this is smaller than it.
    fn largest_machine_pixels(&self) -> u32 {
        let remote = self.registry.as_ref().map_or(0, |registry| {
            registry
                .workers()
                .into_iter()
                .filter(|(info, _idle)| info.batch_credits > 0)
                .map(|(info, _idle)| info.capability.max_pixels)
                .max()
                .unwrap_or(0)
        });
        let own = self.own.as_ref().map_or(0, |own| {
            let lane = own.slot.state();
            if lane.enabled {
                local_render_capability(&lane.setup.gpu, lane.setup.threads).max_pixels
            } else {
                0
            }
        });
        remote.max(own)
    }

    /// Whether the own lane is on now.
    fn own_enabled(&self) -> bool {
        self.own
            .as_ref()
            .is_some_and(|own| own.slot.current().is_some())
    }

    /// Ends the open own lane when the own lane's setting changed since it was started (it was
    /// switched off, or its engines or threads changed): the lane gets no new item and stops
    /// when what it holds is answered; the next item opens a lane from the new setting.
    fn retire_stale_own_lane(&self) {
        let Some(own) = &self.own else {
            return;
        };
        if *lock(&self.own_started) != Some(own.slot.state().generation) {
            self.with_state(|state| state.retire_lane(&LaneKey::Own));
        }
    }

    /// Tries a remote lane for each machine in `wanting` and the own lane, while items wait.
    fn start_lanes(self: &Arc<Self>, wanting: &[LaneKey], own_open: bool) {
        if let Some(registry) = &self.registry {
            for key in wanting {
                if self.stopping.load(Ordering::Acquire) || self.with_state(|s| s.queued()) == 0 {
                    return;
                }
                let sink: Arc<dyn LaneSink> = Arc::<Self>::clone(self);
                if let Some(pending) = prepare_remote(registry, key, self.timeouts, sink) {
                    self.launch(pending);
                }
            }
        }
        if let Some(own) = &self.own
            && !own_open
            && !self.stopping.load(Ordering::Acquire)
            && self.with_state(|state| state.queued()) > 0
        {
            let lane = own.slot.state();
            if lane.enabled {
                let env = PipelineEnv {
                    gpu: Arc::clone(&lane.setup.gpu),
                    threads: lane.setup.threads,
                    compute_mode: lane.setup.compute_mode,
                };
                let max_pixels = local_render_capability(&env.gpu, env.threads).max_pixels;
                *lock(&self.own_started) = Some(lane.generation);
                let sink: Arc<dyn LaneSink> = Arc::<Self>::clone(self);
                self.launch(prepare_own(&env, &own.setup, max_pixels, sink));
            }
        }
    }

    /// Books a prepared lane in the state and then starts its thread, so the thread's first
    /// event (even a `Lost` before anything was sent) always finds its lane in the books. A
    /// thread the system refuses takes the lane out of the books again, with what was placed on
    /// it, and the next pass tries again. Returns whether the lane runs.
    ///
    /// A lane prepared after `stop` began is dropped unrun: the state's `stop_all` has already
    /// run and would never reach it, and its connection goes back to the pool.
    pub(super) fn launch(&self, pending: PendingLane) -> bool {
        let PendingLane { key, spec, body } = pending;
        let generation = self.with_state(|state| {
            (!self.stopping.load(Ordering::Acquire))
                .then(|| state.add_lane(key.clone(), spec, Instant::now()))
        });
        let Some(generation) = generation else {
            return false;
        };
        match self.threads.start(&format!("batch-lane-{key}"), body) {
            Ok(handle) => {
                lock(&self.lanes).push(RunningLane {
                    key,
                    generation,
                    handle,
                });
                self.wake_manager();
                true
            }
            Err(error) => {
                tracing::warn!(
                    "coordinator: the batch lane thread of {key} did not start: {error}"
                );
                self.end_lane(&key, generation, false);
                false
            }
        }
    }

    /// Takes the lane `generation` of `key` out of the books when its thread is gone without
    /// a last report; what it held goes back to the queues. Returns whether it was in the books.
    fn end_lane(&self, key: &LaneKey, generation: u64, lost: bool) -> bool {
        let removed =
            self.with_state(|state| state.end_lane(key, generation, lost, Instant::now()));
        self.wake_manager();
        removed
    }

    /// Joins the lane threads that have finished. A thread that ended (a panic, most likely)
    /// without reporting its end leaves its lane in the books: that lane is lost now, so its
    /// items are placed elsewhere and the machine can get a new lane.
    pub(super) fn reap(&self) {
        let finished: Vec<RunningLane> = {
            let mut lanes = lock(&self.lanes);
            let (done, running): (Vec<_>, Vec<_>) = std::mem::take(&mut *lanes)
                .into_iter()
                .partition(|lane| lane.handle.is_finished());
            *lanes = running;
            done
        };
        for lane in finished {
            let RunningLane {
                key,
                generation,
                handle,
            } = lane;
            if handle.join().is_err() {
                tracing::warn!("coordinator: the batch lane thread of {key} panicked");
            }
            self.end_lane(&key, generation, true);
        }
    }

    /// Sleeps until a pass is requested or the state's pass interval is over. A request made
    /// while the manager was busy is not lost: the wait checks the flag first.
    fn pause(&self) {
        let interval = self.with_state(|state| state.pass_interval());
        self.pause_for(interval);
    }

    /// [`Self::pause`] with the interval given.
    pub(super) fn pause_for(&self, interval: Duration) {
        self.pause_with(interval, |wake, state, limit, asleep| {
            crate::blocks::lock::wait_timeout_while(wake, state, limit, asleep).0
        });
    }

    /// [`Self::pause_for`] with the wait given, so a test can end the sleep at a known point.
    /// `wait` sleeps on the manager's condition variable while its predicate holds, at most
    /// the given time.
    pub(super) fn pause_with(
        &self,
        interval: Duration,
        wait: impl for<'a> FnOnce(
            &'a Condvar,
            MutexGuard<'a, RouterState>,
            Duration,
            fn(&mut RouterState) -> bool,
        ) -> MutexGuard<'a, RouterState>,
    ) {
        let mut guard = wait(&self.wake, lock(&self.state), interval, |state| {
            !state.pass_requested()
        });
        guard.clear_pass_request();
    }

    /// Wakes the manager thread from its sleep; call after the state changed.
    pub(super) fn wake_manager(&self) {
        #[cfg(test)]
        self.notified.fetch_add(1, Ordering::SeqCst);
        self.wake.notify_all();
    }

    /// How often [`Self::wake_manager`] ran.
    #[cfg(test)]
    pub(super) fn notified(&self) -> usize {
        self.notified.load(Ordering::SeqCst)
    }
}

impl LaneSink for Router {
    fn on_lane_event(&self, key: &LaneKey, event: LaneEvent) {
        // Item events (progress, pictures, heartbeats) are placed by the state itself and need
        // no pass; only an event that asks for one (a lane ended) wakes the manager.
        let wanted = self.with_state(|state| {
            state.on_event(key, event, Instant::now());
            state.pass_requested()
        });
        if wanted {
            self.wake_manager();
        }
    }
}

/// The manager thread's body; it ends when the router is gone or stopping.
fn manager_loop(weak: &Weak<Router>) {
    manager_loop_with(weak, Router::pass);
}

/// [`manager_loop`] with its pass given. A pass that panics is logged and the loop goes on: a
/// manager that died silently would leave every queued picture neither placed nor failed.
pub(super) fn manager_loop_with(weak: &Weak<Router>, pass: impl Fn(&Arc<Router>)) {
    loop {
        let Some(router) = weak.upgrade() else {
            return;
        };
        if router.stopping.load(Ordering::Acquire) {
            return;
        }
        if catch_unwind(AssertUnwindSafe(|| pass(&router))).is_err() {
            tracing::error!("coordinator: a pass of the batch router panicked; it runs again");
        }
        router.pause();
    }
}
