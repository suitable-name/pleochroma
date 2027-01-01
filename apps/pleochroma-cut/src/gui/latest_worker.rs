//! A lazy background worker with one waiting request and a flag for overtaken work.

use super::{
    background::guarded,
    thread_start::{start_thread, start_view_worker},
};
use std::{
    fmt, io,
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// A worker's view of whether a newer request or a cancellation overtook it.
pub struct Turn {
    superseded: Arc<AtomicBool>,
}

impl Turn {
    #[must_use]
    pub fn superseded(&self) -> bool {
        self.flag().load(Ordering::Acquire)
    }

    #[must_use]
    pub fn flag(&self) -> &AtomicBool {
        &self.superseded
    }

    /// The same flag, for an answer that will land after this turn has ended.
    #[must_use]
    pub fn shared(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.superseded)
    }
}

/// A request whose worker could not start.
pub struct Refused<R> {
    pub request: Box<R>,
    pub error: io::Error,
}

impl<R> fmt::Debug for Refused<R> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Refused")
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

struct Queue<R> {
    pending: Option<R>,
    // The last turn stays reachable after work ended, until the next turn begins.
    running: Option<Arc<AtomicBool>>,
    started: bool,
    closed: bool,
}

impl<R> Queue<R> {
    fn mark_overtaken(&self) {
        if let Some(flag) = &self.running {
            flag.store(true, Ordering::Release);
        }
    }

    fn cancel(&mut self) -> Option<R> {
        self.mark_overtaken();
        self.pending.take()
    }
}

type Handler<R> = Box<dyn FnMut(R, &Turn) + Send>;

struct Shared<R> {
    queue: Mutex<Queue<R>>,
    wake: Condvar,
    handle: Mutex<Handler<R>>,
}

impl<R> Shared<R> {
    fn next(&self) -> Option<(R, Turn)> {
        let queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        let mut queue = self.wake
            .wait_while(queue, |queue| !queue.closed && queue.pending.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        if queue.closed {
            return None;
        }
        let request = queue.pending.take()?;
        let turn = Turn { superseded: Arc::new(AtomicBool::new(false)) };
        queue.running = Some(turn.shared());
        drop(queue);
        Some((request, turn))
    }

    fn run(&self) {
        while let Some((request, turn)) = self.next() {
            let mut handle = self.handle.lock().unwrap_or_else(PoisonError::into_inner);
            handle(request, &turn);
        }
    }
}

enum Ownership {
    Detached,
    View,
}

/// One worker thread with at most one waiting request, started on the first submit.
///
/// Dropping it drops the waiting request and raises the flag of the running one. The thread
/// ends when the running request returns. The harness joins workers owned by a view.
pub struct LatestWorker<R: Send + 'static> {
    name: &'static str,
    ownership: Ownership,
    shared: Arc<Shared<R>>,
}

impl<R: Send + 'static> LatestWorker<R> {
    /// Keeps the handler ready for the first request. The failure callback receives the
    /// request's key when the handler panics, and the worker carries on.
    pub fn new<K>(
        name: &'static str,
        key: impl Fn(&R) -> K + Send + 'static,
        mut handle: impl FnMut(R, &Turn) + Send + 'static,
        mut failed: impl FnMut(K, &str) + Send + 'static,
    ) -> Self {
        let handle: Handler<R> = Box::new(move |request, turn: &Turn| {
            let key = guarded(name, || key(&request));
            if let Err(text) = guarded(name, || handle(request, turn))
                && let Ok(key) = key
            {
                let _ = guarded(name, || failed(key, &text));
            }
        });
        Self {
            name,
            ownership: Ownership::Detached,
            shared: Arc::new(Shared {
                queue: Mutex::new(Queue { pending: None, running: None, started: false, closed: false }),
                wake: Condvar::new(),
                handle: Mutex::new(handle),
            }),
        }
    }

    /// Starts this worker in the current window's registry so its child workers
    /// belong to that same window.
    pub fn new_for_view<K>(
        name: &'static str,
        key: impl Fn(&R) -> K + Send + 'static,
        handle: impl FnMut(R, &Turn) + Send + 'static,
        failed: impl FnMut(K, &str) + Send + 'static,
    ) -> Self {
        let mut worker = Self::new(name, key, handle, failed);
        worker.ownership = Ownership::View;
        worker
    }

    /// Makes a worker whose thread is always refused.
    #[cfg(test)]
    pub(crate) fn without_thread() -> Self {
        let worker = Self::new("no-worker", |_| (), |_, _| {}, |(), _| {});
        worker.shared.queue.lock().unwrap_or_else(PoisonError::into_inner).closed = true;
        worker
    }

    /// Marks running work overtaken and returns any waiting request this one replaced.
    ///
    /// # Errors
    ///
    /// When the thread cannot start, returns the request to the caller. A later submit tries
    /// again.
    pub fn submit(&self, request: R) -> Result<Option<R>, Refused<R>> {
        let mut queue = self.shared.queue.lock().unwrap_or_else(PoisonError::into_inner);
        if queue.closed {
            return Err(Refused {
                request: Box::new(request),
                error: io::Error::other("the worker thread is closed"),
            });
        }
        if !queue.started {
            let shared = Arc::clone(&self.shared);
            let run = move || shared.run();
            let start = match self.ownership {
                Ownership::Detached => start_thread(self.name, run).map(drop),
                Ownership::View => start_view_worker(self.name, run),
            };
            if let Err(error) = start {
                return Err(Refused { request: Box::new(request), error });
            }
            queue.started = true;
        }
        queue.mark_overtaken();
        let old = queue.pending.replace(request);
        drop(queue);
        self.shared.wake.notify_one();
        Ok(old)
    }

    /// Marks running work cancelled and takes the waiting request, if any.
    pub fn cancel(&self) -> Option<R> {
        self.shared.queue.lock().unwrap_or_else(PoisonError::into_inner).cancel()
    }
}

