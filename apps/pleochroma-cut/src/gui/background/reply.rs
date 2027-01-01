//! Exactly one continuation for each background reply.

use crate::gui::{thread_start::refusal_sentence, window_local::window_local};
use slint::ComponentHandle;
use std::{
    any::Any,
    collections::BTreeMap,
    marker::PhantomData,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread,
};

type Answer = Result<Box<dyn Any + Send>, Lost>;
type Continuation = Box<dyn FnOnce(Answer)>;
type Task = Box<dyn FnOnce() + Send>;
pub(in crate::gui) type Poster = Arc<dyn Fn(Task) + Send + Sync>;

window_local! {
    static WAITING: BTreeMap<u64, Continuation>, holds: |waiting| !waiting.is_empty();
}

static NEXT_REPLY: AtomicU64 = AtomicU64::new(1);

/// Why a worker could not give a result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lost {
    NotStarted(String),
    Panicked,
    Closed,
}

impl Lost {
    /// A sentence about the interrupted operation.
    #[must_use]
    pub fn sentence(&self, what: &str) -> String {
        match self {
            Self::NotStarted(error) => refusal_sentence(what, error),
            Self::Panicked => format!("{what}: the work stopped because of an internal error."),
            Self::Closed => format!("{what}: the work was stopped before it ended."),
        }
    }
}

/// A worker's obligation to answer once. Dropping it posts the applicable failure.
#[must_use = "dropping a reply posts a failure"]
pub struct Reply<T: Send + 'static> {
    id: Option<u64>,
    poster: Poster,
    marker: PhantomData<fn(T)>,
}

impl<T: Send + 'static> Reply<T> {
    /// Registers the continuation on the window thread and queues its delivery there.
    pub fn expect<W: ComponentHandle + 'static>(
        window: &W,
        done: impl FnOnce(&W, Result<T, Lost>) + 'static,
    ) -> Self {
        Self::waiting(event_loop_poster(), super::for_window(window, done))
    }

    #[cfg(test)]
    pub fn expect_with(poster: Poster, done: impl FnOnce(Result<T, Lost>) + 'static) -> Self {
        Self::waiting(poster, done)
    }

    fn waiting(poster: Poster, done: impl FnOnce(Result<T, Lost>) + 'static) -> Self {
        let id = NEXT_REPLY.fetch_add(1, Ordering::Relaxed);
        WAITING.with_mut(|waiting| {
            waiting.insert(id, Box::new(move |answer| {
                let answer = answer.and_then(|value| {
                    value.downcast::<T>().map(|value| *value).map_err(|_| Lost::Panicked)
                });
                done(answer);
            }));
        });
        Self { id: Some(id), poster, marker: PhantomData }
    }

    /// Answers the request with its result.
    pub fn send(mut self, value: T) {
        self.post(Ok(Box::new(value)));
    }

    /// Answers the request with its failure.
    pub fn fail(mut self, lost: Lost) {
        self.post(Err(lost));
    }

    fn post(&mut self, answer: Answer) {
        let Some(id) = self.id.take() else { return };
        (self.poster)(Box::new(move || {
            let continuation = WAITING.with_mut(|waiting| waiting.remove(&id));
            if let Some(continuation) = continuation {
                continuation(answer);
            }
        }));
    }
}

impl<T: Send + 'static> Drop for Reply<T> {
    fn drop(&mut self) {
        let lost = if thread::panicking() { Lost::Panicked } else { Lost::Closed };
        self.post(Err(lost));
    }
}

pub(in crate::gui) fn event_loop_poster() -> Poster {
    #[cfg(test)]
    if let Some(poster) = testing::captured_poster() {
        return poster;
    }
    Arc::new(|task| {
        let _ = slint::invoke_from_event_loop(task);
    })
}

/// Uses a weak window handle so the continuation runs only while that window lives.
pub fn for_window<W: ComponentHandle + 'static, T>(
    window: &W,
    done: impl FnOnce(&W, Result<T, Lost>) + 'static,
) -> impl FnOnce(Result<T, Lost>) + 'static {
    let weak = window.as_weak();
    move |answer| {
        if let Some(window) = weak.upgrade() {
            done(&window, answer);
        }
    }
}

#[cfg(test)]
mod testing {
    use super::{Poster, Task};
    use std::{
        cell::RefCell,
        mem,
        sync::{Arc, Condvar, Mutex, PoisonError},
        time::Duration,
    };

    type Queue = (Mutex<Vec<Task>>, Condvar);

    thread_local! {
        static CAPTURED: RefCell<Option<Poster>> = const { RefCell::new(None) };
    }

    pub(super) fn captured_poster() -> Option<Poster> {
        CAPTURED.with(|captured| captured.borrow().clone())
    }

    struct RestorePoster(Option<Poster>);

    impl Drop for RestorePoster {
        fn drop(&mut self) {
            CAPTURED.with(|captured| *captured.borrow_mut() = self.0.take());
        }
    }

