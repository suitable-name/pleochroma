//! Fallible starts for named workers.
//!
//! Use `start_thread` for independent work and `start_scoped` to borrow within a scope.
//! Use the sized forms when the work needs a custom stack. `std::thread::spawn` and
//! `scope.spawn` panic if the system refuses a thread. These helpers return an error so the
//! caller can report a failed start. A test can arm that refusal on the calling thread.

use std::{
    fmt::Display,
    io,
    thread::{Builder, JoinHandle, Scope, ScopedJoinHandle},
};

/// The sentence of a refused start: `what` could not be done, and why.
#[must_use]
pub fn refusal_sentence(what: &str, error: &dyn Display) -> String {
    format!("{what}: the worker thread could not be created ({error}).")
}

/// Starts `work` like [`start_thread`] and says whether it runs.
///
/// When the system refuses, `refused` runs on the window thread with the error, after the
/// current call has returned.
pub fn start_or_tell<T: slint::ComponentHandle + 'static>(
    name: &'static str,
    ui_weak: &slint::Weak<T>,
    refused: impl FnOnce(&T, &io::Error) + Send + 'static,
    work: impl FnOnce() + Send + 'static,
) -> bool {
    match start_thread(name, work) {
        Ok(_) => true,
        Err(error) => {
            // Queued like the end of a finished worker, so the caller is never re-entered.
            let _ = ui_weak.upgrade_in_event_loop(move |ui| refused(&ui, &error));
            false
        }
    }
}

/// Starts a thread called `name` that runs `work`.
///
/// # Errors
///
/// The system refused the thread. `work` is dropped unrun then.
pub fn start_thread<T: Send + 'static>(
    name: &'static str,
    work: impl FnOnce() -> T + Send + 'static,
) -> io::Result<JoinHandle<T>> {
    builder(name)?.spawn(work)
}

/// Starts a window-owned render or Solid worker. The UI harness keeps its join handle.
pub fn start_view_worker(
    name: &'static str,
    work: impl FnOnce() + Send + 'static,
) -> io::Result<()> {
    #[cfg(any(test, feature = "ui-harness"))]
    if let Some(workers) = crate::harness_support::view_workers::ViewWorkers::current() {
        return workers.start(name, work);
    }
    start_thread(name, work).map(drop)
}

/// Starts an independent thread with a custom stack size.
///
/// # Errors
///
/// The system refused the thread. `work` is dropped unrun then.
pub fn start_thread_sized<T: Send + 'static>(
    name: &'static str,
    stack_bytes: usize,
    work: impl FnOnce() -> T + Send + 'static,
) -> io::Result<JoinHandle<T>> {
    builder(name)?.stack_size(stack_bytes).spawn(work)
}

/// Starts work that can borrow until the end of `scope`.
///
/// # Errors
///
/// The system refused the thread. `work` is dropped unrun then.
pub fn start_scoped<'scope, 'env, T: Send + 'scope>(
    name: &'static str,
    scope: &'scope Scope<'scope, 'env>,
    work: impl FnOnce() -> T + Send + 'scope,
) -> io::Result<ScopedJoinHandle<'scope, T>> {
    builder(name)?.spawn_scoped(scope, work)
}

/// Starts scoped work with a custom stack size.
///
/// # Errors
///
/// The system refused the thread. `work` is dropped unrun then.
pub fn start_scoped_sized<'scope, 'env, T: Send + 'scope>(
    name: &'static str,
    stack_bytes: usize,
    scope: &'scope Scope<'scope, 'env>,
    work: impl FnOnce() -> T + Send + 'scope,
) -> io::Result<ScopedJoinHandle<'scope, T>> {
    builder(name)?.stack_size(stack_bytes).spawn_scoped(scope, work)
}

fn builder(name: &'static str) -> io::Result<Builder> {
    refusal(name).map_or_else(|| Ok(Builder::new().name(name.to_owned())), Err)
}

/// The refusal a test has armed for the thread `name`.
#[cfg(any(test, feature = "ui-harness"))]
fn refusal(name: &str) -> Option<io::Error> {
    crate::harness_support::take_thread_refusal(name)
        .then(|| io::Error::other("refused by the UI harness"))
}

