//! One edit of a library row: the design it names, what it changes, the write in the queue of
//! the vault desk and what the window shows when it has landed.

use super::{EDIT_REFUSED, refresh_after_library_change, refused};
use crate::{
    DiagramItem, EditorModel, LibraryModel, MainWindow,
    bridge::library::source::LibrarySource,
    gui::{
        background::Lost,
        library::{
            detail::target::{CommittedDetail, PaneChange, follow_edit, local_revision},
            own_writes,
            row_write::{self, LIBRARY_REPLACED, OutOfDate, RowRevision},
        },
        messages::MessageKind,
        show_toast,
        vault_desk::{self, Vault},
        vault_write::VaultIdentity,
    },
};
use anyhow::{Context, Result, ensure};
use pleochroma_vault::db::sqlite::{Database, OwnWrites};
use rusqlite::Connection;
use slint::{ComponentHandle, Model};
use std::sync::{Arc, Mutex, PoisonError};

/// What an edit that was not stored is called in its message.
const NOT_CHANGED: &str = "The design could not be changed";

/// The design an edit names, as the window showed it. Plain values, so it can go to the writer
/// thread.
pub(super) struct RowTarget {
    pub(super) id: i64,
    pub(super) url: String,
    pub(super) revision: String,
    /// The title a list card showed; `None` for the committed detail.
    pub(super) title: Option<String>,
}

/// The listed row of `id`; `None` for a negative id.
pub(super) fn listed(ui: &MainWindow, id: i32) -> Option<DiagramItem> {
    ui.global::<LibraryModel>()
        .get_diagram_list()
        .iter()
        .find(|row| row.id == id && id >= 0)
}

impl RowTarget {
    pub(super) fn detail(ui: &MainWindow) -> Option<Self> {
        CommittedDetail::capture(ui).map(|detail| Self {
            id: detail.request.entry_id,
            url: detail.url.to_string(),
            revision: detail.revision.to_string(),
            title: None,
        })
    }

    pub(super) fn card(ui: &MainWindow, id: i32) -> Option<Self> {
        listed(ui, id).map(|card| Self {
            id: i64::from(card.id),
            url: card.row_url.to_string(),
            revision: card.row_revision.to_string(),
            title: Some(card.title.to_string()),
        })
    }

    fn check(&self, row: &RowRevision) -> Result<()> {
        if let Some(title) = &self.title {
            ensure!(*title == row.title, OutOfDate::Changed);
        }
        ensure!(
            self.url == row.url && self.revision == local_revision(row.updated_at),
            OutOfDate::Changed
        );
        Ok(())
    }
}

/// The wanted end of an edit.
#[derive(Clone, Debug)]
pub(super) enum RowEdit {
    Title(String),
    Shape(String),
    Ignored(bool),
    PlannerExcluded(bool),
    Tag { name: String, add: bool },
}

/// The other mark than the one `card` shows.
pub(super) const fn wanted_ignored(card: &DiagramItem) -> RowEdit {
    RowEdit::Ignored(!card.ignored)
}

/// The other planner mark than the one `card` shows.
pub(super) const fn wanted_exclusion(card: &DiagramItem) -> RowEdit {
    RowEdit::PlannerExcluded(!card.planner_excluded)
}

impl RowEdit {
    /// Writes the edit on `conn`; `false` when the row holds the wanted end already.
    fn apply(&self, conn: &Connection, id: i64) -> Result<bool> {
        match self {
            Self::Title(title) => {
                let title = title.trim();
                ensure!(!title.is_empty(), "Enter a design title");
                Database::rename_diagram_entry_conn(conn, id, title)
            }
            Self::Shape(shape) => {
                row_write::check_columns(
                    conn,
                    "diagram_details",
                    &[("entry_id", "INTEGER"), ("shape", "TEXT")],
                )?;
                Database::set_diagram_shape_conn(conn, id, Some(shape))
            }
            Self::Ignored(wanted) => {
                row_write::check_columns(conn, "diagram_entries", &[("ignored", "BOOLEAN")])?;
                Database::set_diagram_ignored_conn(conn, id, *wanted)
            }
            Self::PlannerExcluded(wanted) => {
                row_write::check_columns(
                    conn,
                    "diagram_planner_exclusions",
                    &[("entry_id", "INTEGER")],
                )?;
                if !*wanted {
                    row_write::check_cascades(conn, "diagram_planner_exclusions", &[])?;
                }
                Database::set_planner_excluded_conn(conn, id, *wanted)
            }
            Self::Tag { name, add } => {
                row_write::check_columns(conn, "tags", &[("id", "INTEGER"), ("name", "TEXT")])?;
                row_write::check_columns(
                    conn,
                    "diagram_tag_links",
                    &[("entry_id", "INTEGER"), ("tag_id", "INTEGER")],
                )?;
                if *add {
                    Database::add_tag_to_entry_conn(conn, id, name).map(|(_, new)| new)
                } else {
                    row_write::check_cascades(conn, "diagram_tag_links", &[])?;
                    Database::remove_tag_from_entry_conn(conn, id, name)
                }
            }
        }
    }

    /// What the edit changes in the detail pane.
    fn pane_change(&self) -> PaneChange {
        match self {
            Self::Title(title) => PaneChange::Title(title.trim().to_owned()),
            Self::Shape(shape) => PaneChange::Shape(shape.trim().to_owned()),
            Self::Ignored(_) | Self::PlannerExcluded(_) | Self::Tag { .. } => PaneChange::Nothing,
        }
    }
}