impl<R: Send + 'static> Drop for LatestWorker<R> {
    fn drop(&mut self) {
        let pending = {
            let mut queue = self.shared.queue.lock().unwrap_or_else(PoisonError::into_inner);
            queue.closed = true;
            queue.cancel()
        };
        self.shared.wake.notify_one();
        drop(pending);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness_support::refuse_next_thread;
    use std::{sync::mpsc, time::Duration};

    const WAIT: Duration = Duration::from_secs(10);

    #[test]
    fn a_newer_request_flags_the_running_one_and_comes_back_when_replaced() {
        let (start_tx, start_rx) = mpsc::channel();
        let (open, gate) = mpsc::channel();
        let (seen_tx, seen_rx) = mpsc::channel();
        let worker = LatestWorker::new(
            "t",
            |n: &u32| *n,
            move |n, turn| {
                start_tx.send((n, turn.shared())).expect("the test observes the request");
                if n == 0 || n == 3 {
                    gate.recv_timeout(WAIT).expect("the gate opens");
                    seen_tx.send((n, turn.superseded())).expect("the test observes the flag");
                }
            },
            |_, _| {},
        );

        assert_eq!(worker.submit(0).expect("worker starts"), None);
        let (started, flag) = start_rx.recv_timeout(WAIT).expect("request begins");
        assert_eq!(started, 0);
        assert!(!flag.load(Ordering::Acquire));
        assert_eq!(worker.submit(1).expect("request waits"), None);
        assert!(flag.load(Ordering::Acquire));
        assert_eq!(worker.submit(2).expect("new request wins"), Some(1));
        open.send(()).expect("the first gate opens");
        assert_eq!(seen_rx.recv_timeout(WAIT), Ok((0, true)));
        assert_eq!(start_rx.recv_timeout(WAIT).expect("latest request").0, 2);

        worker.submit(3).expect("next request");
        let (started, flag) = start_rx.recv_timeout(WAIT).expect("cancellable request begins");
        assert_eq!(started, 3);
        assert!(!flag.load(Ordering::Acquire));
        assert_eq!(worker.submit(4).expect("a request waits"), None);
        assert_eq!(worker.cancel(), Some(4));
        assert!(flag.load(Ordering::Acquire));
        assert_eq!(worker.cancel(), None);
        open.send(()).expect("the second gate opens");
        assert_eq!(seen_rx.recv_timeout(WAIT), Ok((3, true)));
        worker.submit(5).expect("request after cancellation");
        assert_eq!(start_rx.recv_timeout(WAIT).expect("request after cancellation").0, 5);
    }

    #[test]
    fn the_flag_of_a_finished_request_is_still_raised_by_the_next_one() {
        let (flag_tx, flag_rx) = mpsc::channel();
        let worker = LatestWorker::new(
            "t",
            |n: &u32| *n,
            move |n, turn| flag_tx.send((n, turn.shared())).expect("the test observes the flag"),
            |_, _| {},
        );
        worker.submit(5).expect("first request");
        let (first, flag5) = flag_rx.recv_timeout(WAIT).expect("first flag");
        assert_eq!(first, 5);
        drop(worker.shared.handle.lock().expect("first handler has returned"));
        assert!(!flag5.load(Ordering::Acquire));

        worker.submit(6).expect("second request");
        let (second, flag6) = flag_rx.recv_timeout(WAIT).expect("second flag");
        assert_eq!(second, 6);
        drop(worker.shared.handle.lock().expect("second handler has returned"));
        assert!(flag5.load(Ordering::Acquire));
        assert!(!flag6.load(Ordering::Acquire));
        assert_eq!(worker.cancel(), None);
        assert!(flag6.load(Ordering::Acquire));
    }

    #[test]
    fn a_refused_start_hands_the_request_back_and_the_next_submit_starts() {
        let (send, receive) = mpsc::channel();
        let worker = LatestWorker::new(
            "t",
            |n: &u32| *n,
            move |n, _| send.send(n).expect("the test observes the request"),
            |_, _| {},
        );
        assert!(!worker.shared.queue.lock().expect("queue").started);
        let fault = refuse_next_thread("t");
        assert!(!fault.reached());
        let refused = worker.submit(1).expect_err("the start is refused");
        assert!(fault.reached());
        assert_eq!(*refused.request, 1);
        assert_eq!(refused.error.to_string(), "refused by the UI harness");
        assert_eq!(receive.try_recv(), Err(mpsc::TryRecvError::Empty));
        assert_eq!(worker.submit(2).expect("the second start works"), None);
        assert_eq!(receive.recv_timeout(WAIT), Ok(2));

        let closed = LatestWorker::<u32>::without_thread();
        for n in [3, 4] {
            assert_eq!(*closed.submit(n).expect_err("there is no thread").request, n);
        }
    }

    #[test]
    fn dropping_the_worker_ends_its_thread() {
        let (send, receive) = mpsc::channel();
        let worker = LatestWorker::new(
            "t",
            |n: &u32| *n,
            move |n, _| send.send(n).expect("the test observes the request"),
            |_, _| {},
        );
        worker.submit(1).expect("worker starts");
        assert_eq!(receive.recv_timeout(WAIT), Ok(1));
        drop(worker);
        assert_eq!(
            receive.recv_timeout(WAIT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn a_panic_reports_its_own_request_and_nothing_runs_after_the_drop() {
        let (started_tx, started_rx) = mpsc::channel();
        let (failed_tx, failed_rx) = mpsc::channel();
        let (open, gate) = mpsc::channel();
        let worker = LatestWorker::new(
            "t",
            |n: &u32| *n,
            move |n, turn| match n {
                6 | 7 => panic!("boom"),
                _ => {
                    started_tx.send((n, turn.shared())).expect("test receiver");
                    if n == 1 {
                        gate.recv_timeout(WAIT).expect("gate opens after drop");
                    }
                }
            },
            move |key, text| {
                failed_tx.send((key, text.to_owned())).expect("test receiver");
                assert_ne!(key, 6, "the failure handler panics too");
            },
        );

        worker.submit(7).expect("the panicking request starts");
        assert_eq!(failed_rx.recv_timeout(WAIT), Ok((7, "boom".to_owned())));
        worker.submit(8).expect("a request after panic");
        assert_eq!(started_rx.recv_timeout(WAIT).expect("first recovery").0, 8);
        worker.submit(6).expect("a request whose failure handler panics");
        assert_eq!(failed_rx.recv_timeout(WAIT), Ok((6, "boom".to_owned())));
        worker.submit(9).expect("a request after the callback panic");
        assert_eq!(started_rx.recv_timeout(WAIT).expect("second recovery").0, 9);
        assert_eq!(failed_rx.try_recv(), Err(mpsc::TryRecvError::Empty));

        worker.submit(1).expect("a blocked request");
        let (started, flag) = started_rx.recv_timeout(WAIT).expect("blocked request starts");
        assert_eq!(started, 1);
        worker.submit(2).expect("a request waits");
        drop(worker);
        assert!(flag.load(Ordering::Acquire));
        open.send(()).expect("release the blocked request");
        assert!(matches!(started_rx.recv_timeout(WAIT), Err(mpsc::RecvTimeoutError::Disconnected)));
    }
}