/// Nothing refuses a thread but the system.
#[cfg(not(any(test, feature = "ui-harness")))]
const fn refusal(_name: &str) -> Option<io::Error> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness_support::refuse_next_thread;
    use std::{sync::mpsc, thread};

    const STACK: usize = 1 << 20;
    const REFUSED: &str = "refused by the UI harness";

    fn named_value(value: u8) -> (u8, Option<String>) {
        (value, thread::current().name().map(str::to_owned))
    }

    fn assert_refused<T>(result: io::Result<T>) {
        let Err(error) = result else {
            panic!("the armed thread start succeeded");
        };
        assert_eq!(error.to_string(), REFUSED);
    }

    #[test]
    fn a_refused_scoped_or_sized_start_is_an_error_and_the_next_one_runs() {
        let expected = (7, Some("t".to_owned()));
        for sized in [false, true] {
            let fault = refuse_next_thread("t");
            let (send, receive) = mpsc::channel();
            let work = move || {
                let _ = send.send(());
                named_value(7)
            };
            assert_refused(if sized {
                start_thread_sized("t", STACK, work)
            } else {
                start_thread("t", work)
            });
            assert_eq!(receive.try_recv(), Err(mpsc::TryRecvError::Disconnected));
            assert!(fault.reached());
            let next = if sized {
                start_thread_sized("t", STACK, || named_value(7))
            } else {
                start_thread("t", || named_value(7))
            };
            assert_eq!(next.expect("next start").join().expect("thread result"), expected);
        }

        thread::scope(|scope| {
            for sized in [false, true] {
                let fault = refuse_next_thread("t");
                let (send, receive) = mpsc::channel();
                let work = move || {
                    let _ = send.send(());
                    named_value(7)
                };
                assert_refused(if sized {
                    start_scoped_sized("t", STACK, scope, work)
                } else {
                    start_scoped("t", scope, work)
                });
                assert_eq!(receive.try_recv(), Err(mpsc::TryRecvError::Disconnected));
                assert!(fault.reached());
                let next = if sized {
                    start_scoped_sized("t", STACK, scope, || named_value(7))
                } else {
                    start_scoped("t", scope, || named_value(7))
                };
                assert_eq!(next.expect("next start").join().expect("thread result"), expected);
            }
        });
    }

    #[test]
    fn a_start_is_refused_only_on_the_thread_that_armed_it() {
        use crate::gui::background::{Lost, Posted, Reply, run};
        use std::{cell::RefCell, rc::Rc};

        let fault = refuse_next_thread("twin");
        let value = thread::scope(|scope| {
            scope.spawn(|| {
                start_thread("twin", || 7)
                    .expect("start from another thread")
                    .join()
                    .expect("thread result")
            })
            .join()
            .expect("scoped result")
        });
        assert_eq!(value, 7);
        assert!(!fault.reached());
        assert_refused(start_thread("twin", || 7));
        assert!(fault.reached());

        let fault = refuse_next_thread("twin");
        assert_refused(start_thread_sized("twin", STACK, || 7));
        assert!(fault.reached());
        thread::scope(|scope| {
            let fault = refuse_next_thread("twin");
            assert_refused(start_scoped("twin", scope, || 7));
            assert!(fault.reached());
            let fault = refuse_next_thread("twin");
            assert_refused(start_scoped_sized("twin", STACK, scope, || 7));
            assert!(fault.reached());
        });

        {
            let unused = refuse_next_thread("twin");
            assert!(!unused.reached());
        }
        let value = start_thread("twin", || 7)
            .expect("start after disarming")
            .join()
            .expect("thread result");
        assert_eq!(value, 7);

        let fault = refuse_next_thread("twin");
        let value = start_thread("other", || {
            start_thread("twin", || 8)
                .expect("start from another worker")
                .join()
                .expect("inner result")
        })
        .expect("start under a different name")
        .join()
        .expect("outer result");
        assert_eq!(value, 8);
        assert!(!fault.reached());
        assert!(fault.withdraw());

        let posted = Posted::default();
        let landed = Rc::new(RefCell::new(None));
        let seen = Rc::clone(&landed);
        let reply = Reply::expect_with(posted.poster(), move |answer| {
            *seen.borrow_mut() = Some(answer);
        });
        let fault = refuse_next_thread("twin");
        run("twin", || 7_u8, reply);
        assert!(fault.reached());
        assert!(landed.borrow().is_none());
        posted.wait_for(1);
        assert_eq!(posted.land(), 1);
        assert_eq!(
            landed.borrow_mut().take(),
            Some(Err(Lost::NotStarted("refused by the UI harness".to_owned()))),
        );
    }
}
