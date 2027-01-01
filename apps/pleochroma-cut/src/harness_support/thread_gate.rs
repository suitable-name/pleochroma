//! A gate that lets a harness stop a worker at a known point.

use std::sync::{
    Condvar, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, Ordering},
};

#[derive(Debug)]
struct Door {
    holds: usize,
    only: Option<String>,
    arrived: u64,
    passes: u64,
    waiting: usize,
}

impl Door {
    const fn new() -> Self {
        Self {
            holds: 0,
            only: None,
            arrived: 0,
            passes: 0,
            waiting: 0,
        }
    }

    fn block(&mut self, only: Option<&str>) {
        if self.holds == 0 {
            self.passes = self.arrived;
            self.only = only.map(str::to_owned);
        } else if self.only.as_deref() != only {
            self.only = None;
        }
        self.holds += 1;
    }

    fn arrive(&mut self, key: Option<&str>) -> Option<u64> {
        if self.holds == 0 || self.only.as_deref().is_some_and(|only| Some(only) != key) {
            return None;
        }
        let ticket = self.arrived;
        self.arrived += 1;
        self.waiting += 1;
        Some(ticket)
    }

    const fn may_pass(&self, ticket: u64) -> bool {
        ticket < self.passes
    }

    const fn leave(&mut self) {
        self.waiting -= 1;
    }

    const fn release_one(&mut self) {
        self.passes += 1;
    }

    fn end_hold(&mut self) {
        self.holds -= 1;
        if self.holds == 0 {
            self.passes = self.arrived;
            self.only = None;
        }
    }
}

/// A gate that workers pass until the harness takes a hold.
#[derive(Debug)]
pub struct ThreadGate {
    door: Mutex<Door>,
    opened: Condvar,
}

impl ThreadGate {
    pub(super) const fn new() -> Self {
        Self {
            door: Mutex::new(Door::new()),
            opened: Condvar::new(),
        }
    }

    fn door(&self) -> MutexGuard<'_, Door> {
        self.door.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Holds every arriving worker.
    pub fn block(&'static self) -> GateHold {
        self.block_for(None)
    }

    /// Holds workers matching this key. Holds for different keys together hold every worker.
    pub fn block_only(&'static self, key: &str) -> GateHold {
        self.block_for(Some(key))
    }

    fn block_for(&'static self, key: Option<&str>) -> GateHold {
        self.door().block(key);
        GateHold {
            gate: self,
            released: AtomicBool::new(false),
        }
    }

    /// Whether the gate is closed right now; for the window thread, which must not wait.
    #[must_use]
    pub(crate) fn is_closed(&self) -> bool {
        self.door().holds > 0
    }

    /// Waits at a gate and returns whether it held this unkeyed worker.
    pub fn wait(&self) -> bool {
        self.wait_for(None)
    }

    /// Waits at a gate and returns whether it held the worker with this key.
    pub fn wait_as(&self, key: &str) -> bool {
        self.wait_for(Some(key))
    }

    fn wait_for(&self, key: Option<&str>) -> bool {
        let mut door = self.door();
        let Some(ticket) = door.arrive(key) else {
            return false;
        };
        door = self
            .opened
            .wait_while(door, |door| !door.may_pass(ticket))
            .unwrap_or_else(PoisonError::into_inner);
        door.leave();
        true
    }
}

/// Holds the answer of a file dialog on its thread.
#[cfg(feature = "ui-harness")]
pub static FILE_DIALOGS: ThreadGate = ThreadGate::new();

/// Keeps a worker gate held until release or drop.
#[must_use]
pub struct GateHold {
    gate: &'static ThreadGate,
    // These accesses are serialized with the door state.
    released: AtomicBool,
}

impl GateHold {
    /// How many workers are currently waiting on the gate.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.gate.door().waiting
    }

    /// Grants one worker a pass in arrival order while this hold is active.
    pub fn release_one(&self) {
        let mut door = self.gate.door();
        if self.released.load(Ordering::Relaxed) {
            return;
        }
        door.release_one();
        drop(door);
        self.gate.opened.notify_all();
    }

    /// Releases this hold. The last hold releases all waiting workers.
    pub fn release(&self) {
        let mut door = self.gate.door();
        if self.released.swap(true, Ordering::Relaxed) {
            return;
        }
        door.end_hold();
        drop(door);
        self.gate.opened.notify_all();
    }
}

impl Drop for GateHold {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::{Door, GateHold, ThreadGate};
    use std::{
        sync::mpsc::{self, Receiver},
        thread,
        time::{Duration, Instant},
    };

    const BOUND: Duration = Duration::from_secs(5);

    fn worker(gate: &'static ThreadGate, key: Option<&'static str>) -> Receiver<bool> {
        let (send, receive) = mpsc::channel();
        let _worker = thread::spawn(move || {
            let held = key.map_or_else(|| gate.wait(), |key| gate.wait_as(key));
            let _ = send.send(held);
        });
        receive
    }

