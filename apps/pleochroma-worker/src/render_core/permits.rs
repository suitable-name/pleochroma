//! The process-wide pool of CPU tracer thread permits (see the module docs of `render_core`).

use super::{
    effective_thread_count,
    row_progress::{RowCount, note_queued},
};
use std::{
    collections::VecDeque,
    sync::{
        Condvar, LazyLock, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// A process-wide counting semaphore over CPU tracer threads (see the module docs), served
/// first in, first out.
///
/// # Who waits for whom
///
/// Waiting requests are granted in the order they arrived, so a request for every core is not
/// overtaken for ever by narrow ones. That is bounded because a tracer holds its permits for
/// one chunk (a sub-batch, a live pass, a batch of taps). An analysis (tilt curves, RI range,
/// pattern score) holds its permits until it ends, which can be minutes, so those are counted
/// apart ([`Self::acquire_long`]): a waiter asks for at most what the analyses leave, and
/// never queues the whole server behind one of them.
pub(super) struct ThreadPermits {
    /// Total capacity, fixed at construction (`effective_thread_count(0)`).
    capacity: usize,
    /// What is held and who waits, guarded by the `Mutex` the [`Condvar`] waits on.
    state: Mutex<Pool>,
    /// Notified when permits come back or the queue changes, so a blocked acquire re-checks
    /// instead of polling.
    freed: Condvar,
    /// How long a waiter is silent between two calls of its `on_wait`.
    quiet: Duration,
    /// The cancel flags of the requests inside [`Self::acquire`]'s wait, by address, so a test
    /// cancels a request only once that request waits.
    #[cfg(test)]
    waiting: (Mutex<Vec<usize>>, Condvar),
}

/// The wait slice of [`ThreadPermits::acquire`] between re-checks of its cancel flag.
const ACQUIRE_POLL: Duration = Duration::from_millis(100);

/// The time between two signs of life of a queued tracer, well inside the producer's stall
/// window (a short wait gives none).
const QUIET: Duration = Duration::from_secs(30);

/// The mutable half of [`ThreadPermits`].
struct Pool {
    /// Permits nobody holds.
    available: usize,
    /// Permits held by analyses, which keep them until they end.
    long_held: usize,
    /// The ticket of the next waiter.
    next_ticket: u64,
    /// The tickets of the waiters, oldest first.
    queue: VecDeque<u64>,
}

impl ThreadPermits {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            state: Mutex::new(Pool {
                available: capacity.max(1),
                long_held: 0,
                next_ticket: 0,
                queue: VecDeque::new(),
            }),
            freed: Condvar::new(),
            quiet: QUIET,
            #[cfg(test)]
            waiting: (Mutex::new(Vec::new()), Condvar::new()),
        }
    }

    /// Blocks until this request is the oldest waiter and its permits are free, then claims them
    /// for one chunk and returns how many were taken; `None` if `cancel` is observed set first,
    /// with nothing claimed.
    ///
    /// The count is `wanted` clamped to what analyses do not hold, at least one: waiting for
    /// more permits than can come back soon would never end or stall the queue, and zero permits
    /// would skip the accounting.
    ///
    /// Waits in [`ACQUIRE_POLL`] slices and re-checks `cancel` between them, so a request
    /// queued behind a wedged tracer can still be cancelled. `on_wait` is called from time to
    /// time while it is queued (waiting for processors is not a stall), under the pool's lock:
    /// keep it short.
    pub(super) fn acquire(
        &self,
        wanted: usize,
        cancel: &AtomicBool,
        on_wait: &dyn Fn(),
    ) -> Option<usize> {
        let wanted = wanted.clamp(1, self.capacity);
        let mut pool = self.lock();
        let ticket = pool.next_ticket;
        pool.next_ticket += 1;
        pool.queue.push_back(ticket);
        let mut heard = Instant::now();
        let granted = loop {
            let need = wanted.min(self.capacity - pool.long_held).max(1);
            if pool.queue.front() == Some(&ticket) && pool.available >= need {
                pool.available -= need;
                break Some(need);
            }
            if cancel.load(Ordering::Relaxed) {
                break None;
            }
            #[cfg(test)]
            self.note_waiter(cancel);
            if heard.elapsed() >= self.quiet {
                on_wait();
                heard = Instant::now();
            }
            pool = crate::blocks::lock::wait_timeout(&self.freed, pool, ACQUIRE_POLL).0;
        };
        pool.queue.retain(|&waiting| waiting != ticket);
        let others = !pool.queue.is_empty();
        drop(pool);
        // The next in line may fit what is left.
        if others {
            self.freed.notify_all();
        }
        #[cfg(test)]
        self.forget_waiter(cancel);
        granted
    }

    /// [`Self::acquire`] for a holder that keeps the permits until a whole analysis ends; give
    /// them back with [`Self::release_long`].
    pub(super) fn acquire_long(&self, wanted: usize, cancel: &AtomicBool) -> Option<usize> {
        let held = self.acquire(wanted, cancel, &|| {})?;
        self.lock().long_held += held;
        self.freed.notify_all();
        Some(held)
    }

    /// [`Self::acquire`], reading `now` once the permits are held: the start of a tracing time,
    /// so a wait behind another request's tracing is never counted.
    pub(super) fn acquire_timed(
        &self,
        wanted: usize,
        cancel: &AtomicBool,
        on_wait: impl Fn(),
        now: impl FnOnce() -> Instant,
    ) -> Option<(usize, Instant)> {
        self.acquire(wanted, cancel, &on_wait)
            .map(|held| (held, now()))
    }

    fn lock(&self) -> MutexGuard<'_, Pool> {
        crate::blocks::lock::lock(&self.state)
    }

    /// Returns `held` permits (from a matching [`Self::acquire`]) to the pool and wakes every
    /// waiter: `notify_all`, since more than one blocked request may now fit.
    pub(super) fn release(&self, held: usize) {
        self.lock().available += held;
        self.freed.notify_all();
    }

    /// [`Self::release`] for permits of [`Self::acquire_long`].
    pub(super) fn release_long(&self, held: usize) {
        let mut pool = self.lock();
        pool.available += held;
        pool.long_held -= held;
        drop(pool);
        self.freed.notify_all();
    }

    /// Blocks until the request holding `cancel` waits in this pool; `false` when it did not
    /// within `timeout`. The flag is told apart by its address.
    #[cfg(test)]
    fn wait_for_waiter(&self, cancel: &AtomicBool, timeout: Duration) -> bool {
        let (lock, entered) = &self.waiting;
        let address = std::ptr::from_ref(cancel).addr();
        // `.1` keeps the outcome alone, so the guard the wait returns is dropped at once.
        let result = crate::blocks::lock::wait_timeout_while(
            entered,
            crate::blocks::lock::lock(lock),
            timeout,
            |seen| !seen.contains(&address),
        )
        .1;
        !result.timed_out()
    }

    #[cfg(test)]
    fn note_waiter(&self, cancel: &AtomicBool) {
        let (lock, entered) = &self.waiting;
        crate::blocks::lock::lock(lock).push(std::ptr::from_ref(cancel).addr());
        entered.notify_all();
    }

    #[cfg(test)]
    fn forget_waiter(&self, cancel: &AtomicBool) {
        let address = std::ptr::from_ref(cancel).addr();
        crate::blocks::lock::lock(&self.waiting.0).retain(|seen| *seen != address);
    }
}

