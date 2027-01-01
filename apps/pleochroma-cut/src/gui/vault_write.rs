//! A checked connection for app writes that span multiple vault operations.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use crate::gui::window_thread;
use anyhow::{Context, Result, bail};
use pleochroma_vault::db::sqlite::{BUSY_TIMEOUT, Database, WRITER_GENERATION};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior};
#[cfg(windows)]
use same_file::Handle;

/// How long a statement of the writer waits for another writer: the window thread never does.
const fn patience(on_window_thread: bool) -> Duration {
    if on_window_thread {
        Duration::ZERO
    } else {
        BUSY_TIMEOUT
    }
}

/// The library is not the one the data was read from: another file, another stamp or a file
/// replaced at the same path. Other failures of the writer are plain errors.
#[derive(Debug)]
pub(super) struct VaultChanged(&'static str);

impl std::fmt::Display for VaultChanged {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.0)
    }
}

impl std::error::Error for VaultChanged {}

const CHANGED_VAULT: &str = "The library changed. Restart the program and try again";

/// Binds a write connection to the vault that supplied the data for an edit.
///
/// On a worker it waits up to `BUSY_TIMEOUT` for another program that writes the library; on
/// the window thread it is refused at once.
pub(super) struct VaultWriter {
    connection: Connection,
    identity: Arc<VaultIdentity>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct VaultIdentity {
    path: PathBuf,
    file: FileIdentity,
    stamp: u32,
}

impl VaultIdentity {
    /// Which library `db` is: its file and its stamp, without a connection to write it.
    ///
    /// The first call on a library writes its stamp, so `db` is the shared handle and the call
    /// stands outside any read transaction.
    pub(super) fn of(db: &Database) -> Result<Arc<Self>> {
        let path = source_path(db)?;
        let file = file_identity(&path)?;
        let stamp = db.library_stamp()?;
        Ok(Arc::new(Self { path, file, stamp }))
    }
}

impl VaultWriter {
    /// Capture this before presenting a decision that may later authorize a write.
    pub(super) fn bind(db: &Database) -> Result<Self> {
        let identity = VaultIdentity::of(db)?;
        let connection =
            Connection::open_with_flags(&identity.path, OpenFlags::SQLITE_OPEN_READ_WRITE)
                .context("The library could not be opened for editing")?;
        connection.busy_timeout(patience(window_thread::is_current()))?;
        connection.execute_batch("PRAGMA foreign_keys = ON;")?;
        check_identity(&identity.file, &identity.path)?;
        check_vault(&connection, identity.stamp)?;
        Ok(Self {
            connection,
            identity,
        })
    }

    pub(super) fn identity(&self) -> Arc<VaultIdentity> {
        Arc::clone(&self.identity)
    }

    /// Read one consistent revision with the original vault mutex held.
    pub(super) fn read<T>(
        &self,
        db: &Database,
        read: impl FnOnce(&Connection) -> Result<T>,
    ) -> Result<T> {
        self.connection
            .busy_timeout(patience(window_thread::is_current()))?;
        let VaultIdentity { path, file, stamp } = self.identity.as_ref();
        if source_path(db)? != *path || db.library_stamp()? != *stamp {
            bail!(VaultChanged(CHANGED_VAULT));
        }
        check_identity(file, path)?;
        let tx = self.connection.unchecked_transaction()?;
        check_identity(file, path)?;
        check_vault(&tx, *stamp)?;
        let outcome = read(&tx)?;
        check_identity(file, path)?;
        tx.commit()?;
        Ok(outcome)
    }

    /// The caller holds the original vault mutex. Check feature-specific schemas and all
    /// expected revisions inside `edit` before changing any rows.
    pub(super) fn write<T>(
        &mut self,
        db: &Database,
        edit: impl FnOnce(&Transaction<'_>) -> Result<T>,
    ) -> Result<T> {
        self.connection
            .busy_timeout(patience(window_thread::is_current()))?;
        let VaultIdentity { path, file, stamp } = self.identity.as_ref();
        if source_path(db)? != *path || db.library_stamp()? != *stamp {
            bail!(VaultChanged(CHANGED_VAULT));
        }
        check_identity(file, path)?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .context("The library could not be locked for editing")?;
        check_identity(file, path)?;
        check_vault(&tx, *stamp)?;
        let outcome = edit(&tx)?;
        check_identity(file, path)?;
        tx.commit()
            .context("The library edit could not be committed")?;
        Ok(outcome)
    }
}

fn source_path(db: &Database) -> Result<PathBuf> {
    let path = db.path().context(
        "The library is a temporary one that is not stored in a file, so it cannot be edited",
    )?;
    std::fs::canonicalize(path).context("The library file could not be located")
}

#[cfg(unix)]
type FileIdentity = (u64, u64);
#[cfg(windows)]
type FileIdentity = Handle;
#[cfg(not(any(unix, windows)))]
type FileIdentity = std::time::SystemTime;

#[cfg(unix)]
fn file_identity(path: &Path) -> Result<FileIdentity> {
    use std::os::unix::fs::MetadataExt;

    // Closing an unrelated file descriptor on the SQLite inode can release its POSIX locks.
    let metadata = std::fs::metadata(path).context("The library file could not be identified")?;
    if !metadata.is_file() {
        bail!("The library is no longer a file");
    }
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
fn file_identity(path: &Path) -> Result<FileIdentity> {
    Handle::from_path(path).context("The library file could not be identified")
}

#[cfg(not(any(unix, windows)))]
fn file_identity(path: &Path) -> Result<FileIdentity> {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.created())
        .context("The library file could not be identified")
}

fn check_identity(file: &FileIdentity, path: &Path) -> Result<()> {
    if *file != file_identity(path)? {
        bail!(VaultChanged(
            "The library file was replaced. Restart the program and try again"
        ));
    }
    Ok(())
}

fn check_vault(connection: &Connection, expected_stamp: u32) -> Result<()> {
    let stamp: u32 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if stamp != expected_stamp {
        bail!(VaultChanged(CHANGED_VAULT));
    }
    let generation: Option<i64> = connection
        .query_row(
            "SELECT min_generation FROM library_writer WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .context("The library writer version could not be checked")?;
    if generation != Some(WRITER_GENERATION) {
        bail!("This version of the program cannot edit this library format");
    }
    Ok(())
}

/// Verify the expected vault table and refuse third-party triggers on it.
pub(super) fn check_table(connection: &Connection, table: &str, expected_sql: &str) -> Result<()> {
    let definition: String = connection
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = ?1",
            [table],
            |row| row.get(0),
        )
        .with_context(|| format!("The library table {table} could not be checked"))?;
    let has_triggers: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema
         WHERE type = 'trigger' AND tbl_name = ?1)",
        [table],
        |row| row.get(0),
    )?;
    let normalize = |sql: &str| {
        sql.trim()
            .trim_end_matches(';')
            .split_whitespace()
            .collect::<String>()
            .to_ascii_lowercase()
            .replacen("createtableifnotexists", "createtable", 1)
    };
    if has_triggers || normalize(&definition) != normalize(expected_sql) {
        bail!("This version of the program cannot edit the library table {table}");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
