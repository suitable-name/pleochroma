//! A join that can be started and stopped from the window: [`JoinHandle`], its live
//! [`JoinStatus`], and the shared state the slot threads write into.
//!
//! The headless `join` command uses the same state through [`super::run`], so a Ctrl-C or
//! SIGTERM stops both the same way: the stop flag is set and every live socket is shut down,
//! which ends each slot's blocked read at once.

use crate::blocks::lock::lock;
use std::{
    net::{Shutdown, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// A write of at least this many bytes counts as "rendering" (pongs and requests are smaller).
const BIG_WRITE_BYTES: usize = 1024;

/// How long after a big write a slot still counts as rendering.
const RENDERING_HOLD: Duration = Duration::from_secs(3);

/// A slot that is dialling or registering.
const SLOT_CONNECTING: u8 = 0;
/// A slot that is registered with the coordinator.
const SLOT_JOINED: u8 = 1;
/// A slot that is waiting to dial again (or has stopped).
const SLOT_WAITING: u8 = 2;

/// Where a join is, as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinPhase {
    /// Starting up or dialling for the first time; nothing joined yet.
    Connecting,
    /// Joined and waiting for work.
    Joined,
    /// Joined and sending rendered pictures to the coordinator.
    Rendering,
    /// No slot is joined: the connection was lost or could not be made; it tries again.
    Reconnecting,
    /// Stopped (asked to, or ended with a problem).
    Stopped,
}

/// What one slot is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotPhase {
    /// Dialling or registering.
    Connecting,
    /// Registered, waiting for a request.
    Idle,
    /// Registered and sending pictures.
    Rendering,
    /// Waiting to dial again.
    Reconnecting,
}

/// A snapshot of a join for the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinStatus {
    /// Where the join is as a whole.
    pub phase: JoinPhase,
    /// The last problem in plain words; empty when nothing is wrong (or a slot is joined).
    pub error: String,
    /// What each slot is doing, in slot order.
    pub slots: Vec<SlotPhase>,
    /// The coordinator address of the longest-joined slot, or empty.
    pub joined_address: String,
    /// How long the longest-joined slot has been joined.
    pub joined_for: Option<Duration>,
    /// The graphics card this join renders on ("Radeon 780M"); empty while the engine starts
    /// or when it renders on the processor only.
    pub adapter: String,
}

/// One slot's live state.
pub(super) struct Slot {
    epoch: Instant,
    state: AtomicU8,
    /// Milliseconds after `epoch` of the last big write, plus one; `0` is never.
    big_write_at: AtomicU64,
    joined_since: Mutex<Option<Instant>>,
    joined_address: Mutex<String>,
    socket: Mutex<Option<TcpStream>>,
    stopped: AtomicBool,
}

impl Slot {
    fn new() -> Self {
        Self {
            epoch: Instant::now(),
            state: AtomicU8::new(SLOT_CONNECTING),
            big_write_at: AtomicU64::new(0),
            joined_since: Mutex::new(None),
            joined_address: Mutex::new(String::new()),
            socket: Mutex::new(None),
            stopped: AtomicBool::new(false),
        }
    }

    /// The slot starts a connection attempt.
    pub(super) fn connecting(&self) {
        self.state.store(SLOT_CONNECTING, Ordering::Relaxed);
    }

    /// The slot registered with the coordinator at `address`.
    pub(super) fn joined(&self, address: &str) {
        // A large write of an earlier connection (or of this one's own certificate flight)
        // is not rendering on the new one.
        self.big_write_at.store(0, Ordering::Relaxed);
        *lock(&self.joined_since) = Some(Instant::now());
        address.clone_into(&mut lock(&self.joined_address));
        self.state.store(SLOT_JOINED, Ordering::Relaxed);
    }

    /// The slot is between connections.
    pub(super) fn waiting(&self) {
        self.big_write_at.store(0, Ordering::Relaxed);
        self.state.store(SLOT_WAITING, Ordering::Relaxed);
        *lock(&self.joined_since) = None;
        *lock(&self.socket) = None;
    }

