//! Storage for `saved_rough_plans` -- persisted user rough planner sessions and layouts.
//!
//! See `Database::migrate_saved_rough_plans_table`'s doc comment (in `super::migrations`)
//! for why this table exists without foreign keys to designs (a saved plan must survive a
//! design's deletion and report it), and `crate::model::saved_rough_plan` for the models.
//!
//! The second `impl` block holds the library lookups a saved plan's staleness check needs
//! (design titles by id, designs by title, the library's identity stamp). They read the
//! catalogue without its `ignored` filter.

use super::{
    Database,
    preview_axis::tolerate_missing_table,
    solid_extents::{ids_json, texts_json},
};
use crate::model::saved_rough_plan::{SavedRoughPlan, SavedRoughPlanMeta};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{BTreeMap, BTreeSet};

/// The side tables keyed by `plan_id` that belong to a saved plan (the rough color, its cached
/// photos and the stone choices); none has a foreign key to `saved_rough_plans`.
const PLAN_CHILD_TABLES: [&str; 4] = [
    "rough_colour",
    "rough_colour_photo",
    "stone_pose_choice",
    "best_color_plan",
];

/// Every character `char::is_whitespace` accepts, as the character set SQL's `trim(x, set)`
/// strips, so a title is trimmed the same way in the query and in Rust.
const WHITESPACE: &str = "\u{9}\u{a}\u{b}\u{c}\u{d}\u{20}\u{85}\u{a0}\u{1680}\u{2000}\u{2001}\
     \u{2002}\u{2003}\u{2004}\u{2005}\u{2006}\u{2007}\u{2008}\u{2009}\u{200a}\u{2028}\u{2029}\
     \u{202f}\u{205f}\u{3000}";

/// Stamps are drawn from `1..=STAMP_RANGE`, which fits SQLite's signed 32-bit
/// `user_version` and never reads as "no stamp" (0).
const STAMP_RANGE: u64 = 0x7FFF_FFFE;

/// The metadata columns of a list or get query, in the order [`meta_of`] reads them.
const META_COLUMNS: &str = "plan_id, name, created_at, updated_at, summary";

/// Reads [`META_COLUMNS`] from `row`.
fn meta_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<SavedRoughPlanMeta> {
    Ok(SavedRoughPlanMeta {
        plan_id: row.get(0)?,
        name: row.get(1)?,
        created_at: row.get(2)?,
        updated_at: row.get(3)?,
        summary: row.get(4)?,
    })
}

impl Database {
    /// Lists metadata for all saved rough plans, ordered newest-first by creation:
    /// `created_at DESC, plan_id DESC` (the date a list shows, so a rename does not move
    /// a plan).
    ///
    /// Excludes the payload text for speed when populating plan pickers and lists.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing the statement or reading rows fails.
    pub fn list_saved_rough_plans(&self) -> Result<Vec<SavedRoughPlanMeta>> {
        tolerate_missing_table(
            self.conn
                .prepare_cached(&format!(
                    "SELECT {META_COLUMNS}
                     FROM saved_rough_plans
                     ORDER BY created_at DESC, plan_id DESC"
                ))
                .and_then(|mut stmt| {
                    stmt.query_map([], meta_of)?
                        .collect::<rusqlite::Result<Vec<_>>>()
                }),
            Vec::new(),
        )
        .context("Failed to read saved rough plan metadata rows")
    }

    /// Fetches a full saved rough plan by its ID, including its serialized payload.
    /// Returns `None` if no plan with `id` exists.
    ///
    /// # Errors
    ///
    /// Returns an error if querying fails or if the stored `payload_version` cannot be
    /// converted to `u32`.
    pub fn get_saved_rough_plan(&self, id: i64) -> Result<Option<SavedRoughPlan>> {
        tolerate_missing_table(
            self.conn
                .prepare_cached(&format!(
                    "SELECT {META_COLUMNS}, payload_version, payload
                     FROM saved_rough_plans
                     WHERE plan_id = ?1"
                ))
                .and_then(|mut stmt| {
                    stmt.query_row(params![id], |row| {
                        Ok(SavedRoughPlan {
                            meta: meta_of(row)?,
                            payload_version: row.get(5)?,
                            payload: row.get(6)?,
                        })
                    })
                    .optional()
                }),
            None,
        )
        .with_context(|| format!("Failed to get saved rough plan for plan_id: {id}"))
    }

    /// Saves a new rough plan, returning the newly allocated `plan_id`.
    ///
    /// Both `created_at` and `updated_at` are initialized to `now` (Unix seconds).
    /// `summary` is the plan's one-line list description, stored so a list never reads
    /// the payload.
    ///
    /// The name is not checked: a second plan with the same name is stored as one more plan.
    /// A caller who wants one plan per name looks first, as the desktop's import does.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `INSERT` fails.
    pub fn save_rough_plan(
        &self,
        name: &str,
        payload_version: u32,
        payload: &str,
        summary: &str,
        now: i64,
    ) -> Result<i64> {
        self.conn
            .execute(
                "INSERT INTO saved_rough_plans (
                     name, created_at, updated_at, payload_version, summary, payload
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![name, now, now, i64::from(payload_version), summary, payload],
            )
            .with_context(|| format!("Failed to insert saved rough plan '{name}'"))?;
        let id = self.conn.last_insert_rowid();
        Ok(id)
    }

