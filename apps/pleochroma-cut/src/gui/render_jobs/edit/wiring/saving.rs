//! What the session's settings mean, for the buttons and for Save Changes and Save as New Job,
//! and what a press says.

use super::{
    super::{
        save::{SaveAnswer, SaveOrder, SaveOutcome, on_job_writer, prepared_job, write_save},
        save_gates::{Blocker, Press, RunKey, SaveAction, SaveFacts},
        seed::{Controls, SESSION, Seed, edit_from_controls, read_controls},
    },
    close, refresh, sync_material,
};
use crate::{
    JobEditModel, MainWindow,
    gui::{
        messages::MessageKind,
        render_jobs::{
            controller::{is_running, job_changed},
            convert::job_state,
            tray_notice::{toast_kind, with_notice},
        },
        show_toast,
    },
};
use pleochroma_render_jobs::edit::{JobEdit, Requeue};
use pleochroma_vault::db::sqlite::{ExpectedRow, RenderJobState};
use slint::ComponentHandle as _;

/// What the dialog's settings mean now: the edit they give and what a save may do with it.
pub(super) struct Reading {
    pub(super) edit: JobEdit,
    /// Why nothing can be saved, when a sentence belongs to the reason.
    pub(super) refusal: Option<String>,
    pub(super) facts: SaveFacts,
}

/// Reads the session with the controls `now`. It takes the armed long-run confirmation out of
/// the seed; the caller stores what stays armed. It asks for no curve measurement.
pub(super) fn read_settings(seed: &mut Seed, now: &Controls) -> Reading {
    sync_material(seed, now);
    seed.curves.follow(now.material_index);
    let (edit, mut error) = match edit_from_controls(seed, now) {
        Ok(edit) => (edit, None),
        Err(sentence) => (JobEdit::default(), Some(sentence)),
    };
    let needs_curves = error.is_none() && edit.needs_curves(&seed.job) && edit.curves.is_none();
    if needs_curves {
        error = seed.curves.failed().map(str::to_owned);
    }
    let measuring = needs_curves && error.is_none();
    let mut run = None;
    if error.is_none() && !measuring {
        match prepared_job(&seed.job, &edit) {
            Ok(job) => run = RunKey::of(&job),
            Err(sentence) => error = Some(sentence),
        }
    }
    let edited = *now != seed.controls || seed.hdr_path.is_some();
    let (blocker, refusal) = if seed.saving {
        (Some(Blocker::Saving), None)
    } else if error.is_some() {
        (Some(Blocker::Refused), error)
    } else if measuring {
        (Some(Blocker::Measuring), None)
    } else if seed.material_blocked {
        (
            Some(Blocker::MaterialBlocked),
            Some(seed.material_note.clone()),
        )
    } else if seed.hdr_checking {
        (Some(Blocker::HdrChecking), None)
    } else {
        (None, None)
    };
    Reading {
        edit,
        refusal,
        facts: SaveFacts {
            edited,
            blocker,
            run,
            armed: seed.armed_long_run.take(),
        },
    }
}

/// What a save press found when it read the session.
enum SavePress {
    /// Save this order for the dialog with this number.
    Save {
        order: Box<SaveOrder>,
        generation: u64,
    },
    /// The press only confirmed a long video for this action and these settings: the same
    /// action pressed again saves.
    Confirm,
    /// Saving is not available; the refreshed dialog says why.
    Refuse,
}

/// Drops an armed long-run confirmation after a save attempt ended without saving.
fn clear_long_run_arming() {
    SESSION.with_mut(|cell| {
        if let Some(seed) = cell.as_mut() {
            seed.armed_long_run = None;
        }
    });
}

