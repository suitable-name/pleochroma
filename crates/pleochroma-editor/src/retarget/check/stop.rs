//! The stop flag of one [`super::run_check`] call.

use std::cell::Cell;

/// A stop flag that stays set once any reader has seen `true`.
///
/// The check reads its caller's flag between its steps and inside every solve, and a caller's
/// flag can turn `false` again (a pause that ends). Once one read sees `true` the check is
/// abandoned, so every later read must agree with the reader that saw the stop: otherwise a
/// solve that came back cancelled would be handed back as a result or a reason. The caller's
/// closure is read only until it returns `true` once. It lives on the worker thread; the
/// closure is `&dyn Fn`, not `Sync`.
pub(super) struct LatchedStop<'a> {
    inner: &'a dyn Fn() -> bool,
    seen: Cell<bool>,
}

impl<'a> LatchedStop<'a> {
    /// A latch around `inner`.
    pub(super) fn new(inner: &'a dyn Fn() -> bool) -> Self {
        Self {
            inner,
            seen: Cell::new(false),
        }
    }

    /// `true` once `inner` has returned `true` on any read, `false` before.
    pub(super) fn stopped(&self) -> bool {
        if self.seen.get() {
            return true;
        }
        let stopped = (self.inner)();
        if stopped {
            self.seen.set(true);
        }
        stopped
    }
}
