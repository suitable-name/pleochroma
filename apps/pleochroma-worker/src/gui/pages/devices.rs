//! The Devices page.
//!
//! Fills `DevicesState` from the coordinator status once a second and answers its callbacks
//! (Rename, Remove access, Copy fingerprint) through the
//! [`CoordinatorBackend`](crate::control::backend::CoordinatorBackend).
//!
//! The page lists the viewer, monitor and administration entries of the status; render
//! computers (the worker role) belong to the Render computers page. Times are relative
//! ("Connected for 12 min", "Last seen 3 h ago"), so no time zone is needed.

use crate::{
    control::backend::{CoordinatorBackend, CoordinatorStatus, DeviceStatus, PeerRole},
    gui::{
        app::{ActiveBackend, AppWindow, DeviceRowData, DevicesState},
        pages,
        util::{
            action::{ActionAnswer, run_action},
            clipboard_thread,
            rows::sync_rows,
            shown::ShownCoordinator,
            text::{ago_at, connected_text, coordinator_now},
            timer,
        },
    },
};
use pleochroma_net::{
    admin::status::ClientCertificates,
    tls::{Fingerprint, fingerprint_from_hex},
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{cell::RefCell, rc::Rc};

thread_local! {
    /// The coordinator the page showed at its last refresh.
    static SHOWN: RefCell<ShownCoordinator> = const { RefCell::new(ShownCoordinator::new()) };
}

/// Connects the Devices page of `window` to `backend`: shows the current devices at once,
/// refreshes them every second, and wires Rename, Remove access and Copy fingerprint.
pub fn wire(window: &AppWindow, backend: &ActiveBackend) {
    let state = window.global::<DevicesState>();
    let model = Rc::new(VecModel::<DeviceRowData>::default());
    state.set_devices(ModelRc::from(Rc::clone(&model)));

    state.on_rename({
        let weak = window.as_weak();
        let backend = backend.clone();
        move |fingerprint, name| {
            let name = name.trim().to_owned();
            start_device_action(
                &weak,
                &backend,
                "devices-rename-device",
                fingerprint.as_str(),
                move |b, fp| b.rename(&fp, &name),
            );
        }
    });
    state.on_remove({
        let weak = window.as_weak();
        let backend = backend.clone();
        move |fingerprint| {
            start_device_action(
                &weak,
                &backend,
                "devices-remove-device",
                fingerprint.as_str(),
                |b, fp| b.revoke(&fp),
            );
        }
    });
    state.on_copy_fingerprint({
        let weak = window.as_weak();
        move |fingerprint| copy_fingerprint(&weak, fingerprint.to_string())
    });

    refresh(window, backend, &model);
    // The one status feed hands the page a snapshot, and only while the page is shown.
    let weak = window.as_weak();
    let backend = backend.clone();
    timer::register_page(
        pages::DEVICES,
        Rc::new(move |status: &CoordinatorStatus| {
            if let Some(window) = weak.upgrade() {
                refresh_with(&window, &backend, status, &model);
            }
        }),
    );
}

/// The name of the device `fingerprint` on the page, for the error text of an action; empty
/// when the device is not listed (any more).
fn device_name(window: &AppWindow, fingerprint: &str) -> String {
    window
        .global::<DevicesState>()
        .get_devices()
        .iter()
        .find(|row| row.fingerprint == fingerprint)
        .map_or_else(String::new, |row| row.name.to_string())
}

/// Runs `action` for the device `hex` (a fingerprint a dialog captured when it opened) on the
/// coordinator that is shown, off the UI thread (a remote coordinator can take seconds to
/// answer), and shows the outcome when it arrives. An answer from another coordinator than
/// the one shown by then is dropped.
fn start_device_action<F>(
    weak: &slint::Weak<AppWindow>,
    backend: &ActiveBackend,
    thread: &'static str,
    hex: &str,
    action: F,
) where
    F: FnOnce(&dyn CoordinatorBackend, Fingerprint) -> Result<(), String> + Send + 'static,
{
    let fingerprint = match parse_fingerprint(hex) {
        Ok(fingerprint) => fingerprint,
        Err(reason) => {
            if let Some(window) = weak.upgrade() {
                window
                    .global::<DevicesState>()
                    .set_error(SharedString::from(reason));
            }
            return;
        }
    };
    let target = weak
        .upgrade()
        .map_or_else(String::new, |window| device_name(&window, hex));
    let active = backend.clone();
    run_action(
        weak,
        backend,
        thread,
        target,
        move |b| action(b, fingerprint),
        move |window, answer| finish_action(window, &active, &answer),
    );
}

/// Shows the outcome of Rename or Remove access: an error in plain words, or none, and the
/// new list at once. The answer of another coordinator than the one shown now is not shown.
fn finish_action(window: &AppWindow, backend: &ActiveBackend, answer: &ActionAnswer) {
    let Some(text) = answer.text_for(backend) else {
        return;
    };
    let state = window.global::<DevicesState>();
    state.set_error(SharedString::from(text));
    // The rows model is the one `wire` put into the page.
    let rows = state.get_devices();
    // The feed takes the new snapshot off the UI thread; without a feed (a test window) the
    // page reads it itself.
    if !timer::refresh_now()
        && let Some(model) = rows.as_any().downcast_ref::<VecModel<DeviceRowData>>()
    {
        refresh(window, backend, model);
    }
}

/// Parses the 64-character hex fingerprint a row carries.
fn parse_fingerprint(hex: &str) -> Result<pleochroma_net::tls::Fingerprint, String> {
    fingerprint_from_hex(hex).ok_or_else(|| "That device's fingerprint is not valid.".to_string())
}

/// Reads the status and permissions and updates the page state and rows.
fn refresh(window: &AppWindow, backend: &ActiveBackend, model: &VecModel<DeviceRowData>) {
    let status = backend.get().status();
    refresh_with(window, backend, &status, model);
}

/// [`refresh`] with a status the one feed (or the caller) already took.
fn refresh_with(
    window: &AppWindow,
    backend: &ActiveBackend,
    status: &CoordinatorStatus,
    model: &VecModel<DeviceRowData>,
) {
    let backend = backend.get();
    let caps = backend.capabilities();
    let now = coordinator_now(status.now);
    let rows = device_rows(status, now);
    let online = rows.iter().filter(|row| row.online).count();

    let state = window.global::<DevicesState>();
    if SHOWN.with(|shown| shown.borrow_mut().changed(&backend)) {
        // Another coordinator: an old error or dialog is not about its devices.
        state.set_error(SharedString::new());
        state.set_rename_fp(SharedString::new());
        state.set_remove_fp(SharedString::new());
    }
    close_dialogs_of_gone_devices(&state, &rows);
    state.set_heading(heading(rows.len()).into());
    state.set_online_text(if rows.is_empty() {
        SharedString::new()
    } else {
        format!("{online} online now").into()
    });
    state.set_accept_any_certificate(accepts_any_certificate(status));
    state.set_can_rename(caps.rename());
    state.set_can_remove(caps.revoke());
    state.set_can_pair(caps.issue_tokens());
    state.set_denied_reason(if caps.rename() && caps.revoke() {
        SharedString::new()
    } else {
        caps.denied_reason().into()
    });
    sync_rows(model, rows, |row| row.fingerprint.clone());
}

/// Whether the device `fingerprint` is among `rows`.
fn is_listed(fingerprint: &str, rows: &[DeviceRowData]) -> bool {
    rows.iter().any(|row| row.fingerprint == fingerprint)
}

/// Closes the Rename and Remove access dialogs whose device left the list: they are about the
/// fingerprint captured when they opened, and that device is gone.
fn close_dialogs_of_gone_devices(state: &DevicesState<'_>, rows: &[DeviceRowData]) {
    let rename = state.get_rename_fp();
    if !rename.is_empty() && !is_listed(rename.as_str(), rows) {
        state.set_rename_fp(SharedString::new());
    }
    let remove = state.get_remove_fp();
    if !remove.is_empty() && !is_listed(remove.as_str(), rows) {
        state.set_remove_fp(SharedString::new());
    }
}

/// The rows of the Devices page: every non-worker entry of the status, in status order.
fn device_rows(status: &CoordinatorStatus, now: u64) -> Vec<DeviceRowData> {
    status
        .devices
        .iter()
        .filter(|device| device.role != PeerRole::Worker)
        .map(|device| row_for(device, now))
        .collect()
}

/// One table row for `device`.
fn row_for(device: &DeviceStatus, now: u64) -> DeviceRowData {
    let now_text = if !device.activity.is_empty() {
        device.activity.clone()
    } else if device.online {
        "Idle".to_string()
    } else {
        "\u{2014}".to_string()
    };
    DeviceRowData {
        name: device.name.clone().into(),
        kind: kind_line(device).into(),
        icon: icon_for(device),
        online: device.online,
        since: since_text(device, now).into(),
        now: now_text.into(),
        addr: device.address.clone().unwrap_or_default().into(),
        fingerprint: device.fingerprint.clone().into(),
        fingerprint_short: device.fingerprint_short.clone().into(),
    }
}

/// "3 devices can connect", "1 device can connect" or "No devices yet".
fn heading(count: usize) -> String {
    match count {
        0 => "No devices yet".to_string(),
        1 => "1 device can connect".to_string(),
        n => format!("{n} devices can connect"),
    }
}

/// Whether the status says every client certificate is accepted (the allowlist is skipped).
/// The status carries this as a typed fact, no longer as a warning text.
fn accepts_any_certificate(status: &CoordinatorStatus) -> bool {
    status.client_certificates == ClientCertificates::AnyAccepted
}

/// The second line under a name: the platform, with the remote-administration role added.
fn kind_line(device: &DeviceStatus) -> String {
    let role = match device.role {
        PeerRole::Viewer | PeerRole::Worker => "",
        PeerRole::Monitor => "Remote monitor",
        PeerRole::Admin => "Remote administrator",
    };
    match (device.platform.is_empty(), role.is_empty()) {
        (true, true) => "Viewer".to_string(),
        (true, false) => role.to_string(),
        (false, true) => device.platform.clone(),
        (false, false) => format!("{} \u{b7} {role}", device.platform),
    }
}

/// 0 phone or tablet, 1 computer, 2 remote administration.
fn icon_for(device: &DeviceStatus) -> i32 {
    if matches!(device.role, PeerRole::Monitor | PeerRole::Admin) {
        return 2;
    }
    let platform = device.platform.to_lowercase();
    let mobile = ["phone", "tablet", "android", "iphone", "ipad", "ios"];
    i32::from(!mobile.iter().any(|word| platform.contains(word)))
}

/// "Connected for 12 min" while online, otherwise when it was last seen.
fn since_text(device: &DeviceStatus, now: u64) -> String {
    if device.online {
        return connected_text(device.connected_since, now);
    }
    let Some(seen) = device.last_seen else {
        return "Never connected".to_string();
    };
    format!("Last seen {}", ago_at(now, seen))
}

/// Copies the fingerprint on the clipboard thread (the clipboard may wait for another program)
/// and shows the outcome when it arrives. A fingerprint is public, so the clipboard is fine for it.
fn copy_fingerprint(weak: &slint::Weak<AppWindow>, fingerprint: String) {
    let started = clipboard_thread::copy_text(weak, fingerprint, |window, copied| {
        window
            .global::<DevicesState>()
            .set_error(copy_error_text(copied.is_ok()).into());
    });
    if started.is_err()
        && let Some(window) = weak.upgrade()
    {
        window
            .global::<DevicesState>()
            .set_error(copy_error_text(false).into());
    }
}

/// The page's error text after a copy: none when it worked.
const fn copy_error_text(copied: bool) -> &'static str {
    if copied {
        ""
    } else {
        "The fingerprint could not be copied."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(role: PeerRole, platform: &str) -> DeviceStatus {
        let mut device = DeviceStatus::new("Test", "ab".repeat(32), role);
        device.platform = platform.to_string();
        device
    }

    #[test]
    fn heading_counts_devices() {
        assert_eq!(heading(0), "No devices yet");
        assert_eq!(heading(1), "1 device can connect");
        assert_eq!(heading(3), "3 devices can connect");
    }

    #[test]
    fn workers_stay_off_the_devices_page() {
        let mut status = CoordinatorStatus::minimal(
            "Studio PC",
            "0.12.0",
            45,
            crate::control::backend::CoordinatorState::Running,
        );
        status
            .devices
            .push(device(PeerRole::Viewer, "Phone \u{b7} Android"));
        status
            .devices
            .push(device(PeerRole::Worker, "Worker \u{b7} Windows"));
        status.devices.push(device(PeerRole::Admin, ""));
        let rows = device_rows(&status, 1_000);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].kind.as_str(), "Remote administrator");
        assert_eq!(rows[1].icon, 2);
    }

    #[test]
    fn kind_and_icon_follow_platform_and_role() {
        assert_eq!(kind_line(&device(PeerRole::Viewer, "")), "Viewer");
        assert_eq!(
            icon_for(&device(PeerRole::Viewer, "Phone \u{b7} Android")),
            0
        );
        assert_eq!(
            icon_for(&device(PeerRole::Viewer, "Desktop app \u{b7} Windows")),
            1
        );
        assert_eq!(
            kind_line(&device(PeerRole::Monitor, "Desktop app")),
            "Desktop app \u{b7} Remote monitor"
        );
    }

    #[test]
    fn since_text_is_relative() {
        let mut online = device(PeerRole::Viewer, "");
        online.online = true;
        online.connected_since = Some(1_000);
        assert_eq!(since_text(&online, 1_030), "Connected just now");
        assert_eq!(since_text(&online, 1_000 + 12 * 60), "Connected for 12 min");
        assert_eq!(
            since_text(&online, 1_000 + 2 * 3600 + 5 * 60),
            "Connected for 2 h 5 min"
        );

        let mut offline = device(PeerRole::Viewer, "");
        assert_eq!(since_text(&offline, 5_000), "Never connected");
        offline.last_seen = Some(1_000);
        assert_eq!(since_text(&offline, 1_000 + 5 * 60), "Last seen 5 min ago");
        assert_eq!(since_text(&offline, 1_000 + 3 * 3600), "Last seen 3 h ago");
        assert_eq!(
            since_text(&offline, 1_000 + 30 * 3600),
            "Last seen yesterday"
        );
        assert_eq!(
            since_text(&offline, 1_000 + 3 * 86_400),
            "Last seen 3 days ago"
        );
    }

    #[test]
    fn the_accept_any_warning_is_recognized() {
        let mut status = CoordinatorStatus::minimal(
            "Studio PC",
            "0.12.0",
            45,
            crate::control::backend::CoordinatorState::Running,
        );
        assert!(!accepts_any_certificate(&status));
        status.client_certificates = ClientCertificates::AnyAccepted;
        assert!(accepts_any_certificate(&status));
    }

    // A dialog is about the fingerprint captured when it opened; it is open only while
    // that device is listed, however the other rows moved.
    #[test]
    fn a_dialog_stays_with_its_device_when_rows_move() {
        let row = |fp: &str| DeviceRowData {
            fingerprint: fp.into(),
            ..DeviceRowData::default()
        };
        let before = [row("aa"), row("bb"), row("cc")];
        assert!(is_listed("cc", &before));
        // The device in row 0 is removed elsewhere: "cc" moves from row 2 to row 1, and the
        // dialog about "bb" must not silently turn into one about "cc".
        let after = [row("bb"), row("cc")];
        assert!(is_listed("bb", &after) && is_listed("cc", &after));
        assert!(
            !is_listed("aa", &after),
            "a dialog about the removed device must close"
        );
        assert!(!is_listed("", &after));
    }

    // The page's relative times are the shared texts (one source), word for word.
    #[test]
    fn the_times_come_from_the_one_source() {
        use crate::gui::util::text;
        let mut offline = device(PeerRole::Viewer, "");
        offline.last_seen = Some(1_000);
        let mut online = device(PeerRole::Viewer, "");
        online.online = true;
        online.connected_since = Some(1_000);
        for span in [
            0_u64,
            59,
            60,
            3_599,
            3_600,
            86_399,
            86_400,
            172_800,
            40 * 86_400,
        ] {
            assert_eq!(
                since_text(&offline, 1_000 + span),
                format!("Last seen {}", text::ago(span))
            );
            if span >= 60 {
                assert_eq!(
                    since_text(&online, 1_000 + span),
                    format!("Connected for {}", text::duration_text(span))
                );
            }
        }
    }

    #[test]
    fn a_copy_that_worked_leaves_no_error() {
        assert_eq!(copy_error_text(true), "");
        assert_eq!(
            copy_error_text(false),
            "The fingerprint could not be copied."
        );
    }

    #[test]
    fn a_bad_fingerprint_is_an_error_not_a_panic() {
        assert!(parse_fingerprint("abcd").is_err());
        assert!(parse_fingerprint(&"ab".repeat(32)).is_ok());
    }
}