    /// Notes that `bytes` were written to the coordinator.
    pub(super) fn note_write(&self, bytes: usize) {
        if bytes >= BIG_WRITE_BYTES {
            let ms = u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX - 1);
            self.big_write_at
                .store(ms.saturating_add(1), Ordering::Relaxed);
        }
    }

    /// Keeps a handle on the connection's socket so a stop can shut it down. If the join was
    /// stopped meanwhile, the socket is shut down at once.
    pub(super) fn attach_socket(&self, tcp: &TcpStream) {
        *lock(&self.socket) = tcp.try_clone().ok();
        if self.stopped.load(Ordering::Relaxed) {
            self.shutdown();
        }
    }

    /// Marks the slot stopped and shuts its socket down.
    fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.shutdown();
    }

    fn shutdown(&self) {
        let _ = lock(&self.socket)
            .as_ref()
            .map(|tcp| tcp.shutdown(Shutdown::Both));
    }

    fn rendering(&self) -> bool {
        let at = self.big_write_at.load(Ordering::Relaxed);
        if at == 0 {
            return false;
        }
        let now = u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX);
        let held = u64::try_from(RENDERING_HOLD.as_millis()).unwrap_or(u64::MAX);
        now.saturating_sub(at - 1) < held
    }

    fn phase(&self) -> SlotPhase {
        match self.state.load(Ordering::Relaxed) {
            SLOT_JOINED if self.rendering() => SlotPhase::Rendering,
            SLOT_JOINED => SlotPhase::Idle,
            SLOT_WAITING => SlotPhase::Reconnecting,
            _ => SlotPhase::Connecting,
        }
    }
}

/// The state a join shares between its slot threads, its supervisor and the window.
pub(super) struct Shared {
    /// Set once a stop is requested.
    pub(super) stop: AtomicBool,
    /// Set when the supervisor has ended (all slots finished, or the start failed).
    pub(super) finished: AtomicBool,
    pub(super) slots: Vec<Arc<Slot>>,
    error: Mutex<String>,
    adapter: Mutex<String>,
}

impl Shared {
    /// State for `slots` slots (at least one).
    pub(super) fn new(slots: usize) -> Self {
        Self {
            stop: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            slots: (0..slots.max(1)).map(|_| Arc::new(Slot::new())).collect(),
            error: Mutex::new(String::new()),
            adapter: Mutex::new(String::new()),
        }
    }

    /// Records the graphics card the join renders on (`None` for the processor only).
    pub(super) fn set_adapter(&self, label: Option<String>) {
        *lock(&self.adapter) = label.unwrap_or_default();
    }

    /// Asks every slot to end: sets the flag and shuts the sockets down.
    pub(super) fn request_stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        for slot in &self.slots {
            slot.stop();
        }
    }

    /// Whether a stop was requested.
    pub(super) fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Records the problem the window shows (an empty text clears it).
    pub(super) fn set_error(&self, text: impl Into<String>) {
        *lock(&self.error) = text.into();
    }

    /// A snapshot for the window.
    pub(super) fn status(&self) -> JoinStatus {
        let slots: Vec<SlotPhase> = self.slots.iter().map(|slot| slot.phase()).collect();
        let joined = slots
            .iter()
            .filter(|p| matches!(p, SlotPhase::Idle | SlotPhase::Rendering))
            .count();
        let rendering = slots.iter().filter(|p| **p == SlotPhase::Rendering).count();
        let waiting = slots
            .iter()
            .filter(|p| **p == SlotPhase::Reconnecting)
            .count();
        let phase = if self.stopping() || self.finished.load(Ordering::Relaxed) {
            JoinPhase::Stopped
        } else if rendering > 0 {
            JoinPhase::Rendering
        } else if joined > 0 {
            JoinPhase::Joined
        } else if waiting > 0 {
            JoinPhase::Reconnecting
        } else {
            JoinPhase::Connecting
        };
        let (joined_for, joined_address) = self
            .slots
            .iter()
            .filter(|slot| slot.state.load(Ordering::Relaxed) == SLOT_JOINED)
            .filter_map(|slot| {
                let since = (*lock(&slot.joined_since))?;
                Some((since.elapsed(), lock(&slot.joined_address).clone()))
            })
            .max_by_key(|(elapsed, _)| *elapsed)
            .map_or((None, String::new()), |(elapsed, address)| {
                (Some(elapsed), address)
            });
        JoinStatus {
            phase,
            error: if joined > 0 {
                String::new()
            } else {
                lock(&self.error).clone()
            },
            slots,
            joined_address,
            joined_for,
            adapter: lock(&self.adapter).clone(),
        }
    }
}

