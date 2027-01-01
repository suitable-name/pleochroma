//! The in-window write-confirm dialog that replaces blocking native dialogs on write paths.
//!
//! [`decide_write_status`] makes the decision and [`ask_write_confirm`] shows the dialog
//! (`EditorModel.write_confirm_*`) and stashes the continuation.

use super::attachment_destination::check_destination;
use crate::gui::messages::MessageKind;
use crate::{
    EditorModel, MainWindow,
    gui::{
        background::{self, Lost},
        show_toast, window_thread,
    },
    publish::{FinalTarget, design_destination_problem, destination_problem},
    settings::SettingsPersister,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use slint::ComponentHandle;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

use tracing::warn;

// --- In-window write confirmations ---

/// [`decide_write_status`]'s outcome -- pure decision from a design's own status,
/// no dialog shown yet.
pub(super) enum StatusDecision {
    /// `design.status()` names no problem -- proceed without asking.
    Fine,
    /// A real problem exists; the cutter must be asked before writing. Carries the
    /// same message the confirm dialog shows (and, if accepted, the message
    /// [`pleochroma_editor::files::headers_with_closure_marker`] stamps into the written file).
    NeedsConfirm(String),
}

/// Decides whether a design can be written based on its status: takes an
/// already-resolved solve (see `resolve_solve_at`) instead of solving `design`
/// itself, upholding the principle that the UI thread never solves.
/// `solved`'s `Err` side is the stringified solve error (`MissingAnchor`'s own
/// `Display`, via `DesignSolveError`'s -- see `resolve_solve_at`'s own doc
/// comment).
#[must_use]
pub(super) fn decide_write_status(
    design: &Design,
    solved: Result<&[SolvedTier], &str>,
) -> StatusDecision {
    match solved {
        Ok(solved) => {
            let (message, is_problem) =
                crate::gui::editor::state::status_text_and_is_problem_from_solved(design, solved);
            if is_problem {
                StatusDecision::NeedsConfirm(message)
            } else {
                StatusDecision::Fine
            }
        }
        Err(missing) => StatusDecision::NeedsConfirm(missing.to_string()),
    }
}

/// The question a Save asks when another program changed the design's own file: the heading,
/// the message and the button.
pub(super) fn changed_on_disk_question(path: &Path) -> (&'static str, String, &'static str) {
    let file = path.display();
    (
        "File Changed on Disk",
        format!(
            "'{file}' was changed by another program since this design was opened or last saved. \
             Replace it? The file as it is now is kept as '{file}.bak'."
        ),
        "Replace File",
    )
}

/// [`ask_write_confirm`]'s stashed continuation.
struct PendingWriteConfirm {
    window: slint::Weak<MainWindow>,
    heading: String,
    message: String,
    primary_label: String,
    on_accept: Box<dyn FnOnce(&MainWindow)>,
    /// Runs when the question closes without accepting (Cancel, Escape, the close button or the
    /// backdrop). Never runs when the window is released.
    on_decline: Box<dyn FnOnce(&MainWindow)>,
    /// The [`AppSettings::suppressed_confirmations`] key this prompt offers
    /// "Don't ask again" under, if any -- read (alongside
    /// `EditorModel.write_confirm_dont_ask`'s own live checkbox state) by
    /// `setup_write_confirm_dialog_callbacks`'s accept handler, to decide whether
    /// to persist the suppression before running [`Self::on_accept`].
    suppress_key: Option<&'static str>,
}

impl PendingWriteConfirm {
    fn is_for(&self, ui: &MainWindow) -> bool {
        self.window
            .upgrade()
            .is_some_and(|owner| std::ptr::eq(owner.window(), ui.window()))
    }
}

/// Stable [`AppSettings::suppressed_confirmations`] keys for the suppressible write-confirm
/// prompt. The unsaved-changes, fingerprint and gear-remap guards have their own
/// `ConfirmActionDialog` mounts without "Don't ask again": suppressing one of them could
/// lose data, while suppressing this prompt only skips a header note.
pub(super) mod confirm_keys {
    /// `finish_native_save`/the Export `.asc` path's "this design is not
    /// a closed solid" prompt.
    pub(in crate::gui::editor::native_io) const NOT_CLOSED_SOLID: &str =
        "write_confirm.not_closed_solid";
}

/// Reads whether the confirm prompt named `key` is currently suppressed, from the
/// application's [`SettingsPersister`] (the handle installed by `gui::main_window`; see
/// [`SettingsPersister::install_for_this_thread`]) so a suppression chosen earlier in
/// this same session counts immediately. With no persister installed nothing is
/// suppressed, so the prompt is shown.
fn confirm_is_suppressed(key: &str) -> bool {
    SettingsPersister::installed_for_this_thread()
        .is_some_and(|persister| persister.snapshot().settings.is_confirm_suppressed(key))
}

/// Records that the confirm prompt named `key` should not be shown again.
///
/// The choice goes through the [`SettingsPersister`], never straight into the
/// settings file: the persister's in-memory snapshot is what every close path flushes
/// over the file, so a suppression written around it would be erased on exit. The
/// in-memory update is synchronous (the very next `confirm_is_suppressed` sees it);
/// only the disk write is debounced, and a failed write only means the NEXT
/// save/export asks again -- never that this save/export itself failed or that any
/// design data was lost.
fn suppress_confirm_permanently(key: &'static str) {
    let Some(persister) = SettingsPersister::installed_for_this_thread() else {
        warn!("No settings persister is installed; not suppressing the prompt `{key}`");
        return;
    };
    persister.update(|file| file.settings.suppress_confirm(key));
}

crate::gui::window_local::window_local! {
    /// The questions waiting for an answer, oldest first. The first one is on screen. Empty
    /// while the dialog is closed.
    static PENDING_WRITE_CONFIRM: VecDeque<PendingWriteConfirm>, holds: |list| !list.is_empty();
}

/// Forgets a write-confirm continuation a previous main window left stashed (it closes over
/// that window's save context). See `gui::window_release`.
pub(super) fn release_window_state() {
    drop(PENDING_WRITE_CONFIRM.take());
}

/// Opens the shared in-window write-confirm dialog (`EditorModel.write_confirm_*`,
/// mounted in `ui/app.slint`) and stashes `on_accept` to run once the cutter
/// accepts. A decline (Cancel) drops it with no toast; [`ask_write_confirm_or`] is for a caller
/// that has something to do then.
///
/// Reused by `gui::library::local::import`'s "Update Existing Designs?" question
/// (see that module's own `confirm_collisions_then`). `EditorModel.write_confirm_*`
/// is a plain global with no notion of which caller is asking, so there is nothing
/// import-specific this dialog needs to know; only this function (and the
/// `PENDING_WRITE_CONFIRM` continuation it stashes) is reachable from outside this
/// module.
///
/// `suppress_key`: `Some` offers "Don't ask again" (`ConfirmActionDialog.
/// show_dont_ask`), persisting the choice via [`suppress_confirm_permanently`] the
/// moment the cutter accepts WITH the checkbox ticked -- and, before even opening
/// the dialog, skips it entirely (runs `on_accept` immediately) if this same key
/// was already suppressed on an earlier run. `None` keeps asking every time,
/// with no checkbox shown at all.
pub(in crate::gui) fn ask_write_confirm(
    ui: &MainWindow,
    heading: &str,
    message: String,
    primary_label: &str,
    suppress_key: Option<&'static str>,
    on_accept: impl FnOnce(&MainWindow) + 'static,
) {
    if suppress_key.is_some_and(confirm_is_suppressed) {
        on_accept(ui);
        return;
    }
    queue_write_confirm(
        ui,
        PendingWriteConfirm {
            window: ui.as_weak(),
            heading: heading.to_owned(),
            message,
            primary_label: primary_label.to_owned(),
            on_accept: Box::new(on_accept),
            on_decline: Box::new(|_| {}),
            suppress_key,
        },
    );
}

/// [`ask_write_confirm`] with a continuation for the decline as well: exactly one of
/// `on_accept` and `on_decline` runs, unless the window is released first. It cannot be
/// suppressed.
pub(in crate::gui) fn ask_write_confirm_or(
    ui: &MainWindow,
    heading: &str,
    message: String,
    primary_label: &str,
    on_accept: impl FnOnce(&MainWindow) + 'static,
    on_decline: impl FnOnce(&MainWindow) + 'static,
) {
    queue_write_confirm(
        ui,
        PendingWriteConfirm {
            window: ui.as_weak(),
            heading: heading.to_owned(),
            message,
            primary_label: primary_label.to_owned(),
            on_accept: Box::new(on_accept),
            on_decline: Box::new(on_decline),
            suppress_key: None,
        },
    );
}

/// Puts `question` behind the `waiting` ones. `true` when none was waiting before, so it is the
/// one to show now.
fn ask_in_order<T>(waiting: &mut VecDeque<T>, question: T) -> bool {
    let first = waiting.is_empty();
    waiting.push_back(question);
    first
}

/// Takes the first of the `waiting` questions when `is_ours` holds for it, else nothing.
fn answer_first<T>(waiting: &mut VecDeque<T>, is_ours: impl Fn(&T) -> bool) -> Option<T> {
    if waiting.front().is_some_and(is_ours) {
        waiting.pop_front()
    } else {
        None
    }
}

/// Queues `question` and shows it when no other one is up.
fn queue_write_confirm(ui: &MainWindow, question: PendingWriteConfirm) {
    if PENDING_WRITE_CONFIRM.with_mut(|pending| ask_in_order(pending, question)) {
        show_next_write_confirm(ui);
    }
}

/// What [`approve_final_path`] does with a destination: the window-free decision.
pub(super) enum FinalApproval {
    /// Nothing is replaced: write at once.
    Write(FinalTarget),
    /// An existing file (and its backup) would be replaced: ask first. A decline drops the target
    /// without a write, so both files stay as they are.
    Ask {
        heading: &'static str,
        accept_label: &'static str,
        message: String,
        target: FinalTarget,
    },
    /// The destination cannot be used; the sentence is the toast.
    Refuse(String),
}

/// A destination the cutter picked in a file dialog.
pub(super) struct PickedDestination {
    /// The name as the dialog gave it.
    pub(super) picked: PathBuf,
    /// The name that will be written, with the extension of the format.
    pub(super) path: PathBuf,
    /// Whether a `.bak` is written beside it.
    pub(super) native_backup: bool,
    /// The open library file, which no export may replace.
    pub(super) library: Option<PathBuf>,
    /// Whether the dialog asked about an existing file before it gave the name.
    pub(super) dialog_asked: bool,
}

/// Looks at the destination once and decides how [`approve_final_path`] proceeds. It reads the
/// disk, so it runs on a worker.
///
/// The window asks only what the dialog did not: about a file under a name the dialog did not
/// show, and about a backup that would be replaced.
pub(super) fn plan_final_path(picked: &PickedDestination) -> FinalApproval {
    window_thread::note_blocking("a look at a destination");
    let path = &picked.path;
    if let Err(sentence) = check_destination(path, picked.library.as_deref()) {
        return FinalApproval::Refuse(sentence);
    }
    let target = match FinalTarget::observe(path.clone(), picked.native_backup) {
        Ok(target) => target,
        Err(error) => {
            let sentence = if picked.native_backup {
                design_destination_problem(path, &error)
            } else {
                destination_problem(path, &error)
            };
            return FinalApproval::Refuse(sentence);
        }
    };
    if !target.needs_overwrite_confirm() {
        return FinalApproval::Write(target);
    }
    let name_was_shown = picked.dialog_asked && picked.picked == *path;
    let backup = target.confirmed_backup();
    if name_was_shown {
        let Some(backup) = backup else {
            return FinalApproval::Write(target);
        };
        return FinalApproval::Ask {
            heading: "Replace the Backup Too?",
            accept_label: "Replace Both",
            message: format!(
                "The backup {} holds an earlier version of this design. Saving replaces it \
                 with the version that is in the file now.",
                backup.display()
            ),
            target,
        };
    }
    let message = backup.map_or_else(
        || format!("Replace the existing file at {}?", path.display()),
        |backup| {
            format!(
                "Replace the existing file at {} and its backup at {}?",
                path.display(),
                backup.display()
            )
        },
    );
    FinalApproval::Ask {
        heading: "Replace Existing File?",
        accept_label: "Replace File",
        message,
        target,
    }
}

/// The continuation `approve_final_path` stashes behind "Replace Existing File?": accepting
/// hands the observed `target` to `on_accept`; dropping it unrun (a decline) drops the target
/// with it, so nothing can write to the destination afterwards. Generic over the window so a test
/// can run both answers without one.
pub(super) fn on_replace_accepted<W: ?Sized + 'static>(
    target: FinalTarget,
    on_accept: impl FnOnce(&W, FinalTarget) + 'static,
) -> impl FnOnce(&W) + 'static {
    move |window| on_accept(window, target)
}

