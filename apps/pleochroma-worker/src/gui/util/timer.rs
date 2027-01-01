//! The one status feed of the window.
//!
//! The shell and every page used to run a timer of their own, and each called
//! `backend.status()` on the UI thread, whichever page was shown and while the window sat in
//! the tray. Here one timer takes one status snapshot per tick and hands it to the shell and
//! to the page that is visible, and only to that one. While the window is hidden the feed
//! takes no snapshot at all. The snapshot is built on a helper thread
//! ([`request_snapshot`]) and handed to the UI thread with `invoke_from_event_loop`: the UI
//! thread never calls `status()` itself, and a tick that finds a snapshot still in flight
//! takes none.
//!
//! [`StatusFeed`] is the decision (who gets a snapshot, and whether one is taken) and is
//! generic over the snapshot, so it is tested without Slint or a backend. The functions
//! below it ([`start_feed`] and friends) keep the one feed of the UI thread and the Slint
//! timer that drives it.
//!
//! The feed belongs to the program, not to a window: it runs for the life of the program, and
//! the quit path ends it ([`shutdown`]) by stopping the timer, joining a `status-snapshot`
//! thread still running and releasing the receivers. Closing a window leaves it alone.

use crate::{
    blocks::thread_start::{SystemThreads, ThreadStarter},
    control::backend::{CoordinatorBackend, CoordinatorStatus},
    gui::app::ActiveBackend,
};
use slint::{Timer, TimerMode};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// What takes a snapshot: a closure of the shell or of one page. It captures what it needs
/// (a weak window, its row models) itself.
pub type Receiver<S> = Rc<dyn Fn(&S)>;

/// Who gets the snapshot of a tick, and whether a snapshot is taken.
pub struct StatusFeed<S> {
    /// The shell's receiver; it gets every snapshot.
    shell: Option<Receiver<S>>,
    /// The receivers of the pages, by page id.
    pages: Vec<(&'static str, Receiver<S>)>,
    /// The page that is shown now.
    visible: Option<&'static str>,
    /// True while the window is hidden.
    paused: bool,
    /// Asks which page is shown when a tick is planned; replaces `visible` when set.
    page_source: Option<PageSource>,
    /// Receivers that get every snapshot, shown page or not (a page that must take in what
    /// arrives while it is hidden, without doing any work for the screen).
    watchers: Vec<(&'static str, Receiver<S>)>,
}

/// Names the page that is shown right now (`None` for a page without a feed).
pub type PageSource = Rc<dyn Fn() -> Option<&'static str>>;

/// One tick's snapshot and the receivers that get it; call [`Self::run`] when no borrow of
/// the feed is held (a receiver may register or switch pages).
pub struct Delivery<S> {
    /// The snapshot, taken once.
    snapshot: S,
    /// The shell's receiver first, then the visible page's.
    receivers: Vec<Receiver<S>>,
}

impl<S> Delivery<S> {
    /// How many receivers get the snapshot.
    #[must_use]
    pub fn receiver_count(&self) -> usize {
        self.receivers.len()
    }

    /// Hands the snapshot to every receiver.
    pub fn run(self) {
        for receiver in &self.receivers {
            receiver(&self.snapshot);
        }
    }
}

impl<S> Default for StatusFeed<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S> StatusFeed<S> {
    /// An empty feed: nobody registered, no page visible, not paused.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            shell: None,
            pages: Vec::new(),
            visible: None,
            paused: false,
            page_source: None,
            watchers: Vec::new(),
        }
    }

    /// Registers a receiver of every snapshot, replacing an earlier one of the same id. It runs
    /// before the visible page's receiver and not while the feed is paused.
    pub fn watch(&mut self, id: &'static str, receiver: Receiver<S>) {
        self.watchers.retain(|(known, _)| *known != id);
        self.watchers.push((id, receiver));
    }

    /// Lets the feed ask which page is shown whenever it plans a tick, so nobody has to tell
    /// it about each page switch.
    pub fn set_page_source(&mut self, source: PageSource) {
        self.page_source = Some(source);
    }

