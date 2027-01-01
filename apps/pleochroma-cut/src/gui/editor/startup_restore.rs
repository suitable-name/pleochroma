//! The start-up question: offers a leftover recovery file or the last design, opens the design
//! named on the command line, and tells what became of a recovery file the cutter deletes.
//!
//! Both looks run on workers. The offer appears when the answer is there and still wanted:
//! a different design open by then, or five seconds without an answer, ends the look.

use super::{
    landing::Landing,
    native_io::{
        self,
        recovery::{RecoveryFile, Removal},
    },
    state::EditorState,
};
use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        background::{self, Asked, Lost, Question},
        messages::MessageKind,
        show_toast, startup_file, window_front, window_thread,
    },
    settings::model::MAX_RECENT_NATIVE_FILES,
};
use pleochroma_editor::HistoryDesignId;
use slint::{ComponentHandle, Model as _, SharedString};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

/// How long the looks for a design to offer may take, from the start of the first one.
const GIVE_UP_AFTER: Duration = Duration::from_secs(5);

/// What the start-up question offers.
struct Offer {
    path: PathBuf,
    recovery: Option<RecoveryFile>,
}

impl Offer {
    /// An offer of a recent file.
    const fn of_recent(path: PathBuf) -> Self {
        Self {
            path,
            recovery: None,
        }
    }

    /// An offer of a leftover recovery file.
    fn of_recovery(file: RecoveryFile) -> Self {
        Self {
            path: file.path().to_path_buf(),
            recovery: Some(file),
        }
    }
}

/// What the recent files have answered so far, the newest first. `None`: no answer yet.
struct RecentLook {
    files: Vec<(PathBuf, Option<bool>)>,
}

/// How far the look at the recent files has got.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    Wait,
    File(PathBuf),
    Nothing,
}

impl RecentLook {
    fn new(paths: &[PathBuf]) -> Self {
        Self {
            files: paths.iter().map(|path| (path.clone(), None)).collect(),
        }
    }

    fn answer(&mut self, index: usize, exists: bool) {
        if let Some(file) = self.files.get_mut(index) {
            file.1 = Some(exists);
        }
    }

    /// The newest file that exists, once every newer one has answered.
    fn found(&self) -> Found {
        for (path, answer) in &self.files {
            match answer {
                None => return Found::Wait,
                Some(true) => return Found::File(path.clone()),
                Some(false) => {}
            }
        }
        Found::Nothing
    }

    /// The newest file that has said yes; a file without an answer counts as missing.
    fn at_the_limit(&self) -> Option<PathBuf> {
        self.files
            .iter()
            .find(|(_, answer)| *answer == Some(true))
            .map(|(path, _)| path.clone())
    }
}

/// The state of the start-up question, shared by its callbacks and its looks.
struct Startup {
    offer: RefCell<Option<Offer>>,
    recent: RefCell<RecentLook>,
    question: Question,
    open_at_start: HistoryDesignId,
    give_up: slint::Timer,
}

impl Startup {
    fn new(open_at_start: HistoryDesignId) -> Self {
        Self {
            offer: RefCell::new(None),
            recent: RefCell::new(RecentLook::new(&[])),
            question: Question::default(),
            open_at_start,
            give_up: slint::Timer::default(),
        }
    }
}

/// What the answer of the first look leads to.
enum Next {
    Offer(Offer),
    LookAtRecent(Vec<PathBuf>),
    End,
}

/// What an end of the deletion of a recovery file means for the question on screen.
struct AfterRemoval {
    keep_question: bool,
    message: Option<(MessageKind, String)>,
}