/// Reads the session for a press: the order to save, or what to do instead. An order marks the
/// dialog as saving.
fn read_press(ui: &MainWindow, as_new: bool, requeue: Requeue) -> Option<SavePress> {
    let now = read_controls(ui);
    let action = SaveAction::of(as_new);
    SESSION.with_mut(|slot| {
        let seed = slot.as_mut()?;
        let Reading { edit, facts, .. } = read_settings(seed, &now);
        seed.armed_long_run = facts.arming_after(action);
        Some(match facts.press(action) {
            Press::Refuse => SavePress::Refuse,
            Press::Confirm => SavePress::Confirm,
            Press::Proceed => {
                seed.saving = true;
                SavePress::Save {
                    order: Box::new(SaveOrder {
                        id: seed.id,
                        expected: seed.expected.clone(),
                        job: seed.job.clone(),
                        edit,
                        as_new,
                        requeue,
                    }),
                    generation: seed.generation,
                }
            }
        })
    })
}

/// Keeps the dialog open with `sentence`; nothing was written.
fn say_refusal(ui: &MainWindow, sentence: &str) {
    clear_long_run_arming();
    refresh(ui);
    ui.global::<JobEditModel>().set_message(sentence.into());
}

/// Save Changes (`as_new` false) or Save as New Job, with the answer to the question if asked.
pub(super) fn do_save(ui: &MainWindow, as_new: bool, requeue: Requeue) {
    let (order, generation) = match read_press(ui, as_new, requeue) {
        None => return,
        // Nothing is written: the dialog shows what was confirmed, or why saving is off.
        Some(SavePress::Confirm | SavePress::Refuse) => {
            refresh(ui);
            return;
        }
        Some(SavePress::Save { order, generation }) => (order, generation),
    };
    refresh(ui);
    let id = order.id;
    // A start in between is caught by the claim the worker takes.
    let running = is_running(id);
    on_job_writer(
        ui,
        move |vault| write_save(vault, &order, running),
        move |ui: &MainWindow, answer| {
            let answer = answer.unwrap_or_else(|lost| {
                SaveAnswer::refused(lost.sentence("The job could not be saved"))
            });
            land_save(ui, id, generation, &answer);
        },
    );
}

/// How the end of a save is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum AfterSave {
    /// The dialog closes and the message is shown.
    Close { text: String, warn: bool },
    /// The dialog that asked is gone: only the message is shown.
    Tell { text: String, warn: bool },
    /// The dialog that asked says the row changed.
    RowChanged,
    /// The dialog that asked takes over how far the job came, and says what Save does now.
    Progressed { row: ExpectedRow, text: String },
    /// The dialog that asked puts the question about rendering again.
    Ask,
    /// The dialog that asked stays with this sentence.
    Message(String),
}

/// What the dialog says when the job rendered further and the save would start it over.
fn progressed_text(row: &ExpectedRow) -> String {
    if row.state == RenderJobState::Done {
        return "This job was finished while you were editing. Save Changes again to render it \
                from the start."
            .to_owned();
    }
    let frames = row.frames_done;
    let noun = if frames == 1 { "frame" } else { "frames" };
    format!(
        "This job has {frames} finished {noun} now. Save Changes again to render it from the \
         start."
    )
}

/// What the save of job `id` ends in; `same_dialog`: the dialog that asked is still open.
pub(super) fn after_save(id: i64, answer: &SaveAnswer, same_dialog: bool) -> AfterSave {
    let written = |message: String| {
        let text = with_notice(
            with_notice(message, answer.taken.as_deref()),
            answer.notice.as_deref(),
        );
        let warn = answer.notice.is_some();
        if same_dialog {
            AfterSave::Close { text, warn }
        } else {
            AfterSave::Tell { text, warn }
        }
    };
    let not_saved = |why: &str| AfterSave::Tell {
        text: format!("Job {id} was not saved: {why}"),
        warn: true,
    };
    match &answer.outcome {
        SaveOutcome::Saved => written(format!("Job {id} saved.")),
        SaveOutcome::Created(new_id) => written(format!("Saved as new job {new_id}.")),
        SaveOutcome::RowChanged if same_dialog => AfterSave::RowChanged,
        SaveOutcome::RowChanged => not_saved("it changed while you were editing."),
        SaveOutcome::Progressed(row) if same_dialog => AfterSave::Progressed {
            row: row.clone(),
            text: progressed_text(row),
        },
        SaveOutcome::Progressed(_) => {
            not_saved("it rendered meanwhile, and the change starts it over.")
        }
        SaveOutcome::AskRequeue if same_dialog => AfterSave::Ask,
        SaveOutcome::AskRequeue => {
            not_saved("it is finished, and the change asks whether to render it again.")
        }
        SaveOutcome::Refused(sentence) if same_dialog => AfterSave::Message(sentence.clone()),
        SaveOutcome::Refused(sentence) => not_saved(sentence),
    }
}