    /// Sets the shell's receiver (replacing the earlier one).
    pub fn set_shell(&mut self, receiver: Receiver<S>) {
        self.shell = Some(receiver);
    }

    /// Registers the refresh of `page`, replacing an earlier one of the same id. Registering
    /// does not make the page visible.
    pub fn register(&mut self, page: &'static str, receiver: Receiver<S>) {
        self.pages.retain(|(id, _)| *id != page);
        self.pages.push((page, receiver));
    }

    /// Removes the refresh of `page`. Returns whether there was one.
    pub fn unregister(&mut self, page: &'static str) -> bool {
        let before = self.pages.len();
        self.pages.retain(|(id, _)| *id != page);
        self.pages.len() != before
    }

    /// Names the page that is shown; only its receiver gets snapshots from now on. `None`
    /// when no page with a feed is shown.
    pub const fn show(&mut self, page: Option<&'static str>) {
        self.visible = page;
    }

    /// The page that is shown.
    #[must_use]
    pub const fn visible(&self) -> Option<&'static str> {
        self.visible
    }

    /// The window is hidden: ticks take no snapshot until [`Self::resume`].
    pub const fn pause(&mut self) {
        self.paused = true;
    }

    /// The window is shown again.
    pub const fn resume(&mut self) {
        self.paused = false;
    }

    /// Whether the feed is paused.
    #[must_use]
    pub const fn is_paused(&self) -> bool {
        self.paused
    }

    /// Decides one tick: `None` while paused (`snapshot` is not called), else the snapshot,
    /// taken once, with the shell's receiver and the visible page's.
    pub fn plan(&self, snapshot: impl FnOnce() -> S) -> Option<Delivery<S>> {
        if self.paused {
            return None;
        }
        let shown = self
            .page_source
            .as_ref()
            .map_or(self.visible, |source| source());
        let visible = shown
            .and_then(|page| self.pages.iter().find(|(id, _)| *id == page))
            .map(|(_, receiver)| Rc::clone(receiver));
        let receivers = self
            .shell
            .iter()
            .map(Rc::clone)
            .chain(
                self.watchers
                    .iter()
                    .map(|(_, receiver)| Rc::clone(receiver)),
            )
            .chain(visible)
            .collect();
        Some(Delivery {
            snapshot: snapshot(),
            receivers,
        })
    }

    /// [`Self::plan`] and [`Self::run`] in one step. Returns whether a snapshot was taken.
    pub fn tick(&self, snapshot: impl FnOnce() -> S) -> bool {
        self.plan(snapshot).map(Delivery::run).is_some()
    }
}

thread_local! {
    /// The feed of this (UI) thread.
    static FEED: RefCell<StatusFeed<CoordinatorStatus>> = const { RefCell::new(StatusFeed::new()) };
    /// A fresh allocation for each start, even when it reads the same active coordinator.
    static SOURCE: RefCell<Option<Arc<ActiveBackend>>> = const { RefCell::new(None) };
    /// The timer that drives the feed; it stops when dropped.
    static TIMER: RefCell<Option<Timer>> = const { RefCell::new(None) };
    /// How many snapshots the feed has handed out. A page that sees a jump between two of its
    /// own deliveries was hidden meanwhile.
    static DELIVERIES: Cell<u64> = const { Cell::new(0) };
}

/// The number of the snapshot being handed out (counted from 1).
#[must_use]
pub fn deliveries() -> u64 {
    DELIVERIES.with(Cell::get)
}

/// Starts the feed: every `period` one `status()` of `active` goes to the shell and the
/// visible page. Replaces a feed already running. UI thread only.
pub fn start_feed(period: Duration, active: &ActiveBackend) {
    start_source(active);
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, period, || {
        let _ = refresh_now();
    });
    TIMER.with(|slot| *slot.borrow_mut() = Some(timer));
}

