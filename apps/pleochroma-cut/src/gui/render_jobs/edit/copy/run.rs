//! The run of copies: one worker makes them all, and the window looks at it from a timer.

use crate::gui::messages::MessageKind;
use super::{
    super::load::load_from,
    Copies, CopyControl, CopyTools, copy_to_materials,
    dialog::{self, close_dialog},
    partial, retained_note,
};
use crate::{
    JobCopyModel, MainWindow,
    gui::{
        background::{CancelOnDrop, JobControl, JobPoll, PolledJob},
        render_jobs::{
            controller::job_changed,
            tray_notice::{TrayDrop, toast_kind, with_notice},
        },
        thread_start::refusal_sentence,
        vault_desk::{self, Vault},
        window_local::window_local,
    },
};
use pleochroma_render_jobs::RenderJobFile;
use slint::{ComponentHandle as _, SharedString, TimerMode};
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// How often the window looks at a run.
const LOOK_EVERY: Duration = Duration::from_millis(100);

/// What the dialog says when the worker of a run stopped by itself.
const RUN_DIED: &str = "The copies stopped because of an internal error. The queue shows which ones were made.";

window_local! {
    /// The run of copies.
    pub(super) static RUN: Option<CopyRun>, holds: Option::is_some;
}

window_local! {
    /// Looks at the run while it works.
    static POLL: slint::Timer, holds: |_| false;
}

/// A run of copies that is being made.
pub(super) struct CopyRun {
    shutdown: CancelOnDrop,
    pub(super) job: PolledJob<Outcome>,
    pub(super) source_id: i64,
    pub(super) total: usize,
    /// "Measuring" or "Copying".
    pub(super) words: &'static str,
    pub(super) stopping: bool,
}

impl CopyRun {
    pub(super) fn start(
        source_id: i64,
        total: usize,
        words: &'static str,
        work: impl FnOnce(&JobControl, &AtomicBool) -> Outcome + Send + 'static,
    ) -> io::Result<Self> {
        let shutdown = CancelOnDrop::new();
        let closing = shutdown.shared();
        let job = PolledJob::start_for_view("job-copies", total, move |control| work(control, &closing))?;
        Ok(Self {
            shutdown,
            job,
            source_id,
            total,
            words,
            stopping: false,
        })
    }
}

impl Drop for CopyRun {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

/// What a run came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Outcome {
    pub(super) copies: Copies,
    /// What the copies lack of the source's stored options, said when a copy was made.
    pub(super) notice: Option<String>,
}

/// What one look at a run finds.
#[derive(Debug, PartialEq, Eq)]
enum Tick {
    /// Still working; the text to show, none while it is stopping.
    Busy(Option<String>),
    /// The run is over.
    Ended(Outcome),
    /// The worker stopped by itself.
    Died,
}

/// How the dialog ends a run.
#[derive(Debug, PartialEq, Eq)]
enum Ending {
    /// It closes, and a toast says what stays in the queue.
    Close { text: String, warn: bool },
    /// It stays open with the sentence that stopped the run.
    Stay { message: String },
}

/// Closes the dialog, or while copies are being made stops before the next one.
pub(super) fn cancel(ui: &MainWindow) {
    let running = RUN.with_mut(|slot| {
        slot.as_mut()
            .map(|run| {
                run.job.cancel();
                run.stopping = true;
            })
            .is_some()
    });
    if running {
        ui.global::<JobCopyModel>()
            .set_busy_text("Stopping after this copy...".into());
    } else {
        close_dialog(ui);
    }
}

/// The word the busy text starts with: a video with a value drawn on it measures its curves.
fn words_for(source: Option<&RenderJobFile>) -> &'static str {
    let measures = source
        .and_then(RenderJobFile::video)
        .is_some_and(|video| video.overlay.count() > 0);
    if measures { "Measuring" } else { "Copying" }
}

