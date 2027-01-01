use super::HistoryDesignId;
use std::sync::{Arc, Mutex, PoisonError};

/// A shared view of the current design identity, including document replacements.
#[derive(Clone, Debug)]
pub struct DesignWatch(Arc<Mutex<HistoryDesignId>>);

impl DesignWatch {
    pub(super) fn new(design: HistoryDesignId) -> Self {
        Self(Arc::new(Mutex::new(design)))
    }

    /// The design this session holds when read.
    #[must_use]
    pub fn now(&self) -> HistoryDesignId {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(super) fn replace(&self, design: HistoryDesignId) -> HistoryDesignId {
        let mut current = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut *current, design)
    }
}
