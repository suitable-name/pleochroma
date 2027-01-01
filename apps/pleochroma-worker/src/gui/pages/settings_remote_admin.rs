//! The Settings page's remote administration.
//!
//! This computer's own side (the switch, the codes and the list of computers with access) and the
//! settings of a remote coordinator while one is shown.
//!
//! **This computer (Security section).** "Allow other computers to monitor or manage this
//! coordinator" is local only and off by default; it changes the setting through
//! [`settings::update`]; the running coordinator reads it at start, so the page's restart strip
//! shows it until the coordinator runs with the saved value (the strip is the comparison of the
//! saved settings with what runs, not a flag). While the coordinator accepts remote
//! administration, "Create code" makes a monitor
//! or administrator code with the local backend's `issue_token` and shows it in a dialog in the
//! style of the pairing dialog: the link with its code masked, a countdown, and a copy button
//! that keeps the link out of the clipboard history and clears it when the code runs out. The
//! list shows the Monitor and Admin entries of the status; "Remove access" is `revoke`.
//!
//! **A remote coordinator.** While `ShellState.remote` is on, the page shows the remote's saved
//! settings from its status (name, pairing, discovery; the running value only when the remote
//! reports no saved ones) and changes them through the backend's `apply_settings`, greyed out by
//! the signed-in access level. Pairing and discovery take effect on the remote at once; a setting
//! that still needs a restart is named in a note beside the Restart button, from the list the
//! remote reports. Network, ports and backups stay on the remote computer and are not offered.
//!
//! A pairing link or code is never logged and never shown in full; the link is held in a wiping
//! string.

use crate::{
    blocks::thread_start::{SystemThreads, ThreadStarter},
    control::{
        backend::{
            CoordinatorBackend, CoordinatorState, CoordinatorStatus, Fingerprint, IssuedToken,
            PeerRole, SettingsPatch,
        },
        status::unix_now,
    },
    gui::{
        app::{AccessRowData, ActiveBackend, AppWindow, SettingsState, ShellState},
        switcher::access_label,
        util::{
            clipboard_thread, clock_text,
            code_life::{LiveCode, Look, clipboard_line, report_in_window, show_in_banner},
            mask_link,
            rows::sync_rows,
            text::ago,
            work::could_not_start,
            write_queue::Writes,
        },
    },
    settings,
};
use pleochroma_net::tls::fingerprint_from_hex;
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

/// How often the code dialog's countdown runs.
const TICK: Duration = Duration::from_secs(1);

thread_local! {
    /// The code dialog's code (UI thread only); its life is the shared [`LiveCode`].
    static LIVE: RefCell<Option<LiveCode>> = const { RefCell::new(None) };
    /// The rows of the list of computers with access.
    static ROWS: Rc<VecModel<AccessRowData>> = Rc::new(VecModel::default());
    /// The countdown timer of the code dialog (not a status timer: a code must run out, and
    /// its link leave the clipboard, whichever page is shown); a `Timer` stops when dropped,
    /// so it lives for the UI thread.
    static TIMER: RefCell<Option<Timer>> = const { RefCell::new(None) };
}