/// Offers the leftover autosave, or else the most recent recent file, at startup. Nothing
/// opens by itself.
///
/// An offer, not a silent reopen: silently reopening would hide a crash-recovery file inside
/// an ordinary-looking session, and a cutter could overwrite unsaved work unaware.
///
/// A leftover autosave outranks the recent-files list. It holds a recovery revision from an
/// earlier installed document and remains available until the recovered design is saved or
/// discarded, or the cutter deletes it.
///
/// The recent file offered is the most recent one still on disk, since a missing file could
/// only fail to reopen. Discard removes it from the recent list only, and never deletes the file.
///
/// A design named on the command line (`pleochroma-cut <file>`) outranks both and opens at
/// once. A leftover autosave stays on disk and is offered at the next start.
///
/// The looks for the files run on workers, so that a drive that does not answer holds nothing
/// up.
///
/// Accepting the offer shows the Design place once the design has landed. A design from the
/// command line leaves the window as it is: the app starts on the Design place.
///
/// A file that the system hands over later (see [`startup_file::hand_over`]) goes to
/// [`open_handed`].
pub(super) fn setup_startup_restore(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let startup = Rc::new(Startup::new(state.borrow().current_design_id()));
    register_answers(ui, &startup, state, render_ctx);
    register_opener(ui, &startup, state, render_ctx);
    if let Some(path) = startup_file::take_requested_open() {
        open_requested_design(ui, state, render_ctx, path);
        return;
    }
    look_for_offer(ui, &startup, state);
}

/// Gives the files the system hands over from now on to [`open_handed`].
fn register_opener(
    ui: &MainWindow,
    startup: &Rc<Startup>,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let ui_weak = ui.as_weak();
    let startup = Rc::clone(startup);
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    startup_file::set_opener(move |path, others| {
        if let Some(ui) = ui_weak.upgrade() {
            open_handed(&ui, &startup, &state, &render_ctx, path, others);
        }
    });
}

/// Opens a file the system handed over while the program runs.
///
/// It goes the way of File > Open Recent, with the question about unsaved changes. A window
/// holds one design, so `others` more files are only counted in a message.
fn open_handed(
    ui: &MainWindow,
    startup: &Startup,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    path: PathBuf,
    others: usize,
) {
    close_offer(ui, startup);
    window_front::bring_main_forward(ui);
    native_io::open_recent_native_path(ui, state, render_ctx, path, Landing::ShowEditView);
    if others > 0 {
        show_toast(ui, &others_sentence(others), MessageKind::Info);
    }
}

/// Answers the offer of the start by another choice.
///
/// The offer on screen goes, and a look that still runs offers nothing afterwards.
fn close_offer(ui: &MainWindow, startup: &Startup) {
    startup.question.withdraw();
    startup.give_up.stop();
    ui.global::<EditorModel>().set_startup_restore_pending(false);
    // What was offered is dropped; a recovery file stays on disk.
    let _ = take_offer(ui, startup);
}

/// The message about the handed files that were not opened.
fn others_sentence(others: usize) -> String {
    let files = if others == 1 {
        "file was"
    } else {
        "files were"
    };
    format!("One window holds one design, so {others} other {files} not opened.")
}

/// Registers the four answers of the start-up question.
fn register_answers(
    ui: &MainWindow,
    startup: &Rc<Startup>,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let startup_accept = Rc::clone(startup);
    let state_accept = Rc::clone(state);
    let render_ctx_accept = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_startup_restore_accept(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            // Taken FIRST: the open below can itself toast or open the fingerprint-mismatch
            // dialog, and this prompt must be gone by then rather than stacked underneath it.
            let Some(offer) = take_offer(&ui, &startup_accept) else {
                return;
            };
            native_io::open_recent_native_path(
                &ui,
                &state_accept,
                &render_ctx_accept,
                offer.path,
                // The cutter chose to go on with this design, so it shows the Design place on
                // its Tiers tab when it lands.
                Landing::ShowEditView,
            );
        });

    let startup_dismiss = Rc::clone(startup);
    let ui_weak_dismiss = ui.as_weak();
    ui.global::<EditorModel>()
        .on_startup_restore_dismiss(move || {
            let Some(ui) = ui_weak_dismiss.upgrade() else {
                return;
            };
            // Dismiss leaves the offered recovery on disk.
            let _ = take_offer(&ui, &startup_dismiss);
        });

    register_delete(ui, startup);

    // "Discard": only ever shown for an ordinary recent file, the counterpart of the
    // autosave's Delete. The file is the cutter's own save, so it stays on disk; only the
    // offer goes, by removing the file from the recent list it was taken from.
    let startup_forget = Rc::clone(startup);
    let ui_weak_forget = ui.as_weak();
    ui.global::<EditorModel>()
        .on_startup_restore_forget(move || {
            let Some(ui) = ui_weak_forget.upgrade() else {
                return;
            };
            let Some(offer) = take_offer(&ui, &startup_forget) else {
                return;
            };
            if offer.recovery.is_none()
                && let Some(path) = offer.path.to_str()
            {
                native_io::forget_recent_native_file(&ui, path);
            }
        });
}

