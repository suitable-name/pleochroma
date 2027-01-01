//! Saved plans: the rough model, the settings and the ticked layouts of the planner,
//! stored in the library database and exchanged as `.psrd` files.
//!
//! The file format itself lives in `pleochroma_cut_core::rough_plan::saved` (shared with the
//! browser) and is re-exported here: [`dto`], [`convert`], [`axis`], [`format`] and
//! [`hull_base`] are its documents, validation and the header-first loader, and [`staleness`]
//! and [`naming`] its staleness check and plan names.
//!
//! - `sections` is the desktop's storage of the sections that travel with a plan but live in
//!   the library's side tables (its rough color and stone choices, schema versions 4 and 5),
//!   and `library_view` implements the staleness check's library over the shared database
//!   handle;
//! - [`store`] is the database table;
//! - [`list`], [`save`], [`open`] and [`transfer`] are the window's flows: the saved
//!   list, saving, opening and export/import. All database and file work runs on a
//!   worker thread ([`spawn_task`]); only the results are applied on the UI thread.

mod atomic;
mod clock;
#[cfg(test)]
pub use pleochroma_cut_core::rough_plan::saved::fixtures;
pub use pleochroma_cut_core::rough_plan::saved::{
    axis, convert, dto, format, hull_base, naming, positions, staleness,
};
#[cfg(feature = "ui-harness")]
pub mod harness_seed;
mod library_view;
mod list;
pub(super) mod open;
mod save;
mod sections;
mod source;
mod stone_choices;
pub mod store;
#[cfg(test)]
mod tests_axis;
#[cfg(test)]
pub(in crate::gui::rough_plan) mod tests_db;
#[cfg(test)]
mod tests_handlers;
#[cfg(test)]
mod tests_locks;
#[cfg(test)]
mod tests_mesh;
#[cfg(test)]
mod tests_open;
#[cfg(test)]
mod tests_replace;
#[cfg(test)]
mod tests_save;
#[cfg(test)]
mod tests_sections;
#[cfg(test)]
mod tests_stone_cap;
mod transfer;

use crate::gui::{background, messages::MessageKind};
use super::host::{Host, answer, on_host, on_owner};
use crate::RoughPlanModel;
use pleochroma_cut_core::rough_plan::saved::dto::DesignShape;
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    collections::BTreeMap,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// The shapes a loaded plan came with, for as long as its layouts are on screen: saving
/// them again must keep the shapes they were planned for, not today's.
struct LoadedFingerprints {
    /// The stored plan the layouts were loaded from.
    plan_id: i64,
    /// The stamp of the library the plan's file came from, which a re-save keeps: the
    /// entry ids the file still carries (designs that were not found here) belong to
    /// that library, not to this one.
    library_id: Option<u32>,
    /// The stored shape of each design, by the entry id the layouts now use.
    shapes: BTreeMap<i64, DesignShape>,
}

/// The value of `RoughPlanModel.results_tab` that shows the ranked layouts.
pub(super) const RESULTS_TAB_LAYOUTS: i32 = 0;

/// The value of `RoughPlanModel.results_tab` that shows the saved plans.
const RESULTS_TAB_SAVED: i32 = 1;

/// The saved plans' UI-thread state.
#[derive(Default)]
pub(super) struct SavedState {
    /// Bumped by every list refresh; an older answer is dropped.
    list_seq: u64,
    /// Bumped by every open or import; an older answer is dropped.
    pub(super) open_seq: u64,
    /// The stored shapes of the loaded plan, if one is on screen.
    loaded: Option<LoadedFingerprints>,
    /// The stored plan the current results belong to.
    source: Option<source::SourceBinding>,
    /// The plan the newest open asked for; `None` for an import.
    opening: Option<i64>,
    /// Whether the banner is to be shown when the opened plan's rows arrive.
    banner_due: bool,
    /// The save that waits for the answer to "Replace Saved Plan?", if that is asked.
    pending_save: Option<save::PendingSave>,
}

impl SavedState {
    /// The stored plan the shown layouts were loaded from, if they were.
    #[cfg(test)]
    #[must_use]
    pub(super) fn loaded_plan_id(&self) -> Option<i64> {
        self.loaded.as_ref().map(|loaded| loaded.plan_id)
    }

    /// The rough the shown layouts were saved with, if they were loaded.
    #[cfg(test)]
    #[must_use]
    pub(super) fn source_model(&self) -> Option<&pleochroma_cut_core::rough_plan::RoughModel> {
        self.source.as_ref().map(|source| &source.model)
    }

