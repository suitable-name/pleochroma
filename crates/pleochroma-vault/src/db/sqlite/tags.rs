//! Storage for the catalogue's flat tag set (`tags`/`diagram_tag_links`).
//!
//! See `TAG_TABLES_SQL` in `migrations::schema` for the
//! schema and why this is a side-table pair rather than a column on `diagram_entries`.

use super::Database;
use crate::model::tag::Tag;
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;

/// The error [`Database::rename_tag`] returns when no `tags` row has the id.
///
/// A caller tells "that tag does not exist" from a database failure with
/// `error.downcast_ref::<TagNotFound>()`; the message is the text of the error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TagNotFound {
    /// The id no tag has.
    pub tag_id: i64,
}

impl std::fmt::Display for TagNotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "No tag with id {}.", self.tag_id)
    }
}

impl std::error::Error for TagNotFound {}

impl Database {
    /// Every diagram entry's tag names, alphabetical within each entry, in ONE query
    /// -- the library list's per-row chips need this for every visible row at once,
    /// and a `tags_for_entry` call per row would be an N+1
    /// query against a catalogue that already tops out in the low thousands of rows.
    /// An entry with no tags simply has no key in the returned map (never an empty
    /// `Vec` -- the caller's own `unwrap_or_default()` on the lookup already reads
    /// the same as "no tags").
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running the underlying `SELECT` fails.
    pub fn tags_by_entry(&self) -> Result<HashMap<i64, Vec<String>>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT l.entry_id, t.name
                 FROM diagram_tag_links l
                 JOIN tags t ON t.id = l.tag_id
                 ORDER BY l.entry_id ASC, sort_key(t.name) ASC, t.name ASC",
            )
            .context("Failed to prepare tags-by-entry query")?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .context("Failed to run tags-by-entry query")?;
        Self::group_tag_rows(rows)
    }

    /// [`Self::tags_by_entry`] restricted to `entry_ids`: the same shape and ordering
    /// (`entry_id` ascending, tag names case-insensitively ascending), but only the
    /// links of the requested entries are read, so a page of search results does not
    /// load the whole catalogue's tag links. An entry with no tags has no key; ids that
    /// match no entry are ignored.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running the underlying `SELECT` fails.
    pub fn tags_for_entries(&self, entry_ids: &[i64]) -> Result<HashMap<i64, Vec<String>>> {
        let ids_json = format!(
            "[{}]",
            entry_ids
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(",")
        );
        let mut stmt = self
            .conn
            .prepare(
                "SELECT l.entry_id, t.name
                 FROM diagram_tag_links l
                 JOIN tags t ON t.id = l.tag_id
                 WHERE l.entry_id IN (SELECT value FROM json_each(?1))
                 ORDER BY l.entry_id ASC, sort_key(t.name) ASC, t.name ASC",
            )
            .context("Failed to prepare tags-for-entries query")?;
        let rows = stmt
            .query_map(params![ids_json], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .context("Failed to run tags-for-entries query")?;
        Self::group_tag_rows(rows)
    }

    /// The `(entry_id, name)` rows of a tag query grouped by entry, in row order. A row that
    /// does not decode fails the call: a damaged file is reported, not shown with a tag missing.
    fn group_tag_rows(
        rows: impl Iterator<Item = rusqlite::Result<(i64, String)>>,
    ) -> Result<HashMap<i64, Vec<String>>> {
        let mut map: HashMap<i64, Vec<String>> = HashMap::new();
        for row in rows {
            let (entry_id, name) = row.context("Failed to read a tag row")?;
            map.entry(entry_id).or_default().push(name);
        }
        Ok(map)
    }

    /// The tags carried by at least one design, including ignored designs. They are ordered
    /// alphabetically, ignoring case and accents on Latin letters.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running the underlying `SELECT` fails.
    pub fn tags_in_use(&self) -> Result<Vec<Tag>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT t.id, t.name FROM tags t
                 WHERE EXISTS (
                     SELECT 1 FROM diagram_tag_links l
                     JOIN diagram_entries e ON e.id = l.entry_id
                     WHERE l.tag_id = t.id
                 )
                 ORDER BY sort_key(t.name) ASC, t.name ASC",
            )
            .context("Failed to prepare tag list query")?;
        let rows = stmt
            .query_map([], |row| {
                Ok(Tag {
                    id: row.get(0)?,
                    name: row.get(1)?,
                })
            })
            .context("Failed to run tag list query")?
            .collect::<rusqlite::Result<Vec<Tag>>>()
            .context("Failed to read a tag row")?;
        Ok(rows)
    }

    /// Every tag attached to `entry_id`, alphabetical -- the card's own tag chips.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running the underlying `SELECT` fails.
    pub fn tags_for_entry(&self, entry_id: i64) -> Result<Vec<Tag>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT t.id, t.name
                 FROM tags t
                 JOIN diagram_tag_links l ON l.tag_id = t.id
                 WHERE l.entry_id = ?1
                 ORDER BY sort_key(t.name) ASC, t.name ASC",
            )
            .context("Failed to prepare tags-for-entry query")?;
        let rows = stmt
            .query_map(params![entry_id], |row| {
                Ok(Tag {
                    id: row.get(0)?,
                    name: row.get(1)?,
                })
            })
            .context("Failed to run tags-for-entry query")?
            .collect::<rusqlite::Result<Vec<Tag>>>()
            .context("Failed to read a tag row")?;
        Ok(rows)
    }

    /// Attaches `tag_name` to `entry_id`, creating the tag first if no tag with that name
    /// exists, ignoring case (Unicode-aware, the same folding the search uses: "Élan" and
    /// "élan" are one tag). This is the only place a tag is created.
    ///
    /// Trims `tag_name` and rejects a blank one (no empty-name tag is ever created).
    /// Idempotent: attaching a tag the entry already carries is not an error. The tag
    /// lookup, the tag insert and the link are one transaction, so a failed link (an
    /// `entry_id` that names no entry) leaves no new, unlinked tag behind.
    ///
    /// # Errors
    ///
    /// Returns an error if `tag_name` is blank after trimming, if `entry_id` names no
    /// entry, or if the underlying `INSERT`/`SELECT` statements fail.
    pub fn add_tag_to_entry(&self, entry_id: i64, tag_name: &str) -> Result<Tag> {
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the add-tag transaction")?;
        let (tag, _) = Self::add_tag_to_entry_conn(&tx, entry_id, tag_name)?;
        tx.commit()
            .context("Failed to commit the add-tag transaction")?;
        Ok(tag)
    }

    /// [`Self::add_tag_to_entry`]'s body on `conn`, which must be inside a transaction (the
    /// lookup, the insert and the link are one change): it opens none itself, so
    /// [`Self::save_design_with_extras`] can write the tags of an import in its own.
    ///
    /// Returns the tag as stored and whether the link is new. `updated_at` stays, because a tag
    /// does not change the design.
    ///
    /// # Errors
    ///
    /// As [`Self::add_tag_to_entry`].
    pub fn add_tag_to_entry_conn(
        conn: &Connection,
        entry_id: i64,
        tag_name: &str,
    ) -> Result<(Tag, bool)> {
        let name = tag_name.trim();
        if name.is_empty() {
            anyhow::bail!("Tag name must not be blank.");
        }

        let tag_id = if let Some(existing) = Self::tag_id_folded(conn, name)? {
            existing
        } else {
            conn.execute("INSERT INTO tags (name) VALUES (?1)", params![name])
                .context("Failed to insert tag")?;
            conn.last_insert_rowid()
        };

        let linked = conn
            .execute(
                "INSERT OR IGNORE INTO diagram_tag_links (entry_id, tag_id) VALUES (?1, ?2)",
                params![entry_id, tag_id],
            )
            .with_context(|| format!("Failed to link a tag to diagram entry {entry_id}"))?;

        // Re-read the stored name: an existing tag keeps its casing ("Competition" stays
        // "Competition" when "competition" is passed).
        Ok((Self::read_tag(conn, tag_id)?, linked == 1))
    }

    /// Detaches the tag named `tag_name` (trimmed, ignoring case) from `entry_id` on `conn`,
    /// the connection or transaction of the caller. Returns whether a link was removed; an
    /// unknown tag is `false`. The tag row stays, and so does `updated_at`, because a tag does
    /// not change the design.
    ///
    /// # Errors
    ///
    /// Returns an error if a statement fails.
    pub fn remove_tag_from_entry_conn(
        conn: &Connection,
        entry_id: i64,
        tag_name: &str,
    ) -> Result<bool> {
        let Some(tag_id) = Self::tag_id_folded(conn, tag_name.trim())? else {
            return Ok(false);
        };
        let removed = conn
            .execute(
                "DELETE FROM diagram_tag_links WHERE entry_id = ?1 AND tag_id = ?2",
                params![entry_id, tag_id],
            )
            .context("Failed to unlink tag from diagram entry")?;
        Ok(removed == 1)
    }

    /// Renames `tag_id` to `new_name` (trimmed) on every design that carries it, and
    /// returns the tag as stored afterwards.
    ///
    /// If another tag already has that name (case-insensitively, Unicode-aware), the two
    /// are merged: every design of `tag_id` gets the other tag, `tag_id` is deleted, and
    /// the other tag is returned with its own spelling. Renaming a tag to a different
    /// spelling of its own name only changes the spelling.
    ///
    /// # Errors
    ///
    /// Returns an error if `new_name` is blank after trimming, if `tag_id` names no tag, or
    /// if a statement fails; nothing is changed in any of these cases.
    pub fn rename_tag(&self, tag_id: i64, new_name: &str) -> Result<Tag> {
        let name = new_name.trim();
        if name.is_empty() {
            anyhow::bail!("Tag name must not be blank.");
        }

        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the rename-tag transaction")?;
        // Fails for an unknown tag before anything is written.
        Self::read_tag(&tx, tag_id)?;

        let result_id = match Self::tag_id_folded(&tx, name)? {
            Some(other) if other != tag_id => {
                tx.execute(
                    "INSERT OR IGNORE INTO diagram_tag_links (entry_id, tag_id)
                     SELECT entry_id, ?1 FROM diagram_tag_links WHERE tag_id = ?2",
                    params![other, tag_id],
                )
                .context("Failed to move the designs of a tag to the tag it merges into")?;
                tx.execute("DELETE FROM tags WHERE id = ?1", params![tag_id])
                    .context("Failed to delete the merged tag")?;
                other
            }
            _ => {
                tx.execute(
                    "UPDATE tags SET name = ?1 WHERE id = ?2",
                    params![name, tag_id],
                )
                .context("Failed to rename the tag")?;
                tag_id
            }
        };

        let tag = Self::read_tag(&tx, result_id)?;
        tx.commit()
            .context("Failed to commit the rename-tag transaction")?;
        Ok(tag)
    }

    /// Deletes the stored tag and detaches it from every design. A tag without links already
    /// stays out of [`Self::tags_in_use`]. An unknown tag id is accepted.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `DELETE` fails.
    pub fn delete_tag(&self, tag_id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM tags WHERE id = ?1", params![tag_id])
            .context("Failed to delete tag")?;
        Ok(())
    }

    /// The id of the tag whose name equals `name` after the search's `fold` is applied to
    /// both, if any. The table's own `UNIQUE COLLATE NOCASE` folds ASCII only, so this
    /// scans the (small) tag table with the Unicode-aware `fold` function instead.
    fn tag_id_folded(conn: &Connection, name: &str) -> Result<Option<i64>> {
        conn.query_row(
            "SELECT id FROM tags WHERE fold(name) = fold(?1) ORDER BY id LIMIT 1",
            params![name],
            |row| row.get(0),
        )
        .optional()
        .context("Failed to look up a tag by name")
    }

    /// The tag `tag_id` as stored; a [`TagNotFound`] error if no tag has the id.
    fn read_tag(conn: &Connection, tag_id: i64) -> Result<Tag> {
        conn.query_row(
            "SELECT id, name FROM tags WHERE id = ?1",
            params![tag_id],
            |row| {
                Ok(Tag {
                    id: row.get(0)?,
                    name: row.get(1)?,
                })
            },
        )
        .optional()
        .with_context(|| format!("Failed to read tag {tag_id}"))?
        .ok_or_else(|| anyhow::Error::new(TagNotFound { tag_id }))
    }

    /// Detaches `tag_id` from `entry_id`. The tag keeps its id and spelling for future use.
    /// After its last link is removed, it leaves [`Self::tags_in_use`].
    ///
    /// Not an error if the link does not exist.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `DELETE` fails.
    pub fn remove_tag_from_entry(&self, entry_id: i64, tag_id: i64) -> Result<()> {
        self.conn
            .execute(
                "DELETE FROM diagram_tag_links WHERE entry_id = ?1 AND tag_id = ?2",
                params![entry_id, tag_id],
            )
            .context("Failed to unlink tag from diagram entry")?;
        Ok(())
    }

    /// The tag id matching `name` (case-insensitively, Unicode-aware), if one exists.
    /// Resolves the chip filter's selection into the `tag_filter` id the search predicate
    /// takes.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` fails.
    pub fn tag_id_by_name(&self, name: &str) -> Result<Option<i64>> {
        Self::tag_id_folded(&self.conn, name.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::entry::FacetingDiagramEntry;

    use crate::db::sqlite::tests::fixtures::{TempDb, temp_db};

    fn stored_tag_count(db: &Database) -> i64 {
        db.conn
            .query_row("SELECT COUNT(*) FROM tags", [], |row| row.get(0))
            .unwrap()
    }

    fn temp_db_with_one_entry(label: &str) -> (TempDb, i64) {
        let db = temp_db(&format!("tags_{label}"));
        let entry_id = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "Tag Test".to_string(),
                    url: format!("local://tag-test-{label}.asc"),
                    design_id: String::new(),
                },
                "local-import",
            )
            .unwrap();
        (db, entry_id)
    }

    #[test]
    fn tags_for_entries_returns_only_the_requested_entries() {
        let (db, first) = temp_db_with_one_entry("subset");
        let second = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "Other".to_string(),
                    url: "local://tag-test-subset-other.asc".to_string(),
                    design_id: String::new(),
                },
                "local-import",
            )
            .unwrap();
        db.add_tag_to_entry(first, "Zebra").unwrap();
        db.add_tag_to_entry(first, "alpha").unwrap();
        db.add_tag_to_entry(second, "Competition").unwrap();

        let map = db.tags_for_entries(&[first]).unwrap();
        assert_eq!(map.len(), 1);
        assert_eq!(map[&first], vec!["alpha".to_string(), "Zebra".to_string()]);
        assert!(db.tags_for_entries(&[]).unwrap().is_empty());
    }

    #[test]
    fn add_tag_to_entry_creates_the_tag_and_links_it() {
        let (db, entry_id) = temp_db_with_one_entry("create");
        let tag = db.add_tag_to_entry(entry_id, "Competition").unwrap();
        assert_eq!(tag.name, "Competition");

        let all = db.tags_in_use().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].name, "Competition");

        let on_entry = db.tags_for_entry(entry_id).unwrap();
        assert_eq!(on_entry.len(), 1);
        assert_eq!(on_entry[0].id, tag.id);
    }

    #[test]
    fn add_tag_to_entry_is_case_insensitive_and_idempotent() {
        let (db, entry_id) = temp_db_with_one_entry("case");
        let first = db.add_tag_to_entry(entry_id, "Competition").unwrap();
        let second = db.add_tag_to_entry(entry_id, "competition").unwrap();
        assert_eq!(first.id, second.id, "must resolve to the same tag row");
        assert_eq!(
            second.name, "Competition",
            "the tag's original casing must survive, not the second call's"
        );
        assert_eq!(
            stored_tag_count(&db),
            1,
            "must not create a second tag row"
        );
        assert_eq!(
            db.tags_for_entry(entry_id).unwrap().len(),
            1,
            "attaching the same tag twice must not duplicate the link"
        );
    }

    #[test]
    fn add_tag_to_entry_rejects_a_blank_name() {
        let (db, entry_id) = temp_db_with_one_entry("blank");
        assert!(db.add_tag_to_entry(entry_id, "   ").is_err());
    }

    #[test]
    fn remove_tag_from_entry_unlinks_but_keeps_the_tag_row() {
        let (db, entry_id) = temp_db_with_one_entry("remove");
        let tag = db.add_tag_to_entry(entry_id, "Draft").unwrap();
        db.remove_tag_from_entry(entry_id, tag.id).unwrap();

        assert_eq!(db.tags_for_entry(entry_id).unwrap(), Vec::new());
        assert_eq!(
            stored_tag_count(&db),
            1,
            "the tag itself must survive its last removal"
        );
    }

    #[test]
    fn tag_id_by_name_is_case_insensitive_and_none_when_missing() {
        let (db, entry_id) = temp_db_with_one_entry("lookup");
        let tag = db.add_tag_to_entry(entry_id, "Heirloom").unwrap();
        assert_eq!(db.tag_id_by_name("heirloom").unwrap(), Some(tag.id));
        assert_eq!(db.tag_id_by_name("nonexistent").unwrap(), None);
    }

    /// The tag insert and the link are one transaction.
    #[test]
    fn adding_a_tag_to_a_missing_entry_fails_and_leaves_no_tag_behind() {
        let (db, entry_id) = temp_db_with_one_entry("missing-entry");
        assert!(db.add_tag_to_entry(entry_id + 1000, "Orphan").is_err());
        assert_eq!(
            stored_tag_count(&db),
            0,
            "the tag insert must roll back with the failed link"
        );
    }

    /// Uniqueness folds Unicode case, not only ASCII.
    #[test]
    fn tag_names_that_differ_only_in_non_ascii_case_are_one_tag() {
        let (db, entry_id) = temp_db_with_one_entry("unicode-case");
        let first = db.add_tag_to_entry(entry_id, "Élan").unwrap();
        let second = db.add_tag_to_entry(entry_id, "élan").unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(second.name, "Élan");
        assert_eq!(stored_tag_count(&db), 1);
        assert_eq!(db.tag_id_by_name("ÉLAN").unwrap(), Some(first.id));
    }

    #[test]
    fn only_tags_that_a_design_carries_are_offered() {
        let (db, first) = temp_db_with_one_entry("in-use");
        let second = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "Other".to_owned(),
                    url: "local://tag-test-in-use-other.asc".to_owned(),
                    design_id: String::new(),
                },
                "local-import",
            )
            .unwrap();
        let tag = db.add_tag_to_entry(first, "keep").unwrap();
        db.add_tag_to_entry(second, "keep").unwrap();
        let offered = || db.tags_in_use().unwrap();
        assert_eq!(offered().as_slice(), std::slice::from_ref(&tag));

        db.remove_tag_from_entry(first, tag.id).unwrap();
        db.set_diagram_ignored(second, true).unwrap();
        assert_eq!(offered().as_slice(), std::slice::from_ref(&tag));
        db.remove_tag_from_entry(second, tag.id).unwrap();
        assert_eq!(offered(), [] as [Tag; 0]);
        assert_eq!(stored_tag_count(&db), 1);

        assert_eq!(db.add_tag_to_entry(first, "KEEP").unwrap(), tag);
        assert_eq!(offered().as_slice(), std::slice::from_ref(&tag));
        db.delete_diagram_entry(first).unwrap();
        assert_eq!(offered(), [] as [Tag; 0]);
        assert_eq!(db.tag_id_by_name("keep").unwrap(), Some(tag.id));
    }

    /// The sort is not ASCII-only.
    #[test]
    fn tags_are_listed_ignoring_case_and_accents() {
        let (db, entry_id) = temp_db_with_one_entry("accent-order");
        for name in ["Zircon", "Émeraude", "diamond"] {
            db.add_tag_to_entry(entry_id, name).unwrap();
        }
        let names: Vec<String> = db
            .tags_in_use()
            .unwrap()
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names, ["diamond", "Émeraude", "Zircon"]);
    }

    /// A mistyped tag can be deleted.
    #[test]
    fn delete_tag_removes_the_tag_and_its_links() {
        let (db, entry_id) = temp_db_with_one_entry("delete");
        let tag = db.add_tag_to_entry(entry_id, "Mistyped").unwrap();
        db.delete_tag(tag.id).unwrap();
        assert_eq!(stored_tag_count(&db), 0, "no tag is left");
        assert!(
            db.tags_for_entry(entry_id).unwrap().is_empty(),
            "the entry has no tag"
        );
        db.delete_tag(tag.id)
            .expect("deleting a tag that is gone is not an error");
    }

    /// A mistyped tag can be renamed.
    #[test]
    fn rename_tag_changes_the_name_on_every_design() {
        let (db, entry_id) = temp_db_with_one_entry("rename");
        let tag = db.add_tag_to_entry(entry_id, "Compeition").unwrap();
        let renamed = db.rename_tag(tag.id, "  Competition ").unwrap();
        assert_eq!(renamed.id, tag.id);
        assert_eq!(renamed.name, "Competition");
        assert_eq!(db.tags_for_entry(entry_id).unwrap(), vec![renamed]);
        assert!(db.rename_tag(tag.id, "   ").is_err());
        assert!(db.rename_tag(tag.id + 1000, "Anything").is_err());
    }

    /// A rename onto an existing name merges the two tags.
    #[test]
    fn rename_tag_onto_an_existing_name_merges_the_two() {
        let (db, first) = temp_db_with_one_entry("merge");
        let second = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "Other".to_string(),
                    url: "local://tag-test-merge-other.asc".to_string(),
                    design_id: String::new(),
                },
                "local-import",
            )
            .unwrap();
        let kept = db.add_tag_to_entry(first, "Heirloom").unwrap();
        let typo = db.add_tag_to_entry(second, "heirlom").unwrap();
        db.add_tag_to_entry(first, "heirlom").unwrap();

        let merged = db.rename_tag(typo.id, "HEIRLOOM").unwrap();
        assert_eq!(merged, kept, "the existing tag keeps its own spelling");
        assert_eq!(db.tags_in_use().unwrap(), vec![kept.clone()]);
        assert_eq!(stored_tag_count(&db), 1);
        assert_eq!(db.tags_for_entry(first).unwrap(), vec![kept.clone()]);
        assert_eq!(db.tags_for_entry(second).unwrap(), vec![kept]);
    }

    /// The tag writes on a caller's transaction say whether they changed something, and leave
    /// the revision stamp alone.
    #[test]
    fn tag_writes_on_a_transaction_say_whether_they_changed_something() {
        let (db, entry_id) = temp_db_with_one_entry("conn");
        let other = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "Other".to_string(),
                    url: "local://tag-test-conn-other.asc".to_string(),
                    design_id: String::new(),
                },
                "local-import",
            )
            .unwrap();
        db.add_tag_to_entry(other, "Elsewhere").unwrap();
        let stamp = db.entry_updated_at(entry_id).unwrap();

        let add = |conn: &Connection, id: i64, name: &str| {
            Database::add_tag_to_entry_conn(conn, id, name).map(|(tag, new)| (tag.name, new))
        };
        assert_eq!(add(&db.conn, entry_id, "Mine").unwrap(), ("Mine".to_owned(), true));
        assert_eq!(add(&db.conn, entry_id, "MINE").unwrap(), ("Mine".to_owned(), false));
        {
            let tx = db.conn.unchecked_transaction().unwrap();
            assert!(add(&tx, entry_id, "  ").is_err());
            assert!(add(&tx, entry_id + 1000, "Orphan").is_err());
        }
        assert_eq!(stored_tag_count(&db), 2, "no new tag is left behind");

        let remove = |name: &str| Database::remove_tag_from_entry_conn(&db.conn, entry_id, name);
        assert!(remove("mine").unwrap());
        assert!(!remove("mine").unwrap());
        assert!(!remove("Nowhere").unwrap());
        assert!(!remove("Elsewhere").unwrap());
        assert_eq!(db.entry_updated_at(entry_id).unwrap(), stamp);
        assert_eq!(stored_tag_count(&db), 2, "the tag rows stay");
    }

    #[test]
    fn deleting_a_diagram_entry_cascades_its_tag_links() {
        let (db, entry_id) = temp_db_with_one_entry("cascade");
        db.add_tag_to_entry(entry_id, "Ephemeral").unwrap();
        db.conn
            .execute(
                "DELETE FROM diagram_entries WHERE id = ?1",
                params![entry_id],
            )
            .unwrap();
        assert!(
            db.tags_for_entry(entry_id).unwrap().is_empty(),
            "ON DELETE CASCADE must drop the link row with its entry"
        );
        assert_eq!(
            stored_tag_count(&db),
            1,
            "the tag row itself is not entry-owned and must survive"
        );
    }
}