/// Delete uses the exact recovery file observed when the offer was created, on a worker. The
/// question stays open until the answer is there.
fn register_delete(ui: &MainWindow, startup: &Rc<Startup>) {
    let startup = Rc::clone(startup);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_startup_restore_delete(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let Some(file) = take_recovery(&startup) else {
                return;
            };
            start_removal(&ui, &startup, file);
        });
}

/// Hands the removal of `file` to a worker. The file is kept in a shared cell, so that it comes
/// back also when the thread is refused.
fn start_removal(ui: &MainWindow, startup: &Rc<Startup>, file: RecoveryFile) {
    let (work, done) = removal_job(startup, file);
    background::run_in_background("recovery-delete", ui, work, done);
}

fn removal_job(
    startup: &Rc<Startup>,
    file: RecoveryFile,
) -> (
    impl FnOnce() -> Removal + Send + 'static,
    impl FnOnce(&MainWindow, Result<Removal, Lost>) + 'static,
) {
    let held = Arc::new(Mutex::new(Some(file)));
    let job = Arc::clone(&held);
    let startup = Rc::clone(startup);
    (
        move || {
            job.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .map_or(Removal::Gone, RecoveryFile::remove_abandoned)
        },
        move |ui: &MainWindow, answer| {
            let file = held.lock().unwrap_or_else(PoisonError::into_inner).take();
            land_removal(ui, &startup, file, &answer);
        },
    )
}

/// The recovery file of the offer on screen, taken out for the time of its removal. The rest
/// of the offer stays.
fn take_recovery(startup: &Startup) -> Option<RecoveryFile> {
    startup
        .offer
        .borrow_mut()
        .as_mut()
        .and_then(|offer| offer.recovery.take())
}

/// What an end of the removal of the recovery file at `path` means.
fn after_removal(answer: &Result<Removal, Lost>, path: &Path) -> AfterRemoval {
    let (keep_question, message) = match answer {
        Ok(Removal::Gone) => (false, None),
        Ok(Removal::Failed(why)) => (
            true,
            Some((
                MessageKind::Error,
                format!(
                    "The recovery file could not be deleted: {}. It is still at {}.",
                    why.trim_end_matches('.'),
                    path.display()
                ),
            )),
        ),
        Err(lost) => (
            true,
            Some((
                MessageKind::Error,
                lost.sentence("The recovery file could not be deleted"),
            )),
        ),
        Ok(Removal::Changed) => (
            false,
            Some((
                MessageKind::Warning,
                "The recovery file was not deleted: it changed after it was offered. The next \
                 start offers it again."
                    .to_owned(),
            )),
        ),
        Ok(Removal::InUse) => (
            false,
            Some((
                MessageKind::Warning,
                "The recovery file was not deleted: another running Pleochroma Cut uses it."
                    .to_owned(),
            )),
        ),
    };
    AfterRemoval {
        keep_question,
        message,
    }
}