/// Blocks until the request holding `cancel` waits for permits of the process-wide pool; `false`
/// when it did not within `timeout`. The flag must be the request's own and live for the whole
/// test, since it is told apart by its address.
#[cfg(test)]
pub fn wait_for_permit_waiter(cancel: &AtomicBool, timeout: Duration) -> bool {
    THREAD_PERMITS.wait_for_waiter(cancel, timeout)
}

/// The process-wide pool, sized once at first use to `effective_thread_count(0)`. Every
/// `trace_into` call takes its permits from this one instance.
pub(super) static THREAD_PERMITS: LazyLock<ThreadPermits> =
    LazyLock::new(|| ThreadPermits::new(effective_thread_count(0)));

/// RAII guard releasing `n` permits to [`THREAD_PERMITS`] on drop, including on unwind, so
/// a panicking tracer never leaks permits.
pub(super) struct PermitGuard(pub(super) usize);

impl Drop for PermitGuard {
    fn drop(&mut self) {
        THREAD_PERMITS.release(self.0);
    }
}

/// CPU thread permits held for the length of a computation that spawns threads of its own (the
/// RI range trace): a live render's `trace_into` waits for them like for any other holder, so the
/// two do not run on the same cores at once. Released on drop, also on unwind.
pub struct CpuThreadHold {
    granted: usize,
    /// Held for a whole analysis and not for one chunk.
    long: bool,
}

