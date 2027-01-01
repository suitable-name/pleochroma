//! The delete of a library row: the question and the delete itself, both in the write queue
//! of the vault desk, so the question sees an edit made just before it.

use super::{is_listed_card, refresh_after_library_change, refused};
use crate::{
    LibraryModel, MainWindow,
    bridge::{
        library::source::LibrarySource,
        render_thread::{PlanesOwner, RenderContext},
    },
    gui::{
        background::{Asked, Lost, Question},
        library::{
            detail::target::{CommittedDetail, local_revision},
            row_write::{self, LIBRARY_REPLACED, OutOfDate, RowRevision},
        },
        messages::MessageKind,
        show_toast,
        vault_desk::{self, Vault},
        vault_write::{VaultIdentity, VaultWriter},
    },
};
use anyhow::{Result, ensure};
use pleochroma::geometry::cuts::StandardGemCuts;
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model, SharedString};
use std::sync::{Arc, Mutex, PoisonError};

/// Why a design of a remote library cannot be deleted; `LibraryModel.delete_reason` says the
/// same.
pub(super) const DELETE_REFUSED: &str = "Switch to the local library to delete a design.";

/// What a delete that did not happen is called in its message.
const NOT_DELETED: &str = "The design could not be deleted";

/// Both delete entry points ask Rust to bind a fresh local row before showing its title.
pub fn setup_delete_callback(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let choice = Arc::new(DeleteContext::new(db, source, render_ctx));
    let selected_choice = Arc::clone(&choice);
    let weak = ui.as_weak();
    ui.global::<LibraryModel>().on_delete_diagram(move || {
        if let Some(ui) = weak.upgrade()
            && let Some(target) = CommittedDetail::capture(&ui)
        {
            selected_choice.ask(&ui, target.request.entry_id, Some(target));
        }
    });
    let weak = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_delete_entry(move |id: i32, title: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            // This is the row-context-menu entry point. Its arguments must identify a visible card.
            let model = ui.global::<LibraryModel>();
            if is_listed_card(&model.get_diagram_list(), id, &title) {
                choice.ask(&ui, i64::from(id), None);
            }
        });
}

pub(super) struct DeleteContext {
    db: Arc<Mutex<Database>>,
    source: Arc<Mutex<LibrarySource>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    /// A second click replaces the question of the first.
    pub(super) question: Question,
}

impl DeleteContext {
    pub(super) fn new(
        db: &Arc<Mutex<Database>>,
        source: &Arc<Mutex<LibrarySource>>,
        render_ctx: &Arc<Mutex<RenderContext>>,
    ) -> Self {
        Self {
            db: Arc::clone(db),
            source: Arc::clone(source),
            render_ctx: Arc::clone(render_ctx),
            question: Question::default(),
        }
    }

    pub(super) fn ask(
        self: &Arc<Self>,
        ui: &MainWindow,
        id: i64,
        target: Option<CommittedDetail>,
    ) {
        if refuse_delete_while_remote(ui, &self.source) {
            return;
        }
        let Some(expected) = expected_vault(ui) else {
            return;
        };
        let asked = self.question.ask();
        let epoch = ui.global::<LibraryModel>().get_source_epoch();
        let context = Arc::clone(self);
        let bound = target.clone();
        vault_desk::write(
            ui,
            move |vault| question_job(vault, id, bound.as_ref(), &expected),
            move |ui: &MainWindow, answer| {
                context.land_question(ui, &asked, epoch, id, target, answer);
            },
        );
    }

    /// Asks "Delete Design?" while the question is still wanted and still names what is shown.
    pub(super) fn land_question(
        self: &Arc<Self>,
        ui: &MainWindow,
        asked: &Asked,
        epoch: i32,
        entry_id: i64,
        target: Option<CommittedDetail>,
        answer: Result<Result<RowRevision>, Lost>,
    ) {
        if !asked.still_wanted() {
            return;
        }
        let row = match answer {
            Ok(Ok(row)) => row,
            Ok(Err(error)) => {
                refused(ui, &self.db, &self.source, epoch, entry_id, NOT_DELETED, &error);
                return;
            }
            Err(lost) => {
                show_toast(ui, &lost.sentence(NOT_DELETED), MessageKind::Error);
                return;
            }
        };
        if !still_confirmable(ui, epoch, target.as_ref(), row.id) {
            return;
        }
        let context = Arc::clone(self);
        let question = delete_question(&row.title);
        crate::gui::editor::native_io::ask_write_confirm(
            ui,
            "Delete Design?",
            question,
            "Delete",
            None,
            move |ui| {
                if !still_confirmable(ui, epoch, target.as_ref(), row.id) {
                    show_toast(
                        ui,
                        "The library selection changed. Confirm deletion again.",
                        MessageKind::Error,
                    );
                    return;
                }
                context.delete(ui, row);
            },
        );
    }

