//! Whether a library could be opened for writing, without changing anything in it.

use super::{BUSY_TIMEOUT, Database, LibraryTooNew, WRITER_GENERATION, register_sql_functions};
use anyhow::{Result, bail};
use rusqlite::{Connection, OpenFlags};
use std::time::Duration;
use tracing::debug;

impl Database {
    /// Whether this build could open the library at `path` for writing now. Changes nothing in
    /// it.
    ///
    /// A table is created and taken back: SQLite begins only a read when a file is
    /// write-protected, so `BEGIN IMMEDIATE` alone succeeds there.
    ///
    /// # Errors
    ///
    /// [`LibraryTooNew`] (found with `downcast_ref`) or the reason: no such file, no
    /// permission, held by another program, damaged.
    pub fn check_can_open(path: &str) -> Result<()> {
        check_can_open_within(path, BUSY_TIMEOUT)
    }
}

/// [`Database::check_can_open`] that waits at most `busy` for another writer.
pub(super) fn check_can_open_within(path: &str, busy: Duration) -> Result<()> {
    // Refused before SQLite sees the file: a connection to a write-protected library can leave
    // side files with the same protection, which would outlast it.
    if std::fs::metadata(path)?.permissions().readonly() {
        bail!("The library file is write-protected.");
    }
    refuse_newer_library(path)?;
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(path, flags)?;
    connection.busy_timeout(busy)?;
    // The schema holds indexes that call these functions.
    register_sql_functions(&connection)?;
    let tried = connection
        .execute_batch("BEGIN IMMEDIATE; CREATE TABLE library_open_probe (x); ROLLBACK");
    if tried.is_err() {
        // The first error is the one to report; after a failed `BEGIN` nothing is open.
        if let Err(error) = connection.execute_batch("ROLLBACK") {
            debug!("nothing to take back after the library probe: {error}");
        }
    }
    Ok(tried?)
}

/// Refuses a library of a newer build before a writing connection to it exists.
fn refuse_newer_library(path: &str) -> Result<()> {
    let reader = Database::open_read_only(path)?;
    match Database::stored_writer_generation(&reader.conn)? {
        Some(file_generation) if file_generation > WRITER_GENERATION => Err(LibraryTooNew {
            file_generation,
            own_generation: WRITER_GENERATION,
        }
        .into()),
        _ => Ok(()),
    }
}