/// Connects the remote administration cards of the Settings page of `window`.
pub fn wire(window: &AppWindow, backend: &ActiveBackend) {
    let state = window.global::<SettingsState>();
    state.set_access_rows(ModelRc::from(ROWS.with(Rc::clone)));

    state.on_set_remote_admin({
        let weak = window.as_weak();
        let backend = backend.clone();
        move |value| {
            if let Some(window) = weak.upgrade() {
                set_remote_admin(&window, &backend, value);
            }
        }
    });
    state.on_create_code({
        let weak = window.as_weak();
        let backend = backend.clone();
        move |level, name| {
            if let Some(window) = weak.upgrade() {
                create_code(&window, &backend, level, name.as_str());
            }
        }
    });
    state.on_copy_code({
        let weak = window.as_weak();
        move || {
            if let Some(window) = weak.upgrade() {
                copy_code(&window);
            }
        }
    });
    state.on_close_code({
        let weak = window.as_weak();
        move || {
            if let Some(window) = weak.upgrade() {
                close_code(&window);
            }
        }
    });
    state.on_remove_access({
        let weak = window.as_weak();
        let backend = backend.clone();
        move |fingerprint| {
            if let Some(window) = weak.upgrade() {
                remove_access(&window, &backend, fingerprint.as_str());
            }
        }
    });
    state.on_remote_set_bool({
        let weak = window.as_weak();
        let backend = backend.clone();
        move |key, value| {
            if let Some(window) = weak.upgrade() {
                let mut patch = SettingsPatch::default();
                match key.as_str() {
                    "allow_pairing" => patch.allow_pairing = Some(value),
                    "discovery" => patch.discovery = Some(value),
                    _ => return,
                }
                apply_remote(&window, &backend, patch);
            }
        }
    });
    state.on_remote_set_name({
        let weak = window.as_weak();
        let backend = backend.clone();
        move |name| {
            if let Some(window) = weak.upgrade() {
                let name = name.trim();
                let state = window.global::<SettingsState>();
                // A blank name is sent: it takes the remote back to its computer's name.
                if name == state.get_remote_display_name().as_str() {
                    return;
                }
                let patch = SettingsPatch {
                    display_name: Some(name.to_owned()),
                    ..SettingsPatch::default()
                };
                apply_remote(&window, &backend, patch);
            }
        }
    });

    let timer = Timer::default();
    timer.start(TimerMode::Repeated, TICK, {
        let weak = window.as_weak();
        move || {
            if let Some(window) = weak.upgrade() {
                countdown(&window);
            }
        }
    });
    TIMER.with(|slot| *slot.borrow_mut() = Some(timer));
    refresh(window, backend);
}

/// Records the live code's link as copied, as "Copy link" does (for the window checks, which
/// have no clipboard).
#[cfg(any(test, feature = "test-support"))]
pub fn show_code_copied() {
    set_copied(true);
}

/// Fills the remote administration properties from the settings and the active coordinator.
pub fn refresh(window: &AppWindow, backend: &ActiveBackend) {
    refresh_with(window, backend, &backend.get().status());
}

/// [`refresh`] with the status snapshot of the status feed (the Settings page takes it only
/// while it is shown).
pub fn refresh_with(window: &AppWindow, backend: &ActiveBackend, status: &CoordinatorStatus) {
    let state = window.global::<SettingsState>();
    let shown = backend.get();
    super::settings::show_restart(window, backend, status);
    if window.global::<ShellState>().get_remote() {
        let caps = shown.capabilities();
        let (allow_pairing, discovery) = saved_switches(status);
        state.set_remote_name(status.name.as_str().into());
        state.set_remote_display_name(status.name.as_str().into());
        state.set_remote_allow_pairing(allow_pairing);
        state.set_remote_discovery(discovery);
        state.set_remote_can_change(caps.apply_settings());
        state.set_remote_can_restart(caps.restart());
        state.set_remote_note(
            if caps.apply_settings() {
                ""
            } else {
                caps.denied_reason()
            }
            .into(),
        );
        return;
    }
    state.set_remote_admin(settings::current().sharing.allow_remote_admin);
    state.set_remote_admin_active(status.remote_admin_enabled);
    ROWS.with(|model| {
        sync_rows(model, access_rows(status, unix_now()), |row| {
            row.fingerprint.clone()
        });
    });
}

/// The two switches of a remote coordinator's page as they are saved there: Allow pairing and
/// Announce. The status's running values stand in only when the coordinator reports no saved
/// settings (it runs without a settings file).
fn saved_switches(status: &CoordinatorStatus) -> (bool, bool) {
    status
        .saved_settings
        .as_ref()
        .map_or((status.allow_pairing, status.discovery), |saved| {
            (
                saved.allow_pairing.unwrap_or(status.allow_pairing),
                saved.discovery.unwrap_or(status.discovery),
            )
        })
}

