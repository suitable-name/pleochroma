//! Read access that does not queue behind the application's shared writer handle.
//!
//! The GUI keeps one `Mutex<Database>` for every write. Reads that went through the same
//! mutex waited behind whatever long operation a worker held it for (a preview batch
//! saving PNGs, a whole-catalogue refresh), so a row click or a slider tick could stall
//! for that whole hold. WAL lets an independent read-only connection read alongside the
//! writer; this module is the one place that opens such a connection and falls back to
//! the shared handle when it cannot.
//!
//! Its users are worker threads. A callback of a window calls none of it: the application's
//! vault desk reads for the callback and hands the answer back.

use super::Database;
use anyhow::{Context, Result};
use rusqlite::{Transaction, TransactionBehavior};
use std::sync::{Mutex, PoisonError};
use tracing::warn;

/// Stops the statement that runs on one connection, from any thread. That statement then fails; when none runs,
/// nothing happens.
pub struct QueryStop(rusqlite::InterruptHandle);

impl QueryStop {
    /// Stops the statement that runs now.
    pub fn stop(&self) {
        self.0.interrupt();
    }
}

impl Database {
    /// The stop of the statement that runs on this connection.
    ///
    /// Use it for a connection of your own, or only while you hold the shared one: a stop hits whatever
    /// statement runs.
    #[must_use]
    pub fn query_stop(&self) -> QueryStop {
        QueryStop(self.conn.get_interrupt_handle())
    }

    /// Runs `read` inside one deferred read transaction.
    ///
    /// Every query of `read` then sees the same committed state of the library: a write that
    /// lands between two of them is seen by none. The transaction ends (with nothing to commit)
    /// when `read` returns or panics. A caller that is already inside a transaction reads inside
    /// that one. `read` must not write and must not start a transaction of its own.
    ///
    /// # Errors
    ///
    /// Returns an error if the transaction cannot be started.
    pub fn in_read_snapshot<T>(&self, read: impl FnOnce(&Self) -> T) -> Result<T> {
        if !self.conn.is_autocommit() {
            return Ok(read(self));
        }
        let transaction = Transaction::new_unchecked(&self.conn, TransactionBehavior::Deferred)
            .context("Failed to start the read transaction")?;
        let value = read(self);
        // Dropping rolls back, which ends the snapshot.
        drop(transaction);
        Ok(value)
    }

    /// [`Self::in_read_snapshot`] for a caller that also reads rows with SQL of its own: `read` gets the
    /// connection of the same snapshot beside the library. It must not write.
    ///
    /// # Errors
    ///
    /// Returns an error if the transaction cannot be started.
    pub fn in_read_snapshot_with<T>(
        &self,
        read: impl FnOnce(&Self, &rusqlite::Connection) -> T,
    ) -> Result<T> {
        self.in_read_snapshot(|db| read(db, &db.conn))
    }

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

#[cfg(test)]
mod tests {
    use crate::{
        db::sqlite::{Database, tests::fixtures::temp_db_path},
        local::LOCAL_SOURCE_ID,
        model::entry::FacetingDiagramEntry,
    };

    const TITLE_SQL: &str = "SELECT title FROM diagram_entries WHERE id = ?1";

    fn title_of(db: &Database, id: i64) -> String {
        db.get_diagram_full_meta(id)
            .expect("reads")
            .expect("the design is there")
            .title
    }

    #[test]
    fn a_stop_ends_the_running_statement_and_no_other() {
        use rusqlite::functions::FunctionFlags;
        use std::sync::mpsc::{channel, sync_channel};

        const ENDLESS: &str = "WITH RECURSIVE n(x) AS (SELECT gate() UNION ALL SELECT gate() FROM n) \
                               SELECT count(*) FROM n";
        let db = Database::new(Some(":memory:")).expect("a library");
        let (row_sender, rows) = sync_channel::<()>(0);
        db.conn
            .create_scalar_function("gate", 0, FunctionFlags::SQLITE_UTF8, move |_| {
                // Fails only when the test has ended.
                let _ = row_sender.send(());
                Ok(1_i64)
            })
            .expect("the function is made");
        let (stop_sender, stops) = channel();
        let query = std::thread::spawn(move || {
            stop_sender.send(db.query_stop()).expect("the test waits");
            let counted = db
                .conn
                .query_row(ENDLESS, [], |row| row.get::<_, i64>(0));
            drop(db);
            counted
        });
        let stop = stops.recv().expect("the stop arrives");
        rows.recv().expect("a first row");
        rows.recv().expect("a second row");
        stop.stop();
        while rows.recv().is_ok() {}
        let error = query
            .join()
            .expect("the thread ends")
            .expect_err("the statement was stopped");
        assert_eq!(
            error.sqlite_error_code(),
            Some(rusqlite::ErrorCode::OperationInterrupted)
        );

        let other = Database::new(Some(":memory:")).expect("another library");
        other.query_stop().stop();
        let entry = FacetingDiagramEntry {
            title: "Afterwards".to_owned(),
            url: "local://afterwards.asc".to_owned(),
            design_id: String::new(),
        };
        other
            .save_diagram_entry(&entry, LOCAL_SOURCE_ID)
            .expect("a stop with nothing running does nothing");
    }

    #[test]
    fn the_design_and_its_row_are_of_one_moment() {
        let file = temp_db_path("snapshot_with");
        let path = file.to_str().expect("UTF-8 path");
        let writer = Database::new(Some(path)).expect("the library opens");
        let entry = FacetingDiagramEntry {
            title: "Before".to_owned(),
            url: "local://before.asc".to_owned(),
            design_id: String::new(),
        };
        let id = writer
            .save_diagram_entry(&entry, LOCAL_SOURCE_ID)
            .expect("saves");
        let reader = Database::open_read_only(path).expect("opens read-only");
        let read_row = |conn: &rusqlite::Connection| -> String {
            conn.query_row(TITLE_SQL, [id], |row| row.get(0))
                .expect("the row is read")
        };

        let inside = reader
            .in_read_snapshot_with(|db, conn| {
                let first = title_of(db, id);
                writer.rename_diagram_entry(id, "After").expect("renames");
                [first, read_row(conn), title_of(db, id)]
            })
            .expect("the snapshot starts");
        assert_eq!(inside, ["Before", "Before", "Before"]);

        let outside = reader
            .in_read_snapshot_with(|_, conn| read_row(conn))
            .expect("the snapshot starts");
        assert_eq!(outside, "After");

        let nested = reader
            .in_read_snapshot(|db| db.in_read_snapshot_with(|_, conn| read_row(conn)))
            .expect("the snapshot starts")
            .expect("the inner call reads inside it");
        assert_eq!(nested, "After");
    }
}
