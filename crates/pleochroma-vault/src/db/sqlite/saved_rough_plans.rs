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
const PLAN_CHILD_TABLES: [&str; 3] = ["rough_colour", "rough_colour_photo", "stone_pose_choice"];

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
    /// [`Self::replace_saved_rough_plans_named`] keeps a name to one plan.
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

    /// Stores a plan under `name` in place of the plan already called that, in one
    /// transaction, so a failure leaves the old plan as it was and no child is left without its
    /// plan. A plan written only through this call never shares its name with another.
    ///
    /// - Exactly one plan has the name: its row is updated in place and keeps its `plan_id`
    ///   (`created_at` and `updated_at` become `now`, the version, the summary and the payload
    ///   are the new ones). What is stored for that `plan_id` in the children (the rough color,
    ///   its cached photos and the stone choices, which have no foreign key) described the old
    ///   plan, so it is deleted in the same transaction: the caller writes the new plan's
    ///   children under the same id afterwards, and must not delete them again.
    /// - No plan has the name: a new row is inserted.
    /// - Several plans have it (a library written by an older build): one new row is inserted
    ///   and the old rows are deleted together with their children.
    ///
    /// Returns the `plan_id` the plan has afterwards and the ids of the plans that were removed
    /// (none when the plan was updated in place or newly inserted).
    ///
    /// # Errors
    ///
    /// Returns an error if the transaction, the `INSERT`, the `UPDATE` or a `DELETE` fails.
    pub fn replace_saved_rough_plans_named(
        &self,
        name: &str,
        payload_version: u32,
        payload: &str,
        summary: &str,
        now: i64,
    ) -> Result<(i64, Vec<i64>)> {
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start replacing the saved rough plan")?;
        let old = self.saved_rough_plan_ids_named(name)?;
        let outcome = if let [kept] = old.as_slice() {
            tx.execute(
                "UPDATE saved_rough_plans
                 SET created_at = ?1, updated_at = ?1, payload_version = ?2, summary = ?3,
                     payload = ?4
                 WHERE plan_id = ?5",
                params![now, i64::from(payload_version), summary, payload, kept],
            )
            .with_context(|| format!("Failed to update saved rough plan '{name}' in place"))?;
            delete_plan_children(&tx, *kept)?;
            (*kept, Vec::new())
        } else {
            let id = self.save_rough_plan(name, payload_version, payload, summary, now)?;
            for old_id in &old {
                delete_plan_with_children(&tx, *old_id)?;
            }
            (id, old)
        };
        tx.commit()
            .context("Failed to commit the replaced saved rough plan")?;
        Ok(outcome)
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
    /// it. The stored summary is kept. The new name is not checked against the other plans'.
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
        if let Some(stamp) = read_library_stamp(&self.conn)? {
            return Ok(stamp);
        }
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
mod tests {
    use super::*;
    use crate::model::entry::FacetingDiagramEntry;

    fn temp_db() -> (Database, std::path::PathBuf) {
        let path = crate::db::sqlite::tests::fixtures::temp_db_path("saved_plans");
        let db = Database::new(Some(path.to_str().unwrap())).unwrap();
        (db, path)
    }

    fn cleanup(db: Database, path: &std::path::Path) {
        drop(db);
        std::fs::remove_file(path).ok();
    }

    fn add_entry(db: &Database, title: &str) -> i64 {
        db.save_diagram_entry(
            &FacetingDiagramEntry {
                title: title.to_string(),
                url: format!("local://{title}.asc"),
                design_id: String::new(),
            },
            "local-import",
        )
        .unwrap()
    }

    #[test]
    fn crud_round_trip() {
        let (db, path) = temp_db();

        let id = db
            .save_rough_plan(
                "Plan Alpha",
                1,
                "payload_alpha",
                "Block · Quartz · 2 results",
                1_000,
            )
            .unwrap();

        let loaded = db.get_saved_rough_plan(id).unwrap().expect("plan exists");
        assert_eq!(loaded.meta.plan_id, id);
        assert_eq!(loaded.meta.name, "Plan Alpha");
        assert_eq!(loaded.meta.created_at, 1_000);
        assert_eq!(loaded.meta.updated_at, 1_000);
        assert_eq!(
            loaded.meta.summary.as_deref(),
            Some("Block · Quartz · 2 results")
        );
        assert_eq!(loaded.payload_version, 1);
        assert_eq!(loaded.payload, "payload_alpha");

        assert_eq!(db.delete_saved_rough_plan(id).unwrap(), 1);
        assert_eq!(db.get_saved_rough_plan(id).unwrap(), None);

        cleanup(db, &path);
    }

    #[test]
    fn newest_first_ordering_follows_the_creation_date() {
        let (db, path) = temp_db();

        let id1 = db.save_rough_plan("Oldest", 1, "p1", "s", 100).unwrap();
        let id2 = db.save_rough_plan("Middle", 1, "p2", "s", 200).unwrap();
        let id3 = db.save_rough_plan("Newest", 1, "p3", "s", 300).unwrap();

        let list = db.list_saved_rough_plans().unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].plan_id, id3);
        assert_eq!(list[1].plan_id, id2);
        assert_eq!(list[2].plan_id, id1);

        // Same timestamp orders by plan_id DESC
        let id4 = db.save_rough_plan("Same Time", 1, "p4", "s", 200).unwrap();
        let list2 = db.list_saved_rough_plans().unwrap();
        assert_eq!(list2.len(), 4);
        assert_eq!(list2[0].plan_id, id3);
        assert_eq!(list2[1].plan_id, id4);
        assert_eq!(list2[2].plan_id, id2);
        assert_eq!(list2[3].plan_id, id1);

        // A rename does not move a plan: the list shows the creation date.
        db.rename_saved_rough_plan(id1, "Oldest, renamed", None, 900)
            .unwrap();
        let list3 = db.list_saved_rough_plans().unwrap();
        assert_eq!(list3[3].plan_id, id1);

        cleanup(db, &path);
    }

    #[test]
    fn rename_updates_name_payload_and_updated_at_and_keeps_the_summary() {
        let (db, path) = temp_db();

        let id = db.save_rough_plan("Initial", 1, "p", "kept", 100).unwrap();
        assert_eq!(
            db.rename_saved_rough_plan(id, "Renamed", Some("p2"), 500)
                .unwrap(),
            1
        );

        let loaded = db.get_saved_rough_plan(id).unwrap().unwrap();
        assert_eq!(loaded.meta.name, "Renamed");
        assert_eq!(loaded.payload, "p2");
        assert_eq!(loaded.meta.summary.as_deref(), Some("kept"));
        assert_eq!(loaded.meta.created_at, 100);
        assert_eq!(loaded.meta.updated_at, 500);

        // No payload given: the stored one stays.
        db.rename_saved_rough_plan(id, "Again", None, 600).unwrap();
        let loaded = db.get_saved_rough_plan(id).unwrap().unwrap();
        assert_eq!(
            (loaded.meta.name.as_str(), loaded.payload.as_str()),
            ("Again", "p2")
        );

        let list = db.list_saved_rough_plans().unwrap();
        assert_eq!(list[0].plan_id, id);
        assert_eq!(list[0].updated_at, 600);

        cleanup(db, &path);
    }

    #[test]
    fn replacing_a_plan_by_name_leaves_one_row_with_the_new_payload() {
        let (db, path) = temp_db();
        let keep = db.save_rough_plan("Other", 1, "other", "s", 100).unwrap();
        let first = db.save_rough_plan("Plan", 1, "old", "s", 100).unwrap();
        // A different case is a different name: the list shows names verbatim.
        let lower = db.save_rough_plan("plan", 1, "lower", "s", 100).unwrap();
        assert_eq!(db.saved_rough_plan_ids_named("Plan").unwrap(), vec![first]);

        let (id, replaced) = db
            .replace_saved_rough_plans_named("Plan", 2, "new", "fresh", 500)
            .unwrap();
        assert_eq!(
            replaced,
            Vec::<i64>::new(),
            "the one plan is updated in place"
        );
        assert_eq!(id, first, "and keeps its id");
        assert_eq!(db.saved_rough_plan_ids_named("Plan").unwrap(), vec![id]);
        let stored = db.get_saved_rough_plan(id).unwrap().unwrap();
        assert_eq!(stored.payload, "new");
        assert_eq!(stored.payload_version, 2);
        assert_eq!(stored.meta.summary.as_deref(), Some("fresh"));
        assert_eq!(stored.meta.created_at, 500);
        assert!(db.get_saved_rough_plan(keep).unwrap().is_some());
        assert!(db.get_saved_rough_plan(lower).unwrap().is_some());
        assert_eq!(db.list_saved_rough_plans().unwrap().len(), 3);

        // Nothing to replace: it is a plain insert.
        let (fresh, none) = db
            .replace_saved_rough_plans_named("Brand New", 1, "p", "s", 600)
            .unwrap();
        assert_eq!(none, Vec::<i64>::new());
        assert_eq!(db.list_saved_rough_plans().unwrap().len(), 4);
        assert!(db.get_saved_rough_plan(fresh).unwrap().is_some());

        cleanup(db, &path);
    }

    #[test]
    fn a_missing_row_reports_zero_rows_changed() {
        let (db, path) = temp_db();
        assert_eq!(db.delete_saved_rough_plan(99_999).unwrap(), 0);
        assert_eq!(db.rename_saved_rough_plan(99_999, "x", None, 1).unwrap(), 0);
        assert_eq!(db.set_saved_rough_plan_summary(99_999, "s").unwrap(), 0);
        cleanup(db, &path);
    }

    #[test]
    fn a_summary_can_be_filled_in_later_without_touching_the_dates() {
        let (db, path) = temp_db();
        let id = db.save_rough_plan("Legacy", 1, "p", "first", 100).unwrap();
        // A row saved before summaries existed reads NULL.
        db.conn
            .execute(
                "UPDATE saved_rough_plans SET summary = NULL WHERE plan_id = ?1",
                params![id],
            )
            .unwrap();
        assert_eq!(db.list_saved_rough_plans().unwrap()[0].summary, None);

        assert_eq!(db.set_saved_rough_plan_summary(id, "later").unwrap(), 1);
        let meta = &db.list_saved_rough_plans().unwrap()[0];
        assert_eq!(meta.summary.as_deref(), Some("later"));
        assert_eq!(meta.updated_at, 100);

        cleanup(db, &path);
    }

    #[test]
    fn the_library_stamp_is_created_once_and_survives_reopening() {
        let (db, path) = temp_db();
        let stamp = db.library_stamp().unwrap();
        assert!((1..=0x7FFF_FFFE).contains(&stamp), "stamp {stamp}");
        assert_eq!(db.library_stamp().unwrap(), stamp);
        drop(db);
        let reopened = Database::new(Some(path.to_str().unwrap())).unwrap();
        assert_eq!(reopened.library_stamp().unwrap(), stamp);
        cleanup(reopened, &path);
    }

    #[test]
    fn titles_are_looked_up_by_id_and_by_name_including_ignored_designs() {
        let (db, path) = temp_db();
        let a = add_entry(&db, "Barion Oval");
        let b = add_entry(&db, "  barion oval ");
        let c = add_entry(&db, "Emerald");
        db.set_diagram_ignored(c, true).unwrap();

        let titles = db.entry_titles_for(&[a, c, 9_999]).unwrap();
        assert_eq!(titles.get(&a).map(String::as_str), Some("Barion Oval"));
        assert_eq!(titles.get(&c).map(String::as_str), Some("Emerald"));
        assert!(!titles.contains_key(&9_999));

        let found = db
            .entry_ids_titled(&[
                " BARION oval".to_string(),
                "emerald".to_string(),
                "none".to_string(),
            ])
            .unwrap();
        assert_eq!(found.get("barion oval"), Some(&vec![a, b]));
        assert_eq!(
            found.get("emerald"),
            Some(&vec![c]),
            "ignored designs count"
        );
        assert!(!found.contains_key("none"));

        cleanup(db, &path);
    }

    /// A title with a tab or a no-break space at its ends is trimmed as Rust trims it, and a
    /// title asked for twice returns each id once.
    #[test]
    fn titles_are_trimmed_by_every_white_space_character_and_ids_are_not_repeated() {
        let (db, path) = temp_db();
        let tab = add_entry(&db, "\tGem Oval");
        let nbsp = add_entry(&db, "Gem Oval\u{a0}");
        let plain = add_entry(&db, "Gem Oval");

        let found = db
            .entry_ids_titled(&[
                "gem oval".to_string(),
                " GEM OVAL ".to_string(),
                "Gem Oval\t".to_string(),
            ])
            .unwrap();
        assert_eq!(found.get("gem oval"), Some(&vec![tab, nbsp, plain]));
        assert_eq!(found.len(), 1);
        assert!(db.entry_ids_titled(&[]).unwrap().is_empty());
        cleanup(db, &path);
    }

    /// Replacing a plan by name takes its stone choices and rough color with it, in the same
    /// transaction; another plan's stay.
    #[test]
    fn replacing_and_deleting_a_plan_remove_what_is_stored_for_its_id() {
        use crate::model::zoning::StoneChoiceRow;

        let (db, path) = temp_db();
        let choice = StoneChoiceRow {
            layout_index: 0,
            stone_index: 1,
            pose: 2,
            free_pose_json: None,
            locked: true,
            reason: String::new(),
        };
        let old = db.save_rough_plan("Plan", 1, "old", "old", 100).unwrap();
        let other = db.save_rough_plan("Other", 1, "other", "o", 100).unwrap();
        db.set_stone_choice(old, &choice).unwrap();
        db.set_stone_choice(other, &choice).unwrap();

        let (new_id, replaced) = db
            .replace_saved_rough_plans_named("Plan", 1, "new", "new", 200)
            .unwrap();
        assert_eq!(replaced, Vec::<i64>::new());
        assert_eq!(new_id, old, "the plan keeps its id");
        assert!(
            db.stone_choices(old).unwrap().is_empty(),
            "the replaced plan keeps no stone choice"
        );
        assert_eq!(
            db.stone_choices(other).unwrap(),
            std::slice::from_ref(&choice)
        );

        db.set_stone_choice(new_id, &choice).unwrap();
        assert_eq!(db.delete_saved_rough_plan_with_children(new_id).unwrap(), 1);
        assert!(db.get_saved_rough_plan(new_id).unwrap().is_none());
        assert!(
            db.stone_choices(new_id).unwrap().is_empty(),
            "the deleted plan keeps no stone choice"
        );
        assert_eq!(db.stone_choices(other).unwrap(), [choice]);
        assert_eq!(db.delete_saved_rough_plan_with_children(new_id).unwrap(), 0);
        cleanup(db, &path);
    }

    /// Two connections on one new file read the same stamp.
    #[test]
    fn two_connections_on_a_new_file_share_one_stamp() {
        let (first, path) = temp_db();
        let second = Database::new(Some(path.to_str().unwrap())).unwrap();
        let stamp = first.library_stamp().unwrap();
        assert_eq!(second.library_stamp().unwrap(), stamp);
        drop(second);
        cleanup(first, &path);
    }
}