/// Starts the run that copies job `id` to `materials`, one after the other.
pub(super) fn start_copy(ui: &MainWindow, id: i64, materials: Vec<String>) {
    if id <= 0 || materials.is_empty() {
        return;
    }
    let model = ui.global::<JobCopyModel>();
    if model.get_busy() {
        return;
    }
    model.set_message(SharedString::new());
    dialog::forget_note();
    let Some(tools) = CopyTools::of_window() else {
        dialog::copies_made(ui, &[], "Copy to Materials is not set up.".to_string());
        return;
    };
    let Some(vault) = vault_desk::vault() else {
        dialog::copies_made(ui, &[], "The job list is not available.".to_string());
        return;
    };
    let words = words_for(dialog::source().as_deref());
    let total = materials.len();
    let started = CopyRun::start(id, total, words, move |control, closing| {
        run_copies(&vault, &tools, id, &materials, control, closing, &mut || true)
    });
    match started {
        Ok(run) => {
            RUN.set(Some(run));
            model.set_busy(true);
            if let Tick::Busy(Some(text)) = tick(JobPoll::Running { done: 0 }, words, total, false)
            {
                model.set_busy_text(text.into());
            }
            start_looking(ui);
        }
        Err(error) => {
            let sentence = refusal_sentence("The copies could not start", &error);
            dialog::copies_made(ui, &[], sentence);
        }
    }
}

/// The work of one run: reads the source and copies it.
pub(super) fn run_copies(
    vault: &Vault,
    tools: &CopyTools,
    id: i64,
    materials: &[String],
    control: &JobControl,
    closing: &AtomicBool,
    observe_step: &mut dyn FnMut() -> bool,
) -> Outcome {
    let read = vault.read(|db| {
        let (_, source) = load_from(db, id)?;
        Ok::<_, String>((source, TrayDrop::of_row(db, id)?))
    });
    let (source, dropped) = match read {
        Ok(read) => read,
        Err(message) => {
            return Outcome {
                copies: Copies {
                    made: Vec::new(),
                    refusal: Some(message),
                },
                notice: None,
            };
        }
    };
    let notice = dropped.map(|dropped| dropped.sentence(&format!("the copies of job {id}")));
    let copies = copy_to_materials(
        vault,
        tools,
        id,
        &source,
        materials,
        CopyControl {
            next: &mut |made| {
                control.set_done(made);
                !control.cancelled()
            },
            current: &mut || observe_step() && !closing.load(Ordering::Relaxed),
        },
    );
    Outcome { copies, notice }
}

/// What a look at a run means. `words` is "Measuring" or "Copying"; no text while the run is
/// stopping, so "Stopping after this copy..." stays.
fn tick(poll: JobPoll<Outcome>, words: &str, total: usize, stopping: bool) -> Tick {
    match poll {
        JobPoll::Running { done } => Tick::Busy(
            (!stopping).then(|| format!("{words}... {} of {total}", (done + 1).min(total))),
        ),
        JobPoll::Finished(outcome) => Tick::Ended(outcome),
        JobPoll::Died(_) => Tick::Died,
    }
}

/// Looks at the run every [`LOOK_EVERY`] until it is over.
fn start_looking(ui: &MainWindow) {
    let weak = ui.as_weak();
    POLL.with(|timer| {
        timer.start(TimerMode::Repeated, LOOK_EVERY, move || {
            if let Some(ui) = weak.upgrade() {
                look(&ui);
            }
        });
    });
}

/// One look at the run, shown in the dialog.
fn look(ui: &MainWindow) {
    let seen = RUN.with_mut(|slot| {
        slot.as_mut()
            .map(|run| tick(run.job.poll(), run.words, run.total, run.stopping))
    });
    let model = ui.global::<JobCopyModel>();
    match seen {
        None => POLL.with(slint::Timer::stop),
        Some(Tick::Busy(Some(text))) => model.set_busy_text(text.into()),
        Some(Tick::Busy(None)) => {}
        Some(Tick::Ended(outcome)) => {
            POLL.with(slint::Timer::stop);
            let total = RUN.take().map_or(0, |run| run.total);
            finish(ui, &outcome, total);
        }
        Some(Tick::Died) => {
            POLL.with(slint::Timer::stop);
            let source_id = RUN.take().map(|run| run.source_id);
            model.set_busy(false);
            model.set_busy_text(SharedString::new());
            dialog::copies_made(ui, &[], RUN_DIED.to_string());
            // Nobody knows how many rows were added.
            if let Some(id) = source_id {
                job_changed(id);
            }
        }
    }
}

