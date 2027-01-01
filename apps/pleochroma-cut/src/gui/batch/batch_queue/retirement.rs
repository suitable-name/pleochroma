//! Retirement and cancellation of one window-owned library batch.

use super::WorkQueue;
use crate::{
    MainWindow,
    bridge::render_thread::RenderContext,
    gui::background::{Lost, run_in_view_background},
};
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

/// The window's ownership of one running library batch. Hiding a dialog keeps its handle.
pub struct BatchHandle(Arc<BatchStop>);

impl BatchHandle {
    pub(in crate::gui::batch) fn start<T: Send + 'static>(
        name: &'static str,
        ui: &MainWindow,
        render_ctx: &Mutex<RenderContext>,
        work: impl FnOnce(&BatchStop) -> T + Send + 'static,
        done: impl FnOnce(&MainWindow, Result<T, Lost>) + 'static,
    ) -> Self {
        let handle = Self(Arc::default());
        let stop = Arc::clone(&handle.0);
        let view_closed = {
            let context = render_ctx.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(&context.view_closed)
        };
        run_in_view_background(
            name,
            ui,
            move || work(&stop),
            move |ui, answer| {
                if !view_closed.load(Ordering::Acquire) {
                    done(ui, answer);
                }
            },
        );
        handle
    }

    /// Stops the batch without discarding its summary or its completed rows.
    pub fn cancel(&self) {
        self.0.cancel();
    }
}

impl Drop for BatchHandle {
    fn drop(&mut self) {
        self.cancel();
    }
}

type Wake = Box<dyn FnOnce() + Send>;

/// The signal read by the lanes and the wake registered by their shared work queue.
#[derive(Default)]
pub struct BatchStop {
    cancelled: AtomicBool,
    wake: Mutex<Option<Wake>>,
}

impl BatchStop {
    pub const fn flag(&self) -> &AtomicBool {
        &self.cancelled
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        let wake = self.wake.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(wake) = wake {
            wake();
        }
    }

    /// Registers the queue before any lane starts. The weak reference holds no queued work.
    pub fn watch<T: Send + 'static>(&self, queue: &Arc<WorkQueue<T>>) {
        let queue = Arc::downgrade(queue);
        let wake: Wake = Box::new(move || {
            if let Some(queue) = queue.upgrade() {
                // Taking the waiter's lock after raising the flag closes the check-to-wait
                // race. The waiter either sees Cancel or is already parked when we wake it.
                let piles = queue.lock();
                queue.changed.notify_all();
                drop(piles);
            }
        });
        let mut slot = self.wake.lock().unwrap_or_else(PoisonError::into_inner);
        if self.cancelled.load(Ordering::Acquire) {
            drop(slot);
            wake();
        } else {
            *slot = Some(wake);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{gui::background::Posted, harness_support::{refuse_next_thread, view_workers::ViewWorkers}};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_vault::db::sqlite::Database;
    use std::{cell::RefCell, rc::Rc, sync::mpsc::channel, time::Duration};

    const GUARD: Duration = Duration::from_secs(10);

    #[test]
    fn dropping_the_batch_wakes_a_parked_lane_even_with_an_outstanding_dispatcher() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("a window");
            let ctx = Mutex::new(RenderContext::default());
            let owner = ViewWorkers::begin();
            let queue = Arc::new(WorkQueue::<i64>::new([]));
            let dispatch = queue.may_return();
            let db = Arc::new(Mutex::new(Database::new(Some(":memory:")).expect("a vault")));
            let db_alive = Arc::downgrade(&db);
            let worker_queue = Arc::clone(&queue);
            let (finished, result) = channel();
            let batch = BatchHandle::start(
                "test-batch",
                &ui,
                &ctx,
                move |stop| {
                    let _db = db;
                    stop.watch(&worker_queue);
                    finished
                        .send(worker_queue.next_local(stop.flag()))
                        .expect("the lane answered");
                },
                |_, _| {},
            );
            assert_eq!(owner.started(), ["test-batch"]);
            let deadline = std::time::Instant::now() + GUARD;
            while queue.waits() == 0 && std::time::Instant::now() < deadline {
                std::thread::yield_now();
            }
            let parked = queue.waits() == 1;
            drop(batch);
            let observed = result.recv_timeout(GUARD);
            // The open guard could have handed a retry back. Cancellation wakes the lane itself.
            assert_eq!(queue.returns_open(), 1);
            drop(dispatch);
            assert!(parked, "the lane was genuinely parked");
            assert_eq!(observed, Ok(None));

            let (finished, result) = channel();
            let retry = BatchHandle::start(
                "test-batch",
                &ui,
                &ctx,
                move |stop| {
                    let queue = WorkQueue::new([7]);
                    finished.send(queue.next_local(stop.flag())).expect("the retry answered");
                },
                |_, _| {},
            );
            assert_eq!(result.recv_timeout(GUARD), Ok(Some(7)));
            owner.end();
            assert!(owner.drained_within(GUARD));
            assert!(db_alive.upgrade().is_none());
            drop(retry);
        });
    }

    #[test]
    fn a_refused_batch_releases_its_vault_and_the_retry_has_a_fresh_turn() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("a window");
            let ctx = Mutex::new(RenderContext::default());
            let owner = ViewWorkers::begin();
            let refused_db = Arc::new(Mutex::new(Database::new(Some(":memory:")).expect("a vault")));
            let refused_alive = Arc::downgrade(&refused_db);
            let replies = Rc::new(RefCell::new(Vec::new()));
            let posted = Posted::default();
            let denied = refuse_next_thread("test-batch");
            let notice = Rc::clone(&replies);
            let refused = posted.capture(|| {
                BatchHandle::start(
                    "test-batch",
                    &ui,
                    &ctx,
                    move |_| {
                        drop(refused_db);
                        panic!("the refused work must not start")
                    },
                    move |_, answer: Result<i64, Lost>| notice.borrow_mut().push(answer),
                )
            });
            assert!(denied.reached());
            drop(denied);
            assert!(refused_alive.upgrade().is_none());
            posted.wait_for(1);
            assert_eq!(posted.land(), 1);
            assert!(matches!(replies.borrow().as_slice(), [Err(Lost::NotStarted(_))]));
            drop(refused);

            let notice = Rc::clone(&replies);
            let retry = posted.capture(|| {
                BatchHandle::start(
                    "test-batch",
                    &ui,
                    &ctx,
                    |stop| WorkQueue::new([42]).next_local(stop.flag()).expect("the retry runs"),
                    move |_, answer| notice.borrow_mut().push(answer),
                )
            });
            owner.end();
            assert!(owner.drained_within(GUARD));
            posted.wait_for(1);
            assert_eq!(posted.land(), 1);
            assert!(matches!(replies.borrow().as_slice(), [Err(Lost::NotStarted(_)), Ok(42)]));
            drop(retry);
        });
    }
}
