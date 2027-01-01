//! The Settings page: shows the live settings ([`crate::settings::current`]) and changes them.
//!
//! The Slint side (`ui/pages/settings*.slint`) calls `set-bool`, `set-int` or `set-text` with
//! a key; this file validates and saves through the backend's `apply_settings` (the safe fields,
//! which another computer may also change; a running coordinator takes the scheduling knobs,
//! the own render lane and the access switches at once) or [`settings::update`] (network, ports,
//! certificate names, "Accept any client certificate", the data folder and the per-user choices),
//! then pushes the new values back. A refused change leaves the settings alone and shows its
//! reason.
//!
//! Keys:
//!
//! - bool: `start_at_login`, `close_to_tray`, `keep_awake`, `update_check`, `high_contrast`,
//!   `discovery`, `allow_pairing`, `accept_workers`, `accept_any_cert` (off only; on goes
//!   through the confirm dialog; the running coordinator takes it at once);
//! - int: `listen`, `max_connections`, `max_per_address`, `job_memory`, `whole_seconds`,
//!   `whole_megapixels`, `jobs_per_device`, `interactive`, `compression`, `cpu_threads`,
//!   `retention_days`, `cache_mib`;
//! - text: `name`, `bind_address`, `port`, `cert_names`, `pinned_worker`, `ov_viewer`,
//!   `ov_viewer_enroll`, `ov_worker`, `ov_worker_enroll`.
//!
//! The rules of the typed fields come from the settings model (`settings_fields.rs`): the
//! base port is 1024 to 65532, an override port 1024 to 65535, an empty name means the
//! computer's own name, and the steppers span the ranges the model and a remote administrator
//! accept.
//!
//! The "Restart now" strip is never remembered: at every refresh it is the list of saved settings
//! that the coordinator does not run yet ([`super::restart_note`]), for this computer's
//! coordinator and for a remote one, so it follows a restart, a change back and a switch of
//! coordinator.
//!
//! The network card is in [`super::settings_network`], the backup and restore dialog in
//! [`super::settings_backup`], the remote administration cards in
//! [`super::settings_remote_admin`].

use super::{
    self as pages, restart_note,
    settings_backup::run_backup,
    settings_fields::{
        NameChange, megapixels_shown, megapixels_to_write, name_change, parse_base_port, parse_port,
    },
    settings_network::start_network_check,
};
use crate::{
    blocks::thread_start::spawn_named,
    control::backend::{CoordinatorBackend, CoordinatorState, CoordinatorStatus, SettingsPatch},
    gui::{
        app::{ActiveBackend, AppWindow, SettingsState, ShellState, Theme},
        local,
        pages::picker::{self, Kind, Request},
        util::{timer, work::could_not_start},
    },
    platform,
    settings::{
        self,
        model::{Listen, parse_cert_names},
    },
};
use pleochroma_net::admin::status::NetworkCompression;
use slint::{ComponentHandle, SharedString};
use std::{path::Path, rc::Rc};
use zeroize::Zeroizing;

/// The stepper value that means "all render computers" for live previews.
const ALL_WORKERS_STEP: i32 = 17;

/// Connects the Settings page of `window` to the settings and the coordinator.
pub fn wire(window: &AppWindow, backend: &ActiveBackend) {
    sync_data_dir();
    refresh(window, backend);
    super::settings_remote_admin::wire(window, backend);
    // The one status feed hands the page a snapshot, and only while the page is shown.
    let (weak, shown) = (window.as_weak(), backend.clone());
    timer::register_page(
        pages::SETTINGS,
        Rc::new(move |status: &CoordinatorStatus| {
            if let Some(window) = weak.upgrade() {
                super::settings_remote_admin::refresh_with(&window, &shown, status);
            }
        }),
    );
    wire_page(window, backend);
    wire_setters(window, backend);
    wire_folders(window, backend);
}