/// The answer of a save of job `id` that the dialog with number `generation` asked for.
fn land_save(ui: &MainWindow, id: i64, generation: u64, answer: &SaveAnswer) {
    let same_dialog = SESSION.with_mut(|cell| {
        cell.as_mut()
            .filter(|seed| seed.generation == generation)
            .map(|seed| seed.saving = false)
            .is_some()
    });
    match answer.outcome {
        SaveOutcome::Saved => job_changed(id),
        SaveOutcome::Created(new_id) => job_changed(new_id),
        _ => {}
    }
    let kind = |warn: bool| toast_kind(MessageKind::Success, warn);
    match after_save(id, answer, same_dialog) {
        AfterSave::Close { text, warn } => {
            close(ui);
            show_toast(ui, &text, kind(warn));
        }
        AfterSave::Tell { text, warn } => show_toast(ui, &text, kind(warn)),
        AfterSave::RowChanged => {
            clear_long_run_arming();
            SESSION.with_mut(|cell| {
                if let Some(seed) = cell.as_mut() {
                    seed.refused = Some(
                        "This job changed while you were editing; nothing was changed.".to_string(),
                    );
                }
            });
            ui.global::<JobEditModel>().set_requeue_question_open(false);
            refresh(ui);
        }
        AfterSave::Progressed { row, text } => {
            SESSION.with_mut(|cell| {
                if let Some(seed) = cell.as_mut() {
                    seed.state = job_state(row.state);
                    seed.expected = row;
                }
            });
            ui.global::<JobEditModel>().set_requeue_question_open(false);
            // Not kept in the seed: the next change of a control takes the sentence away.
            say_refusal(ui, &text);
        }
        AfterSave::Ask => {
            refresh(ui);
            ui.global::<JobEditModel>().set_requeue_question_open(true);
        }
        AfterSave::Message(sentence) => say_refusal(ui, &sentence),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::super::{
            curve_state::Measurement,
            save::{
                EditDeps, SaveAnswer, SaveOrder, SaveOutcome, install_deps, write_save,
            },
            save_gates::{Blocker, Press, SaveAction},
            seed::{SESSION, Seed, write_controls},
            tests_kept::sapphire_video_seed,
            tests_save::{db, reload, still_job, store, video_job, video_seed},
        },
        AfterSave, after_save, do_save, read_settings,
    };
    use crate::{
        JobEditModel, MainWindow,
        bridge::render_thread::RenderContext,
        gui::{vault_desk::Vault, window_local},
        settings::{SettingsFile, SettingsPersister},
    };
    use pleochroma_render_jobs::{
        JobKind, RenderJobFile,
        edit::{JobEdit, Requeue},
    };
    use pleochroma_vault::db::sqlite::{Database, ExpectedRow};
    use slint::ComponentHandle as _;
    use std::{
        path::PathBuf,
        sync::{Arc, Mutex},
    };

    mod notice;
    mod progress;

    fn still_seed() -> Seed {
        let library = db();
        let id = store(&library, &still_job("out/a.png"));
        let (meta, job) = reload(&library, id);
        video_seed(&meta, job)
    }

    /// A tilt video of 0 to 20 degrees in steps of 0.01: 2,001 frames.
    fn long_video_job() -> RenderJobFile {
        let mut job = video_job("frames/clip");
        if let JobKind::TiltVideo(video) = &mut job.kind {
            video.start_deg = 0.0;
            video.end_deg = 20.0;
            video.step_deg = 0.01;
            video.total_frames = 2001;
        }
        job
    }

    /// The blocker and sentence of one reading, and what a press of each action does.
    fn check(
        case: &str,
        seed: &mut Seed,
        now: &super::super::super::seed::Controls,
        blocker: Blocker,
        sentence: Option<&str>,
    ) {
        let reading = read_settings(seed, now);
        assert_eq!(reading.facts.blocker, Some(blocker), "{case}");
        assert_eq!(reading.refusal.as_deref(), sentence, "{case}");
        for action in [SaveAction::Save, SaveAction::SaveAsNew] {
            assert_eq!(reading.facts.press(action), Press::Refuse, "{case}");
        }
    }

    #[test]
    fn every_blocker_of_the_dialog_stops_the_save_too() {
        let colon = "The file name cannot contain \":\".";
        let mut seed = still_seed();
        let mut bad_name = seed.controls.clone();
        bad_name.file_name = "a:b".to_string();
        check("name", &mut seed, &bad_name, Blocker::Refused, Some(colon));

        let mut video = sapphire_video_seed(2);
        let now = video.controls.clone();
        check("curves", &mut video, &now, Blocker::Measuring, None);
        let ticket: Measurement = video.curves.begin(video.generation).0;
        assert!(video.curves.accept(ticket, Err("x".to_string())));
        check(
            "failed curves",
            &mut video,
            &now,
            Blocker::Refused,
            Some("The tilt curves could not be measured: x"),
        );

        let mut seed = still_seed();
        let now = seed.controls.clone();
        seed.material_blocked = true;
        seed.material_note = "Choose an available material.".to_string();
        seed.message.clear();
        check(
            "material",
            &mut seed,
            &now,
            Blocker::MaterialBlocked,
            Some("Choose an available material."),
        );

        let mut seed = still_seed();
        seed.hdr_checking = true;
        let now = seed.controls.clone();
        check("map", &mut seed, &now, Blocker::HdrChecking, None);

        let mut seed = still_seed();
        seed.job.scene.width = 4;
        let mut labelled = seed.controls.clone();
        labelled.label = "x".to_string();
        let reading = read_settings(&mut seed, &labelled);
        assert_eq!(reading.facts.blocker, Some(Blocker::Refused));
        let said = reading.refusal.expect("a sentence");
        assert!(said.contains("picture size"), "{said}");
        for action in [SaveAction::Save, SaveAction::SaveAsNew] {
            assert_eq!(reading.facts.press(action), Press::Refuse);
        }

        let mut seed = still_seed();
        seed.hdr_checking = true;
        check(
            "two reasons",
            &mut seed,
            &bad_name,
            Blocker::Refused,
            Some(colon),
        );
    }

    #[test]
    fn an_edit_and_a_located_map_decide_what_is_edited() {
        let mut seed = still_seed();
        let mut labelled = seed.controls.clone();
        labelled.label = "x".to_string();
        let reading = read_settings(&mut seed, &labelled);
        assert_eq!(reading.facts.blocker, None);
        assert_eq!(reading.refusal, None);
        assert!(reading.facts.edited);
        assert_eq!(reading.facts.run, None);
        for action in [SaveAction::Save, SaveAction::SaveAsNew] {
            assert_eq!(reading.facts.press(action), Press::Proceed);
        }

        let now = seed.controls.clone();
        let reading = read_settings(&mut seed, &now);
        assert!(!reading.facts.edited);
        assert_eq!(reading.facts.press(SaveAction::Save), Press::Refuse);
        assert_eq!(reading.facts.press(SaveAction::SaveAsNew), Press::Proceed);

        seed.hdr_path = Some("maps/a.hdr".into());
        let reading = read_settings(&mut seed, &now);
        assert!(reading.facts.edited);
        assert_eq!(reading.facts.blocker, Some(Blocker::Refused));
    }

    #[test]
    fn a_long_video_is_confirmed_by_the_same_reading() {
        let library = db();
        let id = store(&library, &long_video_job());
        let (meta, job) = reload(&library, id);
        let mut seed = video_seed(&meta, job);
        let mut now = seed.controls.clone();
        now.label = "x".to_string();

        let first = read_settings(&mut seed, &now);
        assert_eq!(seed.armed_long_run, None);
        assert_eq!(first.facts.press(SaveAction::Save), Press::Confirm);
        seed.armed_long_run = first.facts.arming_after(SaveAction::Save);

        let second = read_settings(&mut seed, &now);
        assert_eq!(second.facts.press(SaveAction::Save), Press::Proceed);
        assert_eq!(second.facts.press(SaveAction::SaveAsNew), Press::Confirm);
        seed.armed_long_run = second.facts.arming_after(SaveAction::Save);

        now.end_deg = 21;
        let changed = read_settings(&mut seed, &now);
        assert_eq!(changed.facts.press(SaveAction::Save), Press::Confirm);
    }

    /// Opens the dialog's session and controls on job `id`, as the Edit button does.
    fn open(ui: &MainWindow, library: &Mutex<Database>, id: i64) {
        let (meta, job) = reload(&library.lock().expect("the library"), id);
        let seed = video_seed(&meta, job);
        write_controls(ui, &seed.controls);
        SESSION.set(Some(seed));
        ui.global::<JobEditModel>().set_open(true);
    }

    #[test]
    fn a_save_with_an_unreadable_queue_says_so_and_writes_nothing() {
        let temp = tempfile::tempdir().expect("a temporary folder");
        let path = temp.path().join("vault.sqlite");
        let library = Database::new(path.to_str()).expect("opens");
        let still = store(&library, &still_job("out/a.png"));
        let (meta, job) = reload(&library, still);
        let revision = meta.revision;
        let order = SaveOrder {
            id: still,
            expected: ExpectedRow::from_meta(&meta),
            job,
            edit: JobEdit {
                output: Some(PathBuf::from("out/ring.png")),
                ..JobEdit::default()
            },
            as_new: false,
            requeue: Requeue::NotAsked,
        };
        let library = Arc::new(Mutex::new(library));
        let vault = Vault::for_test(Arc::clone(&library), None);

        let second = rusqlite::Connection::open(&path).expect("a second connection");
        pleochroma_vault::db::sqlite::register_sql_functions(&second).expect("the functions");
        let rename = |from: &str, to: &str| {
            let sql = format!("ALTER TABLE render_jobs RENAME COLUMN {from} TO {to}");
            second.execute(&sql, []).expect("renames");
        };
        rename("output_path", "place");
        let answer = write_save(&vault, &order, false);

        let SaveOutcome::Refused(message) = answer.outcome else {
            panic!("not refused: {:?}", answer.outcome);
        };
        assert!(
            message.starts_with("The render job list could not be read: "),
            "{message}"
        );
        rename("place", "output_path");
        let (meta, job) = reload(&library.lock().expect("the library"), still);
        assert_eq!((meta.revision, job.output.as_str()), (revision, "out/a.png"));
    }

    #[test]
    fn a_saving_dialog_refuses_a_second_save() {
        let mut seed = still_seed();
        seed.saving = true;
        seed.hdr_checking = true;
        let mut bad_name = seed.controls.clone();
        bad_name.file_name = "a:b".to_string();
        check("saving", &mut seed, &bad_name, Blocker::Saving, None);
        let gates = read_settings(&mut seed, &bad_name).facts.gates();
        assert_eq!((gates.save, gates.save_as_new), (false, false));
    }

    #[test]
    fn every_end_of_a_save_is_told_where_the_cutter_is() {
        let said = |outcome: SaveOutcome, notice: Option<&str>, taken: Option<&str>, same| {
            after_save(
                3,
                &SaveAnswer {
                    outcome,
                    notice: notice.map(str::to_owned),
                    taken: taken.map(str::to_owned),
                },
                same,
            )
        };
        let close = |text: &str, warn| AfterSave::Close {
            text: text.to_owned(),
            warn,
        };
        let tell = |text: &str, warn| AfterSave::Tell {
            text: text.to_owned(),
            warn,
        };
        let taken = "The name was taken, so it writes to ring (2).png.";
        let saved = || SaveOutcome::Saved;
        assert_eq!(said(saved(), None, None, true), close("Job 3 saved.", false));
        assert_eq!(
            said(saved(), None, Some(taken), true),
            close(&format!("Job 3 saved. {taken}"), false)
        );
        assert_eq!(
            said(saved(), Some("Off."), None, true),
            close("Job 3 saved. Off.", true)
        );
        assert_eq!(said(saved(), None, None, false), tell("Job 3 saved.", false));
        assert_eq!(
            said(SaveOutcome::Created(5), None, None, true),
            close("Saved as new job 5.", false)
        );
        assert_eq!(
            said(SaveOutcome::Created(5), None, None, false),
            tell("Saved as new job 5.", false)
        );
        assert_eq!(
            said(SaveOutcome::RowChanged, None, None, true),
            AfterSave::RowChanged
        );
        assert_eq!(
            said(SaveOutcome::RowChanged, None, None, false),
            tell(
                "Job 3 was not saved: it changed while you were editing.",
                true
            )
        );
        assert_eq!(
            said(SaveOutcome::AskRequeue, None, None, true),
            AfterSave::Ask
        );
        assert_eq!(
            said(SaveOutcome::AskRequeue, None, None, false),
            tell(
                "Job 3 was not saved: it is finished, and the change asks whether to render it again.",
                true
            )
        );
        let refused = || SaveOutcome::Refused("No room.".to_owned());
        assert_eq!(
            said(refused(), None, None, true),
            AfterSave::Message("No room.".to_owned())
        );
        assert_eq!(
            said(refused(), None, None, false),
            tell("Job 3 was not saved: No room.", true)
        );
    }

    #[test]
    fn a_save_that_is_not_available_writes_nothing_and_says_why() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let library = db();
            let still = store(&library, &still_job("out/a.png"));
            let video = store(&library, &long_video_job());
            let library = Arc::new(Mutex::new(library));
            let temp = tempfile::tempdir().expect("a temporary settings folder");
            install_deps(EditDeps {
                render_ctx: Arc::new(Mutex::new(RenderContext::default())),
                settings_store: Arc::new(SettingsPersister::spawn(
                    temp.path().join("settings.toml"),
                    SettingsFile::default(),
                )),
            });
            let row = |id| reload(&library.lock().expect("the library"), id);
            let model = ui.global::<JobEditModel>();
            let revision = row(still).0.revision;

            open(&ui, &library, still);
            do_save(&ui, false, Requeue::NotAsked);
            assert!(model.get_open());
            assert_eq!(model.get_message(), "");
            assert_eq!(row(still).0.revision, revision);

            model.set_file_name("a:b".into());
            do_save(&ui, false, Requeue::NotAsked);
            assert!(model.get_open());
            assert_eq!(model.get_message(), "The file name cannot contain \":\".");
            assert_eq!(row(still).0.revision, revision);

            // No desk is installed here, so the worker writes nothing and only the press counts.
            model.set_file_name("a.png".into());
            model.set_label("New label".into());
            do_save(&ui, false, Requeue::NotAsked);
            assert!(model.get_open());
            assert!(!model.get_can_save() && !model.get_can_save_as_new());
            let saving = || SESSION.with(|cell| cell.as_ref().is_some_and(|seed| seed.saving));
            assert!(saving());
            do_save(&ui, false, Requeue::NotAsked);
            assert!(saving());
            assert_eq!(row(still).0.revision, revision);

            let revision = row(video).0.revision;
            open(&ui, &library, video);
            model.set_label("New label".into());
            do_save(&ui, false, Requeue::NotAsked);
            assert!(model.get_open());
            let note = model.get_long_run_note();
            assert!(note.starts_with("Confirmed for 2001 frames"), "{note}");
            assert_eq!(row(video).0.revision, revision);
            window_local::release_all();
        });
    }
}
