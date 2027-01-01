//! A helper thread a window owns, and the owner that ends it when the window closes.
//!
//! A page whose helper thread lives as long as its window (it waits for the jobs the page's
//! callbacks send) starts it through [`WindowWorker`]. The page keeps the worker in an `Rc`
//! that its window's callbacks capture: when the window is destroyed, the callbacks and with
//! them the last `Rc` are dropped, the worker sends its thread the stop message and joins it.
//! [`shutdown_all`] does the same for every worker still registered on the user-interface
//! thread, for the quit path where the window object is still alive after its event loop has
//! ended (`gui::app::session_end::shut_down`).
//!
//! Things that belong to the program rather than to a window are not workers: the clipboard
//! thread ([`crate::gui::util::clipboard_thread`]), the status feed and its short-lived
//! snapshot threads ([`crate::gui::util::timer`]) and the coordinator backend's threads
//! ([`crate::gui::local`]). They are documented where they are defined, and the same quit path
//! stops them.

use crate::blocks::thread_start::spawn_named;
use std::{
    cell::{Cell, RefCell},
    io,
    rc::{Rc, Weak},
    sync::mpsc::{Receiver, Sender, channel},
    thread::{self, JoinHandle},
};

/// A message of a worker's queue: `Some(job)` to run a job, `None` to end the loop after the
/// jobs queued before it.
type Message<J> = Option<J>;

/// A helper thread a window owns, with the sender of its job queue.
pub struct WindowWorker<J> {
    /// Hands jobs (and the stop message) to the thread.
    sender: Sender<Message<J>>,
    /// The thread while it runs; taken when it is joined.
    thread: RefCell<Option<JoinHandle<()>>>,
    /// True once the stop message was sent: no job is accepted after it.
    stopped: Cell<bool>,
}

thread_local! {
    /// The workers of the window on this (the user-interface) thread, held weakly: the
    /// window's callbacks keep each worker alive until the window is destroyed.
    static OPEN: RefCell<Vec<Weak<dyn Stoppable>>> = const { RefCell::new(Vec::new()) };
}

/// What [`shutdown_all`] needs of a worker of any job type.
trait Stoppable {
    /// Sends the stop message and joins the thread; the thread's panic, if it panicked.
    fn stop_and_join(&self) -> thread::Result<()>;
}

impl<J> Stoppable for WindowWorker<J> {
    fn stop_and_join(&self) -> thread::Result<()> {
        Self::stop_and_join(self)
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many worker threads of this thread's windows have been joined by their owner.
    static JOINED: Cell<u64> = const { Cell::new(0) };
}

impl<J> WindowWorker<J> {
    /// Hands `job` to the thread. Returns whether it was accepted: `false` once the worker was
    /// stopped or its thread has ended.
    #[must_use]
    pub fn send(&self, job: J) -> bool {
        !self.stopped.get() && self.sender.send(Some(job)).is_ok()
    }

    /// Sends the stop message and joins the thread; the thread's panic, if it panicked.
    /// Nothing more is done when the worker was stopped already.
    fn stop_and_join(&self) -> thread::Result<()> {
        self.stopped.set(true);
        let Some(thread) = self.thread.borrow_mut().take() else {
            return Ok(());
        };
        // The thread ends after the jobs queued before the stop message.
        let _ = self.sender.send(None);
        let result = thread.join();
        #[cfg(any(test, feature = "test-support"))]
        JOINED.with(|joined| joined.set(joined.get() + 1));
        result
    }
}

impl<J: Send + 'static> WindowWorker<J> {
    /// Starts a thread called `name` that runs `run` for every job sent to the worker, one
    /// after the other, and returns the worker that owns it together with the result of the
    /// start. A refused start leaves a worker whose [`Self::send`] refuses jobs, so the page
    /// shows that its work cannot be run.
    ///
    /// # Errors
    ///
    /// The error of the system when a thread cannot be started; the worker is returned either
    /// way and refuses jobs then.
    #[must_use = "the window worker must be kept and the start result checked"]
    pub fn spawn(
        name: &str,
        mut run: impl FnMut(J) + Send + 'static,
    ) -> (Rc<Self>, io::Result<()>) {
        let (sender, receiver) = channel::<Message<J>>();
        let spawned = spawn_named(name, move || run_messages(receiver, &mut run));
        let (thread, started) = match spawned {
            Ok(thread) => (Some(thread), Ok(())),
            Err(error) => (None, Err(error)),
        };
        let worker = Rc::new(Self {
            sender,
            thread: RefCell::new(thread),
            stopped: Cell::new(false),
        });
        OPEN.with_borrow_mut(|open| {
            open.retain(|known| known.strong_count() > 0);
            let handle: Rc<dyn Stoppable> = worker.clone();
            open.push(Rc::downgrade(&handle));
        });
        (worker, started)
    }
}

