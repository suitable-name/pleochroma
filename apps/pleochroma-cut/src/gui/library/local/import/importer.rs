//! The import of one main window: one pick at a time, from the click to the last answer.
//!
//! [`Importer`] holds the ticket of [`LongJob::LibraryImport`] from the click on, so a second
//! pick is refused while the file dialog is open, the files are checked, a question is up or
//! the import runs. The two threads of a pick are [`PolledJob`]s that a timer looks at, so they
//! stop when the window goes. `set_stage` is the one writer of the stage the dialog shows.

use super::{
    confirm::{confirm_changed_then, confirm_collisions_then},
    folder_memory::{last_import_directory, remember_import_directory, reset_import_progress},
    pipeline::{Conflicts, RunOutcome, import_plan},
    plan::{ImportPlan, PlanRefusal, plan_import},
    report::{PickReport, elsewhere_sentence, waiting_sentence},
};
use crate::{
    EditorModel, ImportStage, LibraryModel, MainWindow,
    bridge::library::source::LibrarySource,
    gui::{
        background::{JobPoll, PolledJob},
        batch::preview::offer_import_previews,
        commands,
        library::status::{self, StatusOwner},
        long_jobs::{self, JobId, JobSpec, JobTicket},
        messages::MessageKind,
        pickers::{self, PickerKind, PickerRequest},
        show_toast,
        thread_start::refusal_sentence,
        tutorial_events::raise,
    },
    settings::SettingsPersister,
};
use pleochroma_editor::{guide::viewing_events as events, long_jobs::LongJob};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use std::{
    cell::RefCell,
    mem,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

#[cfg(test)]
mod tests;

/// How often the running job of a pick is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(100);

#[cfg(test)]
thread_local! {
    /// The next look finds the job dead, as if its thread had panicked.
    static PANIC_NEXT_LOOK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The import of one main window: at most one pick at a time, from the click to the last answer.
pub(super) struct Importer {
    ui: Weak<MainWindow>,
    db: Arc<Mutex<Database>>,
    source: Arc<Mutex<LibrarySource>>,
    settings: Arc<SettingsPersister>,
    pick: RefCell<Option<Pick>>,
    poll: slint::Timer,
}

/// The pick under way.
struct Pick {
    ticket: JobTicket,
    work: Work,
    /// What earlier runs did, kept here even while the worker holds its own copy.
    report: PickReport,
    /// The picked file or folder.
    origin: PathBuf,
    /// The designs the runs before the running one wrote.
    before: Vec<i64>,
    /// The files whose question is up.
    conflicts: Option<Conflicts>,
}

/// What a pick does at the moment.
enum Work {
    /// The file dialog or a question is open.
    Waiting,
    Checking(PolledJob<Result<ImportPlan, PlanRefusal>>),
    Importing(PolledJob<RunOutcome>),
}

/// What one look at the running job finds.
enum Seen {
    Nothing,
    Progress {
        done: usize,
        total: usize,
        job: JobId,
    },
    Planned(ImportPlan),
    Refused(PlanRefusal),
    Ran {
        outcome: Box<RunOutcome>,
        total: usize,
    },
    Died(String),
}

impl Importer {
    pub(super) fn new(
        ui: &MainWindow,
        db: Arc<Mutex<Database>>,
        source: Arc<Mutex<LibrarySource>>,
        settings: Arc<SettingsPersister>,
    ) -> Rc<Self> {
        Rc::new(Self {
            ui: ui.as_weak(),
            db,
            source,
            settings,
            pick: RefCell::new(None),
            poll: slint::Timer::default(),
        })
    }

    /// Takes the one turn of an import; `false`, with the refusal told, when one is under way.
    pub(super) fn begin(self: &Rc<Self>) -> bool {
        let Some(ui) = self.ui.upgrade() else {
            return false;
        };
        let weak = Rc::downgrade(self);
        let cancel: Box<dyn Fn()> = Box::new(move || {
            if let Some(importer) = weak.upgrade() {
                importer.cancel();
            }
        });
        let spec = JobSpec::with_chip(LongJob::LibraryImport, "Import", cancel);
        let Some(ticket) = long_jobs::begin_or_tell(&ui, spec) else {
            return false;
        };
        *self.pick.borrow_mut() = Some(Pick {
            ticket,
            work: Work::Waiting,
            report: PickReport::default(),
            origin: PathBuf::new(),
            before: Vec::new(),
            conflicts: None,
        });
        let model = ui.global::<LibraryModel>();
        model.set_import_stopping(false);
        model.set_import_result_text(SharedString::default());
        reset_import_progress(&ui);
        set_stage(&ui, ImportStage::Picking, "");
        true
    }

    /// A pick from a button: opens the file dialog of `kind`. `recurse` is the switch for
    /// subfolders as it stood at the click.
    pub(super) fn start(self: &Rc<Self>, kind: PickerKind, recurse: bool) {
        if !self.begin() {
            return;
        }
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let weak = Rc::downgrade(self);
        let asked = request(kind, last_import_directory(&self.settings));
        pickers::pick(&ui, asked, move |_, path| {
            if let Some(importer) = weak.upgrade() {
                importer.picked(kind, path, recurse);
            }
        });
    }

    /// The answer of the file dialog; `None` when it was cancelled.
    pub(super) fn picked(
        self: &Rc<Self>,
        kind: PickerKind,
        path: Option<PathBuf>,
        recurse: bool,
    ) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(path) = path else {
            self.finish(&ui);
            return;
        };
        remember_import_directory(&self.settings, remembered(kind, &path));
        self.check(path, recurse);
    }

    /// Plans the import of `path` on a worker.
    fn check(self: &Rc<Self>, path: PathBuf, recurse: bool) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if self.pick.borrow().is_none() {
            return;
        }
        // A pick from the start page has no dialog yet; progress and result need one.
        ui.global::<LibraryModel>().set_import_open(true);
        set_stage(&ui, ImportStage::Checking, "Checking the files...");
        let db = Arc::clone(&self.db);
        let started = PolledJob::start("library-import-plan", 0, move |control| {
            plan_import(&db, &path, recurse, control.flag())
        });
        match started {
            Ok(job) => self.run(Work::Checking(job)),
            Err(error) => self.refused(
                &ui,
                &refusal_sentence("The files could not be checked", &error),
            ),
        }
    }

    /// Keeps `work` and has the timer look at it.
    fn run(self: &Rc<Self>, work: Work) {
        if let Some(pick) = self.pick.borrow_mut().as_mut() {
            pick.work = work;
        }
        let weak = Rc::downgrade(self);
        self.poll
            .start(slint::TimerMode::Repeated, LOOK_EVERY, move || {
                if let Some(importer) = weak.upgrade() {
                    importer.look();
                }
            });
    }

    /// One look at the running job.
    pub(super) fn look(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        match self.poll_job() {
            Seen::Nothing => {}
            Seen::Progress { done, total, job } => {
                let fraction = show_counts(&ui, done, total);
                let line = format!("Importing {done} / {total}...");
                set_stage(&ui, ImportStage::Importing, &line);
                long_jobs::progress(job, fraction);
            }
            Seen::Planned(plan) => {
                if ui.global::<LibraryModel>().get_import_stopping() {
                    self.cancelled(&ui);
                } else {
                    self.ask(&ui, plan);
                }
            }
            Seen::Refused(PlanRefusal::Stopped) => self.cancelled(&ui),
            Seen::Refused(PlanRefusal::Message(message)) => self.refused(&ui, &message),
            Seen::Ran { outcome, total } => self.ended(&ui, *outcome, total),
            Seen::Died(text) => self.refused(
                &ui,
                &format!("The import stopped because of an internal error: {text}"),
            ),
        }
    }

    /// Polls the job; a job that is over is taken out and the timer stopped.
    fn poll_job(&self) -> Seen {
        let mut slot = self.pick.borrow_mut();
        let Some(pick) = slot.as_mut() else {
            return Seen::Nothing;
        };
        let id = pick.ticket.id();
        let seen = match &mut pick.work {
            Work::Waiting => return Seen::Nothing,
            Work::Checking(job) => match job.poll() {
                JobPoll::Running { .. } => Seen::Nothing,
                JobPoll::Finished(Ok(plan)) => Seen::Planned(plan),
                JobPoll::Finished(Err(refusal)) => Seen::Refused(refusal),
                JobPoll::Died(text) => Seen::Died(text),
            },
            Work::Importing(job) => {
                let total = job.total();
                match job.poll() {
                    JobPoll::Running { done: 0 } => Seen::Nothing,
                    JobPoll::Running { done } => Seen::Progress {
                        done,
                        total,
                        job: id,
                    },
                    JobPoll::Finished(outcome) => Seen::Ran {
                        outcome: Box::new(outcome),
                        total,
                    },
                    JobPoll::Died(text) => Seen::Died(text),
                }
            }
        };
        #[cfg(test)]
        let seen = if PANIC_NEXT_LOOK.replace(false) {
            Seen::Died("deliberate".to_owned())
        } else {
            seen
        };
        if !matches!(seen, Seen::Nothing | Seen::Progress { .. }) {
            pick.work = Work::Waiting;
            self.poll.stop();
        }
        seen
    }

    /// Asks about names that are taken, then imports `plan`; with none it imports at once.
    fn ask(self: &Rc<Self>, ui: &MainWindow, plan: ImportPlan) {
        let (collisions, total) = (plan.collisions(), plan.files.len());
        let repeated = plan.repeated();
        set_stage(ui, ImportStage::Asking, "");
        let accept = Rc::downgrade(self);
        let decline = Rc::downgrade(self);
        confirm_collisions_then(
            ui,
            collisions,
            total,
            &repeated,
            move |_| {
                if let Some(importer) = accept.upgrade() {
                    importer.import(plan);
                }
            },
            move |ui| {
                if let Some(importer) = decline.upgrade() {
                    importer.finish(ui);
                }
            },
        );
    }

    /// Imports exactly the files of `plan` on a worker.
    pub(super) fn import(self: &Rc<Self>, plan: ImportPlan) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let total = plan.files.len();
        let report = {
            let mut slot = self.pick.borrow_mut();
            let Some(pick) = slot.as_mut() else {
                return;
            };
            pick.before = pick.report.imported_ids().to_vec();
            pick.origin.clone_from(&plan.origin);
            pick.report.clone()
        };
        show_counts(&ui, 0, total);
        set_stage(&ui, ImportStage::Importing, "Importing...");
        let db = Arc::clone(&self.db);
        let started = PolledJob::start("library-import", total, move |control| {
            import_plan(&db, plan, report, control.flag(), |done| {
                control.set_done(done);
            })
        });
        match started {
            Ok(job) => self.run(Work::Importing(job)),
            Err(error) => self.refused(
                &ui,
                &refusal_sentence("The import could not start", &error),
            ),
        }
    }

    /// A run of `total` files ended: asks about the files whose rows changed, else ends the pick.
    fn ended(self: &Rc<Self>, ui: &MainWindow, outcome: RunOutcome, total: usize) {
        let RunOutcome { report, conflicts } = outcome;
        show_counts(ui, total.saturating_sub(report.not_reached), total);
        let Some(conflicts) = conflicts else {
            self.conclude(ui, &report);
            return;
        };
        let mut text = report.summary();
        if let Some(waiting) = waiting_sentence(conflicts.plan.files.len()) {
            text.push_str(&waiting);
        }
        ui.global::<LibraryModel>()
            .set_import_result_text(text.as_str().into());
        set_stage(ui, ImportStage::Asking, &text);
        let changes = conflicts.changes.clone();
        if let Some(pick) = self.pick.borrow_mut().as_mut() {
            pick.report = report;
            pick.conflicts = Some(conflicts);
        }
        let accept = Rc::downgrade(self);
        let decline = Rc::downgrade(self);
        confirm_changed_then(
            ui,
            &changes,
            move |_| {
                if let Some(importer) = accept.upgrade() {
                    importer.answer(true);
                }
            },
            move |_| {
                if let Some(importer) = decline.upgrade() {
                    importer.answer(false);
                }
            },
        );
    }

    /// The answer to the question about the changed rows.
    fn answer(self: &Rc<Self>, accept: bool) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let asked = self
            .pick
            .borrow_mut()
            .as_mut()
            .and_then(|pick| pick.conflicts.take());
        let Some(conflicts) = asked else {
            return;
        };
        if accept {
            self.import(conflicts.plan);
            return;
        }
        let report = self.pick.borrow_mut().as_mut().map(|pick| {
            pick.report.decline(&conflicts);
            mem::take(&mut pick.report)
        });
        if let Some(report) = report {
            self.conclude(&ui, &report);
        }
    }

    /// Ends the pick with the one summary of all its runs.
    fn conclude(&self, ui: &MainWindow, report: &PickReport) {
        let origin = self
            .pick
            .borrow_mut()
            .as_mut()
            .map_or_default(|pick| mem::take(&mut pick.origin));
        self.finish(ui);
        let remote = self
            .source
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_remote();
        let arrived = report.imported_ids().len() + report.unchanged_ids().len();
        let mut text = report.summary();
        if let Some(elsewhere) = elsewhere_sentence(remote, arrived) {
            text.push_str(elsewhere);
        }
        report.log(&origin);
        // The kind comes from the report: a summary that counts files not imported is no success.
        let kind = if report.has_failures() {
            MessageKind::Error
        } else if report.was_cancelled() {
            MessageKind::Info
        } else {
            MessageKind::Success
        };
        say(ui, &text, kind);
        if !report.needs_reading() {
            // The message has said it all, so the text is not kept for the dialog.
            ui.global::<LibraryModel>().invoke_close_import();
        }
        show_imported(ui, &self.db, &self.source, &report.shown_ids());
        // A tutorial step may wait for designs to be imported, and a second run of its lesson
        // finds them in the library already.
        if arrived > 0 {
            raise(ui, events::LIBRARY_IMPORTED);
        }
        // Does nothing when nothing was imported.
        offer_import_previews(ui, report.imported_ids());
    }

    /// Reports why the import could not go on and what any earlier runs did.
    fn refused(&self, ui: &MainWindow, sentence: &str) {
        let (before, report, origin) = self.pick.borrow_mut().as_mut().map_or_default(|pick| {
            (
                mem::take(&mut pick.before),
                mem::take(&mut pick.report),
                mem::take(&mut pick.origin),
            )
        });
        self.finish(ui);

        if report.has_content() {
            report.log(&origin);
            say(ui, &format!("{sentence}\n{}", report.summary()), MessageKind::Error);
            show_imported(ui, &self.db, &self.source, &report.shown_ids());
        } else {
            say(ui, sentence, MessageKind::Error);
        }
        // The preview offer of the designs an earlier run brought in was waiting for this run.
        offer_import_previews(ui, &before);
    }

    /// The check was cancelled: nothing was written.
    fn cancelled(&self, ui: &MainWindow) {
        self.finish(ui);
        say(
            ui,
            "Import cancelled. Nothing was imported.",
            MessageKind::Info,
        );
    }

    /// Stops the running job: the file in hand is finished, no other one is started. Does
    /// nothing while the file dialog or a question is open; those have their own Cancel.
    pub(super) fn cancel(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let model = ui.global::<LibraryModel>();
        if model.get_import_stopping() {
            return;
        }
        let id = {
            let slot = self.pick.borrow();
            let Some(pick) = slot.as_ref() else {
                return;
            };
            match &pick.work {
                Work::Waiting => return,
                Work::Checking(job) => job.cancel(),
                Work::Importing(job) => job.cancel(),
            }
            pick.ticket.id()
        };
        model.set_import_stopping(true);
        long_jobs::stopping(id);
    }

    /// Ends the pick: the ticket, the stage and the timer.
    fn finish(&self, ui: &MainWindow) {
        let pick = self.pick.borrow_mut().take();
        self.poll.stop();
        ui.global::<LibraryModel>().set_import_stopping(false);
        set_stage(ui, ImportStage::Idle, "");
        if let Some(pick) = pick {
            pick.ticket.finish(ui);
        }
    }
}