fn start_source(active: &ActiveBackend) {
    track_snapshots();
    SOURCE.with_borrow_mut(|source| *source = Some(Arc::new(active.clone())));
}

/// Stops the timer. The registrations stay.
pub fn stop_feed() {
    TIMER.with(|slot| slot.borrow_mut().take());
}

thread_local! {
    /// The handles of this UI thread's status snapshot requests while tracking is on
    /// (`track_snapshots`), so [`shutdown`] can join one still running. Finished requests
    /// are joined and dropped on the next request.
    static SNAPSHOTS: RefCell<Option<Vec<std::thread::JoinHandle<()>>>> = const {
        RefCell::new(None)
    };
}

/// Keeps the handles of this UI thread's status requests until they are reaped or joined.
/// [`start_feed`] calls it; a feed does not run without it.
fn track_snapshots() {
    SNAPSHOTS.with_borrow_mut(|tasks| {
        tasks.get_or_insert_with(Vec::new);
    });
}

/// `track_snapshots` for a test that drives `request_snapshot` without starting the feed.
#[cfg(any(test, feature = "test-support"))]
pub fn track_snapshots_for_test() {
    track_snapshots();
}

/// Stops the timer, joins outstanding snapshots and releases the feed's backend and receivers.
///
/// Called by the program's quit path (`gui::app::session_end::shut_down`) after the event
/// loop has ended. The in-flight flag alone cannot signal completion: it clears before
/// delivery, so the handles are joined, not the flag waited for.
pub fn shutdown() {
    if shutdown_and_join().is_err() {
        tracing::warn!("a status snapshot thread panicked");
    }
}

/// [`shutdown`] and passes a snapshot thread's panic on, for the unit tests.
///
/// # Panics
///
/// When a status request panicked.
#[cfg(any(test, feature = "test-support"))]
pub fn shutdown_for_test() {
    if let Err(panic) = shutdown_and_join() {
        std::panic::resume_unwind(panic);
    }
}

/// Stops the timer and the feed, joins every tracked snapshot request and returns the panic
/// of one that panicked.
fn shutdown_and_join() -> std::thread::Result<()> {
    stop_feed();
    SOURCE.with_borrow_mut(Option::take);
    let mut panic = None;
    for task in SNAPSHOTS.with_borrow_mut(Option::take).unwrap_or_default() {
        if let Err(payload) = task.join()
            && panic.is_none()
        {
            panic = Some(payload);
        }
    }
    FEED.with(|feed| feed.replace(StatusFeed::new()));
    panic.map_or(Ok(()), Err)
}

/// Requests a snapshot for the active feed. Returns `true` if a request started or a
/// snapshot is still in flight. Returns `false` while paused or without an active feed.
#[must_use]
pub fn refresh_now() -> bool {
    request_refresh(&IN_FLIGHT, |reply| {
        let _ = slint::invoke_from_event_loop(move || reply.land());
    })
}

struct SnapshotReply {
    source: Arc<ActiveBackend>,
    asked: Arc<dyn CoordinatorBackend>,
    status: CoordinatorStatus,
}

impl SnapshotReply {
    /// Runs on the UI thread. A queued answer is valid only for the same feed and coordinator.
    fn land(self) {
        let still_current = SOURCE.with_borrow(|slot| {
            slot.as_ref().is_some_and(|source| Arc::ptr_eq(source, &self.source))
        });
        if still_current && Arc::ptr_eq(&self.asked, &self.source.get()) {
            deliver(self.status);
        }
    }
}

fn request_refresh(
    flight: &'static AtomicBool,
    post: impl FnOnce(SnapshotReply) + Send + 'static,
) -> bool {
    let Some(source) = SOURCE.with_borrow(Clone::clone) else {
        return false;
    };
    if FEED.with_borrow(StatusFeed::is_paused) {
        return false;
    }
    let asked = source.get();
    let backend = Arc::clone(&asked);
    request_snapshot(
        &SystemThreads,
        flight,
        move || backend.status(),
        move |status| post(SnapshotReply { source, asked, status }),
    ) || flight.load(Ordering::SeqCst)
}