    /// A poster whose callbacks are delivered explicitly by the test thread.
    #[derive(Clone, Default)]
    pub struct Posted {
        queue: Arc<Queue>,
    }

    impl Posted {
        /// Receives replies registered on this thread while `work` is running.
        pub fn capture<R>(&self, work: impl FnOnce() -> R) -> R {
            let previous = CAPTURED.with(|captured| captured.replace(Some(self.poster())));
            let _restore = RestorePoster(previous);
            work()
        }

        pub fn poster(&self) -> Poster {
            let queue = Arc::clone(&self.queue);
            Arc::new(move |task| {
                queue.0.lock().unwrap_or_else(PoisonError::into_inner).push(task);
                queue.1.notify_all();
            })
        }

        pub fn wait_for(&self, count: usize) {
            let (pending, wake) = &*self.queue;
            let got = wake
                .wait_timeout_while(
                    pending.lock().unwrap_or_else(PoisonError::into_inner),
                    Duration::from_secs(10),
                    |tasks| tasks.len() < count,
                )
                .unwrap_or_else(PoisonError::into_inner)
                .0
                .len();
            assert!(got >= count, "expected {count} replies, got {got}");
        }

        pub fn land(&self) -> usize {
            let tasks = mem::take(&mut *self.queue.0.lock().unwrap_or_else(PoisonError::into_inner));
            let count = tasks.len();
            for task in tasks {
                task();
            }
            count
        }
    }
}

#[cfg(test)]
pub use testing::Posted;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MainWindow, gui::window_local::release_all};
    use pleochroma_cut_ui_units::on_ui_thread;
    use std::{cell::{Cell, RefCell}, rc::Rc};

    #[test]
    fn a_reply_is_answered_exactly_once() {
        let posted = Posted::default();
        let log = Rc::new(RefCell::new(Vec::new()));
        let reply = || {
            let log = Rc::clone(&log);
            Reply::<u8>::expect_with(posted.poster(), move |answer| log.borrow_mut().push(answer))
        };
        let check = |expected| {
            assert!(log.borrow().is_empty());
            posted.wait_for(1);
            assert_eq!(posted.land(), 1);
            assert_eq!(log.borrow_mut().pop(), Some(expected));
            assert!(log.borrow().is_empty());
            assert_eq!(posted.land(), 0);
            assert!(WAITING.peek(BTreeMap::is_empty));
        };

        reply().send(7);
        check(Ok(7));
        let refused = Lost::NotStarted("no".into());
        reply().fail(refused.clone());
        check(Err(refused.clone()));
        drop(reply());
        check(Err(Lost::Closed));
        let pending = reply();
        assert!(thread::spawn(move || {
            let _pending = pending;
            panic!("boom");
        }).join().is_err());
        check(Err(Lost::Panicked));

        assert_eq!(refused.sentence("X"), "X: the worker thread could not be created (no).");
        assert_eq!(Lost::Panicked.sentence("X"), "X: the work stopped because of an internal error.");
        assert_eq!(Lost::Closed.sentence("X"), "X: the work was stopped before it ended.");
    }

    #[test]
    fn a_continuation_may_ask_again_and_is_released_with_the_window() {
        let posted = Posted::default();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let second_poster = posted.poster();
        let log = Rc::clone(&seen);
        Reply::expect_with(posted.poster(), move |answer| {
            log.borrow_mut().push(answer);
            Reply::expect_with(second_poster, move |answer| log.borrow_mut().push(answer)).send(2);
        }).send(1);
        assert_eq!(posted.land(), 1);
        assert_eq!(*seen.borrow(), [Ok(1)]);
        assert_eq!(posted.land(), 1);
        assert_eq!(*seen.borrow(), [Ok(1), Ok(2)]);

        let token = Rc::new(());
        let held = Rc::clone(&token);
        let pending = Reply::<u8>::expect_with(posted.poster(), move |_| drop(held));
        assert_eq!(Rc::strong_count(&token), 2);
        release_all();
        assert_eq!(Rc::strong_count(&token), 1);
        pending.send(1);
        assert_eq!(posted.land(), 1);

        on_ui_thread(|| {
            let posted = Posted::default();
            let seen = Rc::new(Cell::new(None));
            for keep in [false, true] {
                let ui = MainWindow::new().expect("a test window");
                let got = Rc::clone(&seen);
                let reply = Reply::expect_with(posted.poster(), for_window(&ui, move |_, answer| {
                    got.set(Some(answer));
                }));
                let _live = keep.then_some(ui);
                reply.send(1);
                assert_eq!(posted.land(), 1);
                assert_eq!(seen.take(), keep.then_some(Ok(1)));
            }

            let ui = MainWindow::new().expect("a test window");
            let called = Rc::new(Cell::new(false));
            let seen = Rc::clone(&called);
            Reply::<u8>::expect(&ui, move |_, _| seen.set(true)).send(1);
            release_all();
            assert!(!called.get());
            assert!(WAITING.peek(BTreeMap::is_empty));
        });
    }
}
