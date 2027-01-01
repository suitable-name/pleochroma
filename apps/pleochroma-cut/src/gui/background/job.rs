//! One-shot worker jobs whose result lands on the window thread.

use super::{Lost, Reply, guarded};
use crate::gui::thread_start::{start_thread, start_view_worker};
use slint::ComponentHandle;
use std::sync::{Arc, Mutex, PoisonError};

/// Starts one job and posts its answer, even when the start is refused.
pub fn run_in_background<W: ComponentHandle + 'static, T: Send + 'static>(
    name: &'static str,
    window: &W,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(&W, Result<T, Lost>) + 'static,
) {
    run(name, work, Reply::expect(window, done));
}

/// Starts a one-shot job that belongs to the window's worker registry.
pub fn run_in_view_background<W: ComponentHandle + 'static, T: Send + 'static>(
    name: &'static str,
    window: &W,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(&W, Result<T, Lost>) + 'static,
) {
    start(name, work, Reply::expect(window, done), true);
}

pub fn run<T: Send + 'static>(
    name: &'static str,
    work: impl FnOnce() -> T + Send + 'static,
    reply: Reply<T>,
) {
    start(name, work, reply, false);
}

fn start<T: Send + 'static>(
    name: &'static str,
    work: impl FnOnce() -> T + Send + 'static,
    reply: Reply<T>,
    view_owned: bool,
) {
    let pending = Arc::new(Mutex::new(Some((work, reply))));
    let worker_pending = Arc::clone(&pending);
    let run = move || {
        let job = worker_pending.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some((work, reply)) = job {
            match guarded(name, work) {
                Ok(value) => reply.send(value),
                Err(_) => reply.fail(Lost::Panicked),
            }
        }
    };
    let started = if view_owned {
        start_view_worker(name, run)
    } else {
        start_thread(name, run).map(drop)
    };
    if let Err(error) = started {
        let job = pending.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some((_, reply)) = job {
            reply.fail(Lost::NotStarted(error.to_string()));
        }
    }
}

/// Turns the job's own error or the loss of its worker into a message.
///
/// # Errors
///
/// Returns the job error as supplied, or a sentence about why the worker was lost.
pub fn settled<T>(answer: Result<Result<T, String>, Lost>, what: &str) -> Result<T, String> {
    answer.map_err(|lost| lost.sentence(what))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{gui::background::Posted, harness_support::refuse_next_thread};
    use std::{cell::RefCell, rc::Rc, sync::atomic::{AtomicBool, Ordering}};

    #[test]
    fn a_job_answers_when_it_works_panics_or_never_starts() {
        let posted = Posted::default();
        let log = Rc::new(RefCell::new(Vec::new()));
        let reply = || {
            let log = Rc::clone(&log);
            Reply::expect_with(posted.poster(), move |answer| log.borrow_mut().push(answer))
        };
        let check = |expected| {
            assert!(log.borrow().is_empty());
            posted.wait_for(1);
            assert_eq!(posted.land(), 1);
            assert_eq!(log.borrow_mut().pop(), Some(expected));
            assert!(log.borrow().is_empty());
            assert_eq!(posted.land(), 0);
        };

        run("t", || 7_u8, reply());
        check(Ok(7));
        run("t", || -> u8 { panic!("boom") }, reply());
        check(Err(Lost::Panicked));
        let ran = Arc::new(AtomicBool::new(false));
        let worker_ran = Arc::clone(&ran);
        let fault = refuse_next_thread("t");
        run("t", move || {
            worker_ran.store(true, Ordering::Relaxed);
            7
        }, reply());
        assert!(fault.reached());
        assert!(!ran.load(Ordering::Relaxed));
        check(Err(Lost::NotStarted("refused by the UI harness".to_owned())));
        run("t", || 7, reply());
        check(Ok(7));

        assert_eq!(settled(Ok(Ok(1)), "X"), Ok(1));
        assert_eq!(settled::<u8>(Ok(Err("bad".to_owned())), "X"), Err("bad".to_owned()));
        assert_eq!(
            settled::<u8>(Err(Lost::Panicked), "X"),
            Err("X: the work stopped because of an internal error.".to_owned()),
        );
    }
}
