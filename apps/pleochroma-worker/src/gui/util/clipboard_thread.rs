//! The clipboard, used from a thread of its own.
//!
//! Opening the clipboard and setting its text can block (a locked session, a slow clipboard
//! manager), so a handler never does it on the UI thread. One named thread owns the
//! [`ClipboardHolder`] for the life of the program (it belongs to no window, so closing a window
//! leaves it running by design; the program's quit path stops it with [`shutdown`]): the
//! clipboard stays open between copies (some platforms drop the text with it) and is never
//! moved between threads. A handler sends the thread a job and returns; the answer comes back
//! to the UI thread through the event loop.

use crate::{
    blocks::thread_start::{SystemThreads, ThreadStarter},
    gui::{
        app::AppWindow,
        util::clipboard::{ClipboardError, ClipboardHolder, ClipboardPort, WipedText},
    },
};
use std::{
    io,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::Duration,
};
use zeroize::Zeroizing;

/// What the clipboard thread is asked to do.
type Job<P> = Box<dyn FnOnce(&mut ClipboardHolder<P>) + Send>;

/// A thread that owns a clipboard holder and runs jobs on it one after the other.
pub struct ClipboardThread<P: ClipboardPort + 'static> {
    sender: Sender<Job<P>>,
    /// Told when the thread leaves its job loop (or panics).
    finished: Receiver<()>,
    worker: std::thread::JoinHandle<()>,
}

impl<P: ClipboardPort + 'static> ClipboardThread<P> {
    /// Starts the thread; the clipboard is opened by `open` on its first use.
    ///
    /// # Errors
    ///
    /// The error of the starter when the thread could not start.
    pub fn start<S: ThreadStarter>(starter: &S, open: fn() -> Option<P>) -> io::Result<Self> {
        let (sender, receiver) = channel::<Job<P>>();
        let (finished_tx, finished) = channel::<()>();
        let worker = starter.start("clipboard", move || {
            let mut holder = ClipboardHolder::with_opener(open);
            for job in receiver {
                job(&mut holder);
            }
            let _ = finished_tx.send(());
        })?;
        Ok(Self {
            sender,
            finished,
            worker,
        })
    }

    /// Drops the job queue and joins the thread, passing a panic of the thread on.
    ///
    /// # Panics
    ///
    /// When the clipboard thread panicked.
    pub fn shutdown(self) {
        let Self {
            sender,
            finished,
            worker,
        } = self;
        drop(sender);
        drop(finished);
        if let Err(panic) = worker.join() {
            std::panic::resume_unwind(panic);
        }
    }

    /// Hands `job` to the thread and returns at once, before it has run.
    ///
    /// # Errors
    ///
    /// When the thread has ended.
    pub fn run(
        &self,
        job: impl FnOnce(&mut ClipboardHolder<P>) + Send + 'static,
    ) -> io::Result<()> {
        self.sender
            .send(Box::new(job))
            .map_err(|_| io::Error::other("the clipboard thread has stopped"))
    }
}

/// The thread of the system clipboard, started on first use.
static SYSTEM: Mutex<Option<ClipboardThread<arboard::Clipboard>>> = Mutex::new(None);

/// Stops the clipboard thread on the program's quit path: drops its job queue and waits at
/// most `wait` for a job it is running, so the queued jobs are drained and the thread has ended.
///
/// Returns whether the thread has ended; one still inside a blocked clipboard call is logged
/// and left to the process exit. Take the thread out of the global slot before waiting for its
/// holder to drop.
#[must_use]
pub fn shutdown(wait: Duration) -> bool {
    set_reader(None);
    let thread = crate::blocks::lock::lock(&SYSTEM).take();
    let Some(thread) = thread else {
        return true;
    };
    let ClipboardThread {
        sender,
        finished,
        worker,
    } = thread;
    drop(sender);
    match finished.recv_timeout(wait) {
        Ok(()) | Err(RecvTimeoutError::Disconnected) => {
            let ended = worker.join();
            if ended.is_err() {
                tracing::warn!("the clipboard thread panicked while ending");
            }
            true
        }
        Err(RecvTimeoutError::Timeout) => {
            tracing::warn!("the clipboard thread is still busy; it ends with the process");
            false
        }
    }
}

