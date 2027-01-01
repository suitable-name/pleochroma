//! This window's own writes to catalogue rows, told apart from every other writer's.
//!
//! A result computed from the open design is stored against the row revision the design was
//! loaded or saved as. A write of this window that leaves the design in the row as it was
//! (title, shape, tags, the ignore and planner marks, metadata, the preview material, an
//! import of the identical file, a save of the unchanged design) is recorded here, so that
//! revision still holds. Whatever is not recorded (another window, another program, a sync, an
//! import or save that replaced the design) ends it.
//!
//! A revision is what the row holds, not who wrote it last: a write by someone else that puts
//! the row back into a state this window loaded or recorded changes nothing a result depends
//! on. A replaced design cannot come back that way, because it moves the row's stamp upward.
//!
//! The record lives in the window's [`Database`] handle. A new writer of a row the editor may
//! have open records its write here, in one of two ways: [`note`] when it knows the revision
//! before and after from its own transaction, [`keeping_design`] around a write through the
//! window's own handle otherwise.

use crate::gui::{
    library::row_write::{self, RowRevision},
    vault_write::VaultWriter,
};
use anyhow::Result;
use pleochroma_vault::db::sqlite::{Database, OwnWrites};

/// Records that a write of this window turned `before` into `after` and left the design the row
/// holds as it was.
pub(in crate::gui) fn note(db: &Database, before: &RowRevision, after: &RowRevision) {
    db.note_own_write(before.id, before.token(), after.token());
}

/// Whether `to` is `from`, or follows from it by this window's recorded writes alone.
pub(in crate::gui) fn follows(db: &Database, from: &RowRevision, to: &RowRevision) -> bool {
    follows_in(&db.own_writes(), from, to)
}

/// [`follows`] asked of the journal alone, so without the library.
pub(in crate::gui) fn follows_in(
    journal: &OwnWrites,
    from: &RowRevision,
    to: &RowRevision,
) -> bool {
    from == to || (from.id == to.id && journal.lead(from.id, from.token(), to.token()))
}

/// The rows `ids` as one moment has them; `None` for one that is gone or cannot be read.
fn read_all(writer: &VaultWriter, db: &Database, ids: &[i64]) -> Vec<Option<RowRevision>> {
    writer
        .read(db, |conn| {
            Ok(ids
                .iter()
                .map(|&id| RowRevision::read(conn, id).ok().flatten())
                .collect::<Vec<_>>())
        })
        .unwrap_or_else(|_| vec![None; ids.len()])
}

/// Runs `write`, a write through `db` that leaves the designs of the rows `ids` as they are,
/// and records what it did to them. A write that fails changes no row and records nothing.
///
/// Nothing is recorded either when another connection committed between the two reads of the
/// rows: what moved may be its work, and a result must not follow that.
pub(in crate::gui) fn keeping_design<T>(
    db: &Database,
    ids: &[i64],
    write: impl FnOnce() -> T,
) -> T {
    if ids.is_empty() {
        return write();
    }
    let commits = db.foreign_commits();
    let Ok(writer) = row_write::bind(db) else {
        return write();
    };
    let before = read_all(&writer, db, ids);
    let written = write();
    let after = read_all(&writer, db, ids);
    let alone = matches!(
        (commits, db.foreign_commits()),
        (Ok(then), Ok(now)) if then == now
    );
    if alone {
        for pair in before.iter().zip(&after) {
            if let (Some(before), Some(after)) = pair {
                note(db, before, after);
            }
        }
    }
    written
}

/// The row `from` names as it is now, while it is that revision or follows from it by this
/// window's writes; `None` once anyone else wrote it, or it is gone.
///
/// # Errors
///
/// The row or the vault cannot be read.
pub(in crate::gui) fn current_since(
    db: &Database,
    from: &RowRevision,
) -> Result<Option<RowRevision>> {
    let writer = row_write::bind(db)?;
    let now = writer.read(db, |conn| RowRevision::read(conn, from.id))?;
    Ok(now.filter(|now| follows(db, from, now)))
}

/// Stores an RI range for the row of `from` through [`current_since`], as the editor's stores
/// do. Returns whether it was stored. For the tests of the writers.
#[cfg(test)]
pub(in crate::gui) fn takes_a_result(db: &Database, from: &RowRevision) -> bool {
    let Ok(Some(row)) = current_since(db, from) else {
        return false;
    };
    let stored = pleochroma_vault::model::ri_range::StoredRiRange {
        entry_id: row.id,
        planes_hash: 1,
        threshold_version: 1,
        n_low: Some(1.5),
        n_high: None,
        n0_e4: Some(15_440),
    };
    db.put_ri_range_at_stamp(&stored, row.updated_at)
        .expect("the range is written")
}

