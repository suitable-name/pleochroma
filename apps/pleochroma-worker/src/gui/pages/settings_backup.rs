//! The Settings page's backup and restore dialog.
//!
//! A backup seals the settings and the certificates with a password. A restore swaps the
//! certificate folder, so the coordinator must not run while it happens: a restore stops the
//! coordinator that runs (through the shell's Start and Stop, the way the owner would), waits
//! until it has stopped, restores, shows every page the restored settings, and starts the
//! coordinator again on the restored certificates. A coordinator that was not running stays
//! stopped.
//!
//! This page only ever runs in the coordinator's own window; a backup is never offered to a
//! remote administrator.

use super::{
    picker::{self, Kind, Request},
    settings, worker_mode,
};
use crate::{
    blocks::thread_start::spawn_named,
    control::backend::CoordinatorState,
    gui::{
        app::{ActiveBackend, AppWindow, SettingsState, ShellState, Theme},
        util::{work::could_not_start, write_queue::Writes},
    },
    settings::backup::{self, MIN_PASSWORD_CHARS},
};
use slint::{ComponentHandle, SharedString};
use std::{path::PathBuf, time::Duration};
use zeroize::Zeroizing;

/// How often a restore looks whether the coordinator has stopped.
const STOP_POLL: Duration = Duration::from_millis(250);

/// How many looks a restore takes before it gives up (two minutes: a render that runs ends at
/// its next slice boundary first).
const STOP_POLLS: u32 = 480;

/// What the dialog's button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Seal a backup file.
    Backup,
    /// Open a backup file and restore it.
    Restore,
}

impl Mode {
    /// The dialog's number: 1 is a backup, 2 a restore, anything else is none of them (a
    /// number the dialog never sends must not fall through to the destructive restore).
    const fn from_index(index: i32) -> Option<Self> {
        match index {
            1 => Some(Self::Backup),
            2 => Some(Self::Restore),
            _ => None,
        }
    }
}

/// What a restore does with the coordinator of this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Plan {
    /// Stop it before the certificates change.
    stop_first: bool,
    /// Start it again afterwards (it ran before).
    start_after: bool,
}

/// What a restore does when the coordinator is in `state`, or why it cannot start now.
const fn plan_restore(state: &CoordinatorState) -> Result<Plan, &'static str> {
    match state {
        CoordinatorState::Running => Ok(Plan {
            stop_first: true,
            start_after: true,
        }),
        CoordinatorState::Stopped | CoordinatorState::Error(_) => Ok(Plan {
            stop_first: false,
            start_after: false,
        }),
        CoordinatorState::Starting => {
            Err("The coordinator is still starting. Try again in a moment.")
        }
        CoordinatorState::Stopping => {
            Err("The coordinator is still stopping. Try again in a moment.")
        }
    }
}

/// True when `state` is a coordinator that is not running and is not on its way.
const fn is_stopped(state: &CoordinatorState) -> bool {
    matches!(
        state,
        CoordinatorState::Stopped | CoordinatorState::Error(_)
    )
}

/// Looks `attempts` times whether `done` holds, with `pause` between the looks; true as soon as
/// it does.
fn wait_until(mut done: impl FnMut() -> bool, pause: impl Fn(), attempts: u32) -> bool {
    for _ in 0..attempts {
        if done() {
            return true;
        }
        pause();
    }
    done()
}

/// The dialog's button: checks the passwords, asks for the file (on a helper thread), then seals
/// or opens it on a thread of its own. `mode` 1 is a backup, 2 a restore.
pub(super) fn run_backup(
    window: &AppWindow,
    backend: &ActiveBackend,
    mode: i32,
    password: Zeroizing<String>,
    repeat: &Zeroizing<String>,
) {
    let state = window.global::<SettingsState>();
    state.set_dialog_error(SharedString::new());
    state.set_dialog_done(SharedString::new());
    let Some(mode) = Mode::from_index(mode) else {
        state.set_dialog_error("That choice is not known.".into());
        return;
    };
    if mode == Mode::Backup {
        if password.chars().count() < MIN_PASSWORD_CHARS {
            state.set_dialog_error(
                format!("The password needs at least {MIN_PASSWORD_CHARS} characters.").into(),
            );
            return;
        }
        if *password != **repeat {
            state.set_dialog_error("The two passwords are not the same.".into());
            return;
        }
    }
    let request = match mode {
        Mode::Backup => Request::new(Kind::SaveFile, "Save the backup")
            .file_name("pleochroma-coordinator.pleobackup"),
        Mode::Restore => Request::new(Kind::OpenFile, "Choose the backup"),
    }
    .filter("Pleochroma backup", &["pleobackup"]);
    let active = backend.clone();
    // The password moves into the continuation; it is wiped there, or when the dialog is
    // cancelled and the continuation is dropped.
    // The dialog is busy while the file picker is open, so a second click opens no second one.
    state.set_dialog_busy(true);
    let started = picker::pick_or_else(
        &window.as_weak(),
        &request,
        move |window, path| start_backup(window, &active, mode, path, password),
        |window| window.global::<SettingsState>().set_dialog_busy(false),
    );
    if let Err(reason) = started {
        state.set_dialog_busy(false);
        state.set_dialog_error(reason.into());
    }
}

