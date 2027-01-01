//! The screens of the whole-window dialogs, the switcher and the menus. Every text a screen
//! shows comes from the same Rust formatters the app uses (`mask_link`, `clock_text`,
//! `certificate_text`, `validity_text`, `gpu_note`, `badge`), so a picture shows
//! what the code would show, not a text written for the picture.

use super::{
    click_label, masked_link, model,
    pages::{self, overview},
    qr_image, s, shell,
};
use pleochroma_net::messages::PeerRole;
use pleochroma_worker::gui::{
    add_coordinator,
    app::{AddState, AppWindow, JobsState, PairState, SwitcherRow, SwitcherState, WizardState},
    pages::{
        pair::{certificate_text, validity_text},
        wizard::{GpuProbe, gpu_note},
    },
    util::clock_text,
};
use slint::{ComponentHandle, Image};
use std::time::Duration;
use uiprobe::prelude::Finding;

/// The certificate fingerprint of the paired device (64 hex characters).
pub const FINGERPRINT: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d78f90";

/// A problem the last "Copy pairing link" can show (the app's own words).
pub const COPY_PROBLEM: &str = "The clipboard is not available.";

/// A long connect error, like a Windows socket timeout text (about 220 characters).
pub const LONG_ERROR: &str = "The connection to 192.168.178.41:7878 failed: A connection attempt failed because the connected party did not properly respond after a period of time, or established connection failed because connected host has failed to respond. (os error 10060)";

/// Opens the first-run wizard on `step` with a monitoring choice of `mode`.
pub fn wizard_at(window: &AppWindow, step: i32, mode: i32) {
    shell(window, 0);
    let w = window.global::<WizardState>();
    w.set_open(true);
    w.set_mode(mode);
    w.set_step(step);
    w.set_name(s("Studio coordinator"));
    w.set_library_path(s("D:\\Gems\\facet_diagrams.sqlite"));
    w.set_network_address(s("192.168.178.40"));
    let found = GpuProbe::Found("Example graphics card".to_owned());
    w.set_gpu_note(s(&gpu_note(cfg!(feature = "gpu"), &found)));
}

/// The Library step with the existing-folder row chosen and the folder's problem shown.
pub fn wizard_library_error(window: &AppWindow) {
    wizard_at(window, 2, 0);
    let w = window.global::<WizardState>();
    w.set_library_kind(2);
    w.set_pick_error(s(
        "This folder has no pki folder, so it is not a coordinator folder. Pick the folder that contains it.",
    ));
}

/// The Library step with an existing coordinator folder chosen (the row that names it).
pub fn wizard_library_folder(window: &AppWindow) {
    wizard_at(window, 2, 0);
    let w = window.global::<WizardState>();
    w.set_library_kind(2);
    w.set_folder_path(s("D:\\Pleochroma\\coordinator"));
}

/// The last step with the problem of the last "Start the coordinator".
pub fn wizard_done_error(window: &AppWindow) {
    wizard_at(window, 5, 0);
    window
        .global::<WizardState>()
        .set_error(s("The settings folder cannot be written."));
}

/// Opens the pairing dialog on tab `mode` in `phase`, with what the app puts there: the QR
/// picture only while a code is shown on the phone tab, the masked link on the computer tab, the
/// address chips of `link_addresses`, the clock and validity texts, the certificate text.
pub fn pair_at(window: &AppWindow, mode: i32, phase: i32) {
    shell(window, 0);
    let p = window.global::<PairState>();
    p.set_open(true);
    p.set_mode(mode);
    p.set_phase(phase);
    // Only a code that waits for its device is shown: the app clears the picture and the link
    // while a code is made, once it expired and when it could not be made.
    let shows_code = phase == 1;
    p.set_qr(if mode == 0 && shows_code {
        qr_image()
    } else {
        Image::default()
    });
    p.set_link_shown(s(&if mode == 1 && shows_code {
        masked_link(PeerRole::Viewer, "192.168.178.40")
    } else {
        String::new()
    }));
    p.set_addresses(model(vec![
        s("192.168.178.40 \u{b7} Wi-Fi"),
        s("10.8.0.5 \u{b7} VPN"),
        s("172.16.4.2 \u{b7} Ethernet"),
    ]));
    p.set_fraction(0.62);
    p.set_remaining_text(s(&clock_text(Duration::from_secs(112))));
    p.set_validity_text(s(&validity_text(Duration::from_secs(180))));
    p.set_coordinator_name(s("Studio coordinator"));
    p.set_device_ip(s("192.168.178.52"));
    p.set_device_name(s("Pixel 8"));
    p.set_device_certificate(s(&certificate_text(FINGERPRINT)));
    p.set_device_access(s("Viewer"));
    if phase == 5 {
        p.set_problem_text(s(
            "This computer has no network connection. Connect to a network, then try again.",
        ));
    }
}