/// Wires what the page does when it opens, the network re-check and "Restart now".
fn wire_page(window: &AppWindow, backend: &ActiveBackend) {
    let state = window.global::<SettingsState>();
    state.on_page_opened({
        let weak = window.as_weak();
        let backend = backend.clone();
        move || {
            if let Some(window) = weak.upgrade() {
                refresh(&window, &backend);
                // The network check is about this computer; a remote coordinator has its own.
                if !window.global::<ShellState>().get_remote() {
                    start_network_check(&window, &backend);
                }
            }
        }
    });
    state.on_recheck_network({
        let weak = window.as_weak();
        let backend = backend.clone();
        move || {
            if let Some(window) = weak.upgrade() {
                start_network_check(&window, &backend);
            }
        }
    });
    state.on_restart_now({
        let weak = window.as_weak();
        let backend = backend.clone();
        move || {
            if let Some(window) = weak.upgrade() {
                restart_shown(&window, &backend);
            }
        }
    });
}

/// Wires the switches, numbers and texts of the page (`set-bool`, `set-int`, `set-text`) and
/// the two buttons that change a setting without a key.
fn wire_setters(window: &AppWindow, backend: &ActiveBackend) {
    let state = window.global::<SettingsState>();
    state.on_set_bool({
        let weak = window.as_weak();
        let backend = backend.clone();
        move |key, value| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            if key.as_str() == "start_at_login" {
                // The login entry is a registry or file write: on the write queue.
                set_autostart(&window, &backend, value);
                return;
            }
            let key = key.to_string();
            let high_contrast = key == "high_contrast";
            apply_off_ui(
                &window,
                &backend,
                through_coordinator(&key),
                move |shown| apply_bool(shown, &key, value),
                move |window| {
                    if high_contrast {
                        window.global::<Theme>().set_high_contrast(value);
                    }
                },
            );
        }
    });
    state.on_set_int({
        let weak = window.as_weak();
        let backend = backend.clone();
        move |key, value| {
            if let Some(window) = weak.upgrade() {
                let key = key.to_string();
                apply_off_ui(
                    &window,
                    &backend,
                    through_coordinator(&key),
                    move |shown| apply_int(shown, &key, value),
                    |_| {},
                );
            }
        }
    });
    state.on_set_text({
        let weak = window.as_weak();
        let backend = backend.clone();
        move |key, text| {
            if let Some(window) = weak.upgrade() {
                let (key, text) = (key.to_string(), text.to_string());
                apply_off_ui(
                    &window,
                    &backend,
                    through_coordinator(&key),
                    move |shown| apply_text(shown, &key, &text),
                    |_| {},
                );
            }
        }
    });
    state.on_confirm_accept_any({
        let weak = window.as_weak();
        let backend = backend.clone();
        move || {
            if let Some(window) = weak.upgrade() {
                window.global::<SettingsState>().set_dialog(0);
                apply_off_ui(
                    &window,
                    &backend,
                    false,
                    |shown| apply_bool(shown, "accept_any_cert", true),
                    |_| {},
                );
            }
        }
    });
    state.on_reset_data_folder({
        let weak = window.as_weak();
        let backend = backend.clone();
        move || {
            if let Some(window) = weak.upgrade() {
                apply_off_ui(
                    &window,
                    &backend,
                    false,
                    |_| settings::update(|s| s.data_folder = None),
                    |_| {},
                );
            }
        }
    });
}

/// Whether the change of `key` is an `apply_settings` of the shown coordinator; every other key
/// is written into this computer's settings file.
fn through_coordinator(key: &str) -> bool {
    matches!(
        key,
        "discovery"
            | "allow_pairing"
            | "accept_workers"
            | "job_memory"
            | "whole_seconds"
            | "whole_megapixels"
            | "jobs_per_device"
            | "interactive"
            | "compression"
            | "cpu_threads"
            | "retention_days"
            | "cache_mib"
            | "name"
            | "pinned_worker"
    )
}