/// Puts `file` back into the offer or closes the question, and says what happened. A question
/// the cutter closed meanwhile is not opened again.
fn land_removal(
    ui: &MainWindow,
    startup: &Startup,
    file: Option<RecoveryFile>,
    answer: &Result<Removal, Lost>,
) {
    let Some(file) = file else {
        return;
    };
    let after = after_removal(answer, file.path());
    let model = ui.global::<EditorModel>();
    if !model.get_startup_restore_path().is_empty() {
        if after.keep_question {
            if let Some(offer) = startup.offer.borrow_mut().as_mut() {
                offer.recovery = Some(file);
            }
        } else {
            *startup.offer.borrow_mut() = None;
            model.set_startup_restore_path(SharedString::default());
        }
    }
    if let Some((kind, text)) = after.message {
        show_toast(ui, &text, kind);
    }
}

/// Closes the question and hands out what it offered. `None` when no question was on screen, or
/// when it was opened without an offer (the UI harness writes the path itself).
fn take_offer(ui: &MainWindow, startup: &Startup) -> Option<Offer> {
    let model = ui.global::<EditorModel>();
    if model.get_startup_restore_path().is_empty() {
        return None;
    }
    model.set_startup_restore_path(SharedString::default());
    startup.offer.borrow_mut().take()
}

/// Starts the look for a recovery file, and after it, without one, the look at the recent files.
fn look_for_offer(ui: &MainWindow, startup: &Rc<Startup>, state: &Rc<RefCell<EditorState>>) {
    let recent: Vec<PathBuf> = ui
        .get_recent_native_files()
        .iter()
        .take(MAX_RECENT_NATIVE_FILES)
        .map(|path| PathBuf::from(path.as_str()))
        .collect();
    let asked = startup.question.ask();
    ui.global::<EditorModel>().set_startup_restore_pending(true);
    arm_give_up(ui, startup, asked.clone(), Rc::downgrade(state));
    let startup = Rc::clone(startup);
    let state = Rc::downgrade(state);
    background::run_in_background(
        "startup-recovery-scan",
        ui,
        scan_for_recovery,
        move |ui: &MainWindow, found| {
            if !asked.still_wanted() {
                return;
            }
            let offer = match after_recovery_look(found, recent) {
                Next::LookAtRecent(paths) => {
                    look_at_recent(ui, &startup, &asked, &state, paths);
                    return;
                }
                Next::Offer(offer) => Some(offer),
                Next::End => None,
            };
            if let Some(state) = state.upgrade() {
                let open_now = state.borrow().current_design_id();
                end_look(ui, &startup, &asked, &open_now, offer);
            }
        },
    );
}

/// The newest leftover recovery file. Runs on a worker.
fn scan_for_recovery() -> Option<RecoveryFile> {
    window_thread::note_blocking("the start-up offer");
    #[cfg(feature = "ui-harness")]
    crate::harness_support::STARTUP_SCANS.wait();
    native_io::find_leftover_autosave()
}

/// Whether `path` is a file. Runs on a worker.
fn recent_file_exists(path: &Path) -> bool {
    window_thread::note_blocking("the start-up offer");
    #[cfg(feature = "ui-harness")]
    crate::harness_support::STARTUP_SCANS.wait();
    path.is_file()
}

/// The recovery file is offered; without one the recent files are looked at.
fn after_recovery_look(
    found: Result<Option<RecoveryFile>, Lost>,
    recent: Vec<PathBuf>,
) -> Next {
    match found {
        Ok(Some(file)) => return Next::Offer(Offer::of_recovery(file)),
        Ok(None) => {}
        Err(lost) => tracing::warn!(?lost, "The look for a recovery file did not run"),
    }
    if recent.is_empty() {
        Next::End
    } else {
        Next::LookAtRecent(recent)
    }
}

/// Asks every recent file at the same time, each on its own thread.
fn look_at_recent(
    ui: &MainWindow,
    startup: &Rc<Startup>,
    asked: &Asked,
    state: &Weak<RefCell<EditorState>>,
    paths: Vec<PathBuf>,
) {
    *startup.recent.borrow_mut() = RecentLook::new(&paths);
    for (index, path) in paths.into_iter().enumerate() {
        let startup = Rc::clone(startup);
        let asked = asked.clone();
        let state = Weak::clone(state);
        background::run_in_background(
            "startup-recent-scan",
            ui,
            move || recent_file_exists(&path),
            move |ui: &MainWindow, exists| {
                let Some(state) = state.upgrade() else {
                    return;
                };
                let open_now = state.borrow().current_design_id();
                recent_answer(ui, &startup, &asked, &open_now, index, exists);
            },
        );
    }
}

