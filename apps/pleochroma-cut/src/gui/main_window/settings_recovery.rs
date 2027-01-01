//! Persistent status and recovery actions for a settings file that cannot be read, at the
//! start or later.

use crate::{
    MainWindow, SettingsRecoveryModel,
    gui::{
        messages::MessageKind,
        pickers::{PickerKind, PickerRequest, pick},
        show_toast,
        thread_start::{refusal_sentence, start_thread},
    },
    settings::{
        SettingsPersister,
        store::{
            self, RecoveryBackup, SettingsLoadOutcome, SettingsRecoveryError, SettingsWriteError,
        },
    },
};
use slint::ComponentHandle;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

type KnownBackup = Arc<Mutex<Option<PathBuf>>>;

/// The sentence once a file that stood in the way can be saved into again.
pub(super) const RESUMED: &str =
    "The settings file can be used again. Your changes are saved.";

/// What the notice keeps between two looks at the settings file.
#[derive(Clone)]
pub(super) struct RecoveryNotice {
    path: PathBuf,
    backup: KnownBackup,
}

impl RecoveryNotice {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            backup: Arc::new(Mutex::new(None)),
        }
    }

    /// A save found a file it cannot read: shows the notice with its actions and looks at the
    /// file.
    pub(super) fn needs_recovery(&self, ui: &MainWindow, settings: &Arc<SettingsPersister>) {
        let model = ui.global::<SettingsRecoveryModel>();
        model.set_notice_visible(true);
        model.set_actions_available(true);
        if model.get_busy() {
            return;
        }
        model.set_busy(true);
        model.set_action_error("".into());
        start_look(ui, self, settings);
    }
}

/// Wires the buttons of the notice and shows it when the start could not use the file.
pub(super) fn wire(
    ui: &MainWindow,
    settings: &Arc<SettingsPersister>,
    notice: RecoveryNotice,
    outcome: SettingsLoadOutcome,
) {
    wire_dismiss(ui, settings);
    if !outcome.permits_writes() {
        ui.global::<SettingsRecoveryModel>().set_notice_visible(true);
        present_outcome(ui, &notice.path, &notice.backup, outcome, false);
    }
    wire_backup(ui, Arc::clone(settings), Arc::clone(&notice.backup));
    wire_retry(ui, notice, Arc::clone(settings));
}

/// Wires the close button of the notice. Closing the note about adjusted settings stores
/// the adjusted values.
fn wire_dismiss(ui: &MainWindow, settings: &Arc<SettingsPersister>) {
    let ui_weak = ui.as_weak();
    let settings = Arc::clone(settings);
    ui.global::<SettingsRecoveryModel>().on_dismiss(move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        let model = ui.global::<SettingsRecoveryModel>();
        if !model.get_can_dismiss() {
            return;
        }
        let corrections = model.get_corrections();
        model.set_corrections("".into());
        model.set_notice_visible(false);
        if corrections.is_empty() {
            return;
        }
        let ui_weak = ui.as_weak();
        settings.accept_corrections(move |result| {
            let _ = ui_weak.upgrade_in_event_loop(move |ui| land_accepted(&ui, result));
        });
    });
}

/// Says so when the adjusted values could not be stored.
fn land_accepted(ui: &MainWindow, result: Result<(), SettingsWriteError>) {
    if let Err(error) = result {
        let sentence = format!("The adjusted settings could not be stored. {error}");
        show_toast(ui, &sentence, MessageKind::Error);
    }
}

/// The writer saved into the file again by itself. While an action runs, that action brings
/// its own text.
pub(super) fn resumed(ui: &MainWindow) {
    let model = ui.global::<SettingsRecoveryModel>();
    if !model.get_notice_visible() || model.get_busy() {
        return;
    }
    model.set_message(RESUMED.into());
    model.set_actions_available(false);
    model.set_action_error("".into());
}

fn present_outcome(
    ui: &MainWindow,
    path: &Path,
    existing_backup: &KnownBackup,
    outcome: SettingsLoadOutcome,
    resumed: bool,
) {
    let model = ui.global::<SettingsRecoveryModel>();
    let blocked = !outcome.permits_writes();
    let message = outcome_message(path, &outcome, resumed);
    let verified_backup = match outcome {
        SettingsLoadOutcome::PreservedCorruption { backup } => Some(backup),
        _ => None,
    };
    model.set_actions_available(blocked);
    set_known_backup(ui, existing_backup, verified_backup);
    model.set_message(message.into());
}

