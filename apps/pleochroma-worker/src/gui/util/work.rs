//! Work that must not run on the UI thread: file writes and probes, process starts, adapter
//! scans, the clipboard.
//!
//! [`start_work`] runs a job on a helper thread and hands its result to a `deliver` closure
//! there; [`off_ui_thread`] is the window form: the result comes back to the UI thread through
//! `upgrade_in_event_loop`. Both take the [`ThreadStarter`], so a test can show that the caller
//! returns before the job has run and what the caller does when no thread can start.

use crate::{
    blocks::thread_start::{SystemThreads, ThreadStarter},
    gui::app::AppWindow,
};

/// The words shown when a helper thread could not start.
#[must_use]
pub fn could_not_start(error: &std::io::Error) -> String {
    format!("Could not start the work: {error}")
}

/// Starts `job` on a thread called `name` and passes its result to `deliver` on that thread.
/// Returns as soon as the thread has started, not when the job is done.
///
/// # Errors
///
/// The error of the system when the thread could not start; `job` and `deliver` are not run.
pub fn start_work<S, R>(
    starter: &S,
    name: &str,
    job: impl FnOnce() -> R + Send + 'static,
    deliver: impl FnOnce(R) + Send + 'static,
) -> std::io::Result<()>
where
    S: ThreadStarter,
    R: Send + 'static,
{
    starter.start(name, move || deliver(job())).map(|_| ())
}

/// Runs `job` off the UI thread and calls `done` with the window and the result.
///
/// `done` runs on the UI thread. A closed window drops the result. When the thread could not start, `done` is not
/// called and the error is returned for the caller to show.
///
/// # Errors
///
/// The error of the system when the thread could not start.
pub fn off_ui_thread<R>(
    weak: &slint::Weak<AppWindow>,
    name: &str,
    job: impl FnOnce() -> R + Send + 'static,
    done: impl FnOnce(&AppWindow, R) + Send + 'static,
) -> std::io::Result<()>
where
    R: Send + 'static,
{
    off_ui_thread_with(&SystemThreads, weak, name, job, done)
}

/// [`off_ui_thread`] with the thread start given.
///
/// # Errors
///
/// The error of the starter.
pub fn off_ui_thread_with<S, R>(
    starter: &S,
    weak: &slint::Weak<AppWindow>,
    name: &str,
    job: impl FnOnce() -> R + Send + 'static,
    done: impl FnOnce(&AppWindow, R) + Send + 'static,
) -> std::io::Result<()>
where
    S: ThreadStarter,
    R: Send + 'static,
{
    let weak = weak.clone();
    start_work(starter, name, job, move |result| {
        let _ = weak.upgrade_in_event_loop(move |window| done(&window, result));
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::thread_start::RefusingThreads;
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::Duration,
    };

    /// The caller is back before the job has run. The job waits for a message that only
    /// the test sends after `start_work` returned, so a job run on the caller would hang.
    #[test]
    fn the_caller_returns_before_the_work_runs() {
        let (release, gate) = mpsc::channel::<()>();
        let (answer_tx, answer) = mpsc::channel::<u32>();
        let started = start_work(
            &SystemThreads,
            "work-test-gate",
            move || {
                gate.recv_timeout(Duration::from_secs(10))
                    .expect("the test releases the work");
                7_u32
            },
            move |result| {
                let _ = answer_tx.send(result);
            },
        );
        started.expect("the thread starts");
        assert!(
            answer.try_recv().is_err(),
            "nothing has been delivered while the work is held"
        );
        release.send(()).expect("the work waits");
        assert_eq!(answer.recv_timeout(Duration::from_secs(10)), Ok(7));
    }

    /// A thread that cannot start is an error for the caller to show, and the work
    /// never runs on the caller instead.
    #[test]
    fn a_refused_thread_is_an_error_and_the_work_does_not_run() {
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        let error = start_work(
            &RefusingThreads::always(),
            "work-test-refused",
            move || flag.store(true, Ordering::SeqCst),
            |()| {},
        )
        .expect_err("the start is refused");
        assert!(could_not_start(&error).starts_with("Could not start the work: "));
        assert!(!ran.load(Ordering::SeqCst));
    }
}
