//! The one place the library UI opens its own read-only database connection.
//!
//! Every library read off the shared `Mutex<Database>` goes through [`with_read_db`]. The
//! shared handle is held by writers and long workers, such as a
//! preview batch or a whole-catalogue refresh, so a read queued behind them would freeze
//! the UI thread for that whole hold. WAL lets the read-only connection run alongside them.
//!
//! The function is for code on a worker thread. A callback of a window reads nothing itself:
//! it asks the vault desk (`gui::vault_desk`).

use pleochroma_vault::db::sqlite::Database;
use std::sync::{Arc, Mutex};

/// Runs `read` against the catalogue through a read-only connection.
///
/// That connection is to [`crate::gui::reader_path`], the file the open handle reports
/// (`Database::path`), or the shared handle when no second connection is possible (the
/// `:memory:` fallback library, which has no path; see
/// [`Database::with_read_connection_for`]). Unit tests always take the shared handle.
pub(in crate::gui::library) fn with_read_db<T>(
    db: &Arc<Mutex<Database>>,
    read: impl FnOnce(&Database) -> T,
) -> T {
    crate::gui::window_thread::note_blocking("a library read");
    Database::with_read_connection_for(crate::gui::reader_path().as_deref(), db, read)
}