/// Seals or opens the backup file `path` on a thread of its own and shows the outcome. A restore
/// first stops the coordinator that runs.
fn start_backup(
    window: &AppWindow,
    backend: &ActiveBackend,
    mode: Mode,
    path: PathBuf,
    password: Zeroizing<String>,
) {
    let state = window.global::<SettingsState>();
    let plan = match mode {
        Mode::Backup => Plan {
            stop_first: false,
            start_after: false,
        },
        Mode::Restore => match plan_restore(&backend.get().status().state) {
            Ok(plan) => plan,
            Err(reason) => {
                state.set_dialog_busy(false);
                state.set_dialog_error(reason.into());
                return;
            }
        },
    };
    state.set_dialog_busy(true);
    if plan.stop_first {
        // The shell's Stop: the same path as the button on the top bar.
        window.global::<ShellState>().invoke_stop_start();
    }
    let weak = window.as_weak();
    let worker = backend.clone();
    let active = backend.clone();
    let report = move |path: PathBuf, result: Result<Option<PathBuf>, String>| {
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(window) = weak.upgrade() {
                finish_backup(&window, &active, mode, plan, &path, result);
            }
        });
    };
    // A restore writes this computer's settings: in order with the other writes.
    let writes = backend.writes().local().clone();
    let spawned = spawn_named("settings-backup", move || {
        match mode {
        Mode::Backup => {
            let result = backup::export_backup(&path, &password).map(|()| None);
            drop(password);
            report(path, result);
        }
        Mode::Restore if plan.stop_first && !stopped_in_time(&worker) => report(
            path,
            Err(
                "The coordinator did not stop in time, so nothing was restored. It stops by itself; start it again with Start and try again."
                    .to_owned(),
            ),
        ),
        Mode::Restore => {
            let (queued_report, file) = (report.clone(), path.clone());
            let queued = writes.write("settings-restore", move || {
                let result = backup::import_backup(&file, &password);
                drop(password);
                queued_report(file, result);
            });
            if let Err(e) = queued {
                report(path, Err(could_not_start(&e)));
            }
        }
    }
    });
    if let Err(e) = spawned {
        state.set_dialog_busy(false);
        state.set_dialog_error(format!("Could not start the work: {e}").into());
        start_again(window, backend, plan);
    }
}

/// Restores the backup file `path` the way the dialog's Restore does once the file is chosen
/// (for the window checks, which have no file dialog).
#[cfg(any(test, feature = "test-support"))]
pub fn restore_chosen(window: &AppWindow, backend: &ActiveBackend, path: PathBuf, password: &str) {
    start_backup(
        window,
        backend,
        Mode::Restore,
        path,
        Zeroizing::new(password.to_owned()),
    );
}

/// Waits until the coordinator of this computer has stopped; false when it did not in time.
fn stopped_in_time(backend: &ActiveBackend) -> bool {
    wait_until(
        || is_stopped(&backend.get().status().state),
        || std::thread::sleep(STOP_POLL),
        STOP_POLLS,
    )
}

/// Starts the coordinator again when the restore stopped it and it is stopped now.
fn start_again(window: &AppWindow, backend: &ActiveBackend, plan: Plan) {
    if plan.start_after && is_stopped(&backend.get().status().state) {
        window.global::<ShellState>().invoke_stop_start();
    }
}

