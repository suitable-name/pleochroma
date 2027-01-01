//! HDR work on the shared HDR worker whose answer comes home to a continuation that is not
//! `Send`.
//!
//! `queue_hdr_work` runs its `finish` on the worker thread, which cannot hold the window state a
//! continuation needs (`Rc`s, the preview state). [`decode_then`] leaves the answer in an
//! inbox instead, and a future on the UI thread's event loop (`slint::spawn_local`) picks it up
//! and runs the continuation there. The window is held weakly: a window released meanwhile gets
//! nothing.
//!
//! For loads the cutter waits for: the Lighting tab, saved lightings, a job view, the start-up
//! reload. A picture that waits in a queue uses `render_export::preset_maps::decode_map`.

use crate::{
    MainWindow,
    bridge::{
        remote::hdr_asset::{MapUse, queue_hdr_work},
        render_thread::load_env_map,
    },
};
use pleochroma::renderer::env_map::EnvironmentMap;
use slint::ComponentHandle;
use std::{
    cell::Cell,
    future::Future,
    pin::Pin,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
    task::{Context, Poll, Waker},
};

/// What the cutter reads when the event loop takes no continuation.
const NO_LOOP: &str = "The HDR map could not be loaded: the program is closing.";

/// Where the worker leaves its answer for the future waiting on the UI thread.
struct Inbox<T> {
    state: Mutex<InboxState<T>>,
}

struct InboxState<T> {
    answer: Option<T>,
    waker: Option<Waker>,
}

impl<T> Inbox<T> {
    const fn new() -> Self {
        Self {
            state: Mutex::new(InboxState {
                answer: None,
                waker: None,
            }),
        }
    }

    fn deliver(&self, answer: T) {
        let waker = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.answer = Some(answer);
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// Waits for an [`Inbox`].
struct Arrival<T>(Arc<Inbox<T>>);

impl<T> Future for Arrival<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let mut state = self.0.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(answer) = state.answer.take() {
            return Poll::Ready(answer);
        }
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

/// Decodes the map at `path` for a choice that begins only when the loader takes the request.
/// `accepted` makes the choice then, and `done` gets it with the answer on the UI thread.
///
/// # Errors
///
/// The loader's refusal as a sentence; neither closure runs then.
pub(in crate::gui) fn decode_chosen<C: 'static>(
    ui: &MainWindow,
    purpose: MapUse,
    path: &str,
    accepted: impl FnOnce() -> C,
    done: impl FnOnce(&MainWindow, C, Result<Arc<EnvironmentMap>, String>) + 'static,
) -> Result<(), String> {
    let path = path.to_owned();
    after_acceptance::<MainWindow, Result<Arc<EnvironmentMap>, String>, C>(
        |land| decode_then(ui, purpose, move || load_env_map(&path), land),
        accepted,
        done,
    )
}

/// Calls `start` with the continuation of a request and makes the choice only when `start`
/// took the request. The continuation must run after `start` returned.
fn after_acceptance<W: 'static, T: 'static, C: 'static>(
    start: impl FnOnce(Box<dyn FnOnce(&W, T)>) -> Result<(), String>,
    accepted: impl FnOnce() -> C,
    done: impl FnOnce(&W, C, T) + 'static,
) -> Result<(), String> {
    let slot = Rc::new(Cell::new(None));
    let choice = Rc::clone(&slot);
    start(Box::new(move |window: &W, answer: T| {
        if let Some(choice) = choice.take() {
            done(window, choice, answer);
        }
    }))?;
    slot.set(Some(accepted()));
    Ok(())
}

/// Runs `work` on the HDR worker and then `done` with its answer on the UI thread, if the window
/// still exists then. A panic in `work` comes back as an `Err`, and so does a newer request of
/// the same `purpose` that took the place of this one while it waited.
///
/// # Errors
///
/// The refusal of the worker thread as a sentence, or [`NO_LOOP`] when the answer cannot be
/// waited for; `done` does not run then.
pub(in crate::gui) fn decode_then<T: Send + 'static>(
    ui: &MainWindow,
    purpose: MapUse,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
    done: impl FnOnce(&MainWindow, Result<T, String>) + 'static,
) -> Result<(), String> {
    let inbox = Arc::new(Inbox::new());
    let answer = Arc::clone(&inbox);
    // Queued first: a refused start queues nothing, so `done` never waits for it. An answer that
    // is ready before the future first runs stays in the inbox.
    queue_hdr_work(purpose, work, move |result| answer.deliver(result))?;
    let weak = ui.as_weak();
    slint::spawn_local(async move {
        let result = Arrival(inbox).await;
        if let Some(ui) = weak.upgrade() {
            done(&ui, result);
        }
    })
    .map(|_| ())
    .map_err(|_| NO_LOOP.to_owned())
}

#[cfg(test)]
mod tests {
    use super::after_acceptance;
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    type Answers = Rc<RefCell<Vec<(&'static str, u32)>>>;
    type Kept = Rc<RefCell<Option<Box<dyn FnOnce(&(), u32)>>>>;

    /// `after_acceptance` with `start`, counting the choices made and noting the answers.
    fn run(
        start: impl FnOnce(Box<dyn FnOnce(&(), u32)>) -> Result<(), String>,
        calls: &Rc<Cell<u32>>,
        answers: &Answers,
    ) -> Result<(), String> {
        let calls = Rc::clone(calls);
        let answers = Rc::clone(answers);
        after_acceptance(
            start,
            move || {
                calls.set(calls.get() + 1);
                "choice"
            },
            move |(): &(), choice: &'static str, answer: u32| {
                answers.borrow_mut().push((choice, answer));
            },
        )
    }

    #[test]
    fn the_choice_is_made_only_when_the_loader_takes_the_request() {
        let calls = Rc::new(Cell::new(0));
        let answers = Answers::default();
        let kept = Kept::default();
        let sink = Rc::clone(&kept);
        let taken = run(
            |land| {
                *sink.borrow_mut() = Some(land);
                Ok(())
            },
            &calls,
            &answers,
        );
        assert_eq!(taken, Ok(()));
        assert_eq!(calls.get(), 1);
        assert!(answers.borrow().is_empty());
        let land = kept.borrow_mut().take().expect("the continuation is kept");
        land(&(), 5);
        assert_eq!(*answers.borrow(), [("choice", 5)]);

        let calls = Rc::new(Cell::new(0));
        let answers = Answers::default();
        let refused = run(|_| Err("no".to_owned()), &calls, &answers);
        assert_eq!(refused, Err("no".to_owned()));
        assert_eq!(calls.get(), 0);
        assert!(answers.borrow().is_empty());

        let early = run(
            |land| {
                land(&(), 5);
                Ok(())
            },
            &calls,
            &answers,
        );
        assert_eq!(early, Ok(()));
        assert_eq!(calls.get(), 1);
        assert!(answers.borrow().is_empty());
    }
}