/// True while a snapshot is being taken on a helper thread: a tick that finds one in flight
/// takes none, so a slow coordinator is never asked twice at once.
static IN_FLIGHT: AtomicBool = AtomicBool::new(false);

/// Asks for one snapshot: `take` runs on a helper thread (the UI thread never calls
/// `status()`), and `deliver` gets the result there. Returns whether a request was started;
/// `false` when one is still in flight or no thread could start.
fn request_snapshot<S, T>(
    starter: &S,
    flight: &'static AtomicBool,
    take: impl FnOnce() -> T + Send + 'static,
    deliver: impl FnOnce(T) + Send + 'static,
) -> bool
where
    S: ThreadStarter,
    T: Send + 'static,
{
    if flight
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return false;
    }
    let in_flight = InFlight(flight);
    let Ok(worker) = starter.start("status-snapshot", move || {
        let snapshot = take();
        // Free before the delivery: the next tick may ask again while this one is handed out.
        drop(in_flight);
        deliver(snapshot);
    }) else {
        return false;
    };
    SNAPSHOTS.with_borrow_mut(|tasks| {
        let Some(tasks) = tasks else {
            // Not started through `start_feed` (a test of `request_snapshot` alone): nothing
            // tracks the thread, so its handle is dropped and the thread ends on its own.
            drop(worker);
            return;
        };
        // Finished requests have delivered: join them now, so the list stays short and a
        // panic is logged instead of being lost with the dropped handle.
        let mut kept = Vec::with_capacity(tasks.len() + 1);
        for task in std::mem::take(tasks) {
            if task.is_finished() {
                if task.join().is_err() {
                    tracing::warn!("a status snapshot thread panicked");
                }
            } else {
                kept.push(task);
            }
        }
        kept.push(worker);
        *tasks = kept;
    });
    true
}