    /// The ids of the saved plans called exactly `name` (the list shows names verbatim,
    /// so "Plan" and "plan" are two names), ascending.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    pub fn saved_rough_plan_ids_named(&self, name: &str) -> Result<Vec<i64>> {
        tolerate_missing_table(
            self.conn
                .prepare_cached(
                    "SELECT plan_id FROM saved_rough_plans WHERE name = ?1 ORDER BY plan_id",
                )
                .and_then(|mut stmt| {
                    stmt.query_map(params![name], |row| row.get::<_, i64>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()
                }),
            Vec::new(),
        )
        .with_context(|| format!("Failed to read the plans named '{name}'"))
    }

    /// Stores the list description of plan `id` without touching its other columns
    /// (`updated_at` included). Returns how many rows changed: 0 when the plan no longer
    /// exists.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `UPDATE` fails.
    pub fn set_saved_rough_plan_summary(&self, id: i64, summary: &str) -> Result<usize> {
        self.conn
            .execute(
                "UPDATE saved_rough_plans SET summary = ?1 WHERE plan_id = ?2",
                params![summary, id],
            )
            .with_context(|| format!("Failed to store the summary of plan_id: {id}"))
    }

    /// Renames an existing saved rough plan, updating its `updated_at` timestamp to `now`.
    ///
    /// `payload`, when given, replaces the stored payload in the same `UPDATE` (the
    /// plan file carries its own name, which a rename must keep in step); `None` leaves
    /// it. The stored summary is kept. The new name is not checked against the other plans': a
    /// caller who wants one plan per name looks first, as the desktop's rename does.
    ///
    /// Returns how many rows changed: 0 when no row with `id` exists (for example it was
    /// deleted in another window), which is not an error here -- the caller decides what
    /// to tell the user.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `UPDATE` fails.
    pub fn rename_saved_rough_plan(
        &self,
        id: i64,
        name: &str,
        payload: Option<&str>,
        now: i64,
    ) -> Result<usize> {
        self.conn
            .execute(
                "UPDATE saved_rough_plans
                 SET name = ?1, updated_at = ?2, payload = COALESCE(?3, payload)
                 WHERE plan_id = ?4",
                params![name, now, payload, id],
            )
            .with_context(|| format!("Failed to rename saved rough plan for plan_id: {id}"))
    }

    /// Deletes a saved rough plan by its ID, and only the plan row: its rough color, cached
    /// photos and stone choices stay. Returns how many rows were deleted: 0 when no row with
    /// `id` exists, which is not an error here.
    ///
    /// [`Self::delete_saved_rough_plan_with_children`] deletes the plan with what belongs to it
    /// in one transaction.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `DELETE` fails.
    pub fn delete_saved_rough_plan(&self, id: i64) -> Result<usize> {
        self.conn
            .execute(
                "DELETE FROM saved_rough_plans WHERE plan_id = ?1",
                params![id],
            )
            .with_context(|| format!("Failed to delete saved rough plan for plan_id: {id}"))
    }

    /// Deletes a saved rough plan and everything stored for its `plan_id` (the rough color, its
    /// cached photos and the stone choices) in one transaction. Returns how many plan rows were
    /// deleted: 0 when no row with `id` exists; children without a plan are removed anyway.
    ///
    /// # Errors
    ///
    /// Returns an error if the transaction cannot start or commit, or a `DELETE` fails; nothing
    /// is deleted then.
    pub fn delete_saved_rough_plan_with_children(&self, id: i64) -> Result<usize> {
        let tx = self
            .conn
            .unchecked_transaction()
            .with_context(|| format!("Failed to start deleting plan_id: {id}"))?;
        let deleted = delete_plan_with_children(&tx, id)?;
        tx.commit()
            .with_context(|| format!("Failed to commit deleting plan_id: {id}"))?;
        Ok(deleted)
    }
}

/// Deletes plan `id` and its rows in [`PLAN_CHILD_TABLES`] on `conn` (a transaction); a child
/// table this file does not have yet is skipped.
fn delete_plan_with_children(conn: &Connection, id: i64) -> Result<usize> {
    let deleted = conn
        .execute(
            "DELETE FROM saved_rough_plans WHERE plan_id = ?1",
            params![id],
        )
        .with_context(|| format!("Failed to delete saved rough plan for plan_id: {id}"))?;
    delete_plan_children(conn, id)?;
    Ok(deleted)
}