impl Drop for CpuThreadHold {
    fn drop(&mut self) {
        if self.long {
            THREAD_PERMITS.release_long(self.granted);
        } else {
            THREAD_PERMITS.release(self.granted);
        }
    }
}

impl CpuThreadHold {
    /// How many permits were granted: the wanted count clamped to the pool, at least one. A
    /// computation that spawns threads runs exactly this many, so the permit accounting states
    /// the load it puts on the machine.
    pub(crate) const fn granted(&self) -> usize {
        self.granted
    }
}

/// How many CPU thread permits a tracer asks the pool for under the process's `--threads`
/// (`threads`, `0` meaning every core): the thread count it will run, at least one. Every CPU
/// tracer (the path tracer, the Ray-Traced tracer) asks through this one rule, so
/// a thread limit means the same everywhere.
pub fn wanted_threads(threads: usize) -> usize {
    effective_thread_count(threads).max(1)
}

/// Blocks until `wanted` of the process-wide CPU thread permits are free (clamped as in
/// [`ThreadPermits::acquire`]) and holds them for an analysis until the guard drops. `None` when
/// `cancel` was raised first, with nothing held.
pub fn hold_cpu_threads(wanted: usize, cancel: &AtomicBool) -> Option<CpuThreadHold> {
    THREAD_PERMITS
        .acquire_long(wanted, cancel)
        .map(|granted| CpuThreadHold {
            granted,
            long: true,
        })
}