/// Drains queued clipboard jobs and joins the thread unconditionally, for tests. Take the
/// thread out of the global slot before waiting for its holder to drop.
///
/// # Panics
///
/// If the clipboard worker panicked.
#[cfg(any(test, feature = "test-support"))]
pub fn shutdown_for_test() {
    set_reader(None);
    let thread = crate::blocks::lock::lock(&SYSTEM).take();
    if let Some(thread) = thread {
        thread.shutdown();
    }
}

/// Runs `job` on the system clipboard's thread, starting it first when needed.
fn run_system(job: impl FnOnce(&mut ClipboardHolder) + Send + 'static) -> io::Result<()> {
    let mut slot = crate::blocks::lock::lock(&SYSTEM);
    if slot.is_none() {
        *slot = Some(ClipboardThread::start(&SystemThreads, || {
            arboard::Clipboard::new().ok()
        })?);
    }
    slot.as_ref().map_or_else(
        || Err(io::Error::other("no clipboard thread")),
        |thread| thread.run(job),
    )
}

/// Copies `text` as plain text and tells `done` (on the UI thread) how it went. Returns before
/// the copy has happened.
///
/// # Errors
///
/// When the clipboard thread could not start; `done` is not called then.
pub fn copy_text(
    weak: &slint::Weak<AppWindow>,
    text: String,
    done: impl FnOnce(&AppWindow, Result<(), ClipboardError>) + Send + 'static,
) -> io::Result<()> {
    let weak = weak.clone();
    run_system(move |holder| {
        let result = holder.copy_text(&text);
        let _ = weak.upgrade_in_event_loop(move |window| done(&window, result));
    })
}

/// Copies a secret (kept out of the platform's history, remembered for [`clear_secret`]) and
/// tells `done` how it went. Returns before the copy has happened.
///
/// # Errors
///
/// When the clipboard thread could not start; `done` is not called then.
pub fn copy_secret(
    weak: &slint::Weak<AppWindow>,
    text: Zeroizing<String>,
    done: impl FnOnce(&AppWindow, Result<(), ClipboardError>) + Send + 'static,
) -> io::Result<()> {
    let weak = weak.clone();
    run_system(move |holder| {
        let result = holder.copy_secret(&text);
        let _ = weak.upgrade_in_event_loop(move |window| done(&window, result));
    })
}

/// What reads the text for [`read_text`] in place of the system clipboard.
pub type Reader = Arc<dyn Fn() -> Result<String, ClipboardError> + Send + Sync>;

/// The reader set by [`set_reader`].
static READER: Mutex<Option<Reader>> = Mutex::new(None);

/// Makes [`read_text`] read through `reader` (on the clipboard thread) instead of the system
/// clipboard, or the system clipboard again for `None`.
///
/// This is the seam a window check uses to
/// hold a read shut and to run without a real clipboard; the program never sets it.
pub fn set_reader(reader: Option<Reader>) {
    *crate::blocks::lock::lock(&READER) = reader;
}