/// The revision of row `id` as an editor that loads it now holds it. For the tests.
#[cfg(test)]
pub(in crate::gui) fn loaded(db: &Database, id: i64) -> RowRevision {
    let writer = row_write::bind(db).expect("the library binds");
    read_all(&writer, db, &[id])
        .pop()
        .flatten()
        .expect("the row reads from a file vault")
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_vault::model::entry::FacetingDiagramEntry;

    /// The writes that are results or choices beside the row (a range,
    /// preview images, the material override digest, the stone width, a design's lighting) do
    /// not move the revision, so they need no record. Fails once the revision compares one of
    /// them.
    #[test]
    fn results_and_choices_beside_the_row_do_not_move_its_revision() {
        let directory = tempfile::tempdir().expect("a scratch folder");
        let path = directory.path().join("vault.sqlite");
        let db = Database::new(path.to_str()).expect("the library opens");
        let entry = FacetingDiagramEntry {
            title: "Beside".to_owned(),
            url: "local://beside.asc".to_owned(),
            design_id: String::new(),
        };
        let id = db
            .save_diagram_entry(&entry, "local-import")
            .expect("the entry saves");
        let from = loaded(&db, id);

        assert!(takes_a_result(&db, &from), "the first range");
        let stamp = from.updated_at;
        db.save_preview_images(id, Some(&[1]), None, 1, "fp", stamp)
            .expect("images");
        db.ensure_material_override_hash(id).expect("digest");
        db.set_preview_girdle_mm(id, Some(8.0)).expect("width");
        db.set_design_lighting("3f2b8c1a-9d4e-4f7a-8c2b-1a2b3c4d5e6f", "Daylight", "{}", 1)
            .expect("lighting");
        assert_eq!(loaded(&db, id), from);
        assert!(takes_a_result(&db, &from), "a second result");
    }

    /// A recorded write of this window is followed by a stored result, a
    /// write of another handle by a refusal, also after a further own write. Fails when the
    /// record is not consulted, when a side value another window wrote is accepted, or when an
    /// own write bridges the other window's write.
    #[test]
    fn an_own_write_keeps_the_loaded_revision_and_a_foreign_write_ends_it() {
        let directory = tempfile::tempdir().expect("a scratch folder");
        let path = directory.path().join("vault.sqlite");
        let db = Database::new(path.to_str()).expect("the library opens");
        let entry = FacetingDiagramEntry {
            title: "Own".to_owned(),
            url: "local://own.asc".to_owned(),
            design_id: String::new(),
        };
        let id = db
            .save_diagram_entry(&entry, "local-import")
            .expect("the entry saves");
        let from = loaded(&db, id);

        keeping_design(&db, &[id], || db.set_planner_excluded(id, true)).expect("marks");
        assert!(takes_a_result(&db, &from), "after an own write");
        keeping_design(&db, &[id], || db.set_planner_excluded(id, false)).expect("unmarks");
        assert!(takes_a_result(&db, &from), "after the mark is taken off");

        let other = Database::new(path.to_str()).expect("another window opens it");
        // A mark this window never set: the planner mark would put the row back into the
        // state its own first write left, which is that revision.
        other.set_diagram_ignored(id, true).expect("ignores");
        assert!(!takes_a_result(&db, &from), "after a foreign write");
        keeping_design(&db, &[id], || db.add_tag_to_entry(id, "Later")).expect("tags");
        assert!(
            !takes_a_result(&db, &from),
            "an own write does not bridge it"
        );
    }

    /// The journal alone decides as the library does.
    #[test]
    fn a_revision_follows_through_the_journal_alone() {
        let directory = tempfile::tempdir().expect("a scratch folder");
        let path = directory.path().join("vault.sqlite");
        let db = Database::new(path.to_str()).expect("the library opens");
        let entry = |title: &str, url: &str| FacetingDiagramEntry {
            title: title.to_owned(),
            url: url.to_owned(),
            design_id: String::new(),
        };
        let id = db
            .save_diagram_entry(&entry("Own", "local://own.asc"), "local-import")
            .expect("the entry saves");
        let second = db
            .save_diagram_entry(&entry("Other", "local://other.asc"), "local-import")
            .expect("the entry saves");

        let from = loaded(&db, id);
        keeping_design(&db, &[id], || db.set_planner_excluded(id, true)).expect("marks");
        let after = loaded(&db, id);
        let other = Database::new(path.to_str()).expect("another window opens it");
        other.set_diagram_ignored(id, true).expect("ignores");
        let foreign = loaded(&db, id);
        let strange = loaded(&db, second);

        for (to, expected) in [
            (&from, true),
            (&after, true),
            (&foreign, false),
            (&strange, false),
        ] {
            assert_eq!(follows_in(&db.own_writes(), &from, to), expected);
            assert_eq!(follows(&db, &from, to), expected);
        }
    }

    /// A write of another window that lands between the reads around an own
    /// write is not taken for part of it. Fails when the row is recorded without asking whether
    /// anyone else committed; the control is the same own write alone.
    #[test]
    fn a_foreign_write_during_an_own_write_is_not_recorded_as_own() {
        let directory = tempfile::tempdir().expect("a scratch folder");
        let path = directory.path().join("vault.sqlite");
        let db = Database::new(path.to_str()).expect("the library opens");
        let entry = FacetingDiagramEntry {
            title: "Raced".to_owned(),
            url: "local://raced.asc".to_owned(),
            design_id: String::new(),
        };
        let id = db
            .save_diagram_entry(&entry, "local-import")
            .expect("the entry saves");
        let other = Database::new(path.to_str()).expect("another window opens it");

        let from = loaded(&db, id);
        keeping_design(&db, &[id], || db.set_planner_excluded(id, true)).expect("marks");
        assert!(takes_a_result(&db, &from), "the own write alone");

        let from = loaded(&db, id);
        keeping_design(&db, &[id], || {
            other
                .add_tag_to_entry(id, "Theirs")
                .expect("the other window tags");
            db.set_planner_excluded(id, false)
        })
        .expect("unmarks");
        assert!(!takes_a_result(&db, &from), "the other window wrote too");
    }

    /// Saves a design of the local library under `name` and returns its id.
    fn saved(db: &Database, name: &str) -> i64 {
        let entry = FacetingDiagramEntry {
            title: name.to_owned(),
            url: format!("local://{name}.asc"),
            design_id: String::new(),
        };
        db.save_diagram_entry(&entry, "local-import")
            .expect("the entry saves")
    }

    #[test]
    fn a_bulk_mark_opens_one_connection() {
        let directory = tempfile::tempdir().expect("a scratch folder");
        let path = directory.path().join("vault.sqlite");
        let db = Database::new(path.to_str()).expect("the library opens");
        let ids: Vec<i64> = (0..50)
            .map(|n| saved(&db, &format!("Bulk{n}")))
            .collect();
        let first = loaded(&db, ids[0]);
        let last = loaded(&db, ids[49]);

        row_write::BINDS.set(0);
        let marked = keeping_design(&db, &ids, || db.set_planner_excluded_many(&ids, true));
        let binds = row_write::BINDS.get();

        marked.expect("marks");
        assert_eq!(binds, 1);
        assert!(takes_a_result(&db, &first), "the first design");
        assert!(takes_a_result(&db, &last), "the last design");
    }

    /// No ids bind nothing, and a library that cannot be bound is still written.
    #[test]
    fn an_empty_list_binds_nothing_and_still_writes() {
        let directory = tempfile::tempdir().expect("a scratch folder");
        let path = directory.path().join("vault.sqlite");
        let db = Database::new(path.to_str()).expect("the library opens");
        row_write::BINDS.set(0);
        assert_eq!(keeping_design(&db, &[], || 7), 7);
        assert_eq!(row_write::BINDS.get(), 0);

        let memory = Database::new(Some(":memory:")).expect("a library in memory");
        let id = saved(&memory, "Memory");
        keeping_design(&memory, &[id], || memory.set_planner_excluded(id, true)).expect("marks");
        assert!(
            memory
                .planner_excluded_ids()
                .expect("the marks are read")
                .contains(&id)
        );
    }

    /// The rows before and after are paired by position, also with a gap on either side.
    #[test]
    fn a_row_that_goes_during_the_write_is_not_recorded() {
        let directory = tempfile::tempdir().expect("a scratch folder");
        let path = directory.path().join("vault.sqlite");
        let db = Database::new(path.to_str()).expect("the library opens");
        let first = saved(&db, "First");
        let second = saved(&db, "Second");
        let third = saved(&db, "Third");
        let [from_first, from_second, from_third] =
            [first, second, third].map(|id| loaded(&db, id));

        keeping_design(&db, &[first, 99, second, third], || {
            db.delete_diagram_entry(second).expect("deletes");
            db.set_planner_excluded(first, true).expect("marks");
            db.set_planner_excluded(third, true).expect("marks");
        });

        assert!(takes_a_result(&db, &from_first), "the first design");
        assert!(!takes_a_result(&db, &from_second), "the deleted design");
        assert!(takes_a_result(&db, &from_third), "the third design");
        let marked = db.planner_excluded_ids().expect("the marks are read");
        assert_eq!(marked.into_iter().collect::<Vec<_>>(), [first, third]);
    }

    /// One unreadable row is `None` alone; a transaction that fails gives `None` for all.
    #[test]
    fn rows_that_cannot_be_read_are_left_out() {
        let directory = tempfile::tempdir().expect("a scratch folder");
        let path = directory.path().join("vault.sqlite");
        let db = Database::new(path.to_str()).expect("the library opens");
        let other_path = directory.path().join("other.sqlite");
        let other = Database::new(other_path.to_str()).expect("another library opens");
        let id = saved(&db, "Kept");
        let row = loaded(&db, id);
        let writer = row_write::bind(&db).expect("binds");

        assert_eq!(read_all(&writer, &db, &[id, 99]), [Some(row), None]);
        assert_eq!(read_all(&writer, &other, &[1, 2]), [None, None]);

        rusqlite::Connection::open(&path)
            .expect("a plain connection opens")
            .execute_batch("DROP TABLE diagram_edge_abrasion")
            .expect("the table is dropped");
        assert_eq!(read_all(&writer, &db, &[id]), [None]);
    }
}
