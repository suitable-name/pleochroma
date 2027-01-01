//! The connection step of [`Database::new`](super::Database::new): everything a read-write
//! handle needs before the schema exists.
//!
//! [`prepare`] opens the file, sets the pragmas and the busy timeout, refuses a library of a
//! newer build, switches to WAL and registers the `fold()`, `sort_key()` and `name_key()` SQL
//! functions. Its result, a [`PreparedConnection`], is the only input of the schema and
//! migration step (`Database::initialize`), so no statement of the schema or of a migration
//! can run on a connection that lacks the functions: the order is enforced by the types.

use super::{BUSY_TIMEOUT, Database, LibraryTooNew, WRITER_GENERATION, search};
use anyhow::{Context, Result};
use rusqlite::{Connection, TransactionBehavior};
use tracing::{debug, warn};

/// What [`prepare`] did about the journal mode of the connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Journal {
    /// The database lives in memory: no WAL was attempted.
    InMemory,
    /// WAL is on, and `synchronous` is `NORMAL`.
    Wal,
    /// WAL could not be had; SQLite's own journal mode and `synchronous` stay.
    Rollback,
}

/// A connection that has been opened, configured and given its SQL functions, and has not
/// seen the schema or a migration yet.
#[derive(Debug)]
pub(super) struct PreparedConnection {
    conn: Connection,
    journal: Journal,
}

impl PreparedConnection {
    /// The connection, for the schema and migration step.
    pub(super) fn into_connection(self) -> Connection {
        self.conn
    }

    /// The connection, to look at what the step set up.
    #[cfg(test)]
    pub(super) const fn connection(&self) -> &Connection {
        &self.conn
    }

    /// What the step did about the journal mode.
    pub(super) const fn journal(&self) -> Journal {
        self.journal
    }
}

/// Whether `path` names a database SQLite keeps in memory, for which `journal_mode=WAL` is
/// meaningless (SQLite always reports `journal_mode` back as `memory` there and refuses to
/// change it).
///
/// It is exactly the set SQLite itself treats so: `:memory:`, an empty name, and a `file:` URI
/// whose path part is `:memory:` or empty or whose query has `mode=memory`. (Opening a `file:`
/// URI works because rusqlite's default open flags include `SQLITE_OPEN_URI`.) Any other name
/// is a file, also one with `memory` in a folder name.
pub(super) fn is_memory_db(path: &str) -> bool {
    if path.is_empty() || path == ":memory:" {
        return true;
    }
    let Some(rest) = path.strip_prefix("file:") else {
        return false;
    };
    let rest = rest.split_once('#').map_or(rest, |(before, _)| before);
    let (target, query) = rest.split_once('?').unwrap_or((rest, ""));
    target.is_empty()
        || target == ":memory:"
        || query.split('&').any(|option| option == "mode=memory")
}

/// Enables WAL journal mode and, only when WAL was actually obtained,
/// `synchronous=NORMAL` on `conn`, opened at `path`. Never fails [`prepare`] on its
/// own -- a WAL attempt can fail for reasons outside this database's control (a network
/// filesystem SQLite's WAL doesn't support, a read-only parent directory that can't hold
/// the new `-wal`/`-shm` files), and falling back to SQLite's default rollback-journal
/// mode is a safe, correct degradation, just a slower one under concurrent access. A
/// missing WAL is logged at warn, and `synchronous` is then left at SQLite's default
/// (`FULL`): `NORMAL` is only crash-safe under WAL.
fn enable_wal(conn: &Connection, path: &str) -> Journal {
    match conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get::<_, String>(0)) {
        Ok(mode) if mode.eq_ignore_ascii_case("wal") => {
            debug!("{path}: journal_mode=WAL enabled");
        }
        Ok(mode) => {
            warn!(
                "{path}: requested journal_mode=WAL but SQLite reports {mode:?} -- continuing with it \
                 and leaving synchronous at its default (common cause: the database file lives on a \
                 filesystem WAL doesn't support, e.g. a network share)"
            );
            return Journal::Rollback;
        }
        Err(e) => {
            warn!(
                "{path}: failed to set journal_mode=WAL ({e}); continuing with the existing journal \
                 mode and leaving synchronous at its default"
            );
            return Journal::Rollback;
        }
    }

    // Safe under WAL specifically (the early returns above guarantee it): a commit is
    // still durable across an application crash (the WAL frame is on disk before
    // `COMMIT` returns), and only an OS crash or power loss between that commit and its
    // later checkpoint could lose it -- an acceptable trade here, not a system of
    // record. Best-effort: leaving `synchronous` at its previous value if this fails
    // costs nothing this database relies on.
    if let Err(e) = conn.pragma_update(None, "synchronous", "NORMAL") {
        debug!(
            "{path}: failed to set synchronous=NORMAL ({e}); continuing with the existing setting"
        );
    }
    Journal::Wal
}

/// Opens `path` read-write and prepares the connection for the schema step.
///
/// # Errors
///
/// Returns an error if the file cannot be opened, if enabling the `foreign_keys` pragma or
/// setting the busy timeout fails, if the library was written by a newer build
/// ([`LibraryTooNew`], found with `downcast_ref`), or if registering the SQL functions fails.
pub(super) fn prepare(path: &str) -> Result<PreparedConnection> {
    let mut conn =
        Connection::open(path).with_context(|| format!("Failed to open database at {path}"))?;
    // Every transaction this handle starts takes the write lock at once, so one that reads
    // before it writes waits for the busy timeout instead of failing at its first write.
    conn.set_transaction_behavior(TransactionBehavior::Immediate);

    // Enforce foreign keys: the `ON DELETE CASCADE` clauses depend on it.
    conn.execute("PRAGMA foreign_keys = ON;", [])
        .context("Failed to enable foreign keys")?;

    // Set before the generation check and the WAL switch below: both issue statements on
    // this connection that can hit SQLITE_BUSY while another process holds the write lock.
    // Retry a locked statement for up to `BUSY_TIMEOUT` instead of failing at once.
    conn.busy_timeout(BUSY_TIMEOUT)
        .context("Failed to set busy timeout")?;

    // Before the WAL switch and before any schema statement: a library from a newer build
    // is left exactly as it is, not even converted to WAL.
    if let Some(file_generation) = Database::stored_writer_generation(&conn)?
        && file_generation > WRITER_GENERATION
    {
        return Err(anyhow::Error::new(LibraryTooNew {
            file_generation,
            own_generation: WRITER_GENERATION,
        }));
    }

    // WAL lets this connection's writes proceed without blocking readers, including
    // readers in other processes, which the rollback journal's every-writer-blocks-
    // every-reader behavior would not allow. A database in memory has no journal to change,
    // so it is skipped.
    let journal = if is_memory_db(path) {
        debug!("journal_mode=WAL skipped: {path} is an in-memory database");
        Journal::InMemory
    } else {
        enable_wal(&conn, path)
    };

    // Before the schema and the migrations, so a migration (or an index of the schema) may
    // use `fold()`, `sort_key()` or `name_key()` like every other statement of this handle.
    search::register_sql_functions(&conn).context("Failed to register the SQL functions")?;
    Ok(PreparedConnection { conn, journal })
}