    /// Queues the delete of the confirmed `row`.
    fn delete(self: &Arc<Self>, ui: &MainWindow, row: RowRevision) {
        if refuse_delete_while_remote(ui, &self.source) {
            return;
        }
        let Some(expected) = expected_vault(ui) else {
            return;
        };
        let context = Arc::clone(self);
        let confirmed = row.clone();
        let epoch = ui.global::<LibraryModel>().get_source_epoch();
        vault_desk::write(
            ui,
            move |vault| delete_job(vault, &confirmed, &expected),
            move |ui: &MainWindow, answer| context.land_delete(ui, epoch, &row, answer),
        );
    }

    /// What follows the delete of `row`.
    pub(super) fn land_delete(
        &self,
        ui: &MainWindow,
        asked_epoch: i32,
        row: &RowRevision,
        answer: Result<Result<()>, Lost>,
    ) {
        match answer {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                refused(
                    ui,
                    &self.db,
                    &self.source,
                    asked_epoch,
                    row.id,
                    NOT_DELETED,
                    &error,
                );
                return;
            }
            Err(lost) => {
                show_toast(ui, &lost.sentence(NOT_DELETED), MessageKind::Error);
                return;
            }
        }
        let Ok(entry_id) = i32::try_from(row.id) else {
            return;
        };
        // Only the selected design's detail pane is cleared. Deleting another row leaves the
        // selected design on screen.
        if ui.global::<LibraryModel>().get_requested_entry_id() == entry_id {
            crate::gui::library::detail::clear_current_detail_display(ui);
        }
        let reclaimed = {
            let mut ctx = RenderContext::lock(&self.render_ctx);
            // Only reset the traced geometry when the deleted row is the one whose planes are
            // loaded: resetting unconditionally would throw away an unrelated design.
            let owns_deleted_row = matches!(
                ctx.planes_owner,
                PlanesOwner::Catalogue { entry_id: owned } if owned == row.id
            );
            if owns_deleted_row {
                ctx.claim_active_planes(
                    Arc::new(StandardGemCuts::standard_round_brilliant()),
                    None,
                    PlanesOwner::Builtin,
                );
                ctx.dirty = true;
            }
            owns_deleted_row.then_some(ctx.planes_owner)
        };
        // Told after the lock is released, like every other claim on this thread.
        if let Some(owner) = reclaimed {
            crate::gui::editor::push_viewport_owner(ui, owner);
        }
        crate::gui::batch::preview_cache::invalidate_committed(ui, row.id);
        show_toast(ui, "Design deleted.", MessageKind::Info);
        refresh_after_library_change(ui, &self.db, &self.source);
    }
}

/// The library of this window; says why when it has none.
fn expected_vault(ui: &MainWindow) -> Option<Arc<VaultIdentity>> {
    vault_desk::expected_identity()
        .inspect_err(|error| {
            show_toast(ui, &format!("{NOT_DELETED}: {error}"), MessageKind::Error);
        })
        .ok()
}

/// Whether the question of `epoch` about row `id` still names what the window shows.
fn still_confirmable(
    ui: &MainWindow,
    epoch: i32,
    target: Option<&CommittedDetail>,
    id: i64,
) -> bool {
    let model = ui.global::<LibraryModel>();
    let card_listed = model
        .get_diagram_list()
        .iter()
        .any(|item| i64::from(item.id) == id);
    confirmation_is_current(
        epoch,
        model.get_source_epoch(),
        target.map(|target| target.is_current(ui)),
        card_listed,
    )
}