/// One recent file has answered. A thread that was lost says no.
fn recent_answer(
    ui: &MainWindow,
    startup: &Startup,
    asked: &Asked,
    open_now: &HistoryDesignId,
    index: usize,
    exists: Result<bool, Lost>,
) {
    if !asked.still_wanted() {
        return;
    }
    startup
        .recent
        .borrow_mut()
        .answer(index, exists.unwrap_or(false));
    let found = startup.recent.borrow().found();
    match found {
        Found::Wait => {}
        Found::File(path) => end_look(ui, startup, asked, open_now, Some(Offer::of_recent(path))),
        Found::Nothing => end_look(ui, startup, asked, open_now, None),
    }
}

/// Whether an answer may still be shown: it is wanted, and the design of the start is still open.
fn may_offer(asked: &Asked, open_at_start: &HistoryDesignId, open_now: &HistoryDesignId) -> bool {
    asked.still_wanted() && open_at_start.same_document(open_now)
}

/// Shows `offer` when `may_offer` allows it, and ends the look: the question is withdrawn, the
/// timer is stopped and `startup_restore_pending` is false afterwards.
fn end_look(
    ui: &MainWindow,
    startup: &Startup,
    asked: &Asked,
    open_now: &HistoryDesignId,
    offer: Option<Offer>,
) {
    let shown = offer.filter(|_| may_offer(asked, &startup.open_at_start, open_now));
    startup.question.withdraw();
    startup.give_up.stop();
    let model = ui.global::<EditorModel>();
    if let Some(offer) = shown {
        model.set_startup_restore_is_autosave(offer.recovery.is_some());
        let path = offer.path.display().to_string();
        *startup.offer.borrow_mut() = Some(offer);
        model.set_startup_restore_path(path.into());
    }
    model.set_startup_restore_pending(false);
}

/// Ends the look with what has answered after [`GIVE_UP_AFTER`].
fn arm_give_up(
    ui: &MainWindow,
    startup: &Rc<Startup>,
    asked: Asked,
    state: Weak<RefCell<EditorState>>,
) {
    let ui_weak = ui.as_weak();
    // Weak, or the timer of the value would keep the value alive.
    let startup_weak = Rc::downgrade(startup);
    startup
        .give_up
        .start(slint::TimerMode::SingleShot, GIVE_UP_AFTER, move || {
            let (Some(ui), Some(startup), Some(state)) =
                (ui_weak.upgrade(), startup_weak.upgrade(), state.upgrade())
            else {
                return;
            };
            let open_now = state.borrow().current_design_id();
            let offer = startup.recent.borrow().at_the_limit().map(Offer::of_recent);
            end_look(&ui, &startup, &asked, &open_now, offer);
        });
}

/// Opens the design named on the command line in the next turn of the event loop: by then every
/// callback the open pushes through is connected.
fn open_requested_design(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    path: PathBuf,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    in_next_turn(ui, move |ui| {
        native_io::open_recent_native_path(
            ui,
            &state,
            &render_ctx,
            path,
            // Start-up stays where it is: the design shows in the Design place, and nobody
            // asked for the Tiers tab.
            Landing::StayOnPage,
        );
    });
}

/// Runs `work` in the next turn of the event loop, never inside this call.
fn in_next_turn<W: ComponentHandle + 'static>(window: &W, work: impl FnOnce(&W) + 'static) {
    let weak = window.as_weak();
    slint::Timer::single_shot(Duration::ZERO, move || {
        if let Some(window) = weak.upgrade() {
            work(&window);
        }
    });
}

#[cfg(test)]
mod tests;