    fn wait_for_count(hold: &GateHold, count: usize) {
        let start = Instant::now();
        while hold.waiting() != count && start.elapsed() < BOUND {
            thread::yield_now();
        }
        assert_eq!(hold.waiting(), count);
    }

    #[test]
    fn a_released_worker_stays_released_when_the_gate_closes_again() {
        static GATE: ThreadGate = ThreadGate::new();
        let mut door = Door::new();
        door.block(None);
        assert_eq!(door.arrive(None), Some(0));
        assert!(!door.may_pass(0));
        door.end_hold();
        door.block(None);
        assert!(door.may_pass(0));
        assert_eq!(door.arrive(None), Some(1));
        assert_eq!(door.arrive(None), Some(2));
        door.release_one();
        assert!(door.may_pass(1));
        assert!(!door.may_pass(2));
        door.end_hold();
        assert!(door.may_pass(2));
        assert_eq!(door.arrive(None), None);

        let first = GATE.block();
        let a = worker(&GATE, None);
        wait_for_count(&first, 1);
        first.release();
        let second = GATE.block();
        assert_eq!(a.recv_timeout(BOUND), Ok(true));

        first.release_one();
        drop(first);
        let b = worker(&GATE, None);
        wait_for_count(&second, 1);
        let c = worker(&GATE, None);
        wait_for_count(&second, 2);
        second.release_one();
        assert_eq!(b.recv_timeout(BOUND), Ok(true));
        assert_eq!(second.waiting(), 1);
        drop(second);
        assert_eq!(c.recv_timeout(BOUND), Ok(true));
        assert!(!GATE.wait());
    }

    #[test]
    fn a_single_release_lets_only_the_first_arrival_through() {
        static GATE: ThreadGate = ThreadGate::new();
        assert!(!GATE.wait());
        let hold = GATE.block();
        let first = worker(&GATE, None);
        wait_for_count(&hold, 1);
        let second = worker(&GATE, None);
        wait_for_count(&hold, 2);
        hold.release_one();
        assert_eq!(first.recv_timeout(BOUND), Ok(true));
        assert_eq!(hold.waiting(), 1);
        hold.release();
        assert_eq!(second.recv_timeout(BOUND), Ok(true));
    }

    #[test]
    fn a_worker_with_another_key_never_waits() {
        static GATE: ThreadGate = ThreadGate::new();
        let hold = GATE.block_only("a.gem");
        assert!(!GATE.wait_as("b.gem"));
        let named = worker(&GATE, Some("a.gem"));
        wait_for_count(&hold, 1);
        let unnamed = worker(&GATE, None);
        assert_eq!(unnamed.recv_timeout(BOUND), Ok(false));
        assert_eq!(hold.waiting(), 1);
        hold.release();
        hold.release();
        assert_eq!(named.recv_timeout(BOUND), Ok(true));
    }

    #[test]
    fn a_gate_holds_by_key_and_by_holder() {
        static GATE: ThreadGate = ThreadGate::new();
        let first = GATE.block();
        let second = GATE.block();
        let waiting = worker(&GATE, None);
        wait_for_count(&second, 1);
        drop(first);
        assert_eq!(second.waiting(), 1);
        drop(second);
        assert_eq!(waiting.recv_timeout(BOUND), Ok(true));

        let hold = GATE.block();
        hold.release_one();
        hold.release_one();
        assert_eq!(worker(&GATE, None).recv_timeout(BOUND), Ok(true));
        assert_eq!(worker(&GATE, None).recv_timeout(BOUND), Ok(true));
        let waiting = worker(&GATE, None);
        wait_for_count(&hold, 1);
        drop(hold);
        assert_eq!(waiting.recv_timeout(BOUND), Ok(true));
    }

    #[test]
    fn a_closed_gate_is_seen_without_waiting() {
        static GATE: ThreadGate = ThreadGate::new();
        assert!(!GATE.is_closed());
        let first = GATE.block();
        let second = GATE.block();
        assert!(GATE.is_closed());
        drop(first);
        assert!(GATE.is_closed());
        drop(second);
        assert!(!GATE.is_closed());
    }

    #[test]
    fn different_keys_keep_every_arrival_blocked_until_the_last_hold_ends() {
        let mut door = Door::new();
        door.block(Some("a.gem"));
        door.block(Some("a.gem"));
        assert_eq!(door.arrive(Some("b.gem")), None);
        door.block(Some("b.gem"));
        assert_eq!(door.arrive(Some("c.gem")), Some(0));
        door.end_hold();
        door.end_hold();
        assert_eq!(door.arrive(None), Some(1));
        door.end_hold();
        assert_eq!(door.arrive(Some("b.gem")), None);
    }
}
