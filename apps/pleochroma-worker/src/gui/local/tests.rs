//! Tests for the coordinator that runs inside this process (the local backend).

// The stop order, the quit path and a start still in flight.
mod evidence;

use super::*;
use crate::{
    blocks::thread_start::{InlineThreads, RefusingThreads, spawn_named},
    cli::{self, Command},
    pki,
    test_support::TempDir,
};
use std::{
    path::{Path, PathBuf},
    sync::{Barrier, atomic::AtomicUsize, mpsc},
};

#[test]
fn config_override_makes_its_folder_the_data_folder() {
    let folder = CoordinatorFolder::locate(Some(Path::new("/srv/pw/coordinator.toml")))
        .expect("an override always locates");
    assert_eq!(
        folder.settings_file(),
        Path::new("/srv/pw/coordinator.toml")
    );
    assert_eq!(folder.data_dir(), Path::new("/srv/pw"));
    assert_eq!(folder.pki_under(None), Path::new("/srv/pw").join("pki"));
}

#[test]
fn first_run_needs_neither_settings_nor_authority() {
    let temp = TempDir::new("first-run");
    let dir = temp.path().to_path_buf();
    let folder = CoordinatorFolder::new(dir.join(SETTINGS_FILE), dir.clone());
    let pki = dir.join("pki");
    assert!(folder.first_run_under(None));
    std::fs::create_dir_all(&pki).unwrap();
    std::fs::write(pki.join(pki::CA_CERT_FILE), b"x").unwrap();
    assert!(!folder.first_run_under(None));
    std::fs::remove_file(pki.join(pki::CA_CERT_FILE)).unwrap();
    std::fs::write(
        folder.settings_file(),
        b"name = \"x\"
",
    )
    .unwrap();
    assert!(!folder.first_run_under(None));
    let chosen = dir.join("elsewhere");
    assert_eq!(folder.pki_under(Some(&chosen)), chosen.join("pki"));
}

/// Takes the test lock of the process-wide restart hook, which `LocalBackend::new` registers
/// (see `crate::admin::restart::TEST_LOCK`). Hold it for the whole test.
fn restart_hook_lock() -> std::sync::MutexGuard<'static, ()> {
    crate::blocks::lock::lock(&crate::admin::restart::TEST_LOCK)
}

#[test]
fn an_idle_backend_is_stopped_and_refuses_pairing() {
    let _hook = restart_hook_lock();
    let backend = LocalBackend::new();
    assert_eq!(backend.state(), CoordinatorState::Stopped);
    assert_eq!(backend.status().state, CoordinatorState::Stopped);
    assert!(backend.issue_token(PeerRole::Viewer, "Phone").is_err());
    assert!(backend.restart().is_err(), "nothing was ever started");
    assert!(backend.capabilities().is_local());
    assert!(backend.events().try_recv().is_err());
}

/// A remote `Restart` of a coordinator that never started is refused as the
/// answer to the request (the hook's prepare step), not 400 ms later in the log.
#[test]
fn a_remote_restart_of_a_coordinator_that_never_started_is_refused_at_once() {
    let _hook = restart_hook_lock();
    let _backend = LocalBackend::new();
    assert_eq!(
        crate::admin::restart::schedule_after(Duration::ZERO),
        Err(NOT_RUNNING.to_owned())
    );
}

/// The window's Restart button follows the one-pending-restart rule: while a restart is pending
/// (a remote administrator's, say) it is refused with the plain answer, not run beside it. Fails
/// when the window restarts on a thread of its own outside the rule (the answer would then be
/// the "never started" refusal, or a second restart).
#[test]
fn the_windows_restart_is_refused_while_another_restart_is_pending() {
    use crate::admin::restart::{ALREADY_PENDING, Restart, run_exclusive};
    let _hook = restart_hook_lock();
    let backend = LocalBackend::new();
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let (started, running) = std::sync::mpsc::channel::<()>();
    run_exclusive("pending-restart-test", Duration::ZERO, move || {
        let held: Restart = Box::new(move || {
            let _ = started.send(());
            let _ = wait.recv();
        });
        Ok(held)
    })
    .expect("the first restart is accepted");
    running
        .recv_timeout(Duration::from_secs(5))
        .expect("the first restart runs");
    assert_eq!(backend.restart(), Err(ALREADY_PENDING.to_owned()));
    release.send(()).unwrap();
    // Once the first has ended the window may restart again (here: it is refused for another
    // reason, which proves the pending mark is gone).
    assert!(crate::test_support::server::wait_for(
        Duration::from_secs(10),
        || { backend.restart() == Err(NOT_RUNNING.to_owned()) }
    ));
}

