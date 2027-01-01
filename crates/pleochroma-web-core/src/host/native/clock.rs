//! The thread's clock and timers. Time stands still until [`advance`] moves it.

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use super::tasks;

/// `Date.now()` when the thread's clock reads 0: 2025-01-01T00:00:00Z.
pub const EPOCH_AT_START_MS: f64 = 1_735_689_600_000.0;

type Call = Rc<RefCell<dyn FnMut()>>;

struct Scheduled {
    due: u64,
    /// Ties of `due` fire in this order.
    order: u64,
    every: Option<u64>,
    call: Call,
}

#[derive(Default)]
struct Clock {
    now: u64,
    next_id: u64,
    next_order: u64,
    timers: BTreeMap<u64, Scheduled>,
}

thread_local! {
    static CLOCK: RefCell<Clock> = RefCell::default();
}

/// The thread's `performance.now()`, in milliseconds.
#[must_use]
pub fn now_ms() -> f64 {
    CLOCK.with_borrow(|clock| clock.now) as f64
}

/// The thread's `Date.now()`, in milliseconds.
#[must_use]
pub fn epoch_ms() -> f64 {
    EPOCH_AT_START_MS + now_ms()
}

/// The wall-clock seconds shown for `unix_seconds`: a test's dates and times are in UTC.
#[must_use]
pub const fn wall_seconds(unix_seconds: i64) -> i64 {
    unix_seconds
}

/// Moves the clock forward by `ms`, firing every timer that falls due, each at its own time
/// and in due order. Ready tasks run first and after each timer.
pub fn advance(ms: u64) {
    let _ = tasks::run_until_stalled();
    let end = CLOCK.with_borrow(|clock| clock.now).saturating_add(ms);
    while let Some(call) = take_due(end) {
        (call.borrow_mut())();
        let _ = tasks::run_until_stalled();
    }
    CLOCK.with_borrow_mut(|clock| clock.now = clock.now.max(end));
}

/// The callback of the earliest timer due by `end`, with the clock set to its time and a
/// repeating timer scheduled again.
fn take_due(end: u64) -> Option<Call> {
    CLOCK.with_borrow_mut(|clock| {
        let id = clock
            .timers
            .iter()
            .filter(|(_, timer)| timer.due <= end)
            .min_by_key(|(_, timer)| (timer.due, timer.order))
            .map(|(id, _)| *id)?;
        let mut timer = clock.timers.remove(&id)?;
        clock.now = clock.now.max(timer.due);
        let call = Rc::clone(&timer.call);
        if let Some(interval) = timer.every {
            timer.due = timer.due.saturating_add(interval);
            timer.order = clock.next_order;
            clock.next_order += 1;
            clock.timers.insert(id, timer);
        }
        Some(call)
    })
}

/// Arms a timer `delay_ms` from now, repeating at that interval when `repeat`; returns its
/// id, or `None` when the thread is ending.
pub(crate) fn schedule(delay_ms: u32, repeat: bool, call: Call) -> Option<u64> {
    CLOCK
        .try_with(|clock| {
            let mut clock = clock.borrow_mut();
            let id = clock.next_id;
            clock.next_id += 1;
            let order = clock.next_order;
            clock.next_order += 1;
            let delay = u64::from(delay_ms);
            let timer = Scheduled {
                due: clock.now.saturating_add(delay),
                order,
                every: repeat.then(|| delay.max(1)),
                call,
            };
            clock.timers.insert(id, timer);
            id
        })
        .ok()
}

/// Disarms timer `id`.
pub(crate) fn cancel(id: u64) {
    // The removed callback is dropped after the clock's borrow has ended.
    let removed = CLOCK.try_with(|clock| clock.borrow_mut().timers.remove(&id));
    drop(removed);
}
