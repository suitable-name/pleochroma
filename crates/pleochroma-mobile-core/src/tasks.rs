//! Small concurrency helpers: a generation counter that lets newer work supersede older
//! work, and a FIFO job queue that runs one job at a time.

use std::{
    collections::VecDeque,
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// A shared counter that names the newest request.
///
/// A background job keeps the value [`Generation::advance`] returned when it started and
/// checks [`Generation::is_current`] before publishing, so a superseded result is dropped.
/// Clones share the same counter.
#[derive(Debug, Clone, Default)]
pub struct Generation {
    counter: Arc<AtomicU64>,
}

impl Generation {
    /// Starts a new request and returns its generation (the first one is 1).
    #[must_use]
    pub fn advance(&self) -> u64 {
        self.counter.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// The newest generation handed out (0 before any [`Self::advance`]).
    #[must_use]
    pub fn current(&self) -> u64 {
        self.counter.load(Ordering::Acquire)
    }

    /// Whether `generation` is still the newest one.
    #[must_use]
    pub fn is_current(&self, generation: u64) -> bool {
        self.current() == generation
    }
}

/// How long [`join_briefly`] waits for a thread to finish.
const JOIN_WAIT: Duration = Duration::from_secs(2);

/// Joins `handle` if its thread finishes within two seconds, else leaves it running
/// (logged).
///
/// It joins only a finished thread: during process exit Windows ends the other threads
/// before thread-local destructors run, and joining such a thread aborts the process.
pub fn join_briefly(handle: JoinHandle<()>, name: &str) {
    let deadline = Instant::now() + JOIN_WAIT;
    while !handle.is_finished() {
        if Instant::now() >= deadline {
            tracing::warn!(thread = name, "thread did not finish in time; left running");
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    if handle.join().is_err() {
        tracing::warn!(thread = name, "thread ended with a panic");
    }
}

type Job = Box<dyn FnOnce() + Send + 'static>;

/// Locks `mutex`; a panic of another holder does not make the value unusable here.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How a thread is started: its name and its body.
type Starter = Arc<dyn Fn(&str, Job) -> io::Result<JoinHandle<()>> + Send + Sync>;

/// The starter that asks the system for a thread.
fn system_starter() -> Starter {
    Arc::new(|name: &str, body: Job| {
        std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(body)
    })
}

/// The jobs of one queue. Its own thread and the spare one take them through `run_waiting`.
struct Jobs {
    name: String,
    state: Mutex<JobState>,
    wake: Condvar,
    /// Told the thread of every call of `run_waiting`.
    #[cfg(test)]
    looks: Mutex<Option<std::sync::mpsc::Sender<std::thread::ThreadId>>>,
}

#[derive(Default)]
struct JobState {
    waiting: VecDeque<Job>,
    /// A thread is working on this queue.
    running: bool,
    /// The queue was dropped.
    closed: bool,
}

impl Jobs {
    /// Runs the waiting jobs one after the other, unless another thread is doing that.
    fn run_waiting(&self) {
        #[cfg(test)]
        if let Some(looks) = locked(&self.looks).as_ref() {
            let _ = looks.send(std::thread::current().id());
        }
        if std::mem::replace(&mut locked(&self.state).running, true) {
            return;
        }
        while let Some(job) = self.next_job() {
            if catch_unwind(AssertUnwindSafe(job)).is_err() {
                tracing::error!(queue = %self.name, "a background job panicked");
            }
        }
        self.wake.notify_all();
    }

    /// The next waiting job; without one the queue is free again, in the same lock.
    fn next_job(&self) -> Option<Job> {
        let mut state = locked(&self.state);
        let job = state.waiting.pop_front();
        state.running = job.is_some();
        job
    }

    /// Runs the jobs until the queue is closed and none waits.
    fn run_as_own_thread(&self) {
        loop {
            self.run_waiting();
            let ended = self
                .wake
                .wait_while(locked(&self.state), |state| {
                    if state.waiting.is_empty() {
                        !state.closed
                    } else {
                        state.running
                    }
                })
                .unwrap_or_else(PoisonError::into_inner)
                .waiting
                .is_empty();
            if ended {
                return;
            }
        }
    }
}

/// The thread that does the jobs of queues whose own thread was refused.
#[derive(Clone)]
struct Spare(Arc<SpareShared>);

struct SpareShared {
    queues: Mutex<Vec<Arc<Jobs>>>,
    started: Mutex<bool>,
    wake: Condvar,
    starter: Starter,
}

impl SpareShared {
    /// The spare thread's loop: take the queues one after the other.
    fn run(&self) {
        loop {
            let jobs = self
                .wake
                .wait_while(locked(&self.queues), |queues| queues.is_empty())
                .unwrap_or_else(PoisonError::into_inner)
                .remove(0);
            jobs.run_waiting();
        }
    }
}

impl Spare {
    fn new(starter: Starter) -> Self {
        let spare = Self(Arc::new(SpareShared {
            queues: Mutex::new(Vec::new()),
            started: Mutex::new(false),
            wake: Condvar::new(),
            starter,
        }));
        spare.start();
        spare
    }

    /// Starts the thread when it is not there yet.
    fn start(&self) {
        let mut started = locked(&self.0.started);
        if *started {
            return;
        }
        let shared = Arc::clone(&self.0);
        match (self.0.starter)("spare", Box::new(move || shared.run())) {
            Ok(_) => *started = true,
            Err(error) => tracing::error!(%error, "could not start the spare thread"),
        }
    }

    /// Has the spare thread run the waiting jobs of `jobs`.
    fn take_over(&self, jobs: &Arc<Jobs>) {
        {
            let mut queues = locked(&self.0.queues);
            if !queues.iter().any(|listed| Arc::ptr_eq(listed, jobs)) {
                queues.push(Arc::clone(jobs));
            }
        }
        self.0.wake.notify_all();
        self.start();
    }
}

static SPARE: OnceLock<Spare> = OnceLock::new();

/// Starts the spare thread. A second call does nothing.
pub fn start_spare_thread() {
    SPARE.get_or_init(|| Spare::new(system_starter()));
}

/// One named background thread that runs submitted jobs one after the other, in the
/// order they were submitted.
///
/// A job that panics is logged and skipped; the queue keeps running. Dropping the queue
/// lets the submitted jobs finish, then ends and joins the thread (waiting at most two
/// seconds, see [`join_briefly`]). A job is never dropped. When the system refuses the
/// thread, the start is tried again with every job, and the app's spare thread does the
/// waiting ones meanwhile.
pub struct BackgroundQueue {
    jobs: Arc<Jobs>,
    handle: Mutex<Option<JoinHandle<()>>>,
    starter: Starter,
    spare: Option<Spare>,
}

impl BackgroundQueue {
    /// Starts the queue's thread, named `name`.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self::with_parts(name, system_starter(), None)
    }

    /// A queue that starts its thread with `starter`; without a `spare` of its own it uses
    /// the app's.
    fn with_parts(name: &str, starter: Starter, spare: Option<Spare>) -> Self {
        let queue = Self {
            jobs: Arc::new(Jobs {
                name: name.to_owned(),
                state: Mutex::default(),
                wake: Condvar::new(),
                #[cfg(test)]
                looks: Mutex::default(),
            }),
            handle: Mutex::new(None),
            starter,
            spare,
        };
        queue.ensure_thread();
        queue
    }

    /// Starts the queue's own thread when it has none; false when the system refuses it.
    fn ensure_thread(&self) -> bool {
        let mut handle = locked(&self.handle);
        if handle.is_some() {
            return true;
        }
        let jobs = Arc::clone(&self.jobs);
        let started = (self.starter)(&self.jobs.name, Box::new(move || jobs.run_as_own_thread()))
            .map(|thread| *handle = Some(thread));
        drop(handle);
        if let Err(error) = started {
            tracing::error!(queue = %self.jobs.name, %error, "could not start the background thread");
            return false;
        }
        true
    }

    /// Queues `job` behind the jobs already submitted.
    pub fn submit(&self, job: impl FnOnce() + Send + 'static) {
        locked(&self.jobs.state).waiting.push_back(Box::new(job));
        self.jobs.wake.notify_all();
        if self.ensure_thread() {
            return;
        }
        if let Some(spare) = self.spare.as_ref().or_else(|| SPARE.get()) {
            spare.take_over(&self.jobs);
        }
    }
}

impl Drop for BackgroundQueue {
    fn drop(&mut self) {
        // The thread ends once the queued jobs are done.
        locked(&self.jobs.state).closed = true;
        self.jobs.wake.notify_all();
        let handle = self
            .handle
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(handle) = handle {
            // The queue can be dropped by one of its own jobs; joining ourselves would
            // deadlock, so let the thread finish on its own then.
            if handle.thread().id() != std::thread::current().id() {
                join_briefly(handle, &self.jobs.name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{
            atomic::{AtomicBool, AtomicUsize},
            mpsc,
        },
        thread,
    };

    /// How long a test waits for a job.
    const WAIT: Duration = Duration::from_secs(30);

    fn refusing() -> Starter {
        Arc::new(|_: &str, _: Job| Err(io::Error::other("no threads")))
    }

    /// Refuses the first `refused` starts and then starts real threads; counts the calls.
    fn refusing_first(refused: usize, calls: &Arc<AtomicUsize>) -> Starter {
        let calls = Arc::clone(calls);
        Arc::new(move |name: &str, body: Job| {
            if calls.fetch_add(1, Ordering::SeqCst) < refused {
                return Err(io::Error::other("no threads"));
            }
            system_starter()(name, body)
        })
    }

    /// Submits a job that pushes `value`.
    fn push_job(queue: &BackgroundQueue, seen: &Arc<Mutex<Vec<i32>>>, value: i32) {
        let seen = Arc::clone(seen);
        queue.submit(move || locked(&seen).push(value));
    }

    /// Submits a job that signals and waits until it has run.
    fn run_marker(queue: &BackgroundQueue) {
        let (done, ran) = mpsc::channel();
        queue.submit(move || {
            let _ = done.send(());
        });
        ran.recv_timeout(WAIT).expect("the job runs");
    }

    /// Jobs 1, 2, a panic, 3 and a marker, all of them run.
    fn runs_one_two_three(queue: &BackgroundQueue) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        push_job(queue, &seen, 1);
        push_job(queue, &seen, 2);
        queue.submit(|| panic!("deliberate test panic"));
        push_job(queue, &seen, 3);
        run_marker(queue);
        assert_eq!(*locked(&seen), vec![1, 2, 3]);
    }

    #[test]
    fn a_job_runs_although_its_thread_was_refused() {
        let spare = Spare::new(system_starter());
        let queue = BackgroundQueue::with_parts("test-refused", refusing(), Some(spare));
        runs_one_two_three(&queue);

        let (done, ran) = mpsc::channel();
        queue.submit(move || {
            let _ = done.send(());
        });
        drop(queue);
        ran.recv_timeout(WAIT).expect("a dropped queue keeps its jobs");

        let calls = Arc::new(AtomicUsize::new(0));
        let late_spare = Spare::new(refusing_first(1, &calls));
        let queue = BackgroundQueue::with_parts("test-late-spare", refusing(), Some(late_spare));
        runs_one_two_three(&queue);

        start_spare_thread();
        start_spare_thread();
        let queue = BackgroundQueue::with_parts("test-app-spare", refusing(), None);
        run_marker(&queue);
    }

    #[test]
    fn waiting_jobs_run_in_order_when_the_thread_starts_later() {
        let calls = Arc::new(AtomicUsize::new(0));
        let spare = Spare::new(refusing());
        let queue =
            BackgroundQueue::with_parts("test-later", refusing_first(2, &calls), Some(spare));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let threads = Arc::new(Mutex::new(Vec::new()));
        for value in [1, 2] {
            let (seen, threads) = (Arc::clone(&seen), Arc::clone(&threads));
            queue.submit(move || {
                locked(&seen).push(value);
                locked(&threads).push(thread::current().name().map(str::to_owned));
            });
        }
        run_marker(&queue);
        assert_eq!(*locked(&seen), vec![1, 2]);
        assert_eq!(*locked(&threads), vec![Some("test-later".to_owned()); 2]);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    /// Marks the begin and the end of one job; a second job inside it counts as an overlap.
    fn guarded(busy: &AtomicBool, overlaps: &AtomicUsize, body: impl FnOnce()) {
        if busy.swap(true, Ordering::SeqCst) {
            overlaps.fetch_add(1, Ordering::SeqCst);
        }
        body();
        busy.store(false, Ordering::SeqCst);
    }

    #[test]
    fn the_spare_thread_and_the_own_one_never_work_on_one_queue_together() {
        let calls = Arc::new(AtomicUsize::new(0));
        let spare = Spare::new(system_starter());
        let queue =
            BackgroundQueue::with_parts("test-shared", refusing_first(2, &calls), Some(spare));
        let (looks, looked) = mpsc::channel();
        *locked(&queue.jobs.looks) = Some(looks);
        let busy = Arc::new(AtomicBool::new(false));
        let overlaps = Arc::new(AtomicUsize::new(0));
        let log = Arc::new(Mutex::new(Vec::new()));
        let (begun, first_begun) = mpsc::channel();
        let (release, wait_release) = mpsc::channel::<()>();
        {
            let (busy, overlaps, log) = (
                Arc::clone(&busy),
                Arc::clone(&overlaps),
                Arc::clone(&log),
            );
            queue.submit(move || {
                guarded(&busy, &overlaps, || {
                    locked(&log).push("first begins");
                    let _ = begun.send(thread::current().id());
                    let _ = wait_release.recv_timeout(WAIT);
                    locked(&log).push("first ends");
                });
            });
        }
        let spare_thread = first_begun.recv_timeout(WAIT).expect("the first job begins");
        let (done, ran) = mpsc::channel();
        {
            let (busy, overlaps, log) = (
                Arc::clone(&busy),
                Arc::clone(&overlaps),
                Arc::clone(&log),
            );
            queue.submit(move || {
                guarded(&busy, &overlaps, || locked(&log).push("second runs"));
                let _ = done.send(());
            });
        }
        while looked.recv_timeout(WAIT).expect("the own thread looks") == spare_thread {}
        // A thread that did not respect the running job would have run the second one by now.
        assert_eq!(
            ran.recv_timeout(Duration::from_millis(200)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        let _ = release.send(());
        ran.recv_timeout(WAIT).expect("the second job runs");
        assert_eq!(overlaps.load(Ordering::SeqCst), 0);
        assert_eq!(
            *locked(&log),
            vec!["first begins", "first ends", "second runs"]
        );
    }

    #[test]
    fn generation_supersedes() {
        let generation = Generation::default();
        assert_eq!(generation.current(), 0);
        let first = generation.advance();
        assert_eq!(first, 1);
        assert!(generation.is_current(first));
        let second = generation.advance();
        assert_eq!(second, 2);
        assert!(!generation.is_current(first));
        assert!(generation.is_current(second));
    }

    #[test]
    fn generation_clones_share_one_counter_across_threads() {
        let generation = Generation::default();
        let first = generation.advance();
        let other = generation.clone();
        let second = std::thread::spawn(move || other.advance())
            .join()
            .expect("the advancing thread must not panic");
        assert!(second > first);
        assert!(!generation.is_current(first));
        assert!(generation.is_current(second));
    }

    #[test]
    fn queue_runs_jobs_in_order() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let queue = BackgroundQueue::new("test-fifo");
        for i in 0..50 {
            let seen = Arc::clone(&seen);
            queue.submit(move || seen.lock().expect("lock").push(i));
        }
        drop(queue); // joins after the queued jobs finished
        let seen = seen.lock().expect("lock");
        assert_eq!(*seen, (0..50).collect::<Vec<_>>());
    }

    #[test]
    fn queue_survives_a_panicking_job() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let queue = BackgroundQueue::new("test-panic");
        {
            let seen = Arc::clone(&seen);
            queue.submit(move || seen.lock().expect("lock").push(1));
        }
        queue.submit(|| panic!("deliberate test panic"));
        let (done_tx, done_rx) = mpsc::channel();
        {
            let seen = Arc::clone(&seen);
            queue.submit(move || {
                seen.lock().expect("lock").push(2);
                let _ = done_tx.send(());
            });
        }
        // The panic hook may first print a symbolized backtrace (RUST_BACKTRACE), which in a
        // large debug build takes longer than the two seconds `drop` waits (`join_briefly`):
        // wait for the job after the panic itself.
        done_rx
            .recv_timeout(Duration::from_secs(30))
            .expect("the job after the panicking one runs");
        drop(queue);
        assert_eq!(*seen.lock().expect("lock"), vec![1, 2]);
    }

    #[test]
    fn queue_thread_has_the_given_name() {
        let name = Arc::new(Mutex::new(None));
        let queue = BackgroundQueue::new("test-named");
        {
            let name = Arc::clone(&name);
            queue.submit(move || {
                *name.lock().expect("lock") = std::thread::current().name().map(str::to_owned);
            });
        }
        drop(queue);
        assert_eq!(name.lock().expect("lock").as_deref(), Some("test-named"));
    }
}