/// Runs the jobs of `receiver` one after the other until the stop message or the end of the
/// queue.
fn run_messages<J>(receiver: Receiver<Message<J>>, run: &mut impl FnMut(J)) {
    for message in receiver {
        let Some(job) = message else {
            break;
        };
        run(job);
    }
}

impl<J> Drop for WindowWorker<J> {
    fn drop(&mut self) {
        if self.stop_and_join().is_err() {
            tracing::warn!("a helper thread owned by the window panicked");
        }
    }
}

/// Stops and joins every window worker still registered on this (the user-interface) thread,
/// for the quit path where the window object is still alive after its event loop has ended.
///
/// A worker that panicked is logged; the others are stopped and joined all the same.
pub fn shutdown_all() {
    let workers = OPEN.with_borrow_mut(|open| {
        let mut workers = Vec::new();
        for weak in open.drain(..) {
            if let Some(worker) = weak.upgrade() {
                workers.push(worker);
            }
        }
        workers
    });
    for worker in workers {
        if worker.stop_and_join().is_err() {
            tracing::warn!("a helper thread owned by the window panicked");
        }
    }
}

/// How many window worker threads of this thread's windows have been joined by their owner so
/// far.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn joined_threads() -> u64 {
    JOINED.with(Cell::get)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// Dropping the last owner sends the stop message after the jobs
    /// already queued, runs them first and joins the thread before the drop returns. Fails when
    /// the thread is left running (detached) or a job queued before the drop is lost.
    #[test]
    fn dropping_the_owner_stops_and_joins_after_the_queued_jobs() {
        thread_local! {
            static UNTIL_EXIT: RefCell<Option<Sender<()>>> = const { RefCell::new(None) };
        }
        let (held, exited) = channel::<()>();
        let (ran_tx, ran) = channel::<u32>();
        let mut held = Some(held);
        let (worker, started) = WindowWorker::spawn("window-worker-test", move |job: u32| {
            if let Some(held) = held.take() {
                UNTIL_EXIT.with_borrow_mut(|slot| *slot = Some(held));
            }
            ran_tx.send(job).expect("the check listens");
        });
        started.expect("the thread starts");
        assert!(worker.send(7), "the job was accepted");
        drop(worker);
        assert_eq!(
            ran.try_recv(),
            Ok(7),
            "the job queued before the stop ran before the thread ended"
        );
        assert_eq!(
            exited.try_recv(),
            Err(mpsc::TryRecvError::Disconnected),
            "the thread had ended when its owner's drop returned"
        );
    }

    /// `shutdown_all` stops and joins a worker that the window still
    /// holds, and the worker accepts no job afterwards; dropping the owner later joins nothing
    /// a second time.
    #[test]
    fn shutdown_all_joins_a_worker_a_live_window_still_holds() {
        let (ran_tx, _ran) = channel::<u32>();
        let (worker, started) = WindowWorker::spawn("window-worker-shutdown-test", move |job| {
            let _ = ran_tx.send(job);
        });
        started.expect("the thread starts");
        let before = joined_threads();
        shutdown_all();
        assert_eq!(
            joined_threads(),
            before + 1,
            "the worker a live window held was joined"
        );
        assert!(!worker.send(1), "a stopped worker takes no more jobs");
        drop(worker);
        assert_eq!(
            joined_threads(),
            before + 1,
            "the worker was joined once only"
        );
    }
}