/// The paired screen after "Not my device" worked.
pub fn pair_removed(window: &AppWindow) {
    pair_at(window, 0, 2);
    window.global::<PairState>().set_removed(true);
}

/// The computer tab right after a successful copy.
pub fn pair_copied(window: &AppWindow) {
    pair_at(window, 1, 1);
    window.global::<PairState>().set_copied(true);
}

/// The computer tab with the notice of a failed copy in the footer.
pub fn pair_notice(window: &AppWindow) {
    pair_at(window, 1, 1);
    window.global::<PairState>().set_notice(s(COPY_PROBLEM));
}

/// "Add a coordinator" on the link tab with a pasted administrator link, as the app shows it.
pub fn add_coordinator_link(window: &AppWindow) {
    shell(window, 0);
    add_coordinator::attach(window);
    add_coordinator::open(window);
    paste_link(window, &real_link(PeerRole::Admin));
}

/// Puts `text` into the link field the way typing does; the dialog keeps the link and shows its
/// masked form.
pub fn paste_link(window: &AppWindow, text: &str) {
    let a = window.global::<AddState>();
    a.set_link(s(text));
    a.invoke_edited();
}

/// "Add a coordinator" on the code tab with an address typed and no code yet.
pub fn add_coordinator_code(window: &AppWindow) {
    shell(window, 0);
    add_coordinator::attach(window);
    add_coordinator::open(window);
    let a = window.global::<AddState>();
    a.set_mode(1);
    a.set_address(s("192.168.178.41:7878"));
    // An edit makes the app check the typed fields for this tab.
    a.invoke_edited();
}

/// The link tab with a link for a phone, which the dialog refuses.
pub fn add_coordinator_refused(window: &AppWindow) {
    shell(window, 0);
    add_coordinator::attach(window);
    add_coordinator::open(window);
    paste_link(window, &real_link(PeerRole::Viewer));
}

/// The link tab with a long connect error in the footer.
pub fn add_coordinator_error(window: &AppWindow) {
    add_coordinator_link(window);
    window.global::<AddState>().set_error(s(LONG_ERROR));
}

/// The link tab while a helper thread pairs.
pub fn add_coordinator_busy(window: &AppWindow) {
    add_coordinator_link(window);
    let a = window.global::<AddState>();
    a.set_busy(true);
    a.set_status_text(s("Connecting\u{2026}"));
    a.set_status_level(1);
}

/// A real pairing link of `role` (the code in it is a made-up one).
fn real_link(role: PeerRole) -> String {
    pleochroma_net::pairing::PairingLink::new(
        role,
        "Garage coordinator",
        vec!["192.168.178.41:7878".parse().expect("an address")],
        7879,
        "GW1-abcDEF0123456789",
    )
    .build()
    .expect("a link")
}

/// Rows for the coordinator switcher: this computer and `remotes` saved coordinators.
fn switcher_rows(remotes: usize) -> Vec<SwitcherRow> {
    let mut rows = vec![SwitcherRow {
        id: s(""),
        name: s("Studio coordinator"),
        place: s("This computer"),
        tag: s("Online"),
        level: 0,
        selected: true,
        remote: false,
    }];
    for n in 0..remotes {
        let offline = n % 3 == 2;
        rows.push(SwitcherRow {
            id: s(&format!("remote-{n}")),
            name: s(&if n == 0 {
                "Garage coordinator".to_owned()
            } else {
                format!("Coordinator of the second floor workshop number {n}")
            }),
            place: s(if n % 2 == 0 {
                "Remote \u{b7} 192.168.178.41"
            } else {
                "Remote \u{b7} a-long-host-name.example.net"
            }),
            tag: s(if offline { "Offline" } else { "Online" }),
            level: if offline { 3 } else { 0 },
            selected: false,
            remote: true,
        });
    }
    rows
}