/// Whether a delete confirmation asked in `asked_epoch` may still delete. A source switch bumps
/// the epoch, so a numeric id that now names another source's record never inherits an old
/// confirmation. A detail-bound ask must still be the committed detail (`Some(true)`); a card ask
/// must still be listed.
pub(super) fn confirmation_is_current(
    asked_epoch: i32,
    current_epoch: i32,
    detail_is_current: Option<bool>,
    card_listed: bool,
) -> bool {
    asked_epoch == current_epoch && detail_is_current.unwrap_or(card_listed)
}

/// The work of the question: the row as it is, in the library the window shows.
pub(super) fn question_job(
    vault: &Vault,
    id: i64,
    target: Option<&CommittedDetail>,
    expected: &VaultIdentity,
) -> Result<RowRevision> {
    vault.write(|db| {
        let (writer, row) = bind_delete(db, id, target)?;
        ensure!(writer.identity().as_ref() == expected, LIBRARY_REPLACED);
        Ok(row)
    })
}

/// The work of the delete; a row that changed since the question is refused.
pub(super) fn delete_job(vault: &Vault, row: &RowRevision, expected: &VaultIdentity) -> Result<()> {
    vault.write(|db| {
        let mut writer = row_write::bind(db)?;
        ensure!(writer.identity().as_ref() == expected, LIBRARY_REPLACED);
        checked_delete(&mut writer, db, row)
    })
}

pub(super) fn bind_delete(
    db: &Database,
    id: i64,
    target: Option<&CommittedDetail>,
) -> Result<(VaultWriter, RowRevision)> {
    let writer = row_write::bind(db)?;
    let row = writer.read(db, |conn| {
        row_write::check_entry_schema(conn)?;
        Ok(RowRevision::read(conn, id)?.ok_or(OutOfDate::Gone)?)
    })?;
    if let Some(target) = target {
        ensure!(
            target.revision == local_revision(row.updated_at).as_str()
                && target.url == row.url.as_str(),
            OutOfDate::Changed
        );
    }
    Ok((writer, row))
}

pub(super) fn checked_delete(
    writer: &mut VaultWriter,
    db: &Database,
    row: &RowRevision,
) -> Result<()> {
    writer.write(db, |tx| {
        row_write::check_entry_schema(tx)?;
        row_write::check_columns(
            tx,
            "library_mirror_state",
            &[("url", "TEXT"), ("deleted_locally", "INTEGER")],
        )?;
        row_write::check_cascades(
            tx,
            "diagram_entries",
            &[
                ("diagram_details", "entry_id"),
                ("diagram_previews", "entry_id"),
                ("diagram_tilt_curves", "entry_id"),
                ("diagram_solid_extents", "entry_id"),
                ("diagram_solid_hull", "entry_id"),
                ("ri_ranges", "entry_id"),
                ("diagram_planner_exclusions", "entry_id"),
                ("diagram_frosting", "entry_id"),
                ("diagram_tag_links", "entry_id"),
                ("diagram_preview_axes", "entry_id"),
                ("diagram_surface_finish", "entry_id"),
                ("diagram_edge_abrasion", "entry_id"),
                ("diagram_inclusion_effects", "entry_id"),
            ],
        )?;
        row_write::check_cascades(
            tx,
            "diagram_details",
            &[
                ("angle_settings", "detail_id"),
                ("attached_files", "detail_id"),
            ],
        )?;
        row.require(tx)?;
        Database::delete_diagram_entry_conn(tx, row.id)
    })
}

/// The question the context menu's delete asks, naming the design.
pub(super) fn delete_question(title: &str) -> String {
    let title = title.trim();
    let name = if title.is_empty() {
        "This design".to_string()
    } else {
        format!("\u{201c}{title}\u{201d}")
    };
    format!(
        "{name} and the files attached to it will be removed from your library. \
         This cannot be undone."
    )
}

/// Shows the "switch to the local library" toast and returns `true` while a remote library is
/// browsed.
fn refuse_delete_while_remote(ui: &MainWindow, source: &Arc<Mutex<LibrarySource>>) -> bool {
    let remote = source
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_remote();
    if remote {
        show_toast(ui, DELETE_REFUSED, MessageKind::Error);
    }
    remote
}

#[cfg(test)]
mod tests;
