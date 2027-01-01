//! A worker that runs every job, one at a time, in the order they were asked for.

use super::{Lost, Reply, guarded};
use crate::gui::thread_start::{start_thread, start_view_worker};
use std::{
    collections::VecDeque,
    mem,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
};

/// A queued job with its obligation to answer.
trait Task: Send {
    fn run(self: Box<Self>, name: &'static str);
    fn refuse(self: Box<Self>, lost: Lost);
}

struct Pending<T: Send + 'static, W> {
    work: W,
    reply: Reply<T>,
}

impl<T: Send + 'static, W: FnOnce() -> T + Send> Task for Pending<T, W> {
    fn run(self: Box<Self>, name: &'static str) {
        let Self { work, reply } = *self;
        match guarded(name, work) {
            Ok(value) => reply.send(value),
            Err(_) => reply.fail(Lost::Panicked),
        }
    }

    fn refuse(self: Box<Self>, lost: Lost) {
        self.reply.fail(lost);
    }
}

#[derive(Default)]
struct Queue {
    pending: VecDeque<Box<dyn Task>>,
    started: bool,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A thread of its own with a first-in, first-out queue. No job of a living worker is skipped.
///
/// Dropping the worker drops the queued jobs, whose replies answer [`Lost::Closed`]; the job
/// that is running finishes.
pub struct OrderedWorker {
    name: &'static str,
    shared: Arc<Shared>,
    view_owned: bool,
}

impl OrderedWorker {
    /// A worker whose thread, called `name`, starts with the first job.
    #[must_use]
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            shared: Arc::new(Shared::default()),
            view_owned: false,
        }
    }

    /// A worker whose thread can be drained with its window in the UI harness.
    #[must_use]
    pub fn new_for_view(name: &'static str) -> Self {
        let mut worker = Self::new(name);
        worker.view_owned = true;
        worker
    }

    /// Queues `work`; `reply` is answered with its value or with why there is none. A refused
    /// thread answers everything queued, and the next call asks for a thread again.
    pub fn submit<T: Send + 'static>(
        &self,
        reply: Reply<T>,
        work: impl FnOnce() -> T + Send + 'static,
    ) {
        let mut queue = self.shared.lock();
        queue.pending.push_back(Box::new(Pending { work, reply }));
        if queue.started {
            drop(queue);
            self.shared.wake.notify_one();
            return;
        }
        let shared = Arc::clone(&self.shared);
        let name = self.name;
        let work = move || run(name, &shared);
        let start = if self.view_owned {
            start_view_worker(name, work)
        } else {
            start_thread(name, work).map(drop)
        };
        match start {
            Ok(()) => queue.started = true,
            Err(error) => {
                let waiting = mem::take(&mut queue.pending);
                drop(queue);
                let text = error.to_string();
                for task in waiting {
                    task.refuse(Lost::NotStarted(text.clone()));
                }
            }
        }
    }
}

impl Drop for OrderedWorker {
    fn drop(&mut self) {
        let waiting = {
            let mut queue = self.shared.lock();
            queue.closed = true;
            mem::take(&mut queue.pending)
        };
        self.shared.wake.notify_all();
        drop(waiting);
    }
}

/// Runs the queued jobs until the worker is dropped.
fn run(name: &'static str, shared: &Shared) {
    loop {
        let task = {
            let queue = shared.lock();
            let mut queue = shared
                .wake
                .wait_while(queue, |queue| !queue.closed && queue.pending.is_empty())
                .unwrap_or_else(PoisonError::into_inner);
            if queue.closed {
                return;
            }
            queue.pending.pop_front()
        };
        if let Some(task) = task {
            task.run(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{gui::background::Posted, harness_support::refuse_next_thread};
    use std::{
        cell::RefCell,
        rc::Rc,
        sync::{
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::Duration,
    };

    /// Long enough for a loaded machine, short enough that a hang fails the test.
    const WAIT: Duration = Duration::from_secs(10);

    /// Pins: no job is skipped or overtaken, and a panic is the answer of its own job only.
    #[test]
    fn an_ordered_worker_runs_all_jobs_in_order_and_answers_a_panic() {
        let posted = Posted::default();
        let answers = Rc::new(RefCell::new(Vec::new()));
        let pushed = Arc::new(Mutex::new(Vec::new()));
        let worker = OrderedWorker::new("t");
        for number in 0..20_u32 {
            let answers = Rc::clone(&answers);
            let reply = Reply::expect_with(posted.poster(), move |answer| {
                answers.borrow_mut().push(answer);
            });
            let pushed = Arc::clone(&pushed);
            worker.submit(reply, move || {
                pushed
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(number);
                assert!(number != 7, "job seven breaks");
                number
            });
        }
        posted.wait_for(20);
        assert_eq!(posted.land(), 20);
        assert_eq!(
            *pushed.lock().unwrap_or_else(PoisonError::into_inner),
            (0..20).collect::<Vec<u32>>()
        );
        let expected: Vec<Result<u32, Lost>> = (0..20)
            .map(|number| {
                if number == 7 {
                    Err(Lost::Panicked)
                } else {
                    Ok(number)
                }
            })
            .collect();
        assert_eq!(*answers.borrow(), expected);
    }

    /// Pins: a refusal and a drop answer everything that waited, and a refused worker starts
    /// with the next job.
    #[test]
    fn a_refused_ordered_worker_answers_and_recovers() {
        let posted = Posted::default();
        let answers = Rc::new(RefCell::new(Vec::new()));
        let reply = || {
            let answers = Rc::clone(&answers);
            Reply::expect_with(posted.poster(), move |answer| {
                answers.borrow_mut().push(answer);
            })
        };
        let land = |count: usize| {
            posted.wait_for(count);
            assert_eq!(posted.land(), count);
            answers.borrow_mut().drain(..).collect::<Vec<Result<u8, Lost>>>()
        };

        let worker = OrderedWorker::new("t");
        let fault = refuse_next_thread("t");
        worker.submit(reply(), || 1);
        assert!(fault.reached());
        assert_eq!(
            land(1),
            [Err(Lost::NotStarted("refused by the UI harness".to_owned()))]
        );
        worker.submit(reply(), || 2);
        assert_eq!(land(1), [Ok(2)]);

        let (entered, running) = mpsc::channel::<()>();
        let (open, gate) = mpsc::channel::<()>();
        worker.submit(reply(), move || {
            let _ = entered.send(());
            let _ = gate.recv_timeout(WAIT);
            3
        });
        running.recv_timeout(WAIT).expect("the job runs");
        let ran = Arc::new(AtomicBool::new(false));
        for value in [4, 5] {
            let ran = Arc::clone(&ran);
            worker.submit(reply(), move || {
                ran.store(true, Ordering::SeqCst);
                value
            });
        }
        drop(worker);
        assert_eq!(land(2), [Err(Lost::Closed), Err(Lost::Closed)]);
        open.send(()).expect("the job waits");
        assert_eq!(land(1), [Ok(3)]);
        assert!(!ran.load(Ordering::SeqCst), "a dropped job never runs");
    }
}
