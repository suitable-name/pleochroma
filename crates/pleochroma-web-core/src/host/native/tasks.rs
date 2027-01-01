//! The thread's task queue: what `spawn_local` does natively. As in the browser, a spawned
//! task never runs inside the call that spawns it.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, VecDeque},
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    task::{Context, Wake, Waker},
};

type Task = Pin<Box<dyn Future<Output = ()>>>;

/// The ids of the tasks that asked to be polled, oldest first.
#[derive(Default)]
struct Ready(Mutex<VecDeque<u64>>);

impl Ready {
    fn push(&self, id: u64) {
        let mut queue = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !queue.contains(&id) {
            queue.push_back(id);
        }
    }

    fn pop(&self) -> Option<u64> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    }
}

struct TaskWaker {
    id: u64,
    ready: Arc<Ready>,
}

impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        self.ready.push(self.id);
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.ready.push(self.id);
    }
}

#[derive(Default)]
struct Queue {
    tasks: BTreeMap<u64, Task>,
    next: u64,
    ready: Arc<Ready>,
}

thread_local! {
    static QUEUE: RefCell<Queue> = RefCell::default();
    static RUNNING: Cell<bool> = const { Cell::new(false) };
}

/// Marks the queue as running until dropped, also when a task panics.
struct Running;

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.set(false);
    }
}

/// Queues `task` on this thread.
pub fn spawn_local(task: impl Future<Output = ()> + 'static) {
    let task: Task = Box::pin(task);
    QUEUE.with_borrow_mut(|queue| {
        let id = queue.next;
        queue.next += 1;
        queue.tasks.insert(id, task);
        queue.ready.push(id);
    });
}

/// Polls the tasks that are ready, in the order they asked, until none is; returns how many
/// polls that took. A call from inside a task does nothing (the outer call goes on).
#[must_use]
pub fn run_until_stalled() -> usize {
    if RUNNING.replace(true) {
        return 0;
    }
    let _running = Running;
    let ready = QUEUE.with_borrow(|queue| Arc::clone(&queue.ready));
    let mut polls = 0;
    while let Some(id) = ready.pop() {
        // Taken out while it is polled, so a task may spawn.
        let Some(mut task) = QUEUE.with_borrow_mut(|queue| queue.tasks.remove(&id)) else {
            continue;
        };
        let waker = Waker::from(Arc::new(TaskWaker {
            id,
            ready: Arc::clone(&ready),
        }));
        polls += 1;
        if task
            .as_mut()
            .poll(&mut Context::from_waker(&waker))
            .is_pending()
        {
            QUEUE.with_borrow_mut(|queue| queue.tasks.insert(id, task));
        }
    }
    polls
}