/// Sets [`Shared::finished`] when dropped, also while the thread unwinds from a panic, so a
/// join whose supervisor panicked never reads as running for good. A panic also leaves the
/// problem in the status.
pub(super) struct FinishGuard(Arc<Shared>);

impl FinishGuard {
    pub(super) const fn new(shared: Arc<Shared>) -> Self {
        Self(shared)
    }
}

impl Drop for FinishGuard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            tracing::error!("pleochroma-worker join: the supervisor thread panicked");
            self.0
                .set_error("The helper stopped unexpectedly. Start it again.");
        }
        self.0.finished.store(true, Ordering::Relaxed);
    }
}

/// A running (or finished) join, started with [`super::start`].
///
/// Dropping the handle stops the join, so closing the window never leaves a worker behind.
pub struct JoinHandle {
    pub(super) shared: Arc<Shared>,
}

impl JoinHandle {
    /// What the join is doing now. Cheap; callable every second.
    #[must_use]
    pub fn status(&self) -> JoinStatus {
        self.shared.status()
    }

    /// Asks the join to end. Returns at once; the slots end within moments (a picture that is
    /// half sent is dropped, the coordinator hands the tile to another computer).
    pub fn stop(&self) {
        self.shared.request_stop();
    }

    /// Whether the join's supervisor has ended. After a stop that outlasted the grace time
    /// (`STOP_GRACE`), slot threads may still be running: the supervisor lets go of them.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.shared.finished.load(Ordering::Relaxed)
    }
}