    /// The stored plan the layouts belong to, with the name it has now.
    #[must_use]
    pub(in crate::gui::rough_plan) fn source_plan(&self) -> Option<(i64, &str)> {
        self.source
            .as_ref()
            .map(|source| (source.row.id, source.name.as_str()))
    }

    pub(super) fn forget_source(&mut self) -> bool {
        self.source = None;
        self.loaded.take().is_some()
    }
}

/// Registers the save, open, rename, delete, export and import callbacks on the planner
/// window and fills the saved list.
pub(super) fn setup_saved_callbacks(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    model.on_begin_save(|selected_only| on_host(|host| save::begin_save(host, selected_only)));
    model.on_confirm_save(|| on_host(save::confirm_save));
    model.on_confirm_overwrite(|replace| on_host(|host| save::confirm_overwrite(host, replace)));
    model.on_open_saved(|id| on_host(|host| open::open_saved(host, i64::from(id))));
    model.on_rename_saved(|id, name| {
        on_host(|host| list::rename_saved(host, i64::from(id), &name));
    });
    model.on_delete_saved(|id| on_host(|host| list::delete_saved(host, i64::from(id))));
    model.on_export_saved(|id| on_host(|host| transfer::export_saved(host, i64::from(id))));
    model.on_import_saved(|| on_host(transfer::import_saved));
    list::refresh_list(host);
}

/// The text of a library error with every cause below it, joined by ": ".
fn reason(error: &anyhow::Error) -> String {
    format!("{error:#}")
}

/// Reads the library in one read transaction, on a connection of its own when the library is a
/// file (worker thread). `read` must not write and must not start a transaction.
fn read_library<T>(
    db: &Mutex<Database>,
    read: impl FnOnce(&Database) -> Result<T, String>,
) -> Result<T, String> {
    Database::with_read_connection_for(crate::gui::reader_path().as_deref(), db, |library| {
        library.in_read_snapshot(read)
    })
    .map_err(|error| format!("{error:#}"))?
}

/// Runs `work` on a worker thread with the database handle, then `done` with its result
/// on the UI thread.
///
/// `done` runs exactly once while the window lives, never inside this call: a refused
/// thread and a panic in `work` reach it as an error that starts with `what` ("The plan
/// could not be saved").
fn spawn_task<T: Send + 'static>(
    host: &Host,
    what: &'static str,
    work: impl FnOnce(&Mutex<Database>) -> Result<T, String> + Send + 'static,
    done: impl FnOnce(&Rc<Host>, Result<T, String>) + 'static,
) {
    let (db, owner) = (Arc::clone(&host.db), Arc::clone(&host.owner));
    background::run_in_background(
        "rough-saved",
        &host.window,
        move || work(&db),
        move |_window, answer| {
            let answer = background::settled(answer, what);
            on_owner(&owner, |host| done(host, answer));
        },
    );
}

/// Shows `message` as the window's error line.
pub(in crate::gui::rough_plan) fn show_error(host: &Host, message: &str) {
    host.window
        .global::<RoughPlanModel>()
        .set_error_text(message.into());
}

/// Shows `message` as the window's neutral status line.
pub(in crate::gui::rough_plan) fn show_status(host: &Host, message: &str) {
    let model = host.window.global::<RoughPlanModel>();
    model.set_status_text(message.into());
    model.set_status_level(0);
}

/// Shows `message` as the window's status line in the warning color (a staleness note).
fn show_warning(host: &Host, message: &str) {
    let model = host.window.global::<RoughPlanModel>();
    model.set_status_text(message.into());
    model.set_status_level(1);
}

/// Tells the user something finished: a message in the planner while it is open, else in the
/// window the cutter works in, and the planner's status line.
pub(in crate::gui::rough_plan) fn announce(host: &Host, message: &str, kind: MessageKind) {
    answer(host, message, kind);
    show_status(host, message);
}

#[cfg(test)]
mod staleness_link_tests {
    use super::staleness::DesignStatus;
    use crate::gui::rough_plan::format::effective_id;
    use std::collections::BTreeMap;

    #[test]
    fn matching_is_one_step_without_following_or_merging_another_source_id() {
        let statuses = BTreeMap::from([
            (
                1,
                DesignStatus::MatchedByTitle {
                    resolved_entry_id: 2,
                },
            ),
            (
                2,
                DesignStatus::MatchedByTitle {
                    resolved_entry_id: 7,
                },
            ),
            (7, DesignStatus::Deleted),
        ]);
        assert_eq!(effective_id(&statuses, 1), Some(2));
        assert_eq!(effective_id(&statuses, 2), Some(7));
        assert_eq!(effective_id(&statuses, 7), None);
    }
}
