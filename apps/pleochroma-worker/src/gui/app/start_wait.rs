//! Starting the coordinator behind a run of this program that is still shutting down.
//!
//! Quitting lets go of the single-instance lock before the coordinator has stopped (so a second
//! start is not told "running" by a window that is gone), and the coordinator then needs up to
//! the shutdown deadline to free its port. A start that took the lock in between finds the port
//! held. [`start_behind_previous_run`] then waits for the port, within a bound, and starts when
//! it is free; with a free port it starts at once.

use crate::{
    blocks::{
        clock::{Clock, SystemClock},
        thread_start::{SystemThreads, ThreadStarter},
        wait_until::wait_until_free,
    },
    cli::ServeArgs,
    gui::local::LocalBackend,
    serve::DEFAULT_SHUTDOWN_DEADLINE,
};
use std::{
    net::{SocketAddr, TcpListener},
    sync::Arc,
    time::Duration,
};

/// The longest a start waits for the port: the old coordinator's shutdown, and the same again
/// for a job executor that is still rendering.
const fn wait_limit() -> Duration {
    DEFAULT_SHUTDOWN_DEADLINE.saturating_mul(2)
}

/// Whether the listen address `bind` (`host:port`) can be bound now. An address that is not a
/// socket address counts as free: the start reports it in its own words.
fn port_is_free(bind: &str) -> bool {
    bind.parse::<SocketAddr>()
        .ok()
        .is_none_or(|addr| TcpListener::bind(addr).is_ok())
}

/// What the start at launch is made of: the program's own ([`Launch::program`]), or a test's
/// that holds the port, moves the clock and records the start.
pub(super) struct Launch<T = SystemThreads> {
    /// Starts the thread that waits.
    threads: T,
    clock: Arc<dyn Clock + Send + Sync>,
    sleep: Arc<dyn Fn(Duration) + Send + Sync>,
    /// Whether the listen address (`host:port`) can be bound now.
    free: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    /// Starts the coordinator.
    start: Arc<dyn Fn(ServeArgs) + Send + Sync>,
}

impl Launch {
    /// A real thread, clock, sleep and look at the port; the start is the one of `local`.
    pub(super) fn program(local: &Arc<LocalBackend>) -> Self {
        let local = Arc::clone(local);
        Self {
            threads: SystemThreads,
            clock: Arc::new(SystemClock),
            sleep: Arc::new(std::thread::sleep),
            free: Arc::new(port_is_free),
            start: Arc::new(move |args| local.start(args)),
        }
    }
}

