//! The SQLite library as the staleness check reads it.
//!
//! [`DatabaseLibrary`] wraps the shared database handle and implements [`LibraryView`]:
//! every method is one query that locks the database for its own call, so a long check never
//! holds the library.

use pleochroma_cut_core::rough_plan::saved::staleness::LibraryView;
use pleochroma_vault::{db::sqlite::Database, model::solid_extents::StoredSolidExtents};
use std::{
    collections::BTreeMap,
    sync::{Mutex, PoisonError},
};
use tracing::warn;

/// The shared database handle, read one query at a time.
pub(super) struct DatabaseLibrary<'a>(pub(super) &'a Mutex<Database>);

impl LibraryView for DatabaseLibrary<'_> {
    fn titles_of(&self, ids: &[i64]) -> Result<BTreeMap<i64, String>, String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry_titles_for(ids)
            .map_err(|e| format!("{e:#}"))
    }

    fn extents_of(&self, ids: &[i64]) -> Result<BTreeMap<i64, StoredSolidExtents>, String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .solid_extents_for(ids)
            .map_err(|e| format!("{e:#}"))
    }

    fn ids_titled(&self, titles: &[String]) -> Result<BTreeMap<String, Vec<i64>>, String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry_ids_titled(titles)
            .map_err(|e| format!("{e:#}"))
    }

    fn stamp(&self) -> Option<u32> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .library_stamp()
            .inspect_err(|e| warn!("Rough planner: could not read the library stamp: {e:#}"))
            .ok()
    }
}