/// The sentence that says what became of the settings file at `path`; `resumed` says that
/// this session saved into it again.
fn outcome_message(path: &Path, outcome: &SettingsLoadOutcome, resumed: bool) -> String {
    let path_label = path.display();
    match outcome {
        SettingsLoadOutcome::New | SettingsLoadOutcome::Loaded if resumed => RESUMED.to_owned(),
        SettingsLoadOutcome::New => format!(
            "The settings file is now absent at {path_label}. Restart to start with defaults. \
             Changes in this session remain temporary."
        ),
        SettingsLoadOutcome::Loaded => format!(
            "The settings file at {path_label} can now be read. Restart to use it. \
             Changes in this session remain temporary."
        ),
        SettingsLoadOutcome::PreservedCorruption { backup } => format!(
            "The settings file is damaged. A verified backup is at {}. Saving is paused.",
            backup.display()
        ),
        SettingsLoadOutcome::Corrupt { backup_error } => format!(
            "The settings file at {path_label} is damaged and its backup failed ({backup_error}). \
             Saving is paused."
        ),
        SettingsLoadOutcome::Inaccessible { reason } => format!(
            "Could not read the settings file at {path_label} ({reason}). Saving is paused."
        ),
        SettingsLoadOutcome::Incompatible { reason } => format!(
            "This version cannot use the settings file at {path_label} ({reason}). \
             Saving is paused."
        ),
    }
}

fn set_known_backup(ui: &MainWindow, known: &KnownBackup, backup: Option<PathBuf>) {
    ui.global::<SettingsRecoveryModel>()
        .set_backup_verified(backup.is_some());
    *known.lock().unwrap_or_else(PoisonError::into_inner) = backup;
}

fn wire_retry(ui: &MainWindow, notice: RecoveryNotice, settings: Arc<SettingsPersister>) {
    let ui_weak = ui.as_weak();
    ui.global::<SettingsRecoveryModel>().on_retry(move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        if begin_action(&ui) {
            start_look(&ui, &notice, &settings);
        }
    });
}

/// Looks at the settings file on a thread of its own and shows what it found. The caller has
/// set the notice to busy.
fn start_look(ui: &MainWindow, notice: &RecoveryNotice, settings: &Arc<SettingsPersister>) {
    let existing = notice
        .backup
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let backup = Arc::clone(&notice.backup);
    let path = notice.path.clone();
    let settings = Arc::clone(settings);
    let ui_weak = ui.as_weak();
    let started = start_thread("settings-retry", move || {
        let (outcome, resumed) = look(&path, existing.as_deref(), &settings);
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            present_outcome(&ui, &path, &backup, outcome, resumed);
            ui.global::<SettingsRecoveryModel>().set_busy(false);
        });
    });
    if let Err(error) = started {
        let what = "The settings file could not be read again";
        let model = ui.global::<SettingsRecoveryModel>();
        model.set_busy(false);
        model.set_message(refusal_sentence(what, &error).into());
    }
}

/// Reads the file again and, when it can be used, saves into it. Blocks.
fn look(
    path: &Path,
    existing: Option<&Path>,
    settings: &SettingsPersister,
) -> (SettingsLoadOutcome, bool) {
    let outcome = store::retry_load_outcome(path, existing);
    let resumed = outcome.permits_writes() && settings.resume();
    (outcome, resumed)
}

fn wire_backup(ui: &MainWindow, settings: Arc<SettingsPersister>, backup: KnownBackup) {
    let ui_weak = ui.as_weak();
    ui.global::<SettingsRecoveryModel>()
        .on_backup_and_enable(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            if !begin_action(&ui) {
                return;
            }
            let known = backup
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            if let Some(known) = known {
                back_up_and_enable(
                    &ui,
                    &settings,
                    RecoveryBackup::Existing(known),
                    Arc::clone(&backup),
                );
                return;
            }
            let settings = Arc::clone(&settings);
            let backup = Arc::clone(&backup);
            pick(
                &ui,
                PickerRequest {
                    kind: PickerKind::SaveFile,
                    title: Some("Save Original Settings to a New Backup File".into()),
                    filters: Vec::new(),
                    default_file_name: Some("pleochroma-cut-settings-backup.toml".into()),
                    start_at: None,
                },
                move |ui, destination| {
                    if let Some(destination) = destination {
                        back_up_and_enable(
                            ui,
                            &settings,
                            RecoveryBackup::Export(destination),
                            backup,
                        );
                    } else {
                        ui.global::<SettingsRecoveryModel>().set_busy(false);
                    }
                },
            );
        });
}

fn begin_action(ui: &MainWindow) -> bool {
    let model = ui.global::<SettingsRecoveryModel>();
    if !model.get_actions_available() || model.get_busy() {
        return false;
    }
    model.set_busy(true);
    model.set_action_error("".into());
    true
}