/// Holds the in-flight gate of [`request_snapshot`] shut and opens it when dropped: after the
/// snapshot was taken, when taking it panicked (the helper thread unwinds and drops what the
/// job holds) and when no thread could start (the job is dropped unrun). Without the panic case
/// one failed snapshot would leave the gate shut and the window would never refresh again.
struct InFlight(&'static AtomicBool);

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Hands a snapshot to the shell and the visible page, on the UI thread.
fn deliver(snapshot: CoordinatorStatus) {
    DELIVERIES.with(|count| count.set(count.get() + 1));
    // The borrow ends before the receivers run: they may register or switch pages.
    let delivery = FEED.with(|feed| feed.borrow().plan(|| snapshot));
    if let Some(delivery) = delivery {
        delivery.run();
    }
}

/// Sets the shell's receiver.
pub fn set_shell(receiver: Receiver<CoordinatorStatus>) {
    FEED.with(|feed| feed.borrow_mut().set_shell(receiver));
}

/// Registers the refresh of `page`.
pub fn register_page(page: &'static str, receiver: Receiver<CoordinatorStatus>) {
    FEED.with(|feed| feed.borrow_mut().register(page, receiver));
}

/// Registers a receiver of every snapshot, whether its page is shown or not.
pub fn register_watcher(id: &'static str, receiver: Receiver<CoordinatorStatus>) {
    FEED.with(|feed| feed.borrow_mut().watch(id, receiver));
}

/// Sets how the feed learns which page is shown (asked at every tick).
pub fn set_page_source(source: PageSource) {
    FEED.with(|feed| feed.borrow_mut().set_page_source(source));
}

/// Names the page that is shown (`None` for a page without a feed).
pub fn show_page(page: Option<&'static str>) {
    FEED.with(|feed| feed.borrow_mut().show(page));
}

/// The window is hidden: no snapshot is taken until [`resume`].
pub fn pause() {
    FEED.with(|feed| feed.borrow_mut().pause());
}

/// Whether the feed is paused (the window is hidden).
#[must_use]
pub fn is_paused() -> bool {
    FEED.with(|feed| feed.borrow().is_paused())
}

/// The window is shown again; one snapshot is taken at once so the page is not stale.
pub fn resume() {
    FEED.with(|feed| feed.borrow_mut().resume());
    let _ = refresh_now();
}

#[cfg(test)]
mod tests_source;

#[cfg(test)]
mod tests {
    use super::*;

    /// A receiver that counts its calls and remembers the last snapshot.
    fn counter() -> (Receiver<u32>, Rc<Cell<u32>>, Rc<Cell<u32>>) {
        let calls = Rc::new(Cell::new(0));
        let last = Rc::new(Cell::new(0));
        let receiver: Receiver<u32> = {
            let (calls, last) = (Rc::clone(&calls), Rc::clone(&last));
            Rc::new(move |snapshot: &u32| {
                calls.set(calls.get() + 1);
                last.set(*snapshot);
            })
        };
        (receiver, calls, last)
    }

    /// A snapshot source that counts how often it is asked.
    fn source(asked: &Rc<Cell<u32>>) -> impl FnOnce() -> u32 {
        let asked = Rc::clone(asked);
        move || {
            asked.set(asked.get() + 1);
            asked.get()
        }
    }

    #[test]
    fn one_tick_takes_one_snapshot_however_many_pages_are_registered() {
        let mut feed = StatusFeed::new();
        let asked = Rc::new(Cell::new(0));
        let (shell, shell_calls, _) = counter();
        feed.set_shell(shell);
        let mut pages = Vec::new();
        for page in ["overview", "devices", "jobs", "library", "log"] {
            let (receiver, calls, _) = counter();
            feed.register(page, receiver);
            pages.push(calls);
        }
        feed.show(Some("jobs"));
        assert!(feed.tick(source(&asked)));
        assert_eq!(asked.get(), 1);
        assert_eq!(shell_calls.get(), 1);
        assert_eq!(pages.iter().map(|c| c.get()).sum::<u32>(), 1);
    }

    #[test]
    fn only_the_visible_page_runs() {
        let mut feed = StatusFeed::new();
        let (a, a_calls, _) = counter();
        let (b, b_calls, _) = counter();
        feed.register("a", a);
        feed.register("b", b);
        feed.show(Some("b"));
        assert!(feed.tick(|| 5));
        assert_eq!((a_calls.get(), b_calls.get()), (0, 1));
    }

    #[test]
    fn the_shell_and_the_page_get_the_same_snapshot() {
        let mut feed = StatusFeed::new();
        let (shell, _, shell_last) = counter();
        let (page, _, page_last) = counter();
        feed.set_shell(shell);
        feed.register("p", page);
        feed.show(Some("p"));
        assert!(feed.tick(|| 42));
        assert_eq!((shell_last.get(), page_last.get()), (42, 42));
    }

    #[test]
    fn a_hidden_window_takes_no_snapshot() {
        let mut feed = StatusFeed::new();
        let asked = Rc::new(Cell::new(0));
        let (shell, shell_calls, _) = counter();
        let (page, page_calls, _) = counter();
        feed.set_shell(shell);
        feed.register("p", page);
        feed.show(Some("p"));
        feed.pause();
        assert!(feed.is_paused());
        assert!(!feed.tick(source(&asked)));
        assert!(feed.plan(|| 1).is_none());
        assert_eq!(asked.get(), 0);
        assert_eq!((shell_calls.get(), page_calls.get()), (0, 0));
        feed.resume();
        assert!(feed.tick(source(&asked)));
        assert_eq!(asked.get(), 1);
        assert_eq!((shell_calls.get(), page_calls.get()), (1, 1));
    }

    #[test]
    fn switching_the_page_switches_the_receiver() {
        let mut feed = StatusFeed::new();
        let (a, a_calls, _) = counter();
        let (b, b_calls, _) = counter();
        feed.register("a", a);
        feed.register("b", b);
        feed.show(Some("a"));
        assert!(feed.tick(|| 1));
        feed.show(Some("b"));
        assert_eq!(feed.visible(), Some("b"));
        assert!(feed.tick(|| 2));
        assert!(feed.tick(|| 3));
        assert_eq!((a_calls.get(), b_calls.get()), (1, 2));
    }

    /// The snapshot is taken on a helper thread (the caller returns before it is
    /// done), a second request while one is in flight takes none, and a thread that cannot
    /// start leaves the gate open.
    #[test]
    fn a_snapshot_is_taken_off_the_calling_thread_and_never_twice_at_once() {
        use crate::blocks::thread_start::RefusingThreads;
        use std::sync::mpsc;
        static FLIGHT: AtomicBool = AtomicBool::new(false);
        static REFUSED: AtomicBool = AtomicBool::new(false);
        let (release, gate) = mpsc::channel::<()>();
        let (tx, answer) = mpsc::channel::<u32>();
        let first = request_snapshot(
            &SystemThreads,
            &FLIGHT,
            move || {
                gate.recv_timeout(Duration::from_secs(10))
                    .expect("released");
                9_u32
            },
            move |snapshot| {
                let _ = tx.send(snapshot);
            },
        );
        assert!(first, "started");
        assert!(
            answer.try_recv().is_err(),
            "the caller is back before the work is done"
        );
        assert!(
            !request_snapshot(&SystemThreads, &FLIGHT, || 1_u32, |_| {}),
            "one is in flight"
        );
        release.send(()).expect("the work waits");
        assert_eq!(answer.recv_timeout(Duration::from_secs(10)), Ok(9));
        assert!(
            request_snapshot(&SystemThreads, &FLIGHT, || 2_u32, |_| {}),
            "free again once delivered"
        );
        assert!(!request_snapshot(
            &RefusingThreads::always(),
            &REFUSED,
            || 3_u32,
            |_| {}
        ));
        assert!(
            !REFUSED.load(Ordering::SeqCst),
            "a refused start leaves the gate open"
        );
    }

    /// A status job belongs to the feed through delivery, even though its request gate
    /// opens before that. Shutdown must reap the job and leave no backend to restart it.
    #[test]
    fn harness_shutdown_joins_the_status_delivery() {
        use std::sync::mpsc;
        static FLIGHT: AtomicBool = AtomicBool::new(false);
        let (ready, entered) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let (sent, delivered) = mpsc::channel();
        track_snapshots_for_test();
        assert!(request_snapshot(
            &SystemThreads,
            &FLIGHT,
            || 42,
            move |value| {
                ready.send(()).expect("the check waits");
                gate.recv().expect("the check releases delivery");
                sent.send(value).expect("the check receives");
            }
        ));
        entered.recv().expect("delivery started");
        assert!(!FLIGHT.load(Ordering::SeqCst));
        assert_eq!(
            SNAPSHOTS.with_borrow(|tasks| tasks.as_ref().map(Vec::len)),
            Some(1)
        );
        release.send(()).expect("the delivery waits");
        shutdown_for_test();
        assert_eq!(delivered.try_recv(), Ok(42));
        assert!(SNAPSHOTS.with_borrow(Option::is_none));
        assert!(!refresh_now());
    }

    /// Dropping the handle after a fast delivery would lose the panic.
    #[test]
    #[should_panic(expected = "snapshot delivery failed")]
    fn harness_shutdown_observes_a_failed_status_delivery() {
        static FLIGHT: AtomicBool = AtomicBool::new(false);
        track_snapshots_for_test();
        assert!(request_snapshot(
            &SystemThreads,
            &FLIGHT,
            || (),
            |()| panic!("snapshot delivery failed"),
        ));
        shutdown_for_test();
    }

    /// A snapshot whose taking panics opens the gate again, and the next request takes one.
    /// Fails if the gate is only opened on the way to a delivery: one panicking `status()` would
    /// then stop every later refresh of the window.
    #[test]
    fn a_snapshot_that_panics_opens_the_gate_again() {
        use std::{sync::mpsc, time::Instant};
        static FLIGHT: AtomicBool = AtomicBool::new(false);
        assert!(
            request_snapshot(
                &SystemThreads,
                &FLIGHT,
                || -> u32 { panic!("the status could not be built") },
                |_| {},
            ),
            "started"
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while FLIGHT.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            !FLIGHT.load(Ordering::SeqCst),
            "the panicked snapshot left the gate shut"
        );
        let (tx, answer) = mpsc::channel::<u32>();
        assert!(
            request_snapshot(
                &SystemThreads,
                &FLIGHT,
                || 4_u32,
                move |snapshot| {
                    let _ = tx.send(snapshot);
                }
            ),
            "the next request takes a snapshot"
        );
        assert_eq!(answer.recv_timeout(Duration::from_secs(10)), Ok(4));
    }

    /// A watcher gets every snapshot while its page is hidden; the page does not.
    /// Fails if watchers are only run for the visible page.
    #[test]
    fn a_watcher_runs_while_its_page_is_hidden() {
        let mut feed = StatusFeed::new();
        let (watcher, watcher_calls, watcher_last) = counter();
        let (page, page_calls, _) = counter();
        feed.watch("p", watcher);
        feed.register("p", page);
        feed.show(Some("other"));
        assert!(feed.tick(|| 11));
        assert!(feed.tick(|| 12));
        assert_eq!((watcher_calls.get(), page_calls.get()), (2, 0));
        assert_eq!(watcher_last.get(), 12);
        feed.pause();
        assert!(!feed.tick(|| 13));
        assert_eq!(watcher_calls.get(), 2, "not while the window is hidden");
    }

    /// A page that is not shown is not polled; the page source decides at each tick.
    #[test]
    fn a_hidden_page_is_not_polled_and_the_source_follows_the_switch() {
        let mut feed = StatusFeed::new();
        let (a, a_calls, _) = counter();
        let (b, b_calls, _) = counter();
        feed.register("a", a);
        feed.register("b", b);
        let shown = Rc::new(Cell::new("a"));
        let source = Rc::clone(&shown);
        feed.set_page_source(Rc::new(move || match source.get() {
            "a" => Some("a"),
            "b" => Some("b"),
            _ => None,
        }));
        assert!(feed.tick(|| 1));
        assert_eq!((a_calls.get(), b_calls.get()), (1, 0), "b is hidden");
        shown.set("b");
        assert!(feed.tick(|| 2));
        assert!(feed.tick(|| 3));
        assert_eq!((a_calls.get(), b_calls.get()), (1, 2), "a is hidden now");
        shown.set("none");
        assert!(feed.tick(|| 4));
        assert_eq!((a_calls.get(), b_calls.get()), (1, 2), "no page is shown");
    }

    #[test]
    fn a_page_without_a_feed_still_feeds_the_shell() {
        let mut feed = StatusFeed::new();
        let (shell, shell_calls, _) = counter();
        let (page, page_calls, _) = counter();
        feed.set_shell(shell);
        feed.register("p", page);
        feed.show(None);
        assert!(feed.tick(|| 1));
        feed.show(Some("unregistered"));
        assert!(feed.tick(|| 1));
        assert_eq!((shell_calls.get(), page_calls.get()), (2, 0));
    }

    #[test]
    fn registering_a_page_again_replaces_it() {
        let mut feed = StatusFeed::new();
        let (old, old_calls, _) = counter();
        let (new, new_calls, _) = counter();
        feed.register("p", old);
        feed.register("p", new);
        feed.show(Some("p"));
        assert!(feed.tick(|| 1));
        assert_eq!((old_calls.get(), new_calls.get()), (0, 1));
        assert!(feed.unregister("p"));
        assert!(!feed.unregister("p"));
        assert_eq!(feed.plan(|| 1).map(|d| d.receiver_count()), Some(0));
    }
}
