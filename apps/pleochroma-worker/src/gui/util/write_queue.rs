//! The settings writes of one window, run off the UI thread in the order they were made.
//!
//! A window has two queues ([`WindowWrites`], held by its
//! [`ActiveBackend`](crate::gui::app::ActiveBackend)):
//!
//! - **Local**: everything that writes THIS computer's settings (the settings file, the login
//!   entry, `apply_settings` of this computer's coordinator), whichever page made it: Settings,
//!   Help another coordinator, Library, Render computers, the wizard, a restore, "Run a
//!   coordinator here" and the claim of a pairing link. No job of it waits for the network.
//! - **Remote**: `apply_settings` of a remote coordinator, another store. A call waits for its
//!   answer at most the request timeout of the connection (`REQUEST_TIMEOUT` of
//!   `gui::remote`), so a slow remote computer holds back no local write.
//!
//! The quit sequence ([`crate::gui::app::session_end::shut_down`]) closes both. The local queue
//! is waited for until every queued write is done: each is a file or registry write of this
//! computer (the login entry too: no program is run for it), the wizard's with its key
//! generation. The remote queue is waited for at most [`REMOTE_CLOSE_WAIT`] in all, however
//! many changes it holds; what has not been sent by then is not sent.

use crate::{
    blocks::{
        lock::lock,
        thread_start::{ThreadStarter, spawn_named},
    },
    control::backend::CoordinatorBackend,
    gui::{app::AppWindow, util::claims::Claims},
};
use std::{
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::Duration,
};

/// How long closing the window waits for the writes of a remote coordinator: the time one
/// request may take, so the call that is waiting gets its answer or its timeout.
pub const REMOTE_CLOSE_WAIT: Duration = crate::gui::remote::REQUEST_TIMEOUT;

/// One queued write, with the report of its outcome.
type Write = Box<dyn FnOnce() + Send>;

