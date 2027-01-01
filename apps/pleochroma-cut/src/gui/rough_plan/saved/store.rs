//! The `saved_rough_plans` table: listing, renaming and deleting.
//!
//! Every function takes the shared database handle and holds its lock only for the database
//! calls; texts are parsed before or after, so a long list never blocks the library on the UI
//! thread. All of them are meant to run on a worker thread.

use super::{
    clock::current_unix_time,
    format::{checked_payload_with_name, plan_summary},
    naming::unique_plan_name,
};
use crate::local_time::WallClock;
use pleochroma_editor::rough_planner::saved_texts::name_taken_message;
use pleochroma_vault::{db::sqlite::Database, model::saved_rough_plan::SavedRoughPlan};
use std::sync::{Mutex, PoisonError};
use tracing::warn;

/// What the list shows for a plan whose payload cannot be read.
const UNREADABLE_SUMMARY: &str = "Saved plan";

/// One row of the saved list, ready to be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedPlan {
    /// The plan's id in the table.
    pub id: i64,
    /// The plan's name.
    pub name: String,
    /// "Pebble · Aquamarine · 3 layouts".
    pub summary: String,
    /// The creation date, "YYYY-MM-DD".
    pub date: String,
}

/// Runs `f` with the database locked.
fn with_db<T>(db: &Mutex<Database>, f: impl FnOnce(&Database) -> T) -> T {
    f(&db.lock().unwrap_or_else(PoisonError::into_inner))
}

/// The message for a plan that is not in the table (deleted in another window, say).
pub(super) fn gone_message(id: i64) -> String {
    format!("Saved rough plan #{id} no longer exists.")
}

/// Reads a stored plan for a list row that has no stored summary.
type ReadPlan<'a> = dyn FnMut(i64) -> Result<Option<SavedRoughPlan>, String> + 'a;

/// The summary of plan `id`, read from its payload once and stored so no later list reads
/// the payload again. `None` when the plan is gone; "Saved plan" (not stored, so a later
/// list tries again) when the read failed.
fn fill_summary(db: &Mutex<Database>, read_plan: &mut ReadPlan<'_>, id: i64) -> Option<String> {
    match read_plan(id) {
        Ok(Some(plan)) => {
            let summary = plan_summary(&plan.payload);
            if let Err(e) = with_db(db, |d| d.set_saved_rough_plan_summary(id, &summary)) {
                warn!("Rough planner: could not store the summary of saved plan {id}: {e:#}");
            }
            Some(summary)
        }
        Ok(None) => None,
        Err(e) => {
            warn!("Rough planner: could not read saved plan {id}: {e:#}");
            Some(UNREADABLE_SUMMARY.to_string())
        }
    }
}

/// Whether a stored summary can be shown as it is: it counts layouts, or it is the text of a
/// plan that cannot be read.
pub(super) fn is_usable_summary(summary: &str) -> bool {
    summary.ends_with(" layout") || summary.ends_with(" layouts") || summary == UNREADABLE_SUMMARY
}

/// [`list_saved`] with the payload reader spelled out: it is called for a row only when
/// the row has no stored summary, or one in other words, which is then written again.
pub(super) fn list_saved_with(
    db: &Mutex<Database>,
    read_plan: &mut ReadPlan<'_>,
) -> Result<Vec<ListedPlan>, String> {
    let metas = with_db(db, Database::list_saved_rough_plans)
        .map_err(|e| format!("Could not list the saved rough plans: {e:#}"))?;
    let mut rows = Vec::with_capacity(metas.len());
    for meta in metas {
        // An empty summary is as good as none: it is what a row written without one holds.
        let stored = meta.summary.filter(|summary| is_usable_summary(summary));
        let Some(summary) = stored.or_else(|| fill_summary(db, read_plan, meta.plan_id)) else {
            continue;
        };
        rows.push(ListedPlan {
            id: meta.plan_id,
            name: meta.name,
            summary,
            date: WallClock::at(meta.created_at).date_text(),
        });
    }
    Ok(rows)
}