/// Runs the settings write `job` off the UI thread, then shows its outcome and calls `on_ok`
/// with the window when it worked. The handler that calls this returns first.
///
/// The job gets the coordinator shown now, also when the window shows another one by the time
/// it runs; `to_coordinator` puts it on that coordinator's queue, else it is a write of this
/// computer. When no thread can start, the outcome says so.
fn apply_off_ui(
    window: &AppWindow,
    backend: &ActiveBackend,
    to_coordinator: bool,
    job: impl FnOnce(&dyn CoordinatorBackend) -> Result<(), String> + Send + 'static,
    on_ok: impl FnOnce(&AppWindow) + Send + 'static,
) {
    let (coordinator, shown) = (backend.get(), backend.clone());
    let writes = backend.writes();
    let queue = if to_coordinator {
        writes.for_coordinator(&*coordinator)
    } else {
        writes.local()
    };
    let started = queue.run(
        &window.as_weak(),
        move || job(&*coordinator),
        move |window, result| {
            if result.is_ok() {
                on_ok(window);
            }
            finish(window, &shown, result);
        },
    );
    if let Err(e) = started {
        finish(window, backend, Err(could_not_start(&e)));
    }
}

/// Wires the buttons that use the file system: the folder picker, "Open folder" and the backup.
fn wire_folders(window: &AppWindow, backend: &ActiveBackend) {
    let state = window.global::<SettingsState>();
    state.on_choose_existing_folder({
        let weak = window.as_weak();
        let backend = backend.clone();
        move || {
            let request = Request::new(Kind::Folder, "Choose the coordinator folder");
            let active = backend.clone();
            let started = picker::pick(&weak, &request, move |window, path| {
                // The check reads the folder: off the UI thread.
                apply_off_ui(
                    window,
                    &active,
                    false,
                    move |_| use_existing_folder(&path),
                    |_| {},
                );
            });
            if let (Err(reason), Some(window)) = (started, weak.upgrade()) {
                window.global::<SettingsState>().set_error(reason.into());
            }
        }
    });
    state.on_open_data_folder({
        let weak = window.as_weak();
        move || {
            // Starting the file manager is a process start: off the UI thread.
            let started = crate::gui::util::work::off_ui_thread(
                &weak,
                "settings-open-folder",
                || {
                    if let Some(dir) = settings::data_dir() {
                        crate::gui::util::open_folder(&dir);
                    }
                },
                |_, ()| {},
            );
            if let (Err(e), Some(window)) = (started, weak.upgrade()) {
                window
                    .global::<SettingsState>()
                    .set_error(could_not_start(&e).into());
            }
        }
    });
    state.on_run_backup({
        let weak = window.as_weak();
        let backend = backend.clone();
        move |mode, password, repeat| {
            if let Some(window) = weak.upgrade() {
                run_backup(
                    &window,
                    &backend,
                    mode,
                    Zeroizing::new(password.to_string()),
                    &Zeroizing::new(repeat.to_string()),
                );
            }
        }
    });
}

/// Restarts the coordinator that is shown, on a helper thread (a remote one can take seconds to
/// answer), and shows the reason on the Settings page when it did not take the restart. The
/// "restart needed" strip is not touched: it is the comparison of the saved settings with what
/// runs, and the next refresh shows what the restart left.
///
/// Used by the strip of this page and by the Restart button of a remote coordinator's settings.
pub(super) fn restart_shown(window: &AppWindow, backend: &ActiveBackend) {
    let shown = backend.get();
    let weak = window.as_weak();
    let spawned = spawn_named("settings-restart", move || {
        let result = shown.restart();
        let _ = weak.upgrade_in_event_loop(move |window| {
            let state = window.global::<SettingsState>();
            match result {
                Ok(()) => state.set_error(SharedString::new()),
                Err(reason) => state.set_error(reason.into()),
            }
        });
    });
    if let Err(e) = spawned {
        window
            .global::<SettingsState>()
            .set_error(format!("Could not start the work: {e}").into());
    }
}

/// The "Start with Windows" switch: writes or removes the login entry, then saves the choice
/// and shows the result (a failure puts the switch back). Both are one queued write.
fn set_autostart(window: &AppWindow, backend: &ActiveBackend, value: bool) {
    let job = move |_: &dyn CoordinatorBackend| {
        let entry = if value {
            platform::autostart::enable()
        } else {
            platform::autostart::disable()
        };
        entry.and_then(|()| settings::update(|s| s.wizard.start_at_login = value))
    };
    apply_off_ui(window, backend, false, job, |_| {});
}