/// Reads the text on the clipboard and passes it to `done` on the UI thread, in a buffer that is
/// wiped when it drops.
///
/// # Errors
///
/// When the clipboard thread could not start; `done` is not called then.
pub fn read_text(
    weak: &slint::Weak<AppWindow>,
    done: impl FnOnce(&AppWindow, Result<WipedText, ClipboardError>) + Send + 'static,
) -> io::Result<()> {
    let weak = weak.clone();
    let reader = crate::blocks::lock::lock(&READER).clone();
    run_system(move |holder| {
        let result = reader.map_or_else(|| holder.read_text(), |read| read().map(WipedText::new));
        let _ = weak.upgrade_in_event_loop(move |window| done(&window, result));
    })
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How often this thread asked for the secret to be cleared.
    static CLEARS_ASKED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How often the calling thread has asked for the copied secret to be cleared (window checks).
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn clears_asked_for_test() -> u64 {
    CLEARS_ASKED.with(std::cell::Cell::get)
}

/// Empties the clipboard if it still holds the secret last copied; nobody waits for it.
pub fn clear_secret() {
    #[cfg(any(test, feature = "test-support"))]
    CLEARS_ASKED.with(|asked| asked.set(asked.get() + 1));
    if let Err(e) = run_system(|holder| {
        holder.clear_secret();
    }) {
        tracing::warn!("the clipboard could not be cleared: {e}");
    }
}

/// [`clear_secret`] for the end of the program, which waits up to `wait` for the thread.
///
/// The process must not end before the clipboard is empty. Returns whether the clipboard thread
/// finished the job in time.
pub fn clear_secret_and_wait(wait: Duration) -> bool {
    let (done, finished) = channel::<()>();
    let sent = run_system(move |holder| {
        holder.clear_secret();
        let _ = done.send(());
    });
    match sent {
        Ok(()) => finished.recv_timeout(wait).is_ok(),
        Err(e) => {
            tracing::warn!("the clipboard could not be cleared: {e}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::thread_start::RefusingThreads;
    use std::{sync::mpsc, time::Duration};

    /// A clipboard with no content that accepts everything.
    struct Fake;

    impl ClipboardPort for Fake {
        fn set_text(&mut self, _text: &str) -> Result<(), String> {
            Ok(())
        }
        fn set_secret(&mut self, _text: &str) -> Result<(), String> {
            Ok(())
        }
        fn text(&mut self) -> Result<WipedText, String> {
            Ok(WipedText::new("x".to_owned()))
        }
        fn clear(&mut self) -> Result<(), String> {
            Ok(())
        }
    }

    /// A handler that sends a clipboard job is back before the job has run. The first
    /// job waits for a message the test sends after `run` returned, so a job run on the
    /// caller would hang; the second shows the jobs run in order on the thread.
    #[test]
    fn the_caller_returns_before_the_clipboard_work_runs() {
        let thread = ClipboardThread::start(&SystemThreads, || Some(Fake)).expect("starts");
        let (release, gate) = mpsc::channel::<()>();
        let (answer_tx, answer) = mpsc::channel::<&'static str>();
        let first = answer_tx.clone();
        thread
            .run(move |_| {
                gate.recv_timeout(Duration::from_secs(10))
                    .expect("the test releases the work");
                first.send("first").expect("listening");
            })
            .expect("sent");
        thread
            .run(move |holder| {
                assert!(holder.copy_text("a").is_ok());
                answer_tx.send("second").expect("listening");
            })
            .expect("sent");
        assert!(
            answer.try_recv().is_err(),
            "nothing ran while the work is held"
        );
        release.send(()).expect("the work waits");
        assert_eq!(answer.recv_timeout(Duration::from_secs(10)), Ok("first"));
        assert_eq!(answer.recv_timeout(Duration::from_secs(10)), Ok("second"));
    }

    /// A thread-local sender survives the queued job itself. It is destroyed only as the
    /// clipboard worker exits, so an acknowledgement from the job alone is insufficient.
    #[test]
    fn harness_shutdown_drains_and_joins_the_clipboard_thread() {
        thread_local! {
            static UNTIL_EXIT: std::cell::RefCell<Option<Sender<()>>> = const {
                std::cell::RefCell::new(None)
            };
        }
        let (held, exited) = channel();
        let (done, ran) = channel();
        let worker = ClipboardThread::start(&SystemThreads, || Some(Fake)).expect("starts");
        worker
            .run(move |_| {
                UNTIL_EXIT.with_borrow_mut(|slot| *slot = Some(held));
                done.send(()).expect("the check is listening");
            })
            .expect("queued");
        worker.shutdown();
        assert_eq!(ran.try_recv(), Ok(()), "the job was drained");
        assert_eq!(exited.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    /// Only joining the private worker can propagate its panic to the test thread.
    #[test]
    #[should_panic(expected = "clipboard job failed")]
    fn harness_shutdown_observes_a_failed_clipboard_job() {
        let worker = ClipboardThread::start(&SystemThreads, || Some(Fake)).expect("starts");
        worker
            .run(|_| panic!("clipboard job failed"))
            .expect("queued");
        worker.shutdown();
    }

    /// A thread that cannot start is an error to show; nothing runs on the caller.
    #[test]
    fn a_refused_clipboard_thread_is_an_error() {
        let started = ClipboardThread::start(&RefusingThreads::always(), || Some(Fake));
        assert!(started.is_err());
    }
}