/// Lists the stored plans, newest first, with a one-line summary each.
///
/// The summaries are stored with the plans, so no payload is read or parsed; a plan without a
/// usable stored summary is read once and gets one. Call it off the UI thread.
///
/// # Errors
///
/// Returns a message if the table cannot be listed. A plan whose payload cannot be read
/// is listed with the summary "Saved plan".
pub fn list_saved(db: &Mutex<Database>) -> Result<Vec<ListedPlan>, String> {
    list_saved_with(db, &mut |id| {
        with_db(db, |d| d.get_saved_rough_plan(id)).map_err(|e| super::reason(&e))
    })
}

/// Why a rename did not happen; each holds the finished sentence.
#[derive(Debug, PartialEq, Eq)]
pub enum RenameRefusal {
    /// The plan is not in the table.
    Gone(String),
    /// Another plan has the name.
    Taken(String),
    /// Anything else.
    Failed(String),
}

impl RenameRefusal {
    /// What the window says.
    #[must_use]
    pub fn sentence(&self) -> &str {
        match self {
            Self::Gone(sentence) | Self::Taken(sentence) | Self::Failed(sentence) => sentence,
        }
    }
}

/// Renames a stored plan: the table's name and the name inside the payload change in one
/// update, so an export, which writes the payload, always carries the current name. The
/// stored summary stays. A name another plan has is refused.
///
/// # Errors
///
/// Returns the refusal if the plan no longer exists, the name is taken or the update fails.
pub fn rename_saved(db: &Mutex<Database>, id: i64, new_name: &str) -> Result<(), RenameRefusal> {
    use super::atomic::{PlanRow, check_schema, named_ids, plan_names, plan_row};
    use crate::gui::vault_write::VaultWriter;
    use rusqlite::params;

    let failed = RenameRefusal::Failed;
    let (mut writer, expected) = with_db(db, |database| {
        let writer = VaultWriter::bind(database).map_err(|error| failed(super::reason(&error)))?;
        let plan = database
            .get_saved_rough_plan(id)
            .map_err(|error| failed(format!("Could not read rough plan #{id}: {error:#}")))?
            .ok_or_else(|| RenameRefusal::Gone(gone_message(id)))?;
        Ok::<_, RenameRefusal>((writer, PlanRow::from(plan)))
    })?;
    let payload = checked_payload_with_name(&expected.payload, new_name).map_err(failed)?;
    let free = with_db(db, |database| {
        writer.write(database, |tx| {
            check_schema(tx)?;
            if plan_row(tx, id)?.as_ref() != Some(&expected) {
                anyhow::bail!("The saved plan changed. Open the list again before renaming it");
            }
            if named_ids(tx, new_name)?.iter().any(|&other| other != id) {
                let names = plan_names(tx)?;
                let free = unique_plan_name(new_name, |name| names.contains(name));
                return Ok(Some(free));
            }
            tx.execute(
                "UPDATE saved_rough_plans SET name = ?1, payload = ?2, updated_at = ?3
                 WHERE plan_id = ?4",
                params![new_name, payload, current_unix_time(), id],
            )?;
            Ok(None)
        })
    })
    .map_err(|error| failed(format!("Could not rename rough plan #{id}: {error:#}")))?;
    free.map_or(Ok(()), |free| {
        Err(RenameRefusal::Taken(name_taken_message(new_name, &free)))
    })
}

/// Deletes a stored plan. Returns `false` when it was gone already.
///
/// # Errors
///
/// Returns a message if the delete fails.
pub fn delete_saved(db: &Mutex<Database>, id: i64) -> Result<bool, String> {
    // The plan's color, cached photos and pose choices go with it, in the library's one
    // transaction.
    let deleted = with_db(db, |d| d.delete_saved_rough_plan_with_children(id))
        .map_err(|e| format!("Could not delete rough plan #{id}: {e:#}"))?;
    Ok(deleted != 0)
}

/// This library's identity stamp (created on first use), or `None` when it cannot be read
/// or written; the plan is then saved without one and opens by the title check.
#[must_use]
#[cfg(feature = "ui-harness")]
pub fn library_stamp(db: &Mutex<Database>) -> Option<u32> {
    with_db(db, Database::library_stamp)
        .inspect_err(|e| warn!("Rough planner: could not read the library stamp: {e:#}"))
        .ok()
}
