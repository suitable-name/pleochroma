//! The views submitted to the GPU stream and not answered yet.
//!
//! The count of views in the stream is the size of this map, read under its lock, so it cannot
//! drift from the entries: whoever removes an entry (the router on an outcome, the router's
//! cleanup after a lost device, a producer whose submit failed) is the one side that counts it
//! out, and a second side finds nothing to remove.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

/// Views in the stream, by stream id.
pub(super) struct StreamBook<P> {
    pending: Mutex<HashMap<u64, P>>,
}

impl<P> Default for StreamBook<P> {
    fn default() -> Self {
        Self {
            pending: Mutex::new(HashMap::new()),
        }
    }
}

impl<P> StreamBook<P> {
    fn lock(&self) -> MutexGuard<'_, HashMap<u64, P>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts the view `id` into the stream. Called before it is submitted, so an outcome that
    /// arrives at once finds it.
    pub(super) fn register(&self, id: u64, pending: P) {
        self.lock().insert(id, pending);
    }

    /// Takes the view `id` out of the stream's count: `None` when the other side did already.
    pub(super) fn retire(&self, id: u64) -> Option<P> {
        self.lock().remove(&id)
    }

    /// Takes every view out, in id order (the stream is gone and answers none of them).
    pub(super) fn drain_in_id_order(&self) -> Vec<(u64, P)> {
        let mut left: Vec<(u64, P)> = self.lock().drain().collect();
        left.sort_by_key(|(id, _)| *id);
        left
    }

    /// How many views the stream holds right now.
    pub(super) fn in_stream(&self) -> usize {
        self.lock().len()
    }
}

#[cfg(test)]
mod tests;