/// Deletes what is stored for plan `id` in [`PLAN_CHILD_TABLES`] on `conn` (a transaction),
/// leaving the plan row; a child table this file does not have yet is skipped.
fn delete_plan_children(conn: &Connection, id: i64) -> Result<()> {
    for table in PLAN_CHILD_TABLES {
        tolerate_missing_table(
            conn.execute(
                &format!("DELETE FROM {table} WHERE plan_id = ?1"),
                params![id],
            ),
            0,
        )
        .with_context(|| format!("Failed to delete plan {id} from {table}"))?;
    }
    Ok(())
}

/// A random stamp in `1..=STAMP_RANGE`, from the standard library's per-process random
/// hasher keys mixed with the clock.
fn random_stamp() -> u32 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    hasher.write_u128(nanos);
    u32::try_from(hasher.finish() % STAMP_RANGE + 1).unwrap_or(1)
}

/// The stamp kept in `conn`'s `user_version`, or `None` when there is none yet.
fn read_library_stamp(conn: &Connection) -> Result<Option<u32>> {
    let current: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .context("Failed to read the library stamp")?;
    Ok(u32::try_from(current).ok().filter(|stamp| *stamp != 0))
}

impl Database {
    /// This library's identity stamp: a random number kept in the database file's own
    /// `user_version`, created on first use and equal for every connection to the file
    /// (and for a copy of it). A saved plan written by this library carries it, so a
    /// later open can tell a plan from this library (whose entry ids are trustworthy)
    /// from one made elsewhere (whose ids may mean other designs here).
    ///
    /// # Errors
    ///
    /// Returns an error if the stamp cannot be read or, when there is none yet, written
    /// (a read-only connection).
    pub fn library_stamp(&self) -> Result<u32> {
        self.library_stamp_with(|| {})
    }

    /// [`Self::library_stamp`] with `between` run after the first read found no stamp and
    /// before the write lock is taken: the place where another connection can write one.
    fn library_stamp_with(&self, between: impl FnOnce()) -> Result<u32> {
        if let Some(stamp) = read_library_stamp(&self.conn)? {
            return Ok(stamp);
        }
        between();
        // No stamp yet: read it again and write it under one write lock, so two connections on a
        // new file cannot each hand out a different one.
        self.conn
            .execute_batch("BEGIN IMMEDIATE")
            .context("Failed to lock the library for its stamp")?;
        let outcome = read_library_stamp(&self.conn).and_then(|found| {
            if let Some(stamp) = found {
                return Ok(stamp);
            }
            let fresh = random_stamp();
            self.conn
                .execute_batch(&format!("PRAGMA user_version = {fresh};"))
                .context("Failed to write the library stamp")?;
            Ok(fresh)
        });
        match outcome {
            Ok(stamp) => {
                self.conn
                    .execute_batch("COMMIT")
                    .context("Failed to commit the library stamp")?;
                Ok(stamp)
            }
            Err(error) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(error)
            }
        }
    }

    /// The title of every design in `ids` that exists, ignored designs included, keyed
    /// by id. An id with no design is absent from the map.
    ///
    /// # Errors
    ///
    /// Returns an error if a batch's `SELECT` fails.
    pub fn entry_titles_for(&self, ids: &[i64]) -> Result<BTreeMap<i64, String>> {
        let mut found = BTreeMap::new();
        if ids.is_empty() {
            return Ok(found);
        }
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, title FROM diagram_entries
                 WHERE id IN (SELECT value FROM json_each(?1))",
            )
            .context("Failed to prepare the design title lookup")?;
        let rows = stmt
            .query_map(params![ids_json(ids)], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .context("Failed to query design titles")?;
        for row in rows {
            let (id, title) = row.context("Failed to read a design title")?;
            found.insert(id, title);
        }
        Ok(found)
    }

    /// The ids of the designs whose title equals each of `titles`, compared without outer
    /// white space (every character `char::is_whitespace` accepts, in the query as in the
    /// keys) and without ASCII case, ignored designs included. The map is keyed by the
    /// trimmed lowercase (ASCII) title; a title nothing carries is absent, and each id
    /// list is ascending and without repeats.
    ///
    /// ONE query however many titles there are: they travel as one JSON array bound to
    /// `json_each`.
    ///
    /// # Errors
    ///
    /// Returns an error if the `SELECT` fails.
    pub fn entry_ids_titled(&self, titles: &[String]) -> Result<BTreeMap<String, Vec<i64>>> {
        let mut found: BTreeMap<String, Vec<i64>> = BTreeMap::new();
        let wanted: BTreeSet<&str> = titles.iter().map(|title| title.trim()).collect();
        if wanted.is_empty() {
            return Ok(found);
        }
        let wanted_json = texts_json(wanted.iter().copied());
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, title FROM diagram_entries
                 WHERE (trim(title, ?2) COLLATE NOCASE) IN (SELECT value FROM json_each(?1))
                 ORDER BY id",
            )
            .context("Failed to prepare the title lookup")?;
        let rows = stmt
            .query_map(params![wanted_json, WHITESPACE], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .context("Failed to query designs by title")?;
        for row in rows {
            let (id, title) = row.context("Failed to read a design row")?;
            let ids = found.entry(title.trim().to_ascii_lowercase()).or_default();
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests;