/// Tells the settings store which per-user folder holds `pki/` (the backup needs it).
fn sync_data_dir() {
    if let Some(folder) = local::folder() {
        settings::set_data_dir(folder.data_dir().to_path_buf());
    }
}

/// Shows the outcome of a change: the reason it was refused, or nothing, and the new values.
fn finish(window: &AppWindow, backend: &ActiveBackend, result: Result<(), String>) {
    let state = window.global::<SettingsState>();
    match result {
        Ok(()) => state.set_error(SharedString::new()),
        Err(reason) => state.set_error(reason.into()),
    }
    refresh(window, backend);
    // Every outcome moves the counter: a text field that shows a refused text goes back to the
    // stored value, also when the same reason comes twice.
    state.set_commit_seq(state.get_commit_seq().wrapping_add(1));
}

/// A patch with the fields `fill` sets, applied through the coordinator's `apply_settings`: it
/// saves the settings and applies at once what a running coordinator can take without a restart.
fn patch(
    backend: &dyn CoordinatorBackend,
    fill: impl FnOnce(&mut SettingsPatch),
) -> Result<(), String> {
    let mut patch = SettingsPatch::default();
    fill(&mut patch);
    backend.apply_settings(&patch)
}

/// A switch changed (`start_at_login` is handled apart, on a helper thread).
fn apply_bool(backend: &dyn CoordinatorBackend, key: &str, value: bool) -> Result<(), String> {
    match key {
        "close_to_tray" => settings::update(|s| s.general.close_to_tray = value),
        "keep_awake" => settings::update(|s| s.wizard.keep_awake = value),
        "update_check" => settings::update(|s| s.general.update_check = value),
        "high_contrast" => settings::update(|s| s.general.high_contrast = value),
        "discovery" => patch(backend, |p| p.discovery = Some(value)),
        "allow_pairing" => patch(backend, |p| p.allow_pairing = Some(value)),
        "accept_workers" => patch(backend, |p| p.accept_render_computers = Some(value)),
        "accept_any_cert" => set_accept_any(backend, value, |on| {
            settings::update(|s| s.security.accept_any_client_cert = on)
        }),
        _ => Err("That setting is not known.".to_owned()),
    }
}

/// Accept any client certificate: `save` writes the setting, then the running coordinator takes
/// it at once (a stopped one reads the saved value when it starts). Nothing reaches the
/// coordinator when the save fails.
fn set_accept_any(
    backend: &dyn CoordinatorBackend,
    value: bool,
    save: impl FnOnce(bool) -> Result<(), String>,
) -> Result<(), String> {
    save(value)?;
    backend
        .set_accept_any_certificate(value)
        .map(|_changed| ())
        .map_err(|reason| {
            format!(
                "The setting is saved, but the running coordinator could not take it now: {reason}"
            )
        })
}

/// A number or a choice changed.
fn apply_int(backend: &dyn CoordinatorBackend, key: &str, value: i32) -> Result<(), String> {
    let unsigned = u32::try_from(value).map_err(|_| "That number is not valid.".to_owned())?;
    match key {
        "listen" => {
            let suggested = first_lan_address();
            settings::update(move |s| {
                s.listen = match value {
                    1 => Listen::Network,
                    2 => Listen::Specific,
                    _ => Listen::ThisComputer,
                };
                if s.listen == Listen::Specific && s.bind_address.trim().is_empty() {
                    s.bind_address = suggested;
                }
            })
        }
        "max_connections" => settings::update(|s| s.max_connections = unsigned),
        "max_per_address" => settings::update(|s| s.max_per_address = unsigned),
        "job_memory" => patch(backend, |p| p.max_job_memory_mib = Some(unsigned)),
        "whole_seconds" => patch(backend, |p| p.whole_image_seconds = Some(unsigned)),
        "whole_megapixels" => {
            let saved = settings::current().whole_image_pixels;
            megapixels_to_write(saved, unsigned).map_or(Ok(()), |pixels| {
                patch(backend, |p| p.whole_image_pixels = Some(pixels))
            })
        }
        "jobs_per_device" => patch(backend, |p| p.jobs_per_device = Some(unsigned)),
        "interactive" => patch(backend, |p| {
            p.interactive_workers = Some(workers_from_step(value));
        }),
        "compression" => {
            let choice = match value {
                1 => NetworkCompression::Fast,
                2 => NetworkCompression::Off,
                _ => NetworkCompression::Default,
            };
            patch(backend, |p| p.network_compression = Some(choice))
        }
        "cpu_threads" => patch(backend, |p| p.cpu_threads = Some(unsigned)),
        "retention_days" => patch(backend, |p| p.job_retention_days = Some(unsigned)),
        "cache_mib" => patch(backend, |p| p.cache_size_mib = Some(unsigned)),
        _ => Err("That setting is not known.".to_owned()),
    }
}

