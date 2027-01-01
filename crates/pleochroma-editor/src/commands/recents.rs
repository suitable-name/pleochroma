//! The commands used most recently in this session.
//!
//! Kept in memory only: the list lives as long as the window and is not saved. The palette
//! lists these first when the search box is empty.

use super::search::RECENT_LIMIT;

/// Most recently used command ids, newest first, without repeats.
#[derive(Debug, Default)]
pub struct Recents {
    ids: Vec<&'static str>,
}

impl Recents {
    /// Records that `id` was just used: it moves to the front, and the oldest entry falls
    /// off once [`RECENT_LIMIT`] is reached.
    pub fn record(&mut self, id: &'static str) {
        self.ids.retain(|existing| *existing != id);
        self.ids.insert(0, id);
        self.ids.truncate(RECENT_LIMIT);
    }

    /// The remembered ids, newest first.
    #[must_use]
    pub fn ids(&self) -> &[&'static str] {
        &self.ids
    }
}

#[cfg(test)]
mod tests;