/// The Monitor and Admin entries of the status as rows.
fn access_rows(status: &CoordinatorStatus, now: u64) -> Vec<AccessRowData> {
    status
        .devices
        .iter()
        .filter(|d| matches!(d.role, PeerRole::Monitor | PeerRole::Admin))
        .map(|d| AccessRowData {
            name: d.name.as_str().into(),
            access: access_text(d.role).into(),
            seen: if d.online {
                "Now".to_owned()
            } else {
                d.last_seen
                    .map_or_else(|| "Never".to_owned(), |t| ago(now.saturating_sub(t)))
            }
            .into(),
            online: d.online,
            admin: d.role == PeerRole::Admin,
            fingerprint: d.fingerprint.as_str().into(),
        })
        .collect()
}

/// "Full administration" for an Admin entry, "Monitor only" for a Monitor.
fn access_text(role: PeerRole) -> &'static str {
    if role == PeerRole::Admin {
        access_label(crate::control::backend::AccessRole::Admin)
    } else {
        access_label(crate::control::backend::AccessRole::Monitor)
    }
}

// ---------------------------------------------------------------------------------------------
// The switch and the list
// ---------------------------------------------------------------------------------------------

/// The switch: the setting changes at once, the coordinator reads it after a restart.
fn set_remote_admin(window: &AppWindow, backend: &ActiveBackend, value: bool) {
    let state = window.global::<SettingsState>();
    if window.global::<ShellState>().get_remote() {
        // Never remote: only this computer's own coordinator can switch it.
        return;
    }
    // The setting is a file write and the restart check reads the status: off the UI thread.
    let (worker, shown) = (backend.clone(), backend.clone());
    let started = backend.writes().local().run(
        &window.as_weak(),
        move || {
            let before = settings::remote_admin::enabled();
            settings::remote_admin::set_enabled(value)?;
            // Switching it off must not leave remote administrators connected until the
            // owner restarts by hand: the coordinator restarts at once. (Switching it on
            // waits for the owner's "Restart now"; the strip shows it meanwhile because
            // the running coordinator does not accept it yet.)
            Ok(before != value
                && !value
                && matches!(
                    worker.get().status().state,
                    CoordinatorState::Starting | CoordinatorState::Running
                ))
        },
        move |window, result: Result<bool, String>| {
            let state = window.global::<SettingsState>();
            match result {
                Ok(restart) => {
                    state.set_error(SharedString::new());
                    if restart {
                        super::settings::restart_shown(window, &shown);
                    }
                }
                Err(reason) => state.set_error(reason.into()),
            }
            refresh(window, &shown);
        },
    );
    if let Err(e) = started {
        state.set_error(could_not_start(&e).into());
    }
}

/// "Remove access" on a row of the list.
fn remove_access(window: &AppWindow, backend: &ActiveBackend, hex: &str) {
    let state = window.global::<SettingsState>();
    let Some(fp) = fingerprint_from_hex(hex) else {
        state.set_error("This computer's certificate could not be read.".into());
        return;
    };
    let spawned = start_remove_access(&SystemThreads, backend.get(), fp, window.as_weak());
    if let Err(e) = spawned {
        state.set_error(could_not_start(&e).into());
    }
}

/// Starts the helper thread that revokes the access of `fp` on `backend`. When the system
/// refuses the thread nothing was revoked, and the error is the caller's to show.
fn start_remove_access(
    starter: &impl ThreadStarter,
    backend: Arc<dyn CoordinatorBackend>,
    fp: Fingerprint,
    weak: slint::Weak<AppWindow>,
) -> std::io::Result<()> {
    starter
        .start("settings-remove-access", move || {
            let result = backend.revoke(&fp);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(window) = weak.upgrade() {
                    let state = window.global::<SettingsState>();
                    match result {
                        Ok(()) => state.set_error(SharedString::new()),
                        Err(reason) => state.set_error(reason.into()),
                    }
                }
            });
        })
        .map(|_| ())
}

// ---------------------------------------------------------------------------------------------
// Codes
// ---------------------------------------------------------------------------------------------

/// "Create code": asks the local coordinator for a monitor or administrator code.
fn create_code(window: &AppWindow, backend: &ActiveBackend, level: i32, typed: &str) {
    let state = window.global::<SettingsState>();
    if window.global::<ShellState>().get_remote() || state.get_code_busy() {
        return;
    }
    let role = if level == 1 {
        PeerRole::Admin
    } else {
        PeerRole::Monitor
    };
    let shown = backend.get();
    let name = if typed.trim().is_empty() {
        DEFAULT_NAME.to_owned()
    } else {
        typed.trim().to_owned()
    };
    state.set_code_busy(true);
    state.set_code_error(SharedString::new());
    let spawned = start_create_code(&SystemThreads, shown, (role, name), window.as_weak());
    if let Err(e) = spawned {
        state.set_code_busy(false);
        state.set_code_error(could_not_start(&e).into());
    }
}