impl Drop for JoinHandle {
    fn drop(&mut self) {
        self.shared.request_stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The card the join renders on is part of its own status, so the page needs no
    /// coordinator to name it.
    #[test]
    fn the_status_names_the_graphics_card_the_join_renders_on() {
        let shared = Shared::new(1);
        assert_eq!(shared.status().adapter, "");
        shared.set_adapter(Some("Radeon 780M".to_owned()));
        assert_eq!(shared.status().adapter, "Radeon 780M");
        shared.set_adapter(None);
        assert_eq!(
            shared.status().adapter,
            "",
            "a processor-only join names none"
        );
    }

    #[test]
    fn a_new_join_is_connecting_and_a_stop_ends_it() {
        let shared = Shared::new(2);
        let status = shared.status();
        assert_eq!(status.phase, JoinPhase::Connecting);
        assert_eq!(status.slots, vec![SlotPhase::Connecting; 2]);
        shared.request_stop();
        assert_eq!(shared.status().phase, JoinPhase::Stopped);
    }

    #[test]
    fn joined_slots_show_idle_then_rendering_after_a_big_write() {
        let shared = Shared::new(2);
        shared.slots[0].joined("10.0.0.5:7880");
        let status = shared.status();
        assert_eq!(status.phase, JoinPhase::Joined);
        assert_eq!(status.joined_address, "10.0.0.5:7880");
        assert_eq!(status.slots, vec![SlotPhase::Idle, SlotPhase::Connecting]);
        // A pong is small; a picture is not.
        shared.slots[0].note_write(40);
        assert_eq!(shared.status().phase, JoinPhase::Joined);
        shared.slots[0].note_write(64 * 1024);
        assert_eq!(shared.status().phase, JoinPhase::Rendering);
    }

    #[test]
    fn with_no_slot_joined_the_problem_shows_and_with_one_it_hides() {
        let shared = Shared::new(1);
        shared.slots[0].waiting();
        shared.set_error("Can't reach the coordinator.");
        let status = shared.status();
        assert_eq!(status.phase, JoinPhase::Reconnecting);
        assert_eq!(status.error, "Can't reach the coordinator.");
        shared.slots[0].joined("10.0.0.5:7880");
        assert_eq!(shared.status().error, "");
    }

    /// A big write of the last connection does not make the next one read as rendering.
    #[test]
    fn a_slot_that_reconnects_is_idle_not_rendering() {
        let shared = Shared::new(1);
        shared.slots[0].joined("10.0.0.5:7880");
        shared.slots[0].note_write(64 * 1024);
        assert_eq!(shared.status().slots, vec![SlotPhase::Rendering]);
        shared.slots[0].waiting();
        shared.slots[0].joined("10.0.0.5:7880");
        assert_eq!(shared.status().slots, vec![SlotPhase::Idle]);
        // A big write between the connection and its registration (a certificate flight)
        // is cleared by the registration.
        shared.slots[0].connecting();
        shared.slots[0].note_write(64 * 1024);
        shared.slots[0].joined("10.0.0.5:7880");
        assert_eq!(shared.status().slots, vec![SlotPhase::Idle]);
    }

    /// The finished flag is set when the supervisor thread panics, and the window
    /// gets a problem text.
    #[test]
    fn a_panicking_supervisor_still_finishes_the_join_with_a_problem() {
        let shared = Arc::new(Shared::new(1));
        let for_thread = Arc::clone(&shared);
        let ended = crate::blocks::thread_start::spawn_named("test-join-supervisor", move || {
            let _finished = FinishGuard::new(for_thread);
            std::panic::resume_unwind(Box::new("supervisor failed"));
        })
        .expect("the system starts the thread")
        .join();
        assert!(ended.is_err(), "the thread panicked");
        assert!(shared.finished.load(Ordering::Relaxed));
        assert_ne!(shared.status().error, "");
        assert_eq!(shared.status().phase, JoinPhase::Stopped);
    }

    /// A supervisor that ends normally finishes the join without a problem text.
    #[test]
    fn a_supervisor_that_ends_normally_finishes_the_join_without_a_problem() {
        let shared = Arc::new(Shared::new(1));
        drop(FinishGuard::new(Arc::clone(&shared)));
        assert!(shared.finished.load(Ordering::Relaxed));
        assert_eq!(shared.status().error, "");
    }

    /// `joined_address` and `joined_for` are the longest-joined slot's, not the latest one's.
    #[test]
    fn the_status_names_the_address_of_the_longest_joined_slot() {
        let shared = Shared::new(2);
        shared.slots[0].joined("newer:7880");
        shared.slots[1].joined("older:7880");
        let long_ago = Instant::now()
            .checked_sub(Duration::from_secs(30))
            .expect("the clock is more than half a minute old");
        *lock(&shared.slots[1].joined_since) = Some(long_ago);
        let status = shared.status();
        assert_eq!(status.joined_address, "older:7880");
        assert!(
            status
                .joined_for
                .is_some_and(|age| age >= Duration::from_secs(30))
        );
    }

    /// After a stop that outlasted the grace time the supervisor lets go of a slot thread that
    /// still runs, and the handle reads as finished although that thread is not.
    #[test]
    fn a_join_whose_supervisor_gave_up_on_a_running_slot_reads_as_finished() {
        use crate::blocks::thread_start::spawn_named;
        let shared = Arc::new(Shared::new(1));
        let release = Arc::new(AtomicBool::new(false));
        let ended = Arc::new(AtomicBool::new(false));
        let (started_tx, started_rx) = std::sync::mpsc::channel::<()>();
        let start = {
            let (release, ended) = (Arc::clone(&release), Arc::clone(&ended));
            move |index: usize| {
                let (release, ended, started_tx) =
                    (Arc::clone(&release), Arc::clone(&ended), started_tx.clone());
                spawn_named(&format!("join-slot-{index}"), move || {
                    started_tx.send(()).ok();
                    while !release.load(Ordering::Relaxed) {
                        std::thread::yield_now();
                    }
                    ended.store(true, Ordering::Relaxed);
                })
            }
        };
        let for_supervisor = Arc::clone(&shared);
        let supervisor = spawn_named("test-join-supervisor", move || {
            let _finished = FinishGuard::new(Arc::clone(&for_supervisor));
            crate::join::supervise_slots(
                1,
                start,
                &for_supervisor,
                (Duration::ZERO, Duration::ZERO),
            );
        })
        .expect("the system starts the thread");
        started_rx.recv().expect("the slot thread runs");
        let handle = JoinHandle {
            shared: Arc::clone(&shared),
        };
        assert!(!handle.is_finished());
        handle.stop();
        supervisor
            .join()
            .expect("the supervisor gives up after the grace time");
        assert!(handle.is_finished());
        assert!(
            !ended.load(Ordering::Relaxed),
            "the slot thread was left running"
        );
        release.store(true, Ordering::Relaxed);
    }

    #[test]
    fn a_finished_join_reads_as_stopped() {
        let shared = Shared::new(1);
        shared.finished.store(true, Ordering::Relaxed);
        assert_eq!(shared.status().phase, JoinPhase::Stopped);
    }
}
