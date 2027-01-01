//! The checked rows of the Library flags: "Ignore" and "Exclude from Planner", judged against
//! what the library file holds.

use super::{
    super::rows_checked::selected_entry,
    COMMIT_WAIT, toast_text,
};
use crate::support::{app::wait_until, reach, waits::WORKER};
use pleochroma_cut::{
    harness_effects::judges::library_writes::{StoredFlags, changed_elsewhere},
    *,
};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model};
use std::collections::BTreeMap;

/// The `(ignored, planner_excluded)` flags of the library row `id`, if the list shows it.
fn row_flags(ui: &MainWindow, id: i32) -> Option<(bool, bool)> {
    ui.global::<LibraryModel>()
        .get_diagram_list()
        .iter()
        .find(|row| row.id == id)
        .map(|row| (row.ignored, row.planner_excluded))
}

/// What the library file of the profile (the harness's copy, never the original) holds for entry
/// `id`: the ignored flag, the planner-exclusion mark and the row's `updated_at`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct StoredRow {
    ignored: bool,
    excluded: bool,
    updated_at: i64,
}

/// Reads the flags of every design through a fresh read-only connection, so the answer is what a
/// reopened library would show, not what the window's list holds.
fn stored_flags() -> Result<StoredFlags, String> {
    let path = harness_support::database_path();
    let fail = |what: &str, e: &dyn std::fmt::Display| {
        format!("cannot read the {what} from {}: {e}", path.display())
    };
    let text = path
        .to_str()
        .ok_or_else(|| "the library copy's path is not UTF-8".to_owned())?;
    let db = Database::open_read_only(text).map_err(|e| fail("library", &e))?;
    let excluded = db
        .planner_excluded_ids()
        .map_err(|e| fail("planner exclusions", &e))?;
    let raw =
        rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| fail("rows", &e))?;
    let mut statement = raw
        .prepare("SELECT id, ignored, updated_at FROM diagram_entries")
        .map_err(|e| fail("rows", &e))?;
    let mut found = statement.query([]).map_err(|e| fail("rows", &e))?;
    let mut rows = BTreeMap::new();
    while let Some(row) = found.next().map_err(|e| fail("rows", &e))? {
        let id: i64 = row.get(0).map_err(|e| fail("id", &e))?;
        let ignored: bool = row.get(1).map_err(|e| fail("ignored flag", &e))?;
        let value: rusqlite::types::Value = row.get(2).map_err(|e| fail("updated_at", &e))?;
        let updated_at = match value {
            rusqlite::types::Value::Integer(value) => value,
            rusqlite::types::Value::Text(text) => {
                text.parse().map_err(|_| fail("updated_at", &text))?
            }
            other => return Err(fail("updated_at", &format!("{other:?}"))),
        };
        rows.insert(id, (ignored, updated_at));
    }
    Ok(StoredFlags { rows, excluded })
}

/// The [`StoredRow`] of entry `id`.
fn stored_row(id: i32) -> Result<StoredRow, String> {
    let flags = stored_flags()?;
    let key = i64::from(id);
    let (ignored, updated_at) = flags
        .rows
        .get(&key)
        .copied()
        .ok_or_else(|| format!("entry {id} has no row in the library file"))?;
    Ok(StoredRow {
        ignored,
        excluded: flags.excluded.contains(&key),
        updated_at,
    })
}

/// A call for a design that is not listed writes to no row at all.
///
/// `act` is invoked with an id that no design has, then with another listed design than `id`. The
/// app does its writes in the order they were asked for, so once that second one is stored, a
/// wrong first one is stored too. `mark` is the flag `act` flips. Every row and every planner mark
/// apart from the second design's must be as before.
fn unknown_entry_writes_nothing(
    ui: &MainWindow,
    id: i32,
    name: &str,
    act: impl Fn(i32),
    mark: impl Fn(&StoredFlags, i64) -> bool,
) -> Result<(), String> {
    let before = stored_flags()?;
    let largest = before
        .rows
        .keys()
        .chain(&before.excluded)
        .max()
        .copied()
        .unwrap_or(0);
    let unknown = i32::try_from(largest.saturating_add(900_000))
        .map_err(|_| format!("no unused id above {largest}"))?;
    act(unknown);
    let witness = ui
        .global::<LibraryModel>()
        .get_diagram_list()
        .iter()
        .map(|row| row.id)
        .find(|&row| row != id)
        .ok_or("the library lists no second design")?;
    act(witness);
    let key = i64::from(witness);
    let was = mark(&before, key);
    let mut read = Ok(StoredFlags::default());
    let stored = reach("the toggle of another design is stored", WORKER, || {
        read = stored_flags();
        !matches!(&read, Ok(now) if mark(now, key) == was)
    });
    let after = read?;
    stored?;
    let ids = changed_elsewhere(&before, &after, key);
    if ids.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{name}({unknown}) for an entry in no row changed the design(s) {ids:?}"
        ))
    }
}