/// Starts the helper thread that asks `shown` for a code of `role` named `name`. When the
/// system refuses the thread no code was made (none is left on the coordinator that nobody
/// sees), and the error is the caller's to show.
fn start_create_code(
    starter: &impl ThreadStarter,
    shown: Arc<dyn CoordinatorBackend>,
    (role, name): (PeerRole, String),
    weak: slint::Weak<AppWindow>,
) -> std::io::Result<()> {
    starter
        .start("settings-create-code", move || {
            let result = shown.issue_token(role, &name);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(window) = weak.upgrade() {
                    show_code(&window, shown, role, &name, result);
                }
            });
        })
        .map(|_| ())
}

/// The base name a code gets when none is typed. The coordinator numbers a name in use
/// ("Computer 2"), so it is sent bare and the dialog shows the name that comes back.
const DEFAULT_NAME: &str = "Computer";

/// Shows the code that was made, or why none was.
fn show_code(
    window: &AppWindow,
    backend: Arc<dyn CoordinatorBackend>,
    role: PeerRole,
    name: &str,
    result: Result<IssuedToken, String>,
) {
    let state = window.global::<SettingsState>();
    state.set_code_busy(false);
    let issued = match result {
        Ok(issued) => issued,
        Err(reason) => {
            state.set_code_error(reason.into());
            return;
        }
    };
    // The name the coordinator gave (it numbers a name that is in use), not the one asked for.
    let (live, given) = LiveCode::new(backend, issued);
    let given = if given.is_empty() {
        name.to_owned()
    } else {
        given
    };
    let remaining = live.countdown().left();
    release_live(window);
    state.set_code_for(given.into());
    state.set_code_access(access_text(role).into());
    state.set_code_link_shown(mask_link(live.link()).into());
    state.set_code_remaining(clock_text(remaining).into());
    state.set_code_fraction(1.0);
    state.set_code_copied(false);
    state.set_code_expired(false);
    state.set_code_clipboard_line(clipboard_line(false, false).into());
    LIVE.with(|slot| *slot.borrow_mut() = Some(live));
    state.set_dialog(CODE_DIALOG);
}

/// The code dialog's part of quitting the program.
///
/// The live code is cancelled on the coordinator that issued it (waiting a moment for the
/// cancel to be sent) and the clipboard is cleared if it still holds the copied link. Call it
/// on the user-interface thread before the program ends.
pub fn shutdown() {
    if let Some(live) = LIVE.with(|slot| slot.borrow_mut().take()) {
        live.cancel_before_quit(std::time::Duration::from_secs(2));
    }
}

/// Updates the countdown of the code dialog and ends the code when it runs out. A code that was
/// used ends the dialog at once: the list of computers with access shows the new one.
fn countdown(window: &AppWindow) {
    let state = window.global::<SettingsState>();
    if state.get_code_expired() {
        return;
    }
    let look = LIVE.with(|slot| slot.borrow().as_ref().map(LiveCode::look));
    match look {
        None => {}
        Some(Look::Claimed(_)) => {
            if let Some(live) = LIVE.with(|slot| slot.borrow_mut().take()) {
                live.release_claimed();
            }
            state.set_dialog(0);
            state.set_code_link_shown(SharedString::new());
            state.set_code_copied(false);
            state.set_code_expired(false);
        }
        Some(Look::Ended) => {
            // The sentence "The clipboard was cleared." is true only if a copy was taken back.
            let had_copy =
                LIVE.with(|slot| slot.borrow_mut().as_mut().is_some_and(LiveCode::expire));
            state.set_code_expired(true);
            state.set_code_copied(false);
            state.set_code_remaining("0:00".into());
            state.set_code_fraction(0.0);
            state.set_code_link_shown(SharedString::new());
            state.set_code_clipboard_line(clipboard_line(true, had_copy).into());
        }
        Some(Look::Running(left)) => {
            let fraction = LIVE.with(|slot| {
                slot.borrow()
                    .as_ref()
                    .map_or(0.0, |live| live.countdown().fraction(left))
            });
            state.set_code_remaining(clock_text(left).into());
            state.set_code_fraction(fraction);
        }
    }
}