#[test]
fn the_computer_stays_awake_only_for_a_busy_running_coordinator() {
    let mut status = CoordinatorStatus::minimal("x", "0", 45, CoordinatorState::Running);
    assert!(!wants_awake(true, &status), "idle");
    status.devices.push({
        let mut device = pleochroma_net::admin::status::DeviceStatus::new(
            "d",
            "ab".repeat(32),
            PeerRole::Viewer,
        );
        device.online = true;
        device
    });
    assert!(wants_awake(true, &status));
    assert!(!wants_awake(false, &status), "the setting is off");
    status.state = CoordinatorState::Stopped;
    assert!(!wants_awake(true, &status));
}

/// The keep-awake setting is read in place. `with_current` hands the closure the live
/// settings (the same address on every call), where `current` makes a whole copy each time; the
/// shell reads the one bool through `with_current` (`update_keep_awake`) once per snapshot, and
/// reading the status does not read settings at all.
#[test]
fn the_keep_awake_setting_is_read_without_copying_the_settings() {
    let address = || crate::settings::with_current(|s| std::ptr::from_ref(s) as usize);
    let (first, second) = (address(), address());
    assert_eq!(first, second, "with_current copied the settings");
    let copy = crate::settings::current();
    assert_ne!(
        std::ptr::from_ref(&copy) as usize,
        first,
        "current() is a copy, so it is not the live settings"
    );
    assert_eq!(
        crate::settings::with_current(|s| s.wizard.keep_awake),
        copy.wizard.keep_awake
    );
    // The two readers on the window's path use the in-place read.
    assert!(
        include_str!("../local.rs").contains("with_current(|s| s.wizard.keep_awake)"),
        "the sleep blocker reads a copy of the settings"
    );
    assert!(
        include_str!("../../control/status/identity.rs")
            .contains("with_current(crate::settings::CoordinatorSettings::display_name)"),
        "the status reads the name from a copy of the settings"
    );
}

#[test]
fn job_and_worker_actions_say_the_coordinator_is_not_running() {
    let _hook = restart_hook_lock();
    let backend = LocalBackend::new();
    assert_eq!(
        backend.cancel_job(JobId([1; 16])),
        Err(NOT_RUNNING.to_owned())
    );
    assert_eq!(
        backend.delete_job(JobId([1; 16])),
        Err(NOT_RUNNING.to_owned())
    );
    assert_eq!(
        backend.disconnect_worker(&[1; 32]),
        Err(NOT_RUNNING.to_owned())
    );
}

/// `serve` on loopback without encryption, workers, pairing or a library, on a free port.
fn quiet_args(dir: &Path) -> ServeArgs {
    let mut words: Vec<String> = [
        "serve",
        "--insecure-no-tls",
        "--bind",
        "127.0.0.1:0",
        "--no-enroll",
        "--no-workers",
        "--db",
    ]
    .iter()
    .map(|word| (*word).to_owned())
    .collect();
    words.push(dir.join("absent.sqlite").display().to_string());
    match cli::parse(&words) {
        Ok(Command::Serve(args)) => *args,
        Ok(_) => panic!("the arguments did not parse to the serve command"),
        Err(error) => panic!("the serve arguments do not parse: {error}"),
    }
}