/// Where a page hands a write to be run off the UI thread.
///
/// Every [`ThreadStarter`] is one too (a thread of its own per write, no order), so a check can
/// hand [`crate::blocks::thread_start::RefusingThreads`] to a caller.
pub trait Writes {
    /// Runs `write` off the calling thread.
    ///
    /// # Errors
    ///
    /// The error of the system when no thread can run it; `write` is dropped unrun then.
    fn write(&self, name: &str, write: impl FnOnce() + Send + 'static) -> io::Result<()>;
}

impl<S: ThreadStarter> Writes for S {
    fn write(&self, name: &str, write: impl FnOnce() + Send + 'static) -> io::Result<()> {
        self.start(name, write).map(drop)
    }
}

/// The thread of a queue while it runs.
struct Worker {
    /// Hands writes to the thread; dropped to end it after those queued.
    writes: mpsc::Sender<Write>,
    /// Nothing is ever sent: it disconnects when the thread has run every write.
    finished: mpsc::Receiver<()>,
    /// The thread itself, to join once it is done.
    thread: JoinHandle<()>,
}

impl Worker {
    /// Starts a thread called `name` that runs the writes in the order they arrive.
    fn start(name: &str) -> io::Result<Self> {
        let (writes, queued) = mpsc::channel::<Write>();
        let (done, finished) = mpsc::channel::<()>();
        let thread = spawn_named(name, move || {
            let _done = done;
            for write in queued {
                write();
            }
        })?;
        Ok(Self {
            writes,
            finished,
            thread,
        })
    }
}

/// What the clones of a queue share.
#[derive(Default)]
struct Slot {
    /// The thread, once a write started it.
    worker: Option<Worker>,
    /// The window is closing: no more writes are taken.
    closed: bool,
}

impl Slot {
    /// Sends `write` to the thread, started as `name` if none runs. A write that is not taken
    /// stays in `write`.
    ///
    /// It takes the whole slot, so closing the queue cannot come between the check and the send.
    fn hand(&mut self, name: &str, write: &mut Option<Write>) -> io::Result<()> {
        if self.closed {
            return Err(io::Error::other("the window is closing"));
        }
        let worker = match self.worker.take() {
            Some(worker) => worker,
            None => Worker::start(name)?,
        };
        if let Some(sent) = write.take()
            && let Err(mpsc::SendError(refused)) = worker.writes.send(sent)
        {
            // The thread has ended: the next write starts another one.
            *write = Some(refused);
            return Err(io::Error::other("the helper thread has ended"));
        }
        self.worker = Some(worker);
        Ok(())
    }
}

/// One queue. Its clones share the thread, which starts with the first write; they may be used
/// from any thread.
#[derive(Clone)]
pub struct WriteQueue {
    /// The name of the thread.
    name: &'static str,
    /// The thread and whether writes are still taken.
    slot: Arc<Mutex<Slot>>,
}

impl WriteQueue {
    /// An empty queue whose thread will be called `name`.
    #[must_use]
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            slot: Arc::default(),
        }
    }

    /// Queues `job` and calls `done` on the UI thread with the window and its result, like
    /// [`super::work::off_ui_thread`] but after every write queued before it. A closed window
    /// drops the result, not the write.
    ///
    /// # Errors
    ///
    /// As [`Writes::write`]; `job` is not run then and the next write tries again.
    pub fn run<R>(
        &self,
        weak: &slint::Weak<AppWindow>,
        job: impl FnOnce() -> R + Send + 'static,
        done: impl FnOnce(&AppWindow, R) + Send + 'static,
    ) -> io::Result<()>
    where
        R: Send + 'static,
    {
        let weak = weak.clone();
        self.write(self.name, move || {
            let result = job();
            let _ = weak.upgrade_in_event_loop(move |window| done(&window, result));
        })
    }

    /// Takes no more writes and waits for those queued: all of them for `None`, else at most
    /// `wait`. Returns whether every queued write ran.
    pub fn close(&self, wait: Option<Duration>) -> bool {
        // The lock is let go of before the wait: a queued write may ask for this queue.
        let worker = {
            let mut slot = lock(&self.slot);
            slot.closed = true;
            slot.worker.take()
        };
        let Some(Worker {
            writes,
            finished,
            thread,
        }) = worker
        else {
            return true;
        };
        drop(writes);
        if let Some(wait) = wait
            && finished.recv_timeout(wait) == Err(mpsc::RecvTimeoutError::Timeout)
        {
            tracing::warn!("{}: closing without the writes still queued", self.name);
            return false;
        }
        if thread.join().is_err() {
            tracing::warn!("{}: the writing thread panicked", self.name);
        }
        true
    }
}

impl Writes for WriteQueue {
    fn write(&self, _name: &str, write: impl FnOnce() + Send + 'static) -> io::Result<()> {
        // Held outside the lock: a write that is not taken is dropped unlocked, since what it
        // owns may ask for this queue.
        let mut write: Option<Write> = Some(Box::new(write));
        lock(&self.slot).hand(self.name, &mut write)
    }
}

/// Numbers the choices of one kind, so a slow check of an older choice does not overwrite a
/// newer one.
#[derive(Clone, Default)]
pub struct Latest(Arc<AtomicU64>);

impl Latest {
    /// Makes a new choice and returns its number.
    #[must_use]
    pub fn take(&self) -> u64 {
        self.0.fetch_add(1, Ordering::SeqCst).wrapping_add(1)
    }

    /// Whether no choice was made after the one numbered `number`.
    #[must_use]
    pub fn is_latest(&self, number: u64) -> bool {
        self.0.load(Ordering::SeqCst) == number
    }
}

/// The queues of one window.
#[derive(Clone)]
pub struct WindowWrites {
    /// The writes of this computer's settings.
    local: WriteQueue,
    /// The changes of a remote coordinator's settings.
    remote: WriteQueue,
    /// Which library choice is the newest.
    library_choice: Latest,
    /// The pairing links being claimed, whose save goes on the local queue.
    claims: Claims,
}