/// An edit that changed its row.
pub(super) struct Edited {
    pub(super) before: RowRevision,
    pub(super) after: RowRevision,
    pub(super) vault: Arc<VaultIdentity>,
    pub(super) journal: OwnWrites,
    pub(super) change: PaneChange,
}

/// What the window asked for, kept until the answer lands.
pub(super) struct Asking {
    pub(super) entry_id: i64,
    pub(super) planner: bool,
    pub(super) source_epoch: i32,
}

/// The revisions before and after a stored edit, and the vault that holds the row.
pub(super) type Stored = (RowRevision, RowRevision, Arc<VaultIdentity>);

/// Writes `edit` to the row of `target`, while the library is the `expected` one and the row
/// is still the one the window showed. `None` when nothing had to be written.
pub(super) fn apply_guarded_edit(
    db: &Database,
    target: &RowTarget,
    edit: &RowEdit,
    expected: &VaultIdentity,
) -> Result<Option<Stored>> {
    let mut writer = row_write::bind(db)?;
    let identity = writer.identity();
    ensure!(identity.as_ref() == expected, LIBRARY_REPLACED);
    let stored = writer.write(db, |conn| {
        row_write::check_entry_schema(conn)?;
        let row = RowRevision::read(conn, target.id)?.ok_or(OutOfDate::Gone)?;
        target.check(&row)?;
        if !edit.apply(conn, row.id)? {
            return Ok(None);
        }
        let updated = RowRevision::read(conn, row.id)?.context("The edit did not keep its row")?;
        Ok(Some((row, updated)))
    })?;
    // No library edit changes the design the row holds.
    Ok(stored.map(|(row, updated)| {
        own_writes::note(db, &row, &updated);
        (row, updated, identity)
    }))
}

/// The work of one edit on the writer thread.
pub(super) fn edit_job(
    vault: &Vault,
    target: &RowTarget,
    edit: &RowEdit,
    expected: &VaultIdentity,
) -> Result<Option<Edited>> {
    vault.write(|db| {
        let stored = apply_guarded_edit(db, target, edit, expected)?;
        Ok(stored.map(|(before, after, vault)| Edited {
            before,
            after,
            vault,
            journal: db.own_writes(),
            change: edit.pane_change(),
        }))
    })
}

#[derive(Clone)]
pub(super) struct RowEditor {
    db: Arc<Mutex<Database>>,
    source: Arc<Mutex<LibrarySource>>,
}

impl RowEditor {
    pub(super) fn new(db: &Arc<Mutex<Database>>, source: &Arc<Mutex<LibrarySource>>) -> Self {
        Self {
            db: Arc::clone(db),
            source: Arc::clone(source),
        }
    }

    /// Queues `edit` of `target` behind the writes asked for before it.
    pub(super) fn update(&self, ui: &MainWindow, target: RowTarget, edit: RowEdit) {
        if self
            .source
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_remote()
        {
            show_toast(ui, EDIT_REFUSED, MessageKind::Error);
            return;
        }
        let expected = match vault_desk::expected_identity() {
            Ok(expected) => expected,
            Err(error) => {
                show_toast(ui, &format!("{NOT_CHANGED}: {error}"), MessageKind::Error);
                return;
            }
        };
        let asked = Asking {
            entry_id: target.id,
            planner: matches!(edit, RowEdit::PlannerExcluded(_)),
            source_epoch: ui.global::<LibraryModel>().get_source_epoch(),
        };
        let pending = crate::gui::editor::native_io::pending_catalogue_edit(target.id, &expected);
        let editor = self.clone();
        vault_desk::write(
            ui,
            move |vault| edit_job(vault, &target, &edit, &expected),
            move |ui: &MainWindow, answer| {
                editor.land_edit(ui, &asked, answer);
                drop(pending);
            },
        );
    }

    /// Shows what an edit did. The open design follows its row, also when the window shows
    /// another library by now.
    pub(super) fn land_edit(
        &self,
        ui: &MainWindow,
        asked: &Asking,
        answer: Result<Result<Option<Edited>>, Lost>,
    ) {
        let edited = match answer {
            Ok(Ok(Some(edited))) => edited,
            Ok(Ok(None)) => return,
            Ok(Err(error)) => {
                refused(
                    ui,
                    &self.db,
                    &self.source,
                    asked.source_epoch,
                    asked.entry_id,
                    NOT_CHANGED,
                    &error,
                );
                return;
            }
            Err(lost) => {
                show_toast(ui, &lost.sentence(NOT_CHANGED), MessageKind::Error);
                return;
            }
        };
        if crate::gui::editor::native_io::rebind_catalogue_edit(
            &edited.journal,
            &edited.before,
            &edited.after,
            &edited.vault,
        ) {
            ui.global::<EditorModel>().set_is_dirty(true);
        }
        if asked.planner {
            crate::gui::rough_plan::exclusions_changed();
        }
        let model = ui.global::<LibraryModel>();
        if model.get_source_epoch() != asked.source_epoch {
            return;
        }
        // Only while it is still asked for: reading it again while another design loads would
        // take that selection back.
        let row = i32::try_from(asked.entry_id).unwrap_or(-1);
        if model.get_selected_entry_id() == row
            && model.get_requested_entry_id() == row
            && !follow_edit(ui, &edited.change, &edited.after)
        {
            model.invoke_select_diagram(row);
        }
        refresh_after_library_change(ui, &self.db, &self.source);
    }
}