/// Toggles the "ignored" flag of the selected entry: the flag flips (an ignored row may also
/// leave the list while ignored rows are hidden) and the planner flag stays as it was. The
/// stored file agrees after a reopen: ignored flipped, planner mark unchanged and an unchanged
/// `updated_at`; a call for a design that is not listed writes to no row at all.
pub(in super::super) fn toggle_ignored(ui: &MainWindow) -> Result<(), String> {
    let mark = harness_support::message_mark();
    let id = selected_entry(ui);
    let (ignored, excluded) = row_flags(ui, id)
        .ok_or_else(|| format!("entry {id} is not in the library list before the toggle"))?;
    let stored_before = stored_row(id)?;
    if stored_before.ignored != ignored {
        return Err(format!(
            "before the toggle the list says ignored={ignored} but the file holds {stored_before:?}"
        ));
    }
    ui.global::<LibraryModel>().invoke_toggle_ignored(id);
    let flipped = wait_until(COMMIT_WAIT, || match row_flags(ui, id) {
        Some((now, _)) => now != ignored,
        None => !ignored,
    });
    if !flipped {
        return Err(format!(
            "invoked toggle_ignored({id}): the list left its ignored flag at {ignored} ({})",
            toast_text(mark)
        ));
    }
    if let Some((_, now)) = row_flags(ui, id)
        && now != excluded
    {
        return Err(format!(
            "invoked toggle_ignored({id}): the planner flag changed {excluded} -> {now}"
        ));
    }
    let stored_after = stored_row(id)?;
    if stored_after.ignored == ignored
        || stored_after.excluded != excluded
        || stored_after.updated_at != stored_before.updated_at
    {
        return Err(format!(
            "invoked toggle_ignored({id}): the file holds {stored_after:?}, expected ignored {} and an unchanged updated_at from {stored_before:?}",
            !ignored
        ));
    }
    unknown_entry_writes_nothing(
        ui,
        id,
        "toggle_ignored",
        |entry| ui.global::<LibraryModel>().invoke_toggle_ignored(entry),
        |flags, entry| {
            flags
                .rows
                .get(&entry)
                .is_some_and(|&(ignored, _)| ignored)
        },
    )
}

/// Excludes (or re-includes) the selected entry from the rough planner: the planner flag flips
/// and the ignored flag stays as it was. The stored file agrees after a reopen: planner mark
/// flipped, ignored flag unchanged and an unchanged `updated_at`. A call for a design that is
/// not listed writes to no row at all.
pub(in super::super) fn toggle_planner_excluded(ui: &MainWindow) -> Result<(), String> {
    let mark = harness_support::message_mark();
    let id = selected_entry(ui);
    let (ignored, excluded) = row_flags(ui, id)
        .ok_or_else(|| format!("entry {id} is not in the library list before the toggle"))?;
    let stored_before = stored_row(id)?;
    if stored_before.excluded != excluded {
        return Err(format!(
            "before the toggle the list says excluded={excluded} but the file holds {stored_before:?}"
        ));
    }
    ui.global::<LibraryModel>()
        .invoke_toggle_planner_excluded(id);
    let flipped = wait_until(COMMIT_WAIT, || {
        row_flags(ui, id).is_some_and(|(_, now)| now != excluded)
    });
    if !flipped {
        return Err(format!(
            "invoked toggle_planner_excluded({id}): the list left its planner flag at {excluded} ({})",
            toast_text(mark)
        ));
    }
    if let Some((now, _)) = row_flags(ui, id)
        && now != ignored
    {
        return Err(format!(
            "invoked toggle_planner_excluded({id}): the ignored flag changed {ignored} -> {now}"
        ));
    }
    let stored_after = stored_row(id)?;
    if stored_after.excluded == excluded
        || stored_after.ignored != ignored
        || stored_after.updated_at != stored_before.updated_at
    {
        return Err(format!(
            "invoked toggle_planner_excluded({id}): the file holds {stored_after:?}, expected excluded {} and an unchanged updated_at from {stored_before:?}",
            !excluded
        ));
    }
    unknown_entry_writes_nothing(
        ui,
        id,
        "toggle_planner_excluded",
        |entry| {
            ui.global::<LibraryModel>()
                .invoke_toggle_planner_excluded(entry);
        },
        |flags, entry| flags.excluded.contains(&entry),
    )
}
