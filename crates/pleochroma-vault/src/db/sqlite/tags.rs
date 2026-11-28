//! Storage for the catalogue's flat tag set (`tags`/`diagram_tag_links`).
//!
//! See [`Database::migrate_tag_tables`](super::Database::migrate_tag_tables)'s doc comment for the
//! schema and why this is a side-table pair rather than a column on `diagram_entries`.

use super::Database;
use crate::model::tag::Tag;
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;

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

        let mut map: HashMap<i64, Vec<String>> = HashMap::new();
        for (entry_id, name) in rows.flatten() {
            map.entry(entry_id).or_default().push(name);
        }
        Ok(map)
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

        let mut map: HashMap<i64, Vec<String>> = HashMap::new();
        for (entry_id, name) in rows.flatten() {
            map.entry(entry_id).or_default().push(name);
        }
        Ok(map)
    }

    /// Every tag in the catalogue, alphabetical (case-insensitive, and ignoring accents on
    /// Latin letters) -- the chip filter row's own option list.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running the underlying `SELECT` fails.
    pub fn list_tags(&self) -> Result<Vec<Tag>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name FROM tags ORDER BY sort_key(name) ASC, name ASC")
            .context("Failed to prepare tag list query")?;
        let rows = stmt
            .query_map([], |row| {
                Ok(Tag {
                    id: row.get(0)?,
                    name: row.get(1)?,
                })
            })
            .context("Failed to run tag list query")?
            .filter_map(std::result::Result::ok)
            .collect();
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
            .filter_map(std::result::Result::ok)
            .collect();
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
        let tag = Self::add_tag_to_entry_conn(&tx, entry_id, tag_name)?;
        tx.commit()
            .context("Failed to commit the add-tag transaction")?;
        Ok(tag)
    }

    /// [`Self::add_tag_to_entry`]'s body on `conn`, which must be inside a transaction (the
    /// lookup, the insert and the link are one change): it opens none itself, so
    /// [`Self::save_design_with_extras`] can write the tags of an import in its own.
    ///
    /// # Errors
    ///
    /// As [`Self::add_tag_to_entry`].
    pub(super) fn add_tag_to_entry_conn(
        conn: &Connection,
        entry_id: i64,
        tag_name: &str,
    ) -> Result<Tag> {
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

        conn.execute(
            "INSERT OR IGNORE INTO diagram_tag_links (entry_id, tag_id) VALUES (?1, ?2)",
            params![entry_id, tag_id],
        )
        .with_context(|| format!("Failed to link a tag to diagram entry {entry_id}"))?;

        // Re-read the stored name: an existing tag keeps its casing ("Competition" stays
        // "Competition" when "competition" is passed).
        Self::read_tag(conn, tag_id)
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

    /// Deletes `tag_id` and detaches it from every design. Not an error if no such tag
    /// exists. The only way a tag leaves [`Self::list_tags`]: [`Self::remove_tag_from_entry`]
    /// keeps the tag row.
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

    /// The tag `tag_id` as stored.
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
        .with_context(|| format!("Failed to read tag {tag_id}"))
    }

    /// Detaches `tag_id` from `entry_id`. The tag row stays even after its last attachment,
    /// so it still appears in [`Self::list_tags`].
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

    fn temp_db_with_one_entry(label: &str) -> (Database, i64, std::path::PathBuf) {
        let path = crate::db::sqlite::tests::fixtures::temp_db_path(&format!("tags_{label}"));
        let db = Database::new(Some(path.to_str().unwrap())).unwrap();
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
        (db, entry_id, path)
    }

    #[test]
    fn tags_for_entries_returns_only_the_requested_entries() {
        let (db, first, path) = temp_db_with_one_entry("subset");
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

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn add_tag_to_entry_creates_the_tag_and_links_it() {
        let (db, entry_id, path) = temp_db_with_one_entry("create");
        let tag = db.add_tag_to_entry(entry_id, "Competition").unwrap();
        assert_eq!(tag.name, "Competition");

        let all = db.list_tags().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].name, "Competition");

        let on_entry = db.tags_for_entry(entry_id).unwrap();
        assert_eq!(on_entry.len(), 1);
        assert_eq!(on_entry[0].id, tag.id);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn add_tag_to_entry_is_case_insensitive_and_idempotent() {
        let (db, entry_id, path) = temp_db_with_one_entry("case");
        let first = db.add_tag_to_entry(entry_id, "Competition").unwrap();
        let second = db.add_tag_to_entry(entry_id, "competition").unwrap();
        assert_eq!(first.id, second.id, "must resolve to the same tag row");
        assert_eq!(
            second.name, "Competition",
            "the tag's original casing must survive, not the second call's"
        );
        assert_eq!(
            db.list_tags().unwrap().len(),
            1,
            "must not create a second tag row"
        );
        assert_eq!(
            db.tags_for_entry(entry_id).unwrap().len(),
            1,
            "attaching the same tag twice must not duplicate the link"
        );

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn add_tag_to_entry_rejects_a_blank_name() {
        let (db, entry_id, path) = temp_db_with_one_entry("blank");
        assert!(db.add_tag_to_entry(entry_id, "   ").is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn remove_tag_from_entry_unlinks_but_keeps_the_tag_row() {
        let (db, entry_id, path) = temp_db_with_one_entry("remove");
        let tag = db.add_tag_to_entry(entry_id, "Draft").unwrap();
        db.remove_tag_from_entry(entry_id, tag.id).unwrap();

        assert_eq!(db.tags_for_entry(entry_id).unwrap(), Vec::new());
        assert_eq!(
            db.list_tags().unwrap().len(),
            1,
            "the tag itself must survive its last removal"
        );

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn tag_id_by_name_is_case_insensitive_and_none_when_missing() {
        let (db, entry_id, path) = temp_db_with_one_entry("lookup");
        let tag = db.add_tag_to_entry(entry_id, "Heirloom").unwrap();
        assert_eq!(db.tag_id_by_name("heirloom").unwrap(), Some(tag.id));
        assert_eq!(db.tag_id_by_name("nonexistent").unwrap(), None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn adding_a_tag_to_a_missing_entry_fails_and_leaves_no_tag_behind() {
        let (db, entry_id, path) = temp_db_with_one_entry("missing-entry");
        assert!(db.add_tag_to_entry(entry_id + 1000, "Orphan").is_err());
        assert!(
            db.list_tags().unwrap().is_empty(),
            "the tag insert must roll back with the failed link"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn tag_names_that_differ_only_in_non_ascii_case_are_one_tag() {
        let (db, entry_id, path) = temp_db_with_one_entry("unicode-case");
        let first = db.add_tag_to_entry(entry_id, "Élan").unwrap();
        let second = db.add_tag_to_entry(entry_id, "élan").unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(second.name, "Élan");
        assert_eq!(db.list_tags().unwrap().len(), 1);
        assert_eq!(db.tag_id_by_name("ÉLAN").unwrap(), Some(first.id));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn tags_are_listed_ignoring_case_and_accents() {
        let (db, entry_id, path) = temp_db_with_one_entry("accent-order");
        for name in ["Zircon", "Émeraude", "diamond"] {
            db.add_tag_to_entry(entry_id, name).unwrap();
        }
        let names: Vec<String> = db
            .list_tags()
            .unwrap()
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names, ["diamond", "Émeraude", "Zircon"]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn delete_tag_removes_the_tag_and_its_links() {
        let (db, entry_id, path) = temp_db_with_one_entry("delete");
        let tag = db.add_tag_to_entry(entry_id, "Mistyped").unwrap();
        db.delete_tag(tag.id).unwrap();
        assert!(db.list_tags().unwrap().is_empty(), "no tag is left");
        assert!(
            db.tags_for_entry(entry_id).unwrap().is_empty(),
            "the entry has no tag"
        );
        db.delete_tag(tag.id)
            .expect("deleting a tag that is gone is not an error");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn rename_tag_changes_the_name_on_every_design() {
        let (db, entry_id, path) = temp_db_with_one_entry("rename");
        let tag = db.add_tag_to_entry(entry_id, "Compeition").unwrap();
        let renamed = db.rename_tag(tag.id, "  Competition ").unwrap();
        assert_eq!(renamed.id, tag.id);
        assert_eq!(renamed.name, "Competition");
        assert_eq!(db.tags_for_entry(entry_id).unwrap(), vec![renamed]);
        assert!(db.rename_tag(tag.id, "   ").is_err());
        assert!(db.rename_tag(tag.id + 1000, "Anything").is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn rename_tag_onto_an_existing_name_merges_the_two() {
        let (db, first, path) = temp_db_with_one_entry("merge");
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
        assert_eq!(db.list_tags().unwrap(), vec![kept.clone()]);
        assert_eq!(db.tags_for_entry(first).unwrap(), vec![kept.clone()]);
        assert_eq!(db.tags_for_entry(second).unwrap(), vec![kept]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn deleting_a_diagram_entry_cascades_its_tag_links() {
        let (db, entry_id, path) = temp_db_with_one_entry("cascade");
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
            db.list_tags().unwrap().len(),
            1,
            "the tag row itself is not entry-owned and must survive"
        );
        let _ = std::fs::remove_file(&path);
    }
}
