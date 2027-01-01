//! The question every CPU loop of an export asks between two pieces of work: is it cancelled?
//! And what stops the lanes of one render before its budget is traced.

use std::sync::atomic::{AtomicBool, Ordering};

/// Why the lanes of one render stop before the budget is traced.
#[derive(Clone, Copy)]
pub(in crate::bridge::export_thread) struct LaneStop<'a> {
    /// The user's Cancel (or the end of a local share nobody needs).
    pub(in crate::bridge::export_thread) cancel: &'a AtomicBool,
    /// Raised by a lane that failed the render, so that the other one stops too.
    pub(in crate::bridge::export_thread) abandoned: &'a AtomicBool,
}

impl LaneStop<'_> {
    /// Whether the user's Cancel is raised.
    #[must_use]
    pub(in crate::bridge::export_thread) fn cancelled(self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Whether either flag is raised.
    #[must_use]
    pub(in crate::bridge::export_thread) fn raised(self) -> bool {
        self.cancelled() || self.abandoned.load(Ordering::Relaxed)
    }

    /// Stops the other lane of a render that has failed.
    pub(in crate::bridge::export_thread) fn abandon(self) {
        self.abandoned.store(true, Ordering::Relaxed);
    }
}

/// Raises [`LaneStop::abandon`] when the thread that holds it panics.
pub(in crate::bridge::export_thread) struct StopOnPanic<'a>(
    pub(in crate::bridge::export_thread) LaneStop<'a>,
);

impl Drop for StopOnPanic<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.abandon();
        }
    }
}

/// Reads the cancel flag for the CPU loops of one export. In test builds it also runs a hook,
/// so a test can raise the flag at a known question and count the questions.
#[derive(Default)]
pub(in crate::bridge::export_thread) struct PollHook {
    /// Runs before each read of the cancel flag.
    #[cfg(test)]
    pub(in crate::bridge::export_thread) hook: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl PollHook {
    /// Whether `cancel` is raised.
    pub(in crate::bridge::export_thread) fn stop(polls: &Self, cancel: &AtomicBool) -> bool {
        #[cfg(test)]
        if let Some(hook) = polls.hook.get() {
            hook();
        }
        #[cfg(not(test))]
        let _ = polls;
        cancel.load(Ordering::Relaxed)
    }
}