impl WindowWrites {
    /// The queues of a new window.
    #[must_use]
    pub fn new() -> Self {
        Self {
            local: WriteQueue::new("settings-write"),
            remote: WriteQueue::new("remote-settings-write"),
            library_choice: Latest::default(),
            claims: Claims::new(),
        }
    }

    /// The queue of this computer's settings.
    #[must_use]
    pub const fn local(&self) -> &WriteQueue {
        &self.local
    }

    /// The queue of an `apply_settings` of `coordinator`, the one the job was made for.
    #[must_use]
    pub fn for_coordinator(&self, coordinator: &dyn CoordinatorBackend) -> &WriteQueue {
        if coordinator.is_remote() {
            &self.remote
        } else {
            &self.local
        }
    }

    /// The choices of a library on the Library page.
    #[must_use]
    pub const fn library_choice(&self) -> &Latest {
        &self.library_choice
    }

    /// The claims in flight, which the quit waits for before [`Self::close_local`].
    #[must_use]
    pub const fn claims(&self) -> &Claims {
        &self.claims
    }

    /// Writes everything queued for this computer and takes no more.
    pub fn close_local(&self) {
        let _ = self.local.close(None);
    }

    /// Sends what is queued for a remote coordinator, for at most [`REMOTE_CLOSE_WAIT`], and
    /// takes no more.
    pub fn close_remote(&self) {
        let _ = self.remote.close(Some(REMOTE_CLOSE_WAIT));
    }
}

impl Default for WindowWrites {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    /// The writes run one after the other on one thread, in the order made, also while the
    /// first is still busy, and closing the queue writes what is left. Fails when each write
    /// gets a thread of its own (the thread ids differ and a later write overtakes the held
    /// one) or when a queued write is discarded at the close.
    #[test]
    fn writes_run_one_after_the_other_in_the_order_made() {
        let queue = WriteQueue::new("write-queue-test");
        let (release, gate) = mpsc::channel::<()>();
        let mut gate = Some(gate);
        let seen = Arc::new(Mutex::new(Vec::new()));
        for n in 1..=5_u32 {
            let seen = Arc::clone(&seen);
            let held = gate.take();
            queue
                .write("write-queue-test", move || {
                    if let Some(held) = held {
                        held.recv_timeout(Duration::from_secs(10))
                            .expect("the check releases the first write");
                    }
                    lock(&seen).push((n, thread::current().id()));
                })
                .expect("the thread starts");
        }
        release.send(()).expect("the first write waits");
        assert!(queue.close(None), "the close waits for every write");
        let seen = lock(&seen);
        let order: Vec<u32> = seen.iter().map(|&(n, _)| n).collect();
        assert_eq!(
            order,
            [1, 2, 3, 4, 5],
            "the last value made is written last"
        );
        assert!(
            seen.iter().all(|&(_, id)| id == seen[0].1),
            "the writes ran on threads of their own"
        );
        assert_ne!(seen[0].1, thread::current().id(), "written on the caller");
    }

    /// A bounded close gives up on a write that does not end, and a closed queue takes no
    /// more. Fails when the close waits without end or a later write is accepted and lost.
    #[test]
    fn a_bounded_close_returns_while_a_write_still_waits() {
        let queue = WriteQueue::new("write-queue-bounded");
        let (release, gate) = mpsc::channel::<()>();
        queue
            .write("write-queue-bounded", move || {
                let _ = gate.recv_timeout(Duration::from_secs(10));
            })
            .expect("the thread starts");
        assert!(
            !queue.close(Some(Duration::from_millis(50))),
            "the close reported a waiting write as done"
        );
        assert!(
            queue.write("write-queue-bounded", || {}).is_err(),
            "a closed queue took a write"
        );
        release.send(()).expect("the write still waits");
    }

    /// A choice made later makes the earlier one stale.
    #[test]
    fn only_the_newest_choice_is_the_latest() {
        let choice = Latest::default();
        let first = choice.take();
        assert!(choice.is_latest(first));
        let second = choice.take();
        assert!(!choice.is_latest(first), "an older choice still counts");
        assert!(choice.is_latest(second));
    }
}