/// How a run of `total` copies ends the dialog.
fn ending(outcome: &Outcome, total: usize) -> Ending {
    let made = outcome.copies.made.len();
    let notice = outcome.notice.as_deref().filter(|_| made > 0);
    outcome.copies.refusal.as_ref().map_or_else(
        || Ending::Close {
            text: with_notice(retained_note(made, total), notice),
            warn: notice.is_some(),
        },
        |message| Ending::Stay {
            message: with_notice(partial(message, made, total), notice),
        },
    )
}

/// Ends the run: refreshes the queue once, then closes the dialog, or keeps it open with what
/// is left to do and the sentence that stopped it.
fn finish(ui: &MainWindow, outcome: &Outcome, total: usize) {
    let model = ui.global::<JobCopyModel>();
    model.set_busy(false);
    model.set_busy_text(SharedString::new());
    if let Some((_, last)) = outcome.copies.made.last() {
        job_changed(*last);
    }
    match ending(outcome, total) {
        Ending::Close { text, warn } => {
            close_dialog(ui);
            crate::gui::show_toast(ui, &text, toast_kind(MessageKind::Info, warn));
        }
        Ending::Stay { message } => {
            let made: Vec<String> = outcome
                .copies
                .made
                .iter()
                .map(|(material, _)| material.clone())
                .collect();
            dialog::copies_made(ui, &made, message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{dialog::{DIALOG, Dialog}, *};
    use crate::{
        bridge::render_thread::RenderContext,
        gui::{
            render_jobs::edit::{
                save::{EditDeps, install_deps},
                fixtures::still_of,
                tests_save::{db, still_job, store, video_job},
            },
            window_local,
        },
        harness_support::refuse_next_thread,
        settings::{SettingsFile, SettingsPersister},
    };
    use pleochroma_render_jobs::job::{JobKind, OverlayMetric, OverlaySelection};
    use slint::Model as _;
    use std::sync::{Arc, Mutex};

    #[test]
    fn a_look_at_the_run_says_which_copy_is_made() {
        let look = |done, words, stopping| {
            tick(JobPoll::Running { done }, words, 3, stopping)
        };
        let busy = |text: &str| Tick::Busy(Some(text.to_string()));
        assert_eq!(look(0, "Measuring", false), busy("Measuring... 1 of 3"));
        assert_eq!(look(2, "Copying", false), busy("Copying... 3 of 3"));
        assert_eq!(look(3, "Copying", false), busy("Copying... 3 of 3"));
        assert_eq!(look(1, "Copying", true), Tick::Busy(None));
        let outcome = made(1, None);
        assert_eq!(
            tick(JobPoll::Finished(outcome.clone()), "Copying", 3, false),
            Tick::Ended(outcome)
        );
        assert_eq!(
            tick(JobPoll::Died("boom".to_string()), "Copying", 3, false),
            Tick::Died
        );
    }

    fn made(count: usize, refusal: Option<&str>) -> Outcome {
        Outcome {
            copies: Copies {
                made: ["Ruby", "Sapphire", "Spinel"]
                    .iter()
                    .take(count)
                    .enumerate()
                    .map(|(at, name)| ((*name).to_string(), 8 + i64::try_from(at).unwrap_or(0)))
                    .collect(),
                refusal: refusal.map(str::to_string),
            },
            notice: None,
        }
    }

    #[test]
    fn every_end_of_a_run_says_what_stays_in_the_queue() {
        let close = |text: &str, warn| Ending::Close {
            text: text.to_string(),
            warn,
        };
        let stay = |message: &str| Ending::Stay {
            message: message.to_string(),
        };
        let noted = |mut outcome: Outcome| {
            outcome.notice = Some("N.".to_string());
            outcome
        };
        assert_eq!(
            ending(&made(3, None), 3),
            close("3 copies were added to the queue.", false)
        );
        assert_eq!(
            ending(&made(1, None), 3),
            close(
                "1 of 3 copies were made and stay in the queue; the others were not made.",
                false
            )
        );
        assert_eq!(
            ending(&made(1, Some("No room.")), 3),
            stay(
                "No room. 1 of 3 copies were made and stay in the queue; the others were not made."
            )
        );
        assert_eq!(
            ending(&noted(made(0, Some("No room."))), 3),
            stay("No room. No copy was made.")
        );
        let Ending::Close { text, warn } = ending(&noted(made(3, None)), 3) else {
            panic!("a finished run closes");
        };
        assert!(warn);
        assert!(text.starts_with("3 copies were added to the queue.") && text.ends_with("N."));
    }

    #[test]
    fn a_copy_run_that_cannot_start_says_so_and_the_dialog_is_free() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<JobCopyModel>();
            let one = || vec!["Sapphire".to_string()];
            let running = || RUN.with(Option::is_some);

            start_copy(&ui, 1, one());
            assert_eq!(model.get_message(), "Copy to Materials is not set up.");

            let library = Arc::new(Mutex::new(db()));
            let temp = tempfile::tempdir().expect("a temporary settings folder");
            install_deps(EditDeps {
                render_ctx: Arc::new(Mutex::new(RenderContext::default())),
                settings_store: Arc::new(SettingsPersister::spawn(
                    temp.path().join("settings.toml"),
                    SettingsFile::default(),
                )),
            });
            start_copy(&ui, 1, one());
            assert_eq!(model.get_message(), "The job list is not available.");

            vault_desk::install(&library);
            let id = store(&library.lock().expect("the vault"), &still_job("out/a.png"));
            model.set_message(SharedString::new());
            start_copy(&ui, id, Vec::new());
            model.set_busy(true);
            start_copy(&ui, id, one());
            model.set_busy(false);
            assert_eq!(model.get_message(), "");
            assert!(!running());

            let fault = refuse_next_thread("job-copies");
            start_copy(&ui, id, one());
            assert!(fault.reached());
            assert!(model.get_message().starts_with(
                "The copies could not start: the worker thread could not be created"
            ));
            assert!(!model.get_busy() && !running());
            window_local::release_all();
        });
    }

    #[test]
    fn the_word_of_a_run_names_what_it_waits_for() {
        let still = still_of(RenderContext::default(), false);
        let plain = video_job("out/clip");
        let mut drawn = video_job("out/clip");
        if let JobKind::TiltVideo(video) = &mut drawn.kind {
            video.overlay = OverlaySelection::default().with(OverlayMetric::Brilliance, true);
        }
        assert_eq!(words_for(Some(&still)), "Copying");
        assert_eq!(words_for(Some(&plain)), "Copying");
        assert_eq!(words_for(Some(&drawn)), "Measuring");
        assert_eq!(words_for(None), "Copying");
    }

    #[test]
    fn a_refused_run_keeps_the_dialog_with_what_is_left() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<JobCopyModel>();
            let names = ["Quartz", "Ruby", "Sapphire", "Spinel"]
                .map(String::from)
                .to_vec();
            let ticked = names[1..].to_vec();
            let job = still_of(RenderContext::default(), false);
            DIALOG.set(Some(Dialog::new(job, names, ticked)));
            model.set_open(true);

            let mut refused = made(2, Some("No room."));
            refused.copies.made = vec![("Ruby".to_string(), 8), ("Sapphire".to_string(), 9)];
            finish(&ui, &refused, 3);
            assert!(model.get_open() && !model.get_busy());
            let picked: Vec<String> = model
                .get_picked()
                .iter()
                .map(|name| name.to_string())
                .collect();
            assert_eq!(picked, ["Spinel"]);
            assert_eq!(
                model.get_message(),
                "No room. 2 of 3 copies were made and stay in the queue; the others were not made."
            );

            finish(&ui, &made(1, None), 1);
            assert!(!model.get_open());
            assert_eq!(
                ui.global::<crate::MessageModel>().get_text(),
                "1 copy was added to the queue."
            );
            window_local::release_all();
        });
    }
}