/// Polls the backend until it reports `wanted` (which also moves a finished start on).
fn wait_for_state(backend: &LocalBackend, wanted: &CoordinatorState) {
    let give_up = Instant::now() + Duration::from_secs(20);
    while backend.state() != *wanted {
        assert!(Instant::now() < give_up, "never became {wanted:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The states a receiver of the backend's events was told, in order.
fn states_of(events: &EventReceiver) -> Vec<CoordinatorState> {
    events
        .try_iter()
        .filter_map(|event| {
            if let CoordinatorEvent::StateChanged(state) = event {
                Some(state)
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn a_restart_stops_before_it_starts_again() {
    let _hook = restart_hook_lock();
    let dir = TempDir::new("local-restart");
    let backend = LocalBackend::new();
    let events = backend.events();
    backend.start(quiet_args(dir.path()));
    wait_for_state(&backend, &CoordinatorState::Running);
    let first = backend.status().addresses.viewer;
    assert!(first.is_some());

    backend.restart_with(quiet_args(dir.path()));
    wait_for_state(&backend, &CoordinatorState::Running);

    assert_eq!(
        states_of(&events),
        vec![
            CoordinatorState::Starting,
            CoordinatorState::Running,
            CoordinatorState::Stopping,
            CoordinatorState::Stopped,
            CoordinatorState::Starting,
            CoordinatorState::Running,
        ],
        "the old coordinator is down before the new one starts"
    );
    assert!(backend.status().addresses.viewer.is_some());

    backend.shutdown_blocking();
    assert_eq!(backend.state(), CoordinatorState::Stopped);
    // With no job running here the order above holds however long the stop may wait; the
    // restart must wait for the job executor without a limit.
    let source: String = include_str!("../local.rs").split_whitespace().collect();
    assert!(
        source.contains(
            "finish_stop(&self.shared,previous,ExecutorWait::Forever);}self.start(args);"
        ),
        "a restart no longer waits for the job executor before it starts"
    );
}

#[test]
fn a_running_coordinator_without_rendering_keeps_no_jobs() {
    let _hook = restart_hook_lock();
    let dir = TempDir::new("local-nojobs");
    let backend = LocalBackend::new();
    backend.start(quiet_args(dir.path()));
    wait_for_state(&backend, &CoordinatorState::Running);

    let cancel = backend.cancel_job(JobId([2; 16])).unwrap_err();
    assert!(cancel.contains("keeps no jobs"), "{cancel}");
    let delete = backend.delete_job(JobId([2; 16])).unwrap_err();
    assert!(delete.contains("keeps no jobs"), "{delete}");
    let worker = backend.disconnect_worker(&[9; 32]).unwrap_err();
    assert_ne!(worker, "");

    let status = backend.status();
    assert_eq!(status.state, CoordinatorState::Running);
    assert_eq!(
        status.jobs,
        [] as [pleochroma_net::admin::status::JobStatus; 0]
    );
    backend.shutdown_blocking();
}

/// The window's status poll reads the snapshot the coordinator's refresher stored; it never
/// builds one on the window's thread (the build reads files and asks the operating system).
#[test]
fn the_windows_status_poll_reads_the_stored_snapshot_and_builds_none() {
    let _hook = restart_hook_lock();
    let dir = TempDir::new("local-status-poll");
    let backend = LocalBackend::new();
    backend.start(quiet_args(dir.path()));
    wait_for_state(&backend, &CoordinatorState::Running);
    let handle = backend
        .shared
        .running_handle()
        .expect("a running coordinator has its handle");
    let board = handle.status_board();
    assert!(board.last().is_some(), "a snapshot exists from the start");
    let before = board.builds_outside_the_refresher();

    for _ in 0..5 {
        assert_eq!(backend.status().state, CoordinatorState::Running);
    }

    assert_eq!(
        board.builds_outside_the_refresher(),
        before,
        "the poll built a snapshot on the calling thread"
    );
    backend.shutdown_blocking();
}

/// A coordinator started without render makes its job service when the own lane is
/// switched on; switching it off again keeps the jobs but the lane is gone for new work.
#[test]
fn switching_the_own_lane_on_later_makes_durable_jobs_available() {
    let _hook = restart_hook_lock();
    // This one is about the absence of a settings file: no other test's store is loaded while
    // the guard is held.
    let _store = crate::settings::empty_for_test();
    let dir = TempDir::new("local-lane-on-later");
    let handle = crate::serve::start(&quiet_args(dir.path())).expect("serve starts");
    let missing = handle.cancel_job(JobId([2; 16])).unwrap_err();
    assert!(missing.contains("keeps no jobs"), "{missing}");

    let on = pleochroma_net::admin::status::SettingsPatch {
        render_enabled: Some(true),
        render_mode: Some(pleochroma_net::admin::status::RenderMode::CpuOnly),
        ..Default::default()
    };
    assert_eq!(handle.apply_live_checked(&on), Ok(true));
    let unknown = handle.cancel_job(JobId([2; 16])).unwrap_err();
    assert!(
        !unknown.contains("keeps no jobs"),
        "the job service exists now: {unknown}"
    );
    assert!(handle.job_admin().is_some());

    let off = pleochroma_net::admin::status::SettingsPatch {
        render_enabled: Some(false),
        ..Default::default()
    };
    assert_eq!(handle.apply_live_checked(&off), Ok(true));
    let coordinator = handle.coordinator.as_ref().expect("a worker build");
    assert!(coordinator.own_slot().current().is_none());
    assert!(handle.job_admin().is_some(), "the jobs stay listed");
    let _ = handle.shutdown(std::time::Duration::from_secs(10));
}

/// When the stop thread cannot start, the stop runs on the calling thread: the state
/// goes `Stopping`, `Stopped` in that order and only once `serve` is down.
#[test]
fn a_stop_whose_thread_cannot_start_runs_on_the_calling_thread() {
    let _hook = restart_hook_lock();
    let dir = TempDir::new("local-stop-refused");
    let backend = LocalBackend::new();
    let events = backend.events();
    backend.start(quiet_args(dir.path()));
    wait_for_state(&backend, &CoordinatorState::Running);

    backend.stop_with(&RefusingThreads::always());

    assert_eq!(backend.state(), CoordinatorState::Stopped);
    assert_eq!(
        states_of(&events),
        vec![
            CoordinatorState::Starting,
            CoordinatorState::Running,
            CoordinatorState::Stopping,
            CoordinatorState::Stopped,
        ]
    );
    assert!(backend.shared.running_handle().is_none());
}

/// Quit while a stop is already going waits for that stop (the module says it does)
/// instead of returning at once.
#[test]
fn quit_waits_for_a_stop_that_is_already_going() {
    let _hook = restart_hook_lock();
    let backend = LocalBackend::new();
    backend.shared.set_phase(Phase::Stopping);
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let quitting = Arc::clone(&backend);
    let quit = spawn_named("quit-during-stop", move || {
        ready_tx.send(()).expect("the test listens");
        quitting.shutdown_blocking();
        quitting.shared.is_stopping()
    })
    .expect("the quit thread starts");
    ready_rx.recv().expect("the quit thread is about to wait");
    assert!(
        !crate::test_support::server::wait_for(Duration::from_millis(200), || quit.is_finished()),
        "quit returned while the stop was still going"
    );

    backend.shared.set_phase(Phase::Stopped);

    assert!(!quit.join().expect("the quit thread ends"));
}

/// A start asked while a stop is going is made once the stop has ended, not dropped. Fails
/// when it is called during the stop (where `start` does nothing) or never.
#[test]
fn a_start_asked_during_a_stop_follows_the_stop() {
    let _hook = restart_hook_lock();
    let backend = LocalBackend::new();
    backend.shared.set_phase(Phase::Stopping);
    let (report, starts) = mpsc::channel();
    backend.launch_once_stopped(move |local| {
        report
            .send(local.shared.is_stopping())
            .expect("the test listens");
    });
    assert!(
        starts.recv_timeout(Duration::from_millis(200)).is_err(),
        "the start did not wait for the stop"
    );
    backend.shared.set_phase(Phase::Stopped);
    assert_eq!(starts.recv_timeout(Duration::from_secs(10)), Ok(false));
}

/// An empty `APPDATA` or `LOCALAPPDATA` gives no folder, never a relative one.
#[test]
fn an_empty_windows_folder_variable_gives_no_folder() {
    assert_eq!(windows_folder(None), None);
    assert_eq!(windows_folder(Some(std::ffi::OsString::new())), None);
    assert_eq!(
        windows_folder(Some("C:\\Users\\x\\AppData".into())),
        Some(PathBuf::from("C:\\Users\\x\\AppData").join("Pleochroma"))
    );
}

/// A `Shared` in `phase`, with nobody listening.
fn shared_in(phase: Phase) -> Arc<Shared> {
    Arc::new(Shared {
        phase: Mutex::new(phase),
        changed: Condvar::new(),
        events: EventHub::new(),
        generation: AtomicU64::new(0),
        awake: Mutex::new(AwakeState::default()),
        acquirer: Arc::new(|| None),
    })
}

/// A running `serve` for the stop tests: its shutdown names the job executor as unfinished
/// until it has been waited for `ended_after` times, and it notes the phase of `shared` at each
/// wait.
struct FakeServe {
    shared: Arc<Shared>,
    executor_busy: bool,
    ended_after: usize,
    waits: AtomicUsize,
    limits: Mutex<Vec<Duration>>,
    stopping_at_wait: Mutex<Vec<bool>>,
    shutdowns: AtomicUsize,
}

impl FakeServe {
    fn new(shared: &Arc<Shared>, executor_busy: bool, ended_after: usize) -> Self {
        Self {
            shared: Arc::clone(shared),
            executor_busy,
            ended_after,
            waits: AtomicUsize::new(0),
            limits: Mutex::new(Vec::new()),
            stopping_at_wait: Mutex::new(Vec::new()),
            shutdowns: AtomicUsize::new(0),
        }
    }
}

impl Stoppable for FakeServe {
    fn stop_within(&self, _deadline: Duration) -> ShutdownReport {
        self.shutdowns.fetch_add(1, Ordering::SeqCst);
        ShutdownReport {
            unfinished: if self.executor_busy {
                vec!["job executor"]
            } else {
                Vec::new()
            },
        }
    }

    fn executor_ended_within(&self, deadline: Duration) -> bool {
        let wait = self.waits.fetch_add(1, Ordering::SeqCst) + 1;
        self.limits.lock().unwrap().push(deadline);
        self.stopping_at_wait
            .lock()
            .unwrap()
            .push(self.shared.is_stopping());
        wait >= self.ended_after
    }
}

/// Stop and Restart used to drop the report, set `Stopped` and start again
/// while the old executor still rendered the job. The stop now waits for the executor, and the
/// state is `Stopping` at every one of those waits.
#[test]
fn a_stop_stays_stopping_until_the_job_executor_has_ended() {
    let shared = shared_in(Phase::Stopping);
    let serve = FakeServe::new(&shared, true, 3);

    assert!(stop_serve(&serve, ExecutorWait::Forever));

    assert_eq!(serve.shutdowns.load(Ordering::SeqCst), 1);
    assert_eq!(
        serve.waits.load(Ordering::SeqCst),
        3,
        "waited until it ended"
    );
    assert_eq!(
        *serve.stopping_at_wait.lock().unwrap(),
        [true, true, true],
        "the phase was Stopping the whole time"
    );
    assert!(
        shared.is_stopping(),
        "only the caller reports Stopped, after the wait"
    );
}

/// The wait for the executor is made in slices of `EXECUTOR_SLICE`, so the log can say the stop
/// is still waiting.
#[test]
fn the_wait_for_the_executor_is_made_in_slices() {
    let shared = shared_in(Phase::Stopping);
    let serve = FakeServe::new(&shared, true, 2);
    assert!(stop_serve(&serve, ExecutorWait::Forever));
    assert_eq!(
        *serve.limits.lock().unwrap(),
        [EXECUTOR_SLICE, EXECUTOR_SLICE]
    );
}

/// A shutdown that ended everything does not wait for an executor.
#[test]
fn a_clean_shutdown_does_not_wait_for_the_executor() {
    let shared = shared_in(Phase::Stopping);
    let serve = FakeServe::new(&shared, false, 1);
    assert!(stop_serve(&serve, ExecutorWait::Forever));
    assert_eq!(serve.waits.load(Ordering::SeqCst), 0);
}

/// Quit waits for a rendering job only up to its limit (the process ends in any case) and
/// reports that the executor had not ended.
#[test]
fn quit_waits_for_the_executor_only_up_to_its_limit() {
    let shared = shared_in(Phase::Stopping);
    let serve = FakeServe::new(&shared, true, usize::MAX);
    let limit = Duration::from_secs(7);
    assert!(!stop_serve(&serve, ExecutorWait::UpTo(limit)));
    assert_eq!(
        serve.waits.load(Ordering::SeqCst),
        1,
        "one bounded wait, no loop"
    );
    assert_eq!(*serve.limits.lock().unwrap(), [limit]);
}

/// A restart waits for a stop that another thread is making, and starts after it has ended
/// (the old 30 s cap started it while the stop still ran, and `start` then did nothing).
#[test]
fn a_restart_waits_for_a_stop_that_is_going() {
    let shared = shared_in(Phase::Stopping);
    let (about_to_wait, started) = mpsc::channel();
    let (finished, done) = mpsc::channel();
    let waiter = {
        let shared = Arc::clone(&shared);
        spawn_named("test-restart-waiter", move || {
            about_to_wait.send(()).unwrap();
            shared.wait_while_stopping();
            finished.send(()).unwrap();
        })
        .expect("thread")
    };
    started.recv().unwrap();
    assert!(done.try_recv().is_err(), "the stop has not ended yet");
    shared.set_phase(Phase::Stopped);
    waiter.join().unwrap();
    assert!(done.try_recv().is_ok());
}

/// The phase is checked and set in one hold of the lock.
#[test]
fn a_transition_checks_and_moves_under_one_lock() {
    let shared = shared_in(Phase::Idle);
    let built = AtomicUsize::new(0);
    let idle = |phase: &Phase| matches!(phase, Phase::Idle);
    let moved = |built: &AtomicUsize| {
        shared.transition(idle, || {
            built.fetch_add(1, Ordering::SeqCst);
            Phase::Failed("moved".to_owned())
        })
    };
    assert!(moved(&built));
    assert!(
        !moved(&built),
        "the second caller finds the phase already moved"
    );
    assert_eq!(
        built.load(Ordering::SeqCst),
        1,
        "its new phase was never built"
    );
}

/// Two callers of `start` at the same moment (the restart thread and the
/// Start button) start one `serve`: the events show one `Starting` and one `Running`.
#[test]
fn two_starts_at_once_start_one_serve() {
    let _hook = restart_hook_lock();
    let dir = TempDir::new("local-two-starts");
    let backend = LocalBackend::new();
    let events = backend.events();
    let barrier = Arc::new(Barrier::new(2));
    let callers: Vec<_> = ["test-start-a", "test-start-b"]
        .into_iter()
        .map(|name| {
            let backend = Arc::clone(&backend);
            let barrier = Arc::clone(&barrier);
            let args = quiet_args(dir.path());
            spawn_named(name, move || {
                barrier.wait();
                backend.start(args);
            })
            .expect("thread")
        })
        .collect();
    for caller in callers {
        caller.join().unwrap();
    }
    wait_for_state(&backend, &CoordinatorState::Running);
    backend.shutdown_blocking();
    assert_eq!(
        states_of(&events),
        vec![
            CoordinatorState::Starting,
            CoordinatorState::Running,
            CoordinatorState::Stopping,
            CoordinatorState::Stopped,
        ],
        "one serve was started"
    );
}

/// Arguments that cannot be built (a start that could not even begin) are
/// a problem the banner can show, and a later start may still go on.
#[test]
fn a_start_that_cannot_be_prepared_shows_as_a_problem() {
    let _hook = restart_hook_lock();
    let dir = TempDir::new("local-fail-start");
    let backend = LocalBackend::new();
    let events = backend.events();
    backend.fail_start("the certificate folder is missing".to_owned());
    assert_eq!(
        backend.state(),
        CoordinatorState::Error("the certificate folder is missing".to_owned())
    );
    assert_eq!(
        states_of(&events),
        vec![CoordinatorState::Error(
            "the certificate folder is missing".to_owned()
        )]
    );
    backend.start(quiet_args(dir.path()));
    wait_for_state(&backend, &CoordinatorState::Running);
    backend.fail_start("ignored while running".to_owned());
    assert_eq!(backend.state(), CoordinatorState::Running);
    backend.shutdown_blocking();
}

/// `start` does nothing while a stop is going (the restart thread calls it only after the stop).
#[test]
fn a_start_does_nothing_while_a_stop_is_going() {
    let _hook = restart_hook_lock();
    let dir = TempDir::new("local-start-while-stopping");
    let backend = LocalBackend::new();
    backend.shared.set_phase(Phase::Stopping);
    backend.start(quiet_args(dir.path()));
    assert!(backend.shared.is_stopping(), "still Stopping");
}

/// A sleep blocker that counts the moment it is let go.
struct CountedBlocker(Arc<AtomicUsize>);

impl Drop for CountedBlocker {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// A running coordinator with a device online (busy, so the computer should stay awake).
fn busy_running_status() -> CoordinatorStatus {
    let mut status = CoordinatorStatus::minimal("x", "0", 45, CoordinatorState::Running);
    let mut device =
        pleochroma_net::admin::status::DeviceStatus::new("d", "ab".repeat(32), PeerRole::Viewer);
    device.online = true;
    status.devices.push(device);
    status
}

/// The sleep blocker follows this computer's own status: taken once when the
/// coordinator becomes busy, let go when it goes idle or the setting is switched off. Run
/// through the real `follow_awake` with the blocker and the thread start injected, so it needs
/// no operating-system blocker and no wait. Fails when the release is dropped (the blocker
/// counter stays 0) or a busy snapshot takes a second blocker.
#[test]
fn the_sleep_blocker_follows_the_own_status() {
    let _hook = restart_hook_lock();
    let (taken, released) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let acquirer: Acquirer = {
        let (taken, released) = (Arc::clone(&taken), Arc::clone(&released));
        Arc::new(move || {
            taken.fetch_add(1, Ordering::SeqCst);
            Some(Box::new(CountedBlocker(Arc::clone(&released))) as AwakeGuard)
        })
    };
    let backend = LocalBackend::with_acquirer(acquirer);
    let counts = || {
        (
            taken.load(Ordering::SeqCst),
            released.load(Ordering::SeqCst),
        )
    };
    let idle = CoordinatorStatus::minimal("x", "0", 45, CoordinatorState::Running);

    backend.follow_awake(true, &idle, &InlineThreads);
    assert_eq!(counts(), (0, 0), "an idle coordinator takes no blocker");

    backend.follow_awake(true, &busy_running_status(), &InlineThreads);
    assert_eq!(counts(), (1, 0), "a busy one takes the blocker");
    backend.follow_awake(true, &busy_running_status(), &InlineThreads);
    assert_eq!(counts(), (1, 0), "and holds it, not a second one");

    backend.follow_awake(true, &idle, &InlineThreads);
    assert_eq!(counts(), (1, 1), "going idle lets the blocker go");

    backend.follow_awake(true, &busy_running_status(), &InlineThreads);
    assert_eq!(counts(), (2, 1));
    backend.follow_awake(false, &busy_running_status(), &InlineThreads);
    assert_eq!(counts(), (2, 2), "switching the setting off lets it go");
}
