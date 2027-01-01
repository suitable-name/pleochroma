//! Counts the writes a degree box commits, so a scenario can assert "exactly once".

use std::sync::atomic::{AtomicUsize, Ordering};

static WRITES: AtomicUsize = AtomicUsize::new(0);
static POSE_WRITES: AtomicUsize = AtomicUsize::new(0);

/// One Stone Pose box commit (not a slider move) reached its Rust callback.
pub(crate) fn note_pose() {
    POSE_WRITES.fetch_add(1, Ordering::AcqRel);
}

/// How many Stone Pose box commits happened since the app started or [`reset`].
#[must_use]
pub fn pose_count() -> usize {
    POSE_WRITES.load(Ordering::Acquire)
}

/// One degree-box commit reached its Rust callback.
pub(crate) fn note() {
    WRITES.fetch_add(1, Ordering::AcqRel);
}

/// How many degree-box writes happened since the app started or [`reset`].
#[must_use]
pub fn count() -> usize {
    WRITES.load(Ordering::Acquire)
}

/// Starts counting from zero.
pub fn reset() {
    WRITES.store(0, Ordering::Release);
    POSE_WRITES.store(0, Ordering::Release);
}