/// The one writer of the stage, of why no other import can start, of the busy flag and of the
/// import's status line (`line`; empty clears it).
fn set_stage(ui: &MainWindow, stage: ImportStage, line: &str) {
    let model = ui.global::<LibraryModel>();
    model.set_import_stage(stage);
    model.set_import_blocked(if stage == ImportStage::Idle {
        SharedString::default()
    } else {
        LongJob::LibraryImport.disabled_hint().into()
    });
    model.set_is_busy(matches!(
        stage,
        ImportStage::Checking | ImportStage::Importing
    ));
    if line.is_empty() {
        status::clear(ui, StatusOwner::Transfer);
    } else {
        status::set(ui, StatusOwner::Transfer, line);
    }
}

/// Shows that `done` of `total` files are done, and returns the fraction.
fn show_counts(ui: &MainWindow, done: usize, total: usize) -> f32 {
    let count = |number: usize| i32::try_from(number).unwrap_or(i32::MAX);
    let fraction = if total == 0 {
        0.0
    } else {
        done as f32 / total as f32
    };
    let model = ui.global::<LibraryModel>();
    model.set_import_done(count(done));
    model.set_import_total(count(total));
    model.set_import_progress(fraction);
    fraction
}

/// Shows `text` in the dialog, on the status line and as a message.
fn say(ui: &MainWindow, text: &str, kind: MessageKind) {
    ui.global::<LibraryModel>()
        .set_import_result_text(text.into());
    status::set(ui, StatusOwner::Transfer, text);
    show_toast(ui, text, kind);
}

