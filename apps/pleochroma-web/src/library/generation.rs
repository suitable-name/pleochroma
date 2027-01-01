//! Which read of the library may still be shown.
//!
//! The library screen, the Rough Planner's refresh and a plan being prepared all read the
//! store and hand what they read to the screen. The reads end in any order, and a change may
//! be committed while one is under way. Every read therefore takes a [`Read`] before its
//! first request and asks again before it changes anything:
//!
//! - [`outdated_by_change`]: a change was committed since it began, so it reads again;
//! - [`may_publish`]: nothing newer has been shown yet;
//! - [`is_newest`]: no read began after it, so its failure is the current state.

use std::cell::RefCell;

/// What a read was when it began.
#[derive(Debug, Clone, Copy)]
pub struct Read {
    /// Its place among the reads begun.
    number: u64,
    /// The changes committed before it began.
    changes: u64,
}

#[derive(Default)]
struct Generation {
    /// Reads begun.
    started: u64,
    /// The number of the newest read whose answer the screen shows.
    shown: u64,
    /// Changes committed to the stored entries.
    changes: u64,
    /// Storage estimates asked for.
    estimates: u64,
    /// Counts the changes of the screen's busy line.
    busy_lines: u64,
    /// The read that is to clear the busy line, and the line it may clear.
    loading: Option<(u64, u64)>,
}

/// What waits for a listing.
type Waiting = Vec<Box<dyn FnOnce()>>;

thread_local! {
    static GENERATION: RefCell<Generation> = RefCell::default();
    static WAITING: RefCell<Waiting> = const { RefCell::new(Vec::new()) };
}

fn with<R>(f: impl FnOnce(&mut Generation) -> R) -> R {
    GENERATION.with_borrow_mut(f)
}

/// Takes the place of a read that is about to begin.
#[must_use]
pub fn begin_read() -> Read {
    with(|g| {
        g.started += 1;
        Read {
            number: g.started,
            changes: g.changes,
        }
    })
}

/// The stored entries were changed: reads under way hold what was there before.
pub fn committed() {
    with(|g| g.changes += 1);
}

/// Whether a change was committed since `read` began.
#[must_use]
pub fn outdated_by_change(read: Read) -> bool {
    with(|g| g.changes != read.changes)
}

/// Whether nothing as new as `read` has been shown.
pub(super) fn may_publish(read: Read) -> bool {
    with(|g| read.number > g.shown)
}

/// Whether no read began after `read`.
#[must_use]
pub fn is_newest(read: Read) -> bool {
    with(|g| g.started == read.number)
}

/// The screen's busy line was set or cleared: whoever set it owns it.
pub(super) fn busy_changed() {
    with(|g| g.busy_lines += 1);
}

/// `read` is to clear the busy line that stands now, once it or a newer read is shown.
pub(super) fn owns_busy_line(read: Read) {
    with(|g| g.loading = Some((read.number, g.busy_lines)));
}

/// Whether a load of the library screen is still to be answered.
pub(super) fn is_loading() -> bool {
    with(|g| g.loading.is_some())
}

/// `read` is what the screen shows now; `true` when its busy line is to be cleared.
pub(super) fn shown(read: Read) -> bool {
    with(|g| {
        g.shown = g.shown.max(read.number);
        match g.loading {
            Some((number, line)) if number <= read.number => {
                g.loading = None;
                line == g.busy_lines
            }
            _ => false,
        }
    })
}

/// Takes the place of a storage estimate that is about to be asked for.
pub(super) fn begin_estimate() -> u64 {
    with(|g| {
        g.estimates += 1;
        g.estimates
    })
}

/// Whether no estimate was asked for after `estimate`.
pub(super) fn is_newest_estimate(estimate: u64) -> bool {
    with(|g| g.estimates == estimate)
}

/// Runs `done` when the next read is shown.
pub(super) fn wait(done: Box<dyn FnOnce()>) {
    WAITING.with_borrow_mut(|waiting| waiting.push(done));
}

/// What waited for a read to be shown.
pub(super) fn take_waiting() -> Waiting {
    WAITING.take()
}