/// A text was committed.
fn apply_text(backend: &dyn CoordinatorBackend, key: &str, text: &str) -> Result<(), String> {
    let text = text.trim();
    match key {
        "name" => {
            let current = settings::current();
            match name_change(text, &current) {
                NameChange::Keep => Ok(()),
                NameChange::Set(name) => patch(backend, |p| p.display_name = Some(name)),
                // A blank name is how both the window and a remote administrator go back to
                // the computer's own name.
                NameChange::UseComputerName => {
                    patch(backend, |p| p.display_name = Some(String::new()))
                }
            }
        }
        "bind_address" => {
            let text = text.to_owned();
            settings::update(move |s| s.bind_address = text)
        }
        "port" => {
            let port = parse_base_port(text)?;
            settings::update(|s| s.port = port)
        }
        "cert_names" => {
            let names = parse_cert_names(text)?;
            settings::update(move |s| s.extra_cert_names = names)
        }
        "pinned_worker" => patch(backend, |p| p.pinned_worker = Some(text.to_owned())),
        "ov_viewer" => port_override(text, |s, p| s.viewer_port = p),
        "ov_viewer_enroll" => port_override(text, |s, p| s.viewer_enroll_port = p),
        "ov_worker" => port_override(text, |s, p| s.worker_port = p),
        "ov_worker_enroll" => port_override(text, |s, p| s.worker_enroll_port = p),
        _ => Err("That setting is not known.".to_owned()),
    }
}

/// Stores a port override (empty clears it).
fn port_override(
    text: &str,
    set: impl FnOnce(&mut settings::CoordinatorSettings, Option<u16>),
) -> Result<(), String> {
    let port = parse_port(text)?;
    settings::update(move |s| set(s, port))
}

/// The stepper's value as a number of render computers (the top step is all of them).
const fn workers_from_step(step: i32) -> u32 {
    if step >= ALL_WORKERS_STEP {
        u32::MAX
    } else {
        step.unsigned_abs()
    }
}

/// The number of render computers as a stepper value.
fn step_from_workers(workers: u32) -> i32 {
    if workers >= u32::try_from(ALL_WORKERS_STEP).unwrap_or(u32::MAX) {
        ALL_WORKERS_STEP
    } else {
        i32::try_from(workers).unwrap_or(0)
    }
}

/// The address of the computer's first network adapter, or `0.0.0.0` when it has none.
fn first_lan_address() -> String {
    pleochroma_net::netinfo::lan_ipv4()
        .first()
        .map_or_else(|| "0.0.0.0".to_owned(), |a| a.addr.to_string())
}

/// "Use an existing coordinator folder": the folder must hold the certificates.
fn use_existing_folder(path: &Path) -> Result<(), String> {
    if !path.join("pki").join(crate::pki::CA_CERT_FILE).is_file() {
        return Err(
            "This folder has no certificates (pki/ca.pem), so it is not a coordinator folder. Pick the folder that contains the pki folder."
                .to_owned(),
        );
    }
    let path = path.to_path_buf();
    settings::update(move |s| s.data_folder = Some(path))
}