pub fn switcher(window: &AppWindow) {
    overview(window);
    window
        .global::<SwitcherState>()
        .set_rows(model(switcher_rows(2)));
}

/// The switcher with ten saved coordinators, some with long names.
pub fn switcher_many(window: &AppWindow) {
    overview(window);
    window
        .global::<SwitcherState>()
        .set_rows(model(switcher_rows(10)));
}

/// Sets `count` saved coordinators in the switcher of a window that is already filled.
pub fn set_switcher_rows(window: &AppWindow, count: usize) {
    window
        .global::<SwitcherState>()
        .set_rows(model(switcher_rows(count)));
}

/// Clicks the coordinator name at the top of the sidebar.
pub fn open_switcher(window: &AppWindow, _size: (u32, u32)) -> Result<(), Finding> {
    click_label(window, "Coordinator: Studio coordinator")
}

pub fn forget_dialog(window: &AppWindow) {
    switcher(window);
    let w = window.global::<SwitcherState>();
    w.invoke_ask_forget(s("remote-0"), s("Garage coordinator"));
    w.set_forget_open(true);
}

/// Click the device's menu button, then activate the named menu item in the popup.
/// Popup coordinates are local to the popup, so a second window click misses the item.
fn device_menu_entry(window: &AppWindow, entry: &str) -> Result<(), Finding> {
    click_label(window, "More actions for Anna's phone")?;
    let action = super::gui_parts::labelled(window, entry)
        .into_iter()
        .find(|item| item.accessible_enabled() == Some(true))
        .ok_or_else(|| Finding::simple("devices", format!("no enabled menu item named {entry}")))?;
    action.invoke_accessible_default_action();
    super::pump(150);
    super::gui_parts::expect(
        super::gui_parts::labelled(window, "Copy fingerprint").is_empty(),
        "the device menu stayed open above its dialog",
    )
}

/// The Rename dialog of the Devices page, opened by its menu entry.
pub fn open_rename(window: &AppWindow, _size: (u32, u32)) -> Result<(), Finding> {
    device_menu_entry(window, "Rename")
}

/// The Remove access question of the Devices page, opened by its menu entry.
pub fn open_remove_access(window: &AppWindow, _size: (u32, u32)) -> Result<(), Finding> {
    device_menu_entry(window, "Remove access")
}

/// The Jobs page with the question about cancelling the running job: the page asks it the way
/// the app does, by naming the job in `cancel-id` and `cancel-name`.
pub fn jobs_cancel_question(window: &AppWindow) {
    pages::jobs(window);
    let jobs = window.global::<JobsState>();
    jobs.set_cancel_id(s("0001"));
    jobs.set_cancel_name(s("Final render"));
}

/// The Jobs page with only the jobs that can be deleted, so the delete button of the first one
/// is in view even in the smallest window.
pub fn jobs_deletable(window: &AppWindow) {
    pages::jobs(window);
    let rows: Vec<_> = pages::jobs_rows()
        .into_iter()
        .filter(|row| row.can_delete)
        .collect();
    let jobs = window.global::<JobsState>();
    jobs.set_count_all(2);
    jobs.set_count_running(0);
    jobs.set_count_queued(0);
    jobs.set_running(model(Vec::new()));
    jobs.set_jobs(model(rows));
}

/// Clicks the delete button of the first job of [`jobs_deletable`].
pub fn open_delete_job(window: &AppWindow, _size: (u32, u32)) -> Result<(), Finding> {
    click_label(window, "Delete job Test")
}

/// Clicks the "More" button of the top bar.
pub fn open_more_menu(window: &AppWindow, _size: (u32, u32)) -> Result<(), Finding> {
    click_label(window, "More")
}