/// "Copy link": the link goes to the clipboard, outside its history.
fn copy_code(window: &AppWindow) {
    let state = window.global::<SettingsState>();
    let Some(link) = LIVE.with(|slot| slot.borrow().as_ref().and_then(LiveCode::copy_source))
    else {
        return;
    };
    // Marked before the copy happens, so a close in between still clears the clipboard. The
    // clipboard is used on its own thread: this handler returns first.
    set_copied(true);
    let started = clipboard_thread::copy_secret(&window.as_weak(), link, |window, result| {
        let state = window.global::<SettingsState>();
        if result.is_ok() {
            state.set_code_copied(true);
            state.set_code_error(SharedString::new());
        } else {
            set_copied(false);
            state.set_code_error("The link could not be copied.".into());
        }
    });
    if let Err(e) = started {
        set_copied(false);
        state.set_code_error(could_not_start(&e).into());
    }
}

/// Records whether this window put the live code's link on the clipboard.
fn set_copied(copied: bool) {
    LIVE.with(|slot| {
        if let Some(live) = slot.borrow_mut().as_mut() {
            live.mark_copied(copied);
        }
    });
}

/// "Close" on the code dialog: the code, if unused, is cancelled and the clipboard cleared.
fn close_code(window: &AppWindow) {
    release_live(window);
    let state = window.global::<SettingsState>();
    state.set_dialog(0);
    state.set_code_link_shown(SharedString::new());
    state.set_code_copied(false);
    state.set_code_expired(false);
}

/// Cancels the code that is on screen, if any, and clears the clipboard if it holds its link.
/// The user asked for this (closing the dialog, making another code), so a coordinator that
/// refuses the cancel is told to the window: see [`cancel_failed`].
fn release_live(window: &AppWindow) {
    let live = LIVE.with(|slot| slot.borrow_mut().take());
    if let Some(live) = live {
        live.cancel_reporting(
            "settings-cancel-code",
            report_in_window(window.as_weak(), cancel_failed),
        );
    }
}

/// Shows why the cancel the user started failed: in the code dialog's status line while a code
/// dialog is open, else in the window's banner, where the dialog was.
fn cancel_failed(window: &AppWindow, text: &str) {
    let state = window.global::<SettingsState>();
    if state.get_dialog() == CODE_DIALOG {
        state.set_code_error(SharedString::from(text));
    } else {
        show_in_banner(window, text);
    }
}

/// The value of `SettingsState.dialog` while the code dialog is shown.
const CODE_DIALOG: i32 = 4;

// ---------------------------------------------------------------------------------------------
// A remote coordinator's settings
// ---------------------------------------------------------------------------------------------

/// Applies `patch` on the coordinator that is shown, off the UI thread and after the changes
/// queued before it for a remote coordinator.
fn apply_remote(window: &AppWindow, backend: &ActiveBackend, patch: SettingsPatch) {
    let state = window.global::<SettingsState>();
    if !window.global::<ShellState>().get_remote() {
        return;
    }
    let shown = backend.get();
    if !shown.capabilities().apply_settings() {
        state.set_error(shown.capabilities().denied_reason().into());
        return;
    }
    let spawned = start_apply_remote(
        backend.writes().for_coordinator(&*shown),
        shown,
        patch,
        (window.as_weak(), backend.clone()),
    );
    if let Err(e) = spawned {
        state.set_error(could_not_start(&e).into());
    }
}