/// Fills every property of the page from the live settings.
pub(super) fn refresh(window: &AppWindow, backend: &ActiveBackend) {
    sync_data_dir();
    let s = settings::current();
    let state = window.global::<SettingsState>();
    state.set_loaded(true);
    state.set_can_restart(matches!(
        backend.get().status().state,
        CoordinatorState::Running
    ));

    state.set_name(s.display_name().into());
    state.set_autostart_label(
        if cfg!(windows) {
            "Start with Windows (in the tray)"
        } else {
            "Start at login (in the tray where there is one)"
        }
        .into(),
    );
    // The saved choice, not the login entry: the program keeps the entry in line with this
    // choice at start.
    state.set_start_at_login(s.wizard.start_at_login);
    state.set_keep_awake(s.wizard.keep_awake);
    state.set_close_to_tray(s.general.close_to_tray);
    state.set_update_check(s.general.update_check);
    state.set_high_contrast(s.general.high_contrast);

    state.set_listen(match s.listen {
        Listen::ThisComputer => 0,
        Listen::Network => 1,
        Listen::Specific => 2,
    });
    state.set_bind_address(s.bind_address.as_str().into());
    state.set_port(s.port.to_string().into());
    let ports = s.effective_ports().ok();
    let text = |port: Option<u16>| port.map_or_else(|| "-".to_owned(), |p| ToString::to_string(&p));
    state.set_port_viewer_enroll(text(ports.map(|p| p.viewer_enroll)).into());
    state.set_port_worker(text(ports.map(|p| p.worker)).into());
    state.set_port_worker_enroll(text(ports.map(|p| p.worker_enroll)).into());
    state.set_max_connections(int(s.max_connections));
    state.set_max_per_address(int(s.max_per_address));
    state.set_discovery(s.security.discovery);

    state.set_allow_pairing(s.security.allow_pairing);
    state.set_cert_names(s.cert_names_text().into());

    state.set_job_memory(int(s.max_job_memory_mib));
    state.set_whole_seconds(int(s.whole_image_seconds));
    state.set_whole_megapixels(megapixels_shown(s.whole_image_pixels));
    state.set_jobs_per_device(int(s.jobs_per_device));
    state.set_interactive_workers(step_from_workers(s.interactive_workers));
    state.set_pinned_worker(s.pinned_worker.as_str().into());
    state.set_compression(match s.network_compression {
        NetworkCompression::Default => 0,
        NetworkCompression::Fast => 1,
        NetworkCompression::Off => 2,
    });
    state.set_accept_workers(s.sharing.accept_render_computers);
    state.set_cpu_threads(int(s.cpu_threads));

    state.set_retention_days(int(s.job_retention_days));
    state.set_cache_mib(int(s.cache_size_mib));
    let default_dir = settings::default_data_dir().unwrap_or_default();
    let data = s.data_dir(&default_dir);
    state.set_data_folder(data.display().to_string().into());
    state.set_data_folder_custom(s.data_folder.is_some());
    state.set_jobs_folder(data.join("jobs").display().to_string().into());
    state.set_cache_folder(data.join("asset-cache").display().to_string().into());
    state.set_log_folder(super::log::log_folder_text().into());

    state.set_accept_any_cert(s.security.accept_any_client_cert);
    let shown = |port: Option<u16>| port.map_or_default(|p| ToString::to_string(&p));
    state.set_override_viewer(shown(s.viewer_port).into());
    state.set_override_viewer_enroll(shown(s.viewer_enroll_port).into());
    state.set_override_worker(shown(s.worker_port).into());
    state.set_override_worker_enroll(shown(s.worker_enroll_port).into());
    super::settings_remote_admin::refresh(window, backend);
}

/// Shows the strip and the note of the saved settings that wait for a restart of the coordinator
/// that is shown (this computer's own, or a remote one). Called by every refresh of the page's
/// coordinator facts ([`super::settings_remote_admin::refresh`]).
pub(super) fn show_restart(
    window: &AppWindow,
    backend: &ActiveBackend,
    status: &crate::control::backend::CoordinatorStatus,
) {
    let state = window.global::<SettingsState>();
    let waiting = if window.global::<ShellState>().get_remote() {
        restart_note::waiting(status, None)
    } else {
        let saved = settings::current();
        let started = backend.get().start_values();
        let data_dir = crate::gui::local::folder().map_or_else(std::path::PathBuf::new, |folder| {
            folder.data_dir().to_path_buf()
        });
        restart_note::waiting(
            status,
            Some(restart_note::Local {
                saved: &saved,
                data_dir: &data_dir,
                started: started.as_ref(),
            }),
        )
    };
    state.set_restart_needed(!waiting.is_empty());
    state.set_restart_note(restart_note::restart_note(&status.name, &waiting).into());
}