fn back_up_and_enable(
    ui: &MainWindow,
    settings: &SettingsPersister,
    backup: RecoveryBackup,
    known: KnownBackup,
) {
    let ui_weak = ui.as_weak();
    settings.back_up_and_enable(backup, move |result| {
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            let model = ui.global::<SettingsRecoveryModel>();
            model.set_busy(false);
            match result {
                Ok(backup) => {
                    model.set_actions_available(false);
                    model.set_message(
                        format!(
                            "Saving is enabled. The original settings are backed up at {}.",
                            backup.display()
                        )
                        .into(),
                    );
                }
                Err(SettingsRecoveryError::Backup(error)) => {
                    if model.get_backup_verified() {
                        model.set_message(
                            "The previous backup could not be used. Saving is paused.".into(),
                        );
                    }
                    set_known_backup(&ui, &known, None);
                    model.set_action_error(format!("Saving is still paused. {error}").into());
                }
                Err(SettingsRecoveryError::Save { backup, error }) => {
                    model.set_message(
                        format!(
                            "The original settings are backed up at {}. Saving is paused.",
                            backup.display()
                        )
                        .into(),
                    );
                    set_known_backup(&ui, &known, Some(backup));
                    model.set_action_error(
                        format!("Could not save this session's settings. {error}").into(),
                    );
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness_support::refuse_next_thread;
    use pleochroma_cut_ui_units::on_ui_thread;

    const GOOD: &str = "[settings]\nexposure = 2.5\n";
    const BROKEN: &str = "[settings";

    #[test]
    fn a_look_resumes_only_what_can_be_resumed() {
        let folder = tempfile::tempdir().unwrap();
        for (row, (start, repair)) in [(GOOD, true), (GOOD, false), ("presets = false\n", true)]
            .into_iter()
            .enumerate()
        {
            let path = folder.path().join(format!("row-{row}.toml"));
            std::fs::write(&path, start).unwrap();
            let (settings, outcome) = SettingsPersister::load(path.clone()).unwrap();
            if outcome.permits_writes() {
                std::fs::write(&path, BROKEN).unwrap();
                settings.update(|file| file.settings.max_bounces = 42);
                assert!(settings.try_flush().is_err(), "row {row}");
            }
            if repair {
                std::fs::write(&path, GOOD).unwrap();
            }
            let (outcome, resumed) = look(&path, None, &settings);
            match row {
                0 => assert_eq!((outcome, resumed), (SettingsLoadOutcome::Loaded, true)),
                1 => {
                    assert!(
                        matches!(outcome, SettingsLoadOutcome::PreservedCorruption { .. }),
                        "{outcome:?}"
                    );
                    assert!(!resumed);
                }
                _ => assert_eq!((outcome, resumed), (SettingsLoadOutcome::Loaded, false)),
            }
        }
    }

    #[test]
    fn the_notice_follows_the_state_of_the_file() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("settings.toml");
            std::fs::write(&path, GOOD).unwrap();
            let (settings, _) = SettingsPersister::load(path.clone()).unwrap();
            let settings = Arc::new(settings);
            let ui = MainWindow::new().unwrap();
            let model = ui.global::<SettingsRecoveryModel>();
            let notice = RecoveryNotice::new(path);
            let show = |outcome, resumed| {
                present_outcome(&ui, &notice.path, &notice.backup, outcome, resumed);
            };

            wire(&ui, &settings, notice.clone(), SettingsLoadOutcome::Loaded);
            assert!(!model.get_notice_visible());
            assert!(!model.get_actions_available());

            show(
                SettingsLoadOutcome::Corrupt {
                    backup_error: "full".into(),
                },
                false,
            );
            assert!(model.get_actions_available());
            let message = model.get_message();
            assert!(
                message.ends_with("its backup failed (full). Saving is paused."),
                "{message}"
            );

            for outcome in [SettingsLoadOutcome::Loaded, SettingsLoadOutcome::New] {
                show(outcome.clone(), true);
                assert!(!model.get_actions_available());
                assert_eq!(model.get_message(), RESUMED);
                show(outcome, false);
                let message = model.get_message();
                assert!(
                    message.ends_with("Changes in this session remain temporary."),
                    "{message}"
                );
            }

            model.set_notice_visible(false);
            model.set_message("x".into());
            resumed(&ui);
            assert_eq!(model.get_message(), "x");
            model.set_notice_visible(true);
            model.set_busy(true);
            resumed(&ui);
            assert_eq!(model.get_message(), "x");
            model.set_busy(false);
            model.set_actions_available(true);
            resumed(&ui);
            assert_eq!(model.get_message(), RESUMED);
            assert!(!model.get_actions_available());

            model.set_busy(true);
            model.set_notice_visible(false);
            model.set_actions_available(false);
            notice.needs_recovery(&ui, &settings);
            assert!(model.get_notice_visible());
            assert!(model.get_actions_available());
            assert!(model.get_busy());
            assert_eq!(model.get_message(), RESUMED);

            model.set_busy(false);
            let fault = refuse_next_thread("settings-retry");
            notice.needs_recovery(&ui, &settings);
            assert!(model.get_notice_visible());
            assert!(model.get_actions_available());
            assert!(!model.get_busy());
            let message = model.get_message();
            assert!(
                message.starts_with("The settings file could not be read again"),
                "{message}"
            );
            assert!(fault.reached());
        });
    }

    #[test]
    fn a_start_that_could_not_use_the_file_shows_the_notice() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("settings.toml");
            std::fs::write(&path, "presets = false\n").unwrap();
            let (settings, _) = SettingsPersister::load(path.clone()).unwrap();
            let settings = Arc::new(settings);
            let ui = MainWindow::new().unwrap();
            let outcome = SettingsLoadOutcome::Incompatible { reason: "x".into() };
            wire(&ui, &settings, RecoveryNotice::new(path), outcome);
            let model = ui.global::<SettingsRecoveryModel>();
            assert!(model.get_notice_visible());
            assert!(model.get_actions_available());
        });
    }

    #[test]
    fn closing_the_note_hides_it_and_stores_only_what_there_is() {
        const ADJUSTED: &str = "Adjusted settings: settings.exposure";
        const HIGH: &str = "[settings]\nexposure = 99.0\n";
        on_ui_thread(|| {
            let folder = tempfile::tempdir().unwrap();
            // Actions waited for, busy, notice shown, the note about adjusted settings.
            for (row, (actions, busy, visible, note)) in [
                (false, false, false, ADJUSTED),
                (false, false, true, ""),
                (true, false, true, "x"),
                (false, true, true, "x"),
            ]
            .into_iter()
            .enumerate()
            {
                let path = folder.path().join(format!("row-{row}.toml"));
                std::fs::write(&path, HIGH).unwrap();
                let (settings, _) = SettingsPersister::load(path.clone()).unwrap();
                let settings = Arc::new(settings);
                let ui = MainWindow::new().unwrap();
                wire_dismiss(&ui, &settings);
                let model = ui.global::<SettingsRecoveryModel>();
                model.set_actions_available(actions);
                model.set_busy(busy);
                model.set_notice_visible(visible);
                model.set_corrections(note.into());
                let may = !actions && !busy;
                assert_eq!(model.get_can_dismiss(), may, "row {row}");

                model.invoke_dismiss();
                settings.try_flush().unwrap();

                assert_eq!(model.get_notice_visible(), visible && !may, "row {row}");
                let left = if may { "" } else { note };
                assert_eq!(model.get_corrections(), left, "row {row}");
                let text = std::fs::read_to_string(&path).unwrap();
                assert_eq!(text != HIGH, row == 0, "row {row}: {text}");
            }
        });
    }

    #[test]
    fn only_a_failure_to_store_the_adjusted_values_is_shown() {
        on_ui_thread(|| {
            let ui = MainWindow::new().unwrap();
            crate::gui::messages::install(&ui);
            let model = ui.global::<crate::MessageModel>();
            land_accepted(&ui, Ok(()));
            assert_eq!(model.get_text(), "");
            land_accepted(&ui, Err(SettingsWriteError::RecoveryRequired));
            assert_eq!(
                model.get_text(),
                "The adjusted settings could not be stored. Back up the original settings \
                 before saving these changes."
            );
            assert_eq!(model.get_kind(), "error");
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn each_outcome_has_its_sentence() {
        let path = Path::new("/c/settings.toml");
        for (outcome, sentence) in [
            (
                SettingsLoadOutcome::New,
                "The settings file is now absent at /c/settings.toml. Restart to start with \
                 defaults. Changes in this session remain temporary.",
            ),
            (
                SettingsLoadOutcome::Loaded,
                "The settings file at /c/settings.toml can now be read. Restart to use it. \
                 Changes in this session remain temporary.",
            ),
            (
                SettingsLoadOutcome::PreservedCorruption {
                    backup: "/c/b".into(),
                },
                "The settings file is damaged. A verified backup is at /c/b. Saving is paused.",
            ),
            (
                SettingsLoadOutcome::Corrupt {
                    backup_error: "full".into(),
                },
                "The settings file at /c/settings.toml is damaged and its backup failed (full). \
                 Saving is paused.",
            ),
            (
                SettingsLoadOutcome::Inaccessible {
                    reason: "denied".into(),
                },
                "Could not read the settings file at /c/settings.toml (denied). Saving is paused.",
            ),
            (
                SettingsLoadOutcome::Incompatible {
                    reason: "`presets` is not a list".into(),
                },
                "This version cannot use the settings file at /c/settings.toml (`presets` is \
                 not a list). Saving is paused.",
            ),
        ] {
            assert_eq!(outcome_message(path, &outcome, false), sentence);
        }
    }
}