/// Starts the helper thread that applies `patch` on `shown`. When the system refuses the
/// thread nothing was applied, and the error is the caller's to show.
fn start_apply_remote(
    starter: &impl Writes,
    shown: Arc<dyn CoordinatorBackend>,
    patch: SettingsPatch,
    (weak, active): (slint::Weak<AppWindow>, ActiveBackend),
) -> std::io::Result<()> {
    starter.write("settings-apply-remote", move || {
        let result = shown.apply_settings(&patch);
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(window) = weak.upgrade() {
                let state = window.global::<SettingsState>();
                match result {
                    Ok(()) => state.set_error(SharedString::new()),
                    Err(reason) => state.set_error(reason.into()),
                }
                refresh(&window, &active);
            }
        });
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::backend::{CoordinatorState, DeviceStatus};

    #[test]
    fn only_monitors_and_administrators_are_listed() {
        let mut status =
            CoordinatorStatus::minimal("Studio", "0.12.0", 45, CoordinatorState::Running);
        for (name, role) in [
            ("Phone", PeerRole::Viewer),
            ("Laptop", PeerRole::Admin),
            ("Office PC", PeerRole::Monitor),
            ("render-01", PeerRole::Worker),
        ] {
            status
                .devices
                .push(DeviceStatus::new(name, "ab".repeat(32), role));
        }
        let rows = access_rows(&status, 1000);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].access.as_str(), "Full administration");
        assert_eq!(rows[1].access.as_str(), "Monitor only");
        assert_eq!(rows[1].seen.as_str(), "Never");
        assert!(
            rows[0].admin && !rows[1].admin,
            "the admin flag follows the role"
        );
        // The badge is styled by that flag, never by the words of the access level.
        let row = include_str!("../../../ui/pages/settings_sections.slint");
        assert!(row.contains("fill: root.data.admin ?"));
        assert!(!row.contains("root.data.access =="));
    }

    // A code that was used ends the dialog and is not cancelled; only the live code's
    // own use counts. That is tested once for all three dialogs in `gui::util::code_life`.

    #[test]
    fn the_name_asked_for_is_a_base_the_coordinator_can_number() {
        assert!(!DEFAULT_NAME.ends_with(|c: char| c.is_ascii_digit()));
    }

    /// The three helper threads of the page, when the system refuses them: each start is an
    /// error for the page to show and the coordinator is never asked, so no access is half
    /// removed, no code is made that nobody sees, and no setting is half applied.
    #[test]
    fn a_refused_page_thread_is_an_error_and_the_coordinator_is_never_asked() {
        use crate::{blocks::thread_start::RefusingThreads, test_support::gui::FakeBackend};
        let fake = Arc::new(FakeBackend::new(CoordinatorState::Running));
        let shown: Arc<dyn CoordinatorBackend> = Arc::clone(&fake) as _;
        let refusing = RefusingThreads::always();
        let fingerprint = fingerprint_from_hex(&"ab".repeat(32)).expect("a fingerprint");

        let removed = start_remove_access(
            &refusing,
            Arc::clone(&shown),
            fingerprint,
            slint::Weak::default(),
        );
        let made = start_create_code(
            &refusing,
            Arc::clone(&shown),
            (PeerRole::Monitor, "Computer".to_owned()),
            slint::Weak::default(),
        );
        let applied = start_apply_remote(
            &refusing,
            shown,
            SettingsPatch::default(),
            (
                slint::Weak::default(),
                ActiveBackend::new(Arc::clone(&fake) as _),
            ),
        );
        for (what, outcome) in [("remove", removed), ("code", made), ("apply", applied)] {
            let error = outcome.expect_err("the refused thread is an error");
            assert!(
                could_not_start(&error).starts_with("Could not start the work: "),
                "{what}: {error}"
            );
        }
        assert!(
            fake.calls().is_empty(),
            "the coordinator was asked: {:?}",
            fake.calls()
        );
    }

    #[test]
    fn the_remote_switches_show_the_saved_value_not_the_running_one() {
        let mut status =
            CoordinatorStatus::minimal("Garage", "0.12.0", 49, CoordinatorState::Running);
        status.allow_pairing = true;
        status.discovery = true;
        assert_eq!(
            saved_switches(&status),
            (true, true),
            "no saved settings: running"
        );
        status.saved_settings = Some(SettingsPatch {
            allow_pairing: Some(false),
            discovery: Some(true),
            ..SettingsPatch::default()
        });
        assert_eq!(saved_switches(&status), (false, true));
    }
}
