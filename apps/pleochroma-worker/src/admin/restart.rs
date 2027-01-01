//! Restarting the coordinator on a remote administrator's request.
//!
//! `serve` itself cannot restart: stopping the coordinator and starting it again with the
//! saved settings is the job of whoever owns it (the coordinator window's local backend).
//! That owner registers a hook with [`set_hook`]. The hook has two steps: a synchronous
//! *prepare* (builds and checks everything the restart needs, and refuses in plain words) whose
//! answer is the answer to the request, and the *run* it returns, which [`schedule`] calls after
//! a short delay so the "done" answer reaches the administrator before the connection ends.
//! One restart is pending at a time. A coordinator with no owner (a headless `serve`) has no
//! hook and refuses in plain words.

use crate::blocks::thread_start::spawn_named;
use std::{
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

/// The restart a successful prepare hands back: run it once, on a thread of its own.
pub type Restart = Box<dyn FnOnce() + Send>;

/// What the owner registers: prepare a restart (the plain-words refusal when it cannot be done),
/// to be run later.
type Hook = Arc<dyn Fn() -> Result<Restart, String> + Send + Sync>;

/// The registered hook.
static HOOK: RwLock<Option<Hook>> = RwLock::new(None);

/// Whether a restart is scheduled or running.
static PENDING: AtomicBool = AtomicBool::new(false);

/// How long a restart waits after the request was accepted, so the answer and the audit
/// event are on their way first.
pub const DELAY: Duration = Duration::from_millis(400);

/// What a headless coordinator answers.
pub const NO_OWNER: &str = "This coordinator was started from the command line and cannot restart itself. \
     Restart it on its own computer.";

/// What a second request answers while a restart is pending.
pub const ALREADY_PENDING: &str = "The coordinator is already restarting.";

/// Registers the function that prepares a restart. A second call replaces the first.
/// The coordinator window's local backend calls this once it exists.
pub fn set_hook(hook: impl Fn() -> Result<Restart, String> + Send + Sync + 'static) {
    *crate::blocks::lock::write(&HOOK) = Some(Arc::new(hook));
}

/// Removes the registered function (tests only: the window never goes away before the process).
#[cfg(test)]
pub fn clear_hook() {
    *crate::blocks::lock::write(&HOOK) = None;
}

/// Whether a restart hook is registered (tests only: production asks the hook itself).
#[cfg(test)]
#[must_use]
fn available() -> bool {
    crate::blocks::lock::read(&HOOK).is_some()
}

/// Marks a restart as pending until it is dropped (also when the run panics).
struct PendingGuard;

impl PendingGuard {
    /// Takes the pending mark, or `None` when a restart already holds it.
    ///
    /// The guard is built only on the branch that took the mark: `bool::then_some(Self)` would
    /// build it on both, and dropping the unused one on a refusal would clear the mark of the
    /// restart that holds it.
    fn take() -> Option<Self> {
        if PENDING.swap(true, Ordering::AcqRel) {
            None
        } else {
            Some(Self)
        }
    }
}

impl Drop for PendingGuard {
    fn drop(&mut self) {
        PENDING.store(false, Ordering::Release);
    }
}

/// Asks for a restart after [`DELAY`] and returns at once.
///
/// # Errors
///
/// [`NO_OWNER`] when nobody registered a hook, [`ALREADY_PENDING`] while another restart is
/// pending, the owner's own refusal (the settings cannot start a coordinator, no folder) or a
/// plain sentence when the thread that waits could not start. Every one of them is the answer to
/// the request: nothing is restarted later that was refused now.
pub fn schedule() -> Result<(), String> {
    schedule_after(DELAY)
}

/// [`schedule`] with a chosen delay (tests use none).
///
/// # Errors
///
/// As [`schedule`].
pub fn schedule_after(delay: Duration) -> Result<(), String> {
    let hook = crate::blocks::lock::read(&HOOK)
        .clone()
        .ok_or_else(|| NO_OWNER.to_owned())?;
    run_exclusive("admin-restart", delay, || hook())
}

/// Prepares a restart with `prepare` and runs it on a thread named `name` after `delay`.
///
/// It is the one restart that is pending: while it is, every other restart, a remote administrator's or
/// the window's own, is refused with [`ALREADY_PENDING`] instead of stopping the coordinator
/// under the one that is running.
///
/// # Errors
///
/// [`ALREADY_PENDING`], the refusal of `prepare`, or a plain sentence when the thread could not
/// start. Nothing is restarted later that was refused now.
pub fn run_exclusive(
    name: &'static str,
    delay: Duration,
    prepare: impl FnOnce() -> Result<Restart, String>,
) -> Result<(), String> {
    let pending = PendingGuard::take().ok_or_else(|| ALREADY_PENDING.to_owned())?;
    // Prepared now, run later: a refusal reaches the person who asked instead of the log.
    let run = prepare()?;
    spawn_named(name, move || {
        let _pending = pending;
        thread::sleep(delay);
        tracing::info!("{name}: restarting the coordinator");
        run();
    })
    .map(|_| ())
    .map_err(|error| format!("The coordinator could not restart: {error}"))
}

/// Runs `attempt` until it works, at most `retries` more times after the first, waiting `wait`
/// between two tries. The error of the last try when none worked.
///
/// # Errors
///
/// The last error of `attempt`.
pub fn with_retries(
    retries: u32,
    wait: Duration,
    mut attempt: impl FnMut() -> Result<(), String>,
) -> Result<(), String> {
    let mut result = attempt();
    for _ in 0..retries {
        let Err(error) = &result else {
            break;
        };
        tracing::warn!("admin restart: the coordinator did not start ({error}); trying again");
        thread::sleep(wait);
        result = attempt();
    }
    result
}

/// The hook is process-wide: every test that sets it (directly or through
/// `LocalBackend::new`, which registers it) or relies on it being unset takes this lock first.
#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, mpsc};

    /// A hook that sends `()` when its run is called.
    fn counting_hook() -> mpsc::Receiver<()> {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let tx = Arc::new(tx);
        set_hook(move || {
            let tx = Arc::clone(&tx);
            Ok(Box::new(move || {
                let _ = crate::blocks::lock::lock(&tx).send(());
            }))
        });
        rx
    }

    /// Takes the hook's test lock and waits until no restart of an earlier test is still ending.
    fn locked() -> std::sync::MutexGuard<'static, ()> {
        let guard = crate::blocks::lock::lock(&TEST_LOCK);
        assert!(crate::test_support::wait_for(
            Duration::from_secs(10),
            || !PENDING.load(Ordering::Acquire)
        ));
        guard
    }

    #[test]
    fn without_a_hook_a_restart_is_refused_and_with_one_it_runs_once() {
        let _guard = locked();
        clear_hook();
        assert!(!available());
        assert_eq!(schedule_after(Duration::ZERO), Err(NO_OWNER.to_owned()));

        let rx = counting_hook();
        assert!(available());
        schedule_after(Duration::ZERO).unwrap();
        rx.recv_timeout(Duration::from_secs(5))
            .expect("the hook ran");
        assert!(
            rx.recv_timeout(Duration::from_millis(100)).is_err(),
            "only once"
        );
        clear_hook();
    }

    /// The owner's own refusal is the answer to the request, and nothing
    /// runs later.
    #[test]
    fn the_owners_refusal_is_the_answer_and_nothing_runs_later() {
        let _guard = locked();
        set_hook(|| Err("The settings cannot start a coordinator.".to_owned()));
        assert_eq!(
            schedule_after(Duration::ZERO),
            Err("The settings cannot start a coordinator.".to_owned())
        );
        // The refusal released the pending mark: the next request is judged on its own.
        let rx = counting_hook();
        schedule_after(Duration::ZERO).expect("the next request is accepted");
        rx.recv_timeout(Duration::from_secs(5)).expect("it ran");
        clear_hook();
    }

    /// A second request while one is pending is refused, so two
    /// administrators (or a double click) restart once.
    #[test]
    fn a_second_request_while_one_is_pending_is_refused() {
        let _guard = locked();
        let (release, wait) = mpsc::channel::<()>();
        let (started, running) = mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let started = Mutex::new(started);
        let wait = Arc::new(wait);
        let started = Arc::new(started);
        set_hook(move || {
            let wait = Arc::clone(&wait);
            let started = Arc::clone(&started);
            Ok(Box::new(move || {
                let _ = crate::blocks::lock::lock(&started).send(());
                let _ = crate::blocks::lock::lock(&wait).recv();
            }))
        });
        schedule_after(Duration::ZERO).expect("the first request is accepted");
        assert_eq!(
            schedule_after(Duration::ZERO),
            Err(ALREADY_PENDING.to_owned()),
            "the first one is scheduled or running"
        );
        running
            .recv_timeout(Duration::from_secs(5))
            .expect("it runs");
        assert_eq!(
            schedule_after(Duration::ZERO),
            Err(ALREADY_PENDING.to_owned())
        );
        release.send(()).unwrap();
        // Once it has ended the mark is released.
        let accepted = crate::test_support::wait_for(Duration::from_secs(10), || {
            !PENDING.load(Ordering::Acquire)
        });
        assert!(accepted, "the pending mark is released when the run ends");
        clear_hook();
    }

    /// The window's own restart takes the same single pending mark as a remote request: while
    /// a remote restart is pending it is refused (its prepare is not even asked), and the other
    /// way round. Fails when the window restarts on a thread of its own, outside the rule.
    #[test]
    fn the_windows_restart_and_a_remote_one_never_overlap() {
        let _guard = locked();
        let (release, wait) = mpsc::channel::<()>();
        let (started, running) = mpsc::channel::<()>();
        let held: Restart = Box::new(move || {
            let _ = started.send(());
            let _ = wait.recv();
        });

        // The window's restart is pending: a remote request is refused.
        run_exclusive("window-restart-test", Duration::ZERO, move || Ok(held))
            .expect("the window's restart is accepted");
        running
            .recv_timeout(Duration::from_secs(5))
            .expect("it runs");
        let rx = counting_hook();
        assert_eq!(
            schedule_after(Duration::ZERO),
            Err(ALREADY_PENDING.to_owned())
        );
        assert!(rx.try_recv().is_err(), "the refused request did not run");

        // And a second window restart is refused without asking its prepare step.
        let asked = std::cell::Cell::new(false);
        let again = run_exclusive("window-restart-test", Duration::ZERO, || {
            asked.set(true);
            Ok(Box::new(|| {}) as Restart)
        });
        assert_eq!(again, Err(ALREADY_PENDING.to_owned()));
        assert!(!asked.get());

        release.send(()).unwrap();
        assert!(crate::test_support::wait_for(
            Duration::from_secs(10),
            || !PENDING.load(Ordering::Acquire)
        ));
        // The other way round: a remote restart is pending, the window's is refused.
        let (release, wait) = mpsc::channel::<()>();
        let (started, running) = mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        let started = Arc::new(Mutex::new(started));
        set_hook(move || {
            let wait = Arc::clone(&wait);
            let started = Arc::clone(&started);
            Ok(Box::new(move || {
                let _ = crate::blocks::lock::lock(&started).send(());
                let _ = crate::blocks::lock::lock(&wait).recv();
            }))
        });
        schedule_after(Duration::ZERO).expect("the remote request is accepted");
        running
            .recv_timeout(Duration::from_secs(5))
            .expect("it runs");
        assert_eq!(
            run_exclusive("window-restart-test", Duration::ZERO, || Ok(
                Box::new(|| {}) as Restart
            )),
            Err(ALREADY_PENDING.to_owned())
        );
        release.send(()).unwrap();
        assert!(crate::test_support::wait_for(
            Duration::from_secs(10),
            || !PENDING.load(Ordering::Acquire)
        ));
        clear_hook();
    }

    /// Fails when a start that failed after a remote restart is not tried again, or is tried
    /// with other arguments than the ones the restart was made with.
    #[test]
    fn an_unattended_restart_retries_the_start_with_the_same_arguments() {
        let owner = include_str!("../gui/local.rs");
        let unattended = &owner[owner
            .find("fn restart_unattended(&self, args: &ServeArgs)")
            .expect("the unattended restart")..];
        let body = &unattended[..unattended
            .find("fn prepare_restart")
            .expect("the next item")];
        assert!(body.contains("self.restart_with(args.clone());"));
        assert!(body.contains("with_retries(RESTART_RETRIES, RESTART_RETRY_WAIT,"));
        assert!(body.contains("self.start(args.clone());"));
    }

    /// A start that fails is tried again a bounded number of times, then
    /// the last error is the result.
    #[test]
    fn a_failed_start_is_retried_a_bounded_number_of_times() {
        let mut tries = 0;
        let worked = with_retries(3, Duration::ZERO, || {
            tries += 1;
            if tries < 3 {
                Err("port in use".to_owned())
            } else {
                Ok(())
            }
        });
        assert_eq!(worked, Ok(()));
        assert_eq!(tries, 3);

        let mut tries = 0;
        let failed = with_retries(3, Duration::ZERO, || {
            tries += 1;
            Err(format!("try {tries}"))
        });
        assert_eq!(failed, Err("try 4".to_owned()), "one try and three retries");
    }
}
