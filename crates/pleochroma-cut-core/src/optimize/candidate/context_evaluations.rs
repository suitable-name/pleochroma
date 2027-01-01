//! How many times this thread has called [`super::evaluate_in_context`], for the tests that
//! count the evaluations one decision of a sweep spends.

use std::cell::Cell;

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn bump() {
    CALLS.with(|calls| calls.set(calls.get() + 1));
}

/// The calls so far on this thread.
pub(in crate::optimize) fn count() -> usize {
    CALLS.with(Cell::get)
}
