//! The run-once marker of a one-time data repair: `library_repairs`.
//!
//! A repair that has to read the stored design files (the gear-twin facets, the stored design
//! files) must not do so on every open. It is recorded here by name, in the same transaction as
//! its work, and every later open returns before it takes the write lock or reads a file. A
//! library with nothing to repair (a fresh one) gets the marker too.
//!
//! An additive table: an older build ignores it.

use super::Database;
use anyhow::{Context, Result};
use rusqlite::Connection;

/// `library_repairs`' `CREATE TABLE IF NOT EXISTS` text.
const LIBRARY_REPAIRS_TABLE_SQL: &str =
    "CREATE TABLE IF NOT EXISTS library_repairs (name TEXT PRIMARY KEY)";

impl Database {
    /// Whether the repair `name` is recorded on `conn`; `false` when the table does not exist
    /// yet.
    ///
    /// # Errors
    ///
    /// Returns an error if a query fails.
    pub(super) fn repair_done(conn: &Connection, name: &str) -> Result<bool> {
        if !Self::table_exists(conn, "library_repairs")? {
            return Ok(false);
        }
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM library_repairs WHERE name = ?1)",
            [name],
            |row| row.get(0),
        )
        .with_context(|| format!("Failed to look for the repair '{name}'"))
    }

    /// Records the repair `name` on `conn` (a connection or the transaction of its work),
    /// creating the table when needed.
    ///
    /// # Errors
    ///
    /// Returns an error if the table cannot be created or the row cannot be written.
    pub(super) fn mark_repair_done(conn: &Connection, name: &str) -> Result<()> {
        conn.execute_batch(LIBRARY_REPAIRS_TABLE_SQL)
            .context("Failed to create the library_repairs table")?;
        conn.execute(
            "INSERT OR IGNORE INTO library_repairs (name) VALUES (?1)",
            [name],
        )
        .with_context(|| format!("Failed to record the repair '{name}'"))?;
        Ok(())
    }
}