/// The sentence after a restore. When the previous certificates were set aside it names the
/// folder and says that it holds the previous keys; nothing is deleted by the restore.
fn restored_message(start_after: bool, aside: Option<&std::path::Path>) -> String {
    let text = if start_after {
        "Restored. The coordinator is starting again with the restored certificates."
    } else {
        "Restored. Start the coordinator to use the restored certificates."
    };
    aside.map_or_else(
        || text.to_owned(),
        |aside| {
            format!(
                "{text} The previous certificates, with the previous private keys, are kept in {}. Nothing was deleted; delete that folder yourself when you no longer need it.",
                aside.display()
            )
        },
    )
}

/// Shows the outcome of a backup or restore.
fn finish_backup(
    window: &AppWindow,
    backend: &ActiveBackend,
    mode: Mode,
    plan: Plan,
    path: &std::path::Path,
    result: Result<Option<PathBuf>, String>,
) {
    let state = window.global::<SettingsState>();
    state.set_dialog_busy(false);
    match (mode, result) {
        (Mode::Backup, Ok(_)) => {
            state.set_dialog_done(format!("Backup saved to {}.", path.display()).into());
        }
        (Mode::Restore, Ok(aside)) => {
            state.set_dialog_done(restored_message(plan.start_after, aside.as_deref()).into());
            // The restored settings are the live ones now: every page shows them.
            window
                .global::<Theme>()
                .set_high_contrast(crate::settings::current().general.high_contrast);
            worker_mode::reload_choices();
        }
        (_, Err(reason)) => state.set_dialog_error(reason.into()),
    }
    if mode == Mode::Restore {
        start_again(window, backend, plan);
    }
    settings::refresh(window, backend);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// A number the dialog never sends is not a restore: the restore swaps the certificates.
    #[test]
    fn only_the_two_dialog_numbers_are_a_backup_or_a_restore() {
        assert_eq!(Mode::from_index(1), Some(Mode::Backup));
        assert_eq!(Mode::from_index(2), Some(Mode::Restore));
        for other in [0, 3, -1, i32::MAX] {
            assert_eq!(Mode::from_index(other), None, "{other}");
        }
    }

    /// The sentence after a restore names the folder that holds the previous
    /// keys, and says nothing was deleted.
    #[test]
    fn the_restored_message_names_the_folder_with_the_previous_keys() {
        let aside = std::path::Path::new("/data/pki.before-restore-20261208-101500");
        let text = restored_message(true, Some(aside));
        assert!(
            text.starts_with("Restored. The coordinator is starting again"),
            "{text}"
        );
        assert!(
            text.contains("pki.before-restore-20261208-101500"),
            "{text}"
        );
        assert!(
            text.contains("previous private keys") && text.contains("Nothing was deleted"),
            "{text}"
        );
        assert_eq!(
            restored_message(false, None),
            "Restored. Start the coordinator to use the restored certificates."
        );
    }

    #[test]
    fn a_restore_stops_a_running_coordinator_and_starts_it_again() {
        assert_eq!(
            plan_restore(&CoordinatorState::Running),
            Ok(Plan {
                stop_first: true,
                start_after: true
            })
        );
        let idle = Plan {
            stop_first: false,
            start_after: false,
        };
        assert_eq!(plan_restore(&CoordinatorState::Stopped), Ok(idle));
        assert_eq!(
            plan_restore(&CoordinatorState::Error("port in use".to_owned())),
            Ok(idle)
        );
    }

    #[test]
    fn a_restore_waits_for_a_coordinator_that_is_starting_or_stopping() {
        assert!(plan_restore(&CoordinatorState::Starting).is_err());
        assert!(plan_restore(&CoordinatorState::Stopping).is_err());
    }

    #[test]
    fn the_wait_for_the_stop_ends_when_it_happened_or_the_looks_ran_out() {
        let looks = Cell::new(0_u32);
        let pauses = Cell::new(0_u32);
        let stopped = wait_until(
            || {
                looks.set(looks.get() + 1);
                looks.get() == 3
            },
            || pauses.set(pauses.get() + 1),
            10,
        );
        assert!(stopped);
        assert_eq!((looks.get(), pauses.get()), (3, 2));
        assert!(!wait_until(|| false, || (), 4), "it never stopped");
    }

    #[test]
    fn a_stopped_coordinator_is_stopped_or_failed_not_on_its_way() {
        assert!(is_stopped(&CoordinatorState::Stopped));
        assert!(is_stopped(&CoordinatorState::Error(String::new())));
        for state in [
            CoordinatorState::Running,
            CoordinatorState::Starting,
            CoordinatorState::Stopping,
        ] {
            assert!(!is_stopped(&state));
        }
    }
}