/// Approves the destination `picked`: a worker looks at the disk ([`plan_final_path`]) and the
/// window only asks. Nothing is written when the destination is refused or the question is
/// declined: `on_accept` is dropped then, with everything it holds.
pub(super) fn approve_final_path(
    ui: &MainWindow,
    picked: PickedDestination,
    on_accept: impl FnOnce(&MainWindow, FinalTarget) + 'static,
) {
    background::run_in_background(
        "destination-check",
        ui,
        move || plan_final_path(&picked),
        move |ui: &MainWindow, answer| {
            land_destination_check(ui, answer, on_accept);
        },
    );
}

/// What the window does with the answer of the look at a destination.
fn land_destination_check(
    ui: &MainWindow,
    answer: Result<FinalApproval, Lost>,
    on_accept: impl FnOnce(&MainWindow, FinalTarget) + 'static,
) {
    match answer {
        Ok(FinalApproval::Write(target)) => on_accept(ui, target),
        Ok(FinalApproval::Ask {
            heading,
            accept_label,
            message,
            target,
        }) => ask_write_confirm(
            ui,
            heading,
            message,
            accept_label,
            None,
            on_replace_accepted(target, on_accept),
        ),
        Ok(FinalApproval::Refuse(sentence)) => {
            show_toast(ui, &sentence, MessageKind::Error);
        }
        Err(lost) => {
            show_toast(
                ui,
                &lost.sentence("The destination could not be checked"),
                MessageKind::Error,
            );
        }
    }
}