/// The file dialog of a pick of `kind`, starting at `start_at`.
fn request(kind: PickerKind, start_at: Option<PathBuf>) -> PickerRequest {
    PickerRequest {
        kind,
        title: None,
        filters: match kind {
            // `.psdd` is listed first: the scan reads it stand-alone or beside a design.
            PickerKind::OpenFile => vec![pickers::all_designs_filter()],
            PickerKind::SaveFile | PickerKind::SaveNewFile | PickerKind::PickFolder => Vec::new(),
        },
        default_file_name: None,
        start_at,
    }
}

/// The folder a pick of `path` is remembered by: the folder of a picked file, a picked folder
/// itself, since the next import is more likely to come from inside it.
fn remembered(kind: PickerKind, path: &Path) -> Option<&Path> {
    match kind {
        PickerKind::PickFolder => Some(path),
        PickerKind::OpenFile | PickerKind::SaveFile | PickerKind::SaveNewFile => path.parent(),
    }
}

/// What the library list does with the designs an import brought.
#[derive(Debug, PartialEq, Eq)]
enum ListMove {
    Nothing,
    /// The one design is selected, which opens it.
    SelectOnly(i64),
    /// The list shows these designs; `unfold` opens a folded list.
    Filter {
        unfold: bool,
    },
}