/// A setting as a Slint number.
fn int(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

// Which queue each key's change goes to.
#[cfg(test)]
mod key_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        control::backend::CoordinatorState,
        test_support::{TempDir, gui::FakeBackend},
    };
    use std::cell::Cell;

    /// A running fake coordinator, to read its calls.
    fn fake() -> FakeBackend {
        FakeBackend::new(CoordinatorState::Running)
    }

    /// The save runs first and the running coordinator is told afterwards. The save is a
    /// parameter, so no process-global settings store takes part and no other test can
    /// pre-empt it.
    #[test]
    fn accept_any_certificate_is_saved_then_given_to_the_running_coordinator() {
        let backend = fake();
        let saved = Cell::new(None);
        let result = set_accept_any(&backend, true, |on| {
            assert!(
                backend.calls().is_empty(),
                "the coordinator was told before the save"
            );
            saved.set(Some(on));
            Ok(())
        });
        assert_eq!(result, Ok(()));
        assert_eq!(saved.get(), Some(true));
        assert_eq!(backend.calls(), ["set_accept_any_certificate:true"]);
    }

    #[test]
    fn a_failed_save_tells_the_coordinator_nothing() {
        let backend = fake();
        let result = set_accept_any(&backend, true, |_| Err("The disk is full.".to_owned()));
        assert_eq!(result, Err("The disk is full.".to_owned()));
        assert_eq!(backend.calls(), Vec::<String>::new());
    }

    #[test]
    fn a_coordinator_that_refuses_says_the_setting_is_saved() {
        let backend = fake();
        backend.refuse_with(Some("Not now."));
        let reason = set_accept_any(&backend, false, |_| Ok(())).expect_err("refused");
        assert!(reason.starts_with("The setting is saved"), "{reason}");
        assert!(reason.contains("Not now."), "{reason}");
    }

    #[test]
    fn ports_are_parsed_or_cleared() {
        assert_eq!(parse_port(""), Ok(None));
        assert_eq!(parse_port("7878"), Ok(Some(7878)));
        assert!(parse_port("0").is_err());
        assert!(parse_port("70000").is_err());
        assert!(parse_port("abc").is_err());
    }

    /// The lowest port is the one the settings validation takes (1024), not 1: 1023 is refused
    /// here with the same words the range names, 1024 and 65535 pass.
    #[test]
    fn the_port_range_in_the_words_is_the_range_that_is_accepted() {
        assert_eq!(settings::model::MIN_PORT, 1024);
        assert!(parse_port("1").is_err());
        let refused = parse_port("1023").unwrap_err();
        assert!(refused.contains("1024 to 65535"), "{refused}");
        assert_eq!(parse_port("1024"), Ok(Some(1024)));
        assert_eq!(parse_port("65535"), Ok(Some(65535)));
        assert!(parse_port("65536").is_err());
    }

    /// The size step writes whole true millions (10^6), the unit the page's " million" says,
    /// and the default reads as 64 of them.
    #[test]
    fn the_size_step_writes_true_millions_and_the_default_reads_64() {
        assert_eq!(crate::gui::pages::settings_fields::MEGA, 1_000_000);
        assert_eq!(
            megapixels_shown(crate::cli::DEFAULT_WHOLE_IMAGE_PIXEL_SAMPLES),
            64
        );
    }

    #[test]
    fn the_top_stepper_value_means_all_render_computers() {
        assert_eq!(workers_from_step(17), u32::MAX);
        assert_eq!(workers_from_step(3), 3);
        assert_eq!(step_from_workers(u32::MAX), 17);
        assert_eq!(step_from_workers(4), 4);
    }

    #[test]
    fn a_folder_without_certificates_is_refused() {
        let dir = TempDir::new("settings-page");
        let reason = use_existing_folder(dir.path()).expect_err("no pki");
        assert!(reason.contains("pki/ca.pem"));
    }
}