/// [`hold_cpu_threads`] for one chunk of a render, which counts its wait on `rows` (see
/// [`note_queued`]).
pub fn hold_cpu_threads_for_chunk(
    wanted: usize,
    cancel: &AtomicBool,
    rows: RowCount<'_>,
) -> Option<CpuThreadHold> {
    THREAD_PERMITS
        .acquire_timed(wanted, cancel, || note_queued(rows), Instant::now)
        .map(|(granted, _)| CpuThreadHold {
            granted,
            long: false,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn free(pool: &ThreadPermits) -> usize {
        pool.lock().available
    }

    /// The permits of one chunk, for a request that gives no sign of life while it waits.
    fn take(pool: &ThreadPermits, wanted: usize, cancel: &AtomicBool) -> Option<usize> {
        pool.acquire(wanted, cancel, &|| {})
    }

    /// How long a test waits for another thread before it gives up on a hang.
    const HANG: Duration = crate::test_support::WAIT;

    /// Waiters are served in the order they came: a narrow request that would fit does not
    /// overtake a wide one that waits. Fails when the free permit goes to it.
    #[test]
    fn waiters_are_served_in_arrival_order() {
        let pool = ThreadPermits::new(2);
        let never = AtomicBool::new(false);
        assert_eq!(take(&pool, 1, &never), Some(1));
        let (wide, narrow) = (AtomicBool::new(false), AtomicBool::new(false));
        let (sender, granted) = std::sync::mpsc::channel();
        let (queued, first, second) = std::thread::scope(|scope| {
            let (pool, sender_wide, sender_narrow) = (&pool, sender.clone(), sender);
            let wide = &wide;
            let narrow = &narrow;
            scope.spawn(move || sender_wide.send(("wide", take(pool, 2, wide))));
            let wide_queued = pool.wait_for_waiter(wide, HANG);
            scope.spawn(move || sender_narrow.send(("narrow", take(pool, 1, narrow))));
            let narrow_queued = pool.wait_for_waiter(narrow, HANG);
            pool.release(1);
            let first = granted.recv_timeout(HANG);
            pool.release(2);
            let second = granted.recv_timeout(HANG);
            // Ends any waiter a fault left behind.
            wide.store(true, Ordering::Relaxed);
            narrow.store(true, Ordering::Relaxed);
            (wide_queued && narrow_queued, first, second)
        });
        assert!(queued, "the narrow request queues behind the wide one");
        assert_eq!(first, Ok(("wide", Some(2))));
        assert_eq!(second, Ok(("narrow", Some(1))));
    }

    /// A request for every core does not wait for an analysis to end: it takes what the
    /// analysis leaves.
    #[test]
    fn a_wide_request_takes_what_an_analysis_leaves() {
        let pool = ThreadPermits::new(4);
        let never = AtomicBool::new(false);
        assert_eq!(pool.acquire_long(1, &never), Some(1));
        assert_eq!(take(&pool, 4, &never), Some(3));
        pool.release(3);
        pool.release_long(1);
        assert_eq!(take(&pool, 4, &never), Some(4));
    }

    /// A queued tracer gives signs of life. Fails when the wait is silent, which the stall
    /// watch reads as a wedged tracer.
    #[test]
    fn a_queued_request_reports_that_it_waits() {
        let mut pool = ThreadPermits::new(1);
        pool.quiet = Duration::ZERO;
        let never = AtomicBool::new(false);
        assert_eq!(take(&pool, 1, &never), Some(1));
        let cancel = AtomicBool::new(false);
        let rows = std::sync::atomic::AtomicU64::new(0);
        let (sender, waiting) = std::sync::mpsc::channel();
        let (noted, granted) = std::thread::scope(|scope| {
            let (pool, cancel, rows) = (&pool, &cancel, &rows);
            let queued = scope.spawn(move || {
                let on_wait = || {
                    note_queued(Some(rows));
                    let _ = sender.send(());
                };
                pool.acquire_timed(1, cancel, on_wait, Instant::now)
            });
            let noted = waiting.recv_timeout(HANG);
            cancel.store(true, Ordering::Relaxed);
            (noted, queued.join().expect("the waiter ends"))
        });
        assert_eq!(noted, Ok(()));
        assert!(granted.is_none(), "cancelled while it waited");
        assert!(rows.load(Ordering::Relaxed) > 0, "the heartbeat moved");
    }

    /// A hold states how many permits it was granted, so a caller runs that many
    /// threads and no more.
    #[test]
    fn a_hold_reports_the_permits_it_was_granted() {
        let never = AtomicBool::new(false);
        let hold = hold_cpu_threads(1, &never).expect("one permit is granted");
        assert_eq!(hold.granted(), 1);
        drop(hold);
        let hold = hold_cpu_threads(0, &never).expect("a request for none still takes one");
        assert_eq!(hold.granted(), 1);
    }

    /// A tracer given `--threads 1` asks the pool for one permit and is granted one, so it
    /// runs on one thread whatever the machine has; `0` asks for every core, never for none.
    #[test]
    fn a_thread_limit_is_the_number_of_permits_a_tracer_asks_for() {
        assert_eq!(wanted_threads(1), 1);
        assert_eq!(wanted_threads(0), effective_thread_count(0).max(1));
        assert!(wanted_threads(0) >= 1);
        let never = AtomicBool::new(false);
        let hold = hold_cpu_threads(wanted_threads(1), &never).expect("one permit is granted");
        assert_eq!(hold.granted(), 1);
    }

    #[test]
    fn a_request_for_more_than_the_pool_holds_gets_the_whole_pool() {
        let pool = ThreadPermits::new(3);
        let never = AtomicBool::new(false);
        assert_eq!(take(&pool, 99, &never), Some(3));
        assert_eq!(free(&pool), 0);
    }

    #[test]
    fn a_request_for_zero_permits_still_takes_one() {
        let pool = ThreadPermits::new(3);
        let never = AtomicBool::new(false);
        assert_eq!(take(&pool, 0, &never), Some(1));
        assert_eq!(free(&pool), 2);
    }

    #[test]
    fn a_cancelled_wait_claims_nothing() {
        let pool = ThreadPermits::new(2);
        let never = AtomicBool::new(false);
        assert_eq!(take(&pool, 2, &never), Some(2));
        let cancelled = AtomicBool::new(true);
        assert_eq!(take(&pool, 1, &cancelled), None);
        assert_eq!(free(&pool), 0, "the refused wait took no permit");
    }

    /// The clock of a tracing time is read with the permits already held.
    /// Fails when the time is taken before the wait, which would count it as CPU time.
    #[test]
    fn the_tracing_clock_starts_once_the_permits_are_held() {
        let pool = ThreadPermits::new(2);
        let never = AtomicBool::new(false);
        let mut free_at_reading = None;
        let granted = pool.acquire_timed(
            2,
            &never,
            || {},
            || {
                free_at_reading = Some(free(&pool));
                Instant::now()
            },
        );
        assert_eq!(granted.map(|(held, _)| held), Some(2));
        assert_eq!(
            free_at_reading,
            Some(0),
            "the clock is read once the permits are held"
        );
    }

    #[test]
    fn released_permits_serve_the_next_request() {
        let pool = ThreadPermits::new(2);
        let never = AtomicBool::new(false);
        assert_eq!(take(&pool, 2, &never), Some(2));
        pool.release(2);
        assert_eq!(free(&pool), 2);
        assert_eq!(take(&pool, 2, &never), Some(2));
    }
}
