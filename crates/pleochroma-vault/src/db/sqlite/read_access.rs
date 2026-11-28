//! Read access that does not queue behind the application's shared writer handle.
//!
//! The GUI keeps one `Mutex<Database>` for every write. Reads that went through the same
//! mutex waited behind whatever long operation a worker held it for (a preview batch
//! saving PNGs, a whole-catalogue refresh), so a row click or a slider tick could stall
//! for that whole hold. WAL lets an independent read-only connection read alongside the
//! writer; this module is the one place that opens such a connection and falls back to
//! the shared handle when it cannot.

use super::Database;
use std::sync::{Mutex, PoisonError};
use tracing::warn;

impl Database {
    /// Runs `read` against a fresh read-only connection to the file the shared handle
    /// `shared` has open (`read_path`, taken from [`Database::path`]), or against `shared`
    /// itself when no second connection is possible.
    ///
    /// `read_path` is what the handle opened, not a path the application kept on the side:
    /// the two can disagree (an application that falls back to an in-memory database after
    /// its file failed to open still remembers the file's path), and a read from the file then
    /// shows rows that the handle's writes never reach. The caller takes the path once, when it
    /// has the handle (`db.lock().path()`), and passes it on every call, so the read never
    /// takes the lock for it.
    ///
    /// Opening is cheap (no schema work, see [`Database::open_read_only`]); the gain is
    /// that `read` never takes the shared
    /// lock, so it neither waits for a worker holding it nor makes the UI thread wait
    /// for this read. The fallback exists for the in-memory database (`read_path` is `None`:
    /// it only lives inside the already-open handle) and for a file that cannot be opened
    /// read-only; both keep working through the shared lock, a poisoned one included.
    ///
    /// Reads only: a write issued from `read` would fail on the read-only connection
    /// and silently succeed on the fallback, so keep writes on the shared handle.
    pub fn with_read_connection_for<T>(
        read_path: Option<&str>,
        shared: &Mutex<Self>,
        read: impl FnOnce(&Self) -> T,
    ) -> T {
        if let Some(path) = read_path {
            match Self::open_read_only(path) {
                Ok(read_db) => return read(&read_db),
                Err(e) => warn!(
                    "could not open a dedicated read-only connection to {path:?} ({e}); \
                     reading through the shared database lock instead"
                ),
            }
        }
        let guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
        read(&guard)
    }
}