fn take_visible_confirm(ui: &MainWindow) -> Option<PendingWriteConfirm> {
    PENDING_WRITE_CONFIRM.with_mut(|pending| answer_first(pending, |front| front.is_for(ui)))
}

fn show_next_write_confirm(ui: &MainWindow) {
    let details = PENDING_WRITE_CONFIRM.with(|pending| {
        pending.front()
            .filter(|pending| pending.is_for(ui))
            .map(|pending| {
                (
                    pending.heading.clone(),
                    pending.message.clone(),
                    pending.primary_label.clone(),
                    pending.suppress_key,
                )
            })
    });
    let model = ui.global::<EditorModel>();
    if let Some((heading, message, label, key)) = details {
        model.set_write_confirm_heading(heading.into());
        model.set_write_confirm_message(message.into());
        model.set_write_confirm_primary_label(label.into());
        model.set_write_confirm_show_dont_ask(key.is_some());
        model.set_write_confirm_dont_ask(false);
        model.set_write_confirm_open(true);
    } else {
        model.set_write_confirm_open(false);
    }
}

/// Registers the write-confirm dialog's own two callbacks -- bundled into
/// [`setup_save_native_callback`] (called exactly once, like every other `setup_*`
/// entry point here) rather than given its own, the same reasoning
/// [`setup_dirty_tracking`]/[`setup_autosave_timer`] document on themselves.
pub(in crate::gui) fn setup_write_confirm_dialog_callbacks(ui: &MainWindow) {
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_write_confirm_accept(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let model = ui.global::<EditorModel>();
        model.set_write_confirm_open(false);
        let Some(pending) = take_visible_confirm(&ui) else {
            return;
        };
        // Record the suppression BEFORE running `on_accept` -- that closure may itself
        // trigger a save whose settings snapshot (e.g. `record_recent_native_file`) must
        // already include it; the persister's in-memory update is synchronous.
        if let Some(key) = pending.suppress_key
            && model.get_write_confirm_dont_ask()
        {
            suppress_confirm_permanently(key);
        }
        crate::gui::editor::stall_guard::stall_guard("write_confirm_accept", || {
            (pending.on_accept)(&ui);
        });
        show_next_write_confirm(&ui);
    });
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_write_confirm_cancel(move || {
        if let Some(ui) = ui_weak.upgrade() {
            if let Some(pending) = take_visible_confirm(&ui) {
                crate::gui::editor::stall_guard::stall_guard("write_confirm_cancel", || {
                    (pending.on_decline)(&ui);
                });
            }
            show_next_write_confirm(&ui);
        }
    });
}

#[cfg(test)]
mod tests;