/// Starts the coordinator with `args`. With a free port the start runs here at once. When the
/// port is still held by the run that is ending, the start waits for it on a thread of its own
/// (the window stays usable), then starts, and this returns; a port that never frees within
/// the bound is started on anyway, and the start's own error says what is wrong.
pub(super) fn start_behind_previous_run<T: ThreadStarter>(launch: &Launch<T>, args: ServeArgs) {
    if (launch.free)(&args.bind) {
        (launch.start)(args);
        return;
    }
    tracing::info!("the coordinator's port is still held by the run that is ending: waiting");
    let waiting_args = args.clone();
    let (clock, sleep, free) = (
        Arc::clone(&launch.clock),
        Arc::clone(&launch.sleep),
        Arc::clone(&launch.free),
    );
    let waiting_start = Arc::clone(&launch.start);
    let spawned = launch.threads.start("coordinator-start-wait", move || {
        let bind = waiting_args.bind.clone();
        let freed = wait_until_free(clock.as_ref(), sleep.as_ref(), wait_limit(), &|| {
            free(&bind)
        });
        if !freed {
            tracing::warn!("the coordinator's port is still held after the wait: starting anyway");
        }
        waiting_start(waiting_args);
    });
    if let Err(e) = spawned {
        tracing::warn!("could not start the wait for the port, starting at once: {e}");
        (launch.start)(args);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        blocks::{
            lock::lock,
            thread_start::{InlineThreads, RefusingThreads},
            wait_until::LOOK_EVERY,
        },
        cli::DEFAULT_BIND,
        control::backend::CoordinatorState,
        gui::{
            app::start_at_launch,
            local::{CoordinatorFolder, LocalBackend},
        },
        test_support::{TempDir, log_capture::captured},
    };
    use std::{
        cell::Cell,
        sync::{
            Mutex,
            atomic::{AtomicU32, Ordering},
            mpsc,
        },
        time::Instant,
    };

    /// How long a test waits before it calls a helper thread stuck. It never satisfies a test.
    const WATCHDOG: Duration = Duration::from_secs(10);

    /// A clock the fake sleep moves forward.
    struct StepClock {
        start: Instant,
        slept: Mutex<Duration>,
    }

    impl StepClock {
        fn slept(&self) -> Duration {
            *lock(&self.slept)
        }

        fn sleep(&self, pause: Duration) {
            *lock(&self.slept) += pause;
        }
    }

    impl Clock for StepClock {
        fn now(&self) -> Instant {
            self.start + self.slept()
        }
    }

    fn step_clock() -> StepClock {
        StepClock {
            start: Instant::now(),
            slept: Mutex::new(Duration::ZERO),
        }
    }

    /// The port is held for two looks and free on the third: the start goes ahead then and is not
    /// refused.
    #[test]
    fn a_start_goes_ahead_on_the_look_that_finds_the_port_free() {
        let clock = step_clock();
        let looks = Cell::new(0_u32);
        let freed = wait_until_free(&clock, &|pause| clock.sleep(pause), wait_limit(), &|| {
            looks.set(looks.get() + 1);
            looks.get() >= 3
        });
        assert!(freed);
        assert_eq!(looks.get(), 3);
        assert_eq!(clock.slept(), LOOK_EVERY * 2);
    }

    #[test]
    fn a_free_port_starts_without_any_wait() {
        let clock = step_clock();
        let freed = wait_until_free(&clock, &|pause| clock.sleep(pause), wait_limit(), &|| true);
        assert!(freed);
        assert_eq!(clock.slept(), Duration::ZERO);
    }

    #[test]
    fn a_port_that_never_frees_ends_the_wait_at_the_shutdown_bound() {
        let clock = step_clock();
        let freed = wait_until_free(&clock, &|pause| clock.sleep(pause), wait_limit(), &|| false);
        assert!(!freed);
        assert!(clock.slept() >= wait_limit());
        assert!(clock.slept() < wait_limit() + LOOK_EVERY * 2);
    }

    /// A [`Launch`] over a scripted port look and a start that reports the address it was
    /// given; the receiver is disconnected once the launch and its thread are gone.
    fn scripted<T: ThreadStarter>(
        threads: T,
        clock: &Arc<StepClock>,
        free: impl Fn(&str) -> bool + Send + Sync + 'static,
    ) -> (Launch<T>, mpsc::Receiver<String>) {
        let (started_tx, started) = mpsc::channel();
        let started_tx = Mutex::new(started_tx);
        let sleeper = Arc::clone(clock);
        let launch = Launch {
            threads,
            clock: Arc::<StepClock>::clone(clock),
            sleep: Arc::new(move |pause| sleeper.sleep(pause)),
            free: Arc::new(free),
            start: Arc::new(move |args: ServeArgs| {
                let _ = lock(&started_tx).send(args.bind);
            }),
        };
        (launch, started)
    }

    /// The window's launch step over default settings (this computer runs a coordinator, on
    /// the default address).
    fn start_at_launch_over<T: ThreadStarter>(launch: &Launch<T>) {
        let _hook = lock(&crate::admin::restart::TEST_LOCK);
        let _no_settings = crate::settings::absent_for_test();
        let data = TempDir::new("start-at-launch");
        let folder = CoordinatorFolder::new(
            data.path().join("coordinator.toml"),
            data.path().to_path_buf(),
        );
        start_at_launch(&LocalBackend::new(), &folder, launch);
    }

    /// The window's launch step waits for a
    /// held port. While the second look is held nothing has started; released with a free port
    /// there is exactly one start, on the default address. Fails when the launch step or
    /// `start_behind_previous_run` starts without the wait.
    #[test]
    fn the_launch_step_holds_the_start_until_the_second_look_finds_the_port_free() {
        let looks = Arc::new(AtomicU32::new(0));
        let (looking_tx, looking) = mpsc::channel::<()>();
        let (release, released) = mpsc::channel::<bool>();
        let (looking_tx, released) = (Mutex::new(looking_tx), Mutex::new(released));
        let counted = Arc::clone(&looks);
        let (launch, started) = scripted(SystemThreads, &Arc::new(step_clock()), move |_| {
            // The first look is the caller's and finds the port held.
            if counted.fetch_add(1, Ordering::SeqCst) == 0 {
                return false;
            }
            let _ = lock(&looking_tx).send(());
            lock(&released).recv_timeout(WATCHDOG).unwrap_or(false)
        });

        start_at_launch_over(&launch);
        looking
            .recv_timeout(WATCHDOG)
            .expect("the port was looked at a second time");
        assert_eq!(started.try_recv(), Err(mpsc::TryRecvError::Empty));

        release.send(true).expect("the wait listens");
        assert_eq!(started.recv_timeout(WATCHDOG).as_deref(), Ok(DEFAULT_BIND));
        drop(launch);
        assert_eq!(
            started.recv_timeout(WATCHDOG),
            Err(mpsc::RecvTimeoutError::Disconnected),
            "a second start"
        );
        assert_eq!(looks.load(Ordering::SeqCst), 2);
    }

    /// A port that stays held is waited for up to the bound, then
    /// started on once, and the reason is logged; a free port starts at once without that
    /// line, and a refused thread starts at once and says so.
    #[test]
    fn the_launch_step_reports_why_it_started_on_a_held_port() {
        let clock = Arc::new(step_clock());
        let (launch, started) = scripted(InlineThreads, &clock, |_| false);
        let ((), log) = captured(|| start_at_launch_over(&launch));
        assert_eq!(started.try_recv().as_deref(), Ok(DEFAULT_BIND));
        assert_eq!(started.try_recv(), Err(mpsc::TryRecvError::Empty));
        assert!(clock.slept() >= wait_limit(), "{:?}", clock.slept());
        assert!(
            log.contains("the coordinator's port is still held after the wait: starting anyway"),
            "{log}"
        );

        let clock = Arc::new(step_clock());
        let (launch, started) = scripted(InlineThreads, &clock, |_| true);
        let ((), log) = captured(|| start_at_launch_over(&launch));
        assert_eq!(started.try_recv().as_deref(), Ok(DEFAULT_BIND));
        assert_eq!(clock.slept(), Duration::ZERO);
        assert!(!log.contains("still held"), "{log}");

        let (launch, started) = scripted(RefusingThreads::always(), &clock, |_| false);
        let ((), log) = captured(|| start_at_launch_over(&launch));
        assert_eq!(started.try_recv().as_deref(), Ok(DEFAULT_BIND));
        assert!(
            log.contains("could not start the wait for the port, starting at once"),
            "{log}"
        );
    }

    /// The program's launch looks at the real port and its start is
    /// the local coordinator's. Fails when either is replaced by something else.
    #[test]
    fn the_programs_launch_looks_at_the_port_and_starts_the_local_coordinator() {
        let _hook = lock(&crate::admin::restart::TEST_LOCK);
        let _no_settings = crate::settings::absent_for_test();
        let data = TempDir::new("program-launch");
        let local = LocalBackend::new();
        let launch = Launch::program(&local);
        let holder = TcpListener::bind("127.0.0.1:0").expect("bind");
        let bind = holder.local_addr().expect("addr").to_string();
        assert!(!(launch.free)(&bind));

        // No certificates in the data folder: the start begins and then fails on its own.
        let args = crate::settings::current()
            .serve_args(data.path())
            .expect("the default settings make arguments");
        assert_eq!(local.state(), CoordinatorState::Stopped);
        (launch.start)(args);
        assert_ne!(local.state(), CoordinatorState::Stopped);
        local.shutdown_blocking();
    }

    /// The probe sees a port that another listener holds, then free after it is dropped, and
    /// leaves an address it cannot read to the start.
    #[test]
    fn the_probe_sees_a_held_port_and_a_freed_one() {
        let holder = TcpListener::bind("127.0.0.1:0").expect("bind");
        let bind = holder.local_addr().expect("addr").to_string();
        assert!(!port_is_free(&bind));
        drop(holder);
        assert!(port_is_free(&bind));
        assert!(port_is_free("not an address"));
    }
}