/// A `remote` list is left alone: the ids are rows of the local library. A design being edited
/// keeps the picture and the layout.
const fn list_move(ids: &[i64], remote: bool, editing: bool) -> ListMove {
    match ids {
        [] => ListMove::Nothing,
        _ if remote => ListMove::Nothing,
        [id] if !editing => ListMove::SelectOnly(*id),
        _ => ListMove::Filter { unfold: !editing },
    }
}

/// Brings the library list to the designs `ids` that were just imported.
fn show_imported(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    ids: &[i64],
) {
    let remote = source
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_remote();
    let editing = commands::edit_view_showing(ui) && ui.global::<EditorModel>().get_has_design();
    // The filter is set before the refresh, which applies it. The next real search or filter
    // change drops it.
    let (filter, unfold, select): (Vec<i32>, bool, Option<i32>) =
        match list_move(ids, remote, editing) {
            ListMove::Nothing => return,
            ListMove::SelectOnly(id) => (Vec::new(), true, i32::try_from(id).ok()),
            ListMove::Filter { unfold } => (
                ids.iter()
                    .filter_map(|&id| i32::try_from(id).ok())
                    .collect(),
                unfold,
                None,
            ),
        };
    let model = ui.global::<LibraryModel>();
    model.set_id_filter_label("".into());
    model.set_recent_import_filter(ModelRc::new(VecModel::from(filter)));
    super::super::helpers::refresh_after_library_change(ui, db, source);
    // The new rows are in the library list, which may be folded (a narrow window folds it).
    if unfold {
        commands::show_library_panel(ui);
    }
    // The same path as a click on the row.
    if let Some(id) = select {
        ui.global::<LibraryModel>().invoke_select_diagram(id);
    }
}
