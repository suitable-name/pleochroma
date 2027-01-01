//! The order of a stop, what quitting lets go of first, and a start that is still in flight.

use super::*;
use crate::platform::instance::{Claim, claim};

/// The lock that found the phase allowed is still held while the new phase is built,
/// so no second caller can act on the old one. Fails when the check and the move take the
/// lock one after the other.
#[test]
fn the_new_phase_is_built_while_the_phase_lock_is_held() {
    let shared = shared_in(Phase::Idle);
    let moved = shared.transition(
        |_| true,
        || {
            assert!(
                shared.phase.try_lock().is_err(),
                "the phase was free between the check and the move"
            );
            Phase::Stopped
        },
    );
    assert!(moved);
}

/// `Stopped` is reported only after the job executor has ended. Fails when the stop
/// sets the phase before it has waited.
#[test]
fn stopped_is_reported_only_after_the_job_executor_has_ended() {
    let shared = shared_in(Phase::Stopping);
    let events = shared.events.subscribe();
    let serve = FakeServe::new(&shared, true, 3);

    stop_then_report(&shared, Some(&serve), ExecutorWait::Forever);

    assert_eq!(
        *serve.stopping_at_wait.lock().unwrap(),
        [true, true, true],
        "the phase left Stopping while the executor still ran"
    );
    assert_eq!(states_of(&events), vec![CoordinatorState::Stopped]);
}

/// The quit sequence lets go of the single-instance lock before it stops the
/// coordinator, so a second start is not told "running" by a window that is gone. Fails when
/// the lock is released after the blocking shutdown.
#[test]
fn quit_frees_the_instance_lock_while_the_coordinator_is_still_stopping() {
    let _hook = restart_hook_lock();
    let folder = TempDir::new("local-quit-lock");
    let Claim::First(guard) = claim(folder.path(), true) else {
        panic!("the first claim on an empty folder is the instance");
    };
    let handle = guard.listen(|| {});
    let backend = LocalBackend::new();
    backend.shared.set_phase(Phase::Stopping);
    let quitting = Arc::clone(&backend);
    let quit = spawn_named("quit-releases-first", move || {
        crate::gui::app::session_end::shut_down(
            Some(handle),
            &quitting,
            &crate::gui::util::write_queue::WindowWrites::new(),
        );
    })
    .expect("the quit thread starts");

    // Shorter than the wait of the blocking shutdown for the stop that is going.
    let freed = crate::test_support::server::wait_for(Duration::from_secs(10), || {
        matches!(claim(folder.path(), true), Claim::First(_))
    });
    let still_quitting = !quit.is_finished();
    backend.shared.set_phase(Phase::Stopped);
    quit.join().expect("the quit thread ends");

    assert!(freed, "the lock was not let go of before the shutdown");
    assert!(still_quitting, "the quit did not wait for the stop");
}

/// A second start during the quit, while the last settings write is still held, waits for the
/// lock and reads the settings only with that write in them. Fails when the lock is let go of
/// before the writes are done, or the quit does not say it is closing.
#[test]
fn a_start_during_the_quit_reads_the_settings_only_after_the_last_write() {
    use crate::gui::{app::session_end, util::write_queue::Writes};

    let _hook = restart_hook_lock();
    let folder = TempDir::new("local-quit-second-start");
    let file = folder.join("coordinator.toml");
    let _store = crate::settings::init_for_test(file.clone());
    let Claim::First(guard) = claim(folder.path(), true) else {
        panic!("the first claim on an empty folder is the instance");
    };
    let handle = guard.listen(|| {});
    let writes = crate::gui::util::write_queue::WindowWrites::new();
    let (release, held) = mpsc::channel::<()>();
    writes
        .local()
        .write("worker-claim-save", move || {
            let _ = held.recv_timeout(Duration::from_secs(30));
            let _ = crate::settings::update(|s| {
                s.worker_coordinator_name = "Saved at quit".to_owned();
            });
        })
        .expect("the write is queued");
    let quit = spawn_named("quit-with-a-held-write", move || {
        session_end::shut_down(Some(handle), &LocalBackend::new(), &writes);
    })
    .expect("the quit thread starts");

    let mut found = None;
    let announced =
        crate::test_support::server::wait_for(Duration::from_secs(10), || {
            match claim(folder.path(), true) {
                closing @ Claim::Closing(_) => {
                    found = Some(closing);
                    true
                }
                _ => false,
            }
        });
    assert!(announced, "the quit did not say it is closing");
    let releaser = spawn_named("release-the-held-write", move || {
        std::thread::sleep(Duration::from_millis(300));
        let _ = release.send(());
    })
    .expect("the release thread starts");

    let taken = found
        .expect("the closing claim")
        .after_closing(session_end::CLOSING_HOLDER_LIMIT);
    let read = crate::settings::CoordinatorSettings::load(&file).settings;

    assert!(matches!(taken, Claim::First(_)), "{taken:?}");
    assert_eq!(read.worker_coordinator_name, "Saved at quit");
    releaser.join().expect("the release thread ends");
    quit.join().expect("the quit thread ends");
}

/// A start beside a running window raises it at once and leaves; one beside a window that
/// says it is closing and never lets go ends in the sentence after the bound (shortened
/// here). Fails when a running window is waited for, or the wait has no end.
#[test]
fn a_start_leaves_at_once_or_says_the_window_has_not_closed() {
    use crate::gui::app::session_end::{STILL_CLOSING, Startup, claim_window};

    let folder = TempDir::new("local-quit-stuck");
    let Claim::First(guard) = claim(folder.path(), true) else {
        panic!("the first claim on an empty folder is the instance");
    };
    let (raised_tx, raised) = mpsc::channel();
    let handle = guard.listen(move || {
        let _ = raised_tx.send(());
    });

    // A wait for the lock would end in the error instead.
    let running = claim_window(folder.path(), true, Duration::ZERO);
    assert!(matches!(running, Ok(Startup::Leave)), "{running:?}");
    assert!(
        raised.try_recv().is_ok(),
        "the running window was not raised"
    );

    handle.announce_closing();
    let stuck = claim_window(folder.path(), true, Duration::from_millis(300));
    assert!(matches!(stuck, Err(STILL_CLOSING)), "{stuck:?}");
    assert!(raised.try_recv().is_err(), "a closing window was raised");
    handle.release();
}

/// Quitting does not wait without limit for a start that is still going. Fails when the
/// quit path waits for the start's outcome instead of waiting up to its limit.
#[test]
fn quit_does_not_wait_past_its_limit_for_a_start_in_flight() {
    let dir = TempDir::new("local-quit-starting");
    let mut args = quiet_args(dir.path());
    // Released at the end, the start then fails at once and leaves nothing running.
    args.bind = "not an address".to_owned();
    let (release, held) = mpsc::channel::<()>();
    let starting = crate::serve::spawn_start(args, move || {
        let _ = held.recv();
    });
    let shared = shared_in(Phase::Stopping);
    let events = shared.events.subscribe();
    let (done_tx, done) = mpsc::channel();
    let stopping = Arc::clone(&shared);
    spawn_named("quit-during-start", move || {
        finish_stop(
            &stopping,
            Phase::Starting(starting),
            ExecutorWait::UpTo(Duration::from_millis(50)),
        );
        let _ = done_tx.send(());
    })
    .expect("the stop thread starts");

    let returned = done.recv_timeout(Duration::from_secs(10));
    drop(release);

    assert!(returned.is_ok(), "the quit waited for the held start");
    assert_eq!(states_of(&events), vec![CoordinatorState::Stopped]);
}
