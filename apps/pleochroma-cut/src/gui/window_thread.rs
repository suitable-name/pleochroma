//! Which thread is the window thread, and the record of the work on it that may block.

use std::cell::Cell;
#[cfg(any(test, feature = "ui-harness"))]
use std::cell::RefCell;

thread_local! {
    static IS_WINDOW: Cell<bool> = const { Cell::new(false) };
}

// What the window thread was asked to do that may block, since the last `take_blocking`.
// The record is the thread's own: only the marked thread writes and reads it.
#[cfg(any(test, feature = "ui-harness"))]
thread_local! {
    static BLOCKING: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

/// This thread is the window thread from now on. Called when the window is wired.
pub fn mark() {
    IS_WINDOW.set(true);
}

/// Whether this thread is the window thread.
#[must_use]
pub fn is_current() -> bool {
    IS_WINDOW.get()
}

/// Says that work which may block starts here. On the window thread that is a mistake: test
/// and harness builds record `what` for their checks; other builds do nothing.
pub fn note_blocking(what: &'static str) {
    if is_current() {
        record(what);
    }
}

#[cfg(any(test, feature = "ui-harness"))]
fn record(what: &'static str) {
    BLOCKING.with_borrow_mut(|work| work.push(what));
}

#[cfg(not(any(test, feature = "ui-harness")))]
const fn record(_what: &'static str) {}

/// The work recorded on this thread, which is forgotten here. To be called on the window
/// thread.
#[cfg(any(test, feature = "ui-harness"))]
#[must_use]
pub fn take_blocking() -> Vec<&'static str> {
    BLOCKING.take()
}

#[cfg(test)]
mod tests {
    use super::{is_current, mark, note_blocking, take_blocking};
    use std::thread;

    /// Pins: only the marked thread is held to the rule.
    #[test]
    fn blocking_work_is_recorded_only_on_the_window_thread() {
        let window = thread::spawn(|| {
            let before = is_current();
            note_blocking("before the mark");
            mark();
            let after = is_current();
            note_blocking("on the window");
            (before, after, take_blocking(), take_blocking())
        });
        let worker = thread::spawn(|| {
            note_blocking("on a worker");
            (is_current(), take_blocking())
        });
        let (before, after, first, second) = window.join().expect("the window thread ends");
        assert_eq!((before, after), (false, true));
        assert_eq!(first, ["on the window"]);
        assert!(second.is_empty(), "{second:?}");
        let (marked, recorded) = worker.join().expect("the worker ends");
        assert!(!marked);
        assert!(recorded.is_empty(), "{recorded:?}");
    }
}
