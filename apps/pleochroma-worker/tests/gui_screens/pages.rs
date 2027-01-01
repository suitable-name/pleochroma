//! The screens of the pages of a local coordinator.

use super::{masked_link, model, qr_image, s, shell};
use pleochroma_net::messages::PeerRole;
use pleochroma_worker::gui::app::{
    AccessRowData, AppWindow, DeviceRowData, DevicesState, JobRowData, JobsState, LibraryState,
    LogRow, LogState, OvActivityRow, OvLiveRow, OverviewState, RcAllowedRow, RcConnectedRow,
    RenderState, SettingsState, ToolsState, WorkerModeState,
};
use slint::ComponentHandle;

pub fn overview(window: &AppWindow) {
    shell(window, 0);
    let o = window.global::<OverviewState>();
    o.set_loaded(true);
    o.set_hero_title(s("Running · phones on your network can connect"));
    o.set_hero_level(0);
    o.set_hero_sub(s("Ports 7878 · 7879 · 7880 · 7881"));
    o.set_address(s("192.168.178.40"));
    o.set_uptime(s("3 h 12 min"));
    o.set_devices_value(s("2 of 3"));
    o.set_devices_sub(s("Anna's phone, Studio laptop"));
    o.set_computers_value(s("1 + this computer"));
    o.set_computers_sub(s("garage-rig online"));
    o.set_jobs_value(s("1 running"));
    o.set_jobs_sub(s("2 queued"));
    o.set_live_note(s("1 active"));
    o.set_live(model(vec![OvLiveRow {
        owner: s("Anna's phone"),
        label: s("Final render"),
        size: s("3840 × 2160"),
        progress: 0.62,
        percent: s("62 %"),
        route: s("This computer + garage-rig"),
        samples: s("318 of 512 samples"),
        rate: s("4.2 M samples/s"),
        elapsed: s("2 min"),
        determinate: true,
        preparing: false,
    }]));
    o.set_activity(model(vec![
        OvActivityRow {
            when: s("just now"),
            text: s("Anna's phone started a render"),
            tone: 0,
        },
        OvActivityRow {
            when: s("5 min ago"),
            text: s("Studio laptop paired"),
            tone: 1,
        },
        OvActivityRow {
            when: s("1 h ago"),
            text: s("garage-rig lost its connection and came back"),
            tone: 2,
        },
        OvActivityRow {
            when: s("2 h ago"),
            text: s("A render failed: out of memory"),
            tone: 3,
        },
    ]));
    o.set_warnings(model(vec![s(
        "Windows Firewall may block phones. Allow Pleochroma on private networks.",
    )]));
    o.set_can_pair(true);
}

/// Three devices for the Devices page.
fn device_rows() -> Vec<DeviceRowData> {
    vec![
        DeviceRowData {
            name: s("Anna's phone"),
            kind: s("Phone · Android"),
            icon: 0,
            online: true,
            since: s("Connected for 12 min"),
            now: s("Rendering Final render"),
            addr: s("192.168.178.52"),
            fingerprint: s("a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90"),
            fingerprint_short: s("a1b2c3d4"),
        },
        DeviceRowData {
            name: s("Studio laptop"),
            kind: s("Computer · Windows"),
            icon: 1,
            online: true,
            since: s("Connected for 4 h"),
            now: s("Idle"),
            addr: s("192.168.178.61"),
            fingerprint: s("b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90a1"),
            fingerprint_short: s("b2c3d4e5"),
        },
        DeviceRowData {
            name: s("Garage coordinator"),
            kind: s("Remote administration · Admin"),
            icon: 2,
            online: false,
            since: s("Last seen yesterday"),
            now: s("—"),
            addr: s(""),
            fingerprint: s("c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2"),
            fingerprint_short: s("c3d4e5f6"),
        },
    ]
}

pub fn devices(window: &AppWindow) {
    shell(window, 1);
    let d = window.global::<DevicesState>();
    d.set_devices(model(device_rows()));
    d.set_heading(s("3 devices can connect"));
    d.set_online_text(s("2 online now"));
}

/// Two joined render computers and one allowed one.
fn render_rows(window: &AppWindow) {
    let r = window.global::<RenderState>();
    r.set_loaded(true);
    r.set_own_enabled(true);
    r.set_own_mode(0);
    r.set_own_threads(0);
    r.set_own_hardware(s("Radeon 780M · 16 threads"));
    r.set_own_level(0);
    r.set_own_state(s("Idle"));
    r.set_connected(model(vec![RcConnectedRow {
        id: 1,
        name: s("garage-rig"),
        kind: s("Worker · Windows"),
        hardware: s("RTX 4070"),
        hardware_sub: s("24 threads · 2 slots"),
        busy: true,
        state: s("Busy"),
        state_sub: s("1 of 2 slots busy"),
        since: s("Connected for 12 min"),
        rate: s("12.5 samples per second"),
        addr: s("192.168.178.70"),
    }]));
    r.set_allowed(model(vec![RcAllowedRow {
        name: s("attic-box"),
        kind: s("Worker · Linux"),
        added: s("Added 3 days ago"),
        online: false,
        state: s("Offline"),
        state_sub: s("Will join when it starts"),
        seen: s("Last seen 2 h ago"),
        addr: s(""),
        fingerprint: s("ef01a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f"),
        fingerprint_short: s("ef01a2b3c4d5"),
    }]));
    r.set_capacity(s("2 GPUs · 40 threads · up to 7680 × 4320"));
}

pub fn render_computers(window: &AppWindow) {
    shell(window, 2);
    render_rows(window);
}

pub fn render_add_dialog(window: &AppWindow) {
    render_computers(window);
    let r = window.global::<RenderState>();
    r.set_add_open(true);
    r.set_add_phase(1);
    r.set_add_qr(qr_image());
    r.set_add_link_shown(s(&masked_link(PeerRole::Worker, "192.168.178.40")));
    r.set_add_fraction(0.7);
    r.set_add_remaining(s("2:06"));
}

pub fn jobs_rows() -> Vec<JobRowData> {
    vec![
        JobRowData {
            id: s("0001"),
            owner: s("Anna's phone"),
            label: s("Final render"),
            detail: s("Emerald oval"),
            detail_bad: false,
            size: s("4096 × 2304"),
            samples: s("645 / 1024"),
            state: 1,
            state_text: s("Running"),
            progress: 0.63,
            progress_text: s("63%"),
            created: s("12 min ago"),
            finished: s(""),
            route: s("this computer + garage-rig"),
            can_cancel: true,
            can_delete: false,
        },
        JobRowData {
            id: s("0002"),
            owner: s("Studio laptop"),
            label: s("Preview"),
            detail: s("Round brilliant"),
            detail_bad: false,
            size: s("1920 × 1080"),
            samples: s("0 / 256"),
            state: 0,
            state_text: s("Queued"),
            progress: 0.0,
            progress_text: s("waiting"),
            created: s("3 min ago"),
            finished: s(""),
            route: s(""),
            can_cancel: true,
            can_delete: false,
        },
        JobRowData {
            id: s("0003"),
            owner: s("Anna's phone"),
            label: s("Test"),
            detail: s("Out of memory on garage-rig"),
            detail_bad: true,
            size: s("8192 × 4608"),
            samples: s("12 / 512"),
            state: 3,
            state_text: s("Failed"),
            progress: 0.02,
            progress_text: s("2%"),
            created: s("1 h ago"),
            finished: s("Finished 1 h ago"),
            route: s(""),
            can_cancel: false,
            can_delete: true,
        },
        JobRowData {
            id: s("0004"),
            owner: s("Studio laptop"),
            label: s("Hero shot"),
            detail: s("Sapphire cushion"),
            detail_bad: false,
            size: s("3840 × 2160"),
            samples: s("1024 / 1024"),
            state: 2,
            state_text: s("Done"),
            progress: 1.0,
            progress_text: s("100%"),
            created: s("yesterday"),
            finished: s("Finished yesterday"),
            route: s(""),
            can_cancel: false,
            can_delete: true,
        },
    ]
}

pub fn jobs(window: &AppWindow) {
    shell(window, 3);
    let j = window.global::<JobsState>();
    let rows = jobs_rows();
    j.set_running(model(rows.iter().take(1).cloned().collect()));
    j.set_jobs(model(rows));
    j.set_count_all(4);
    j.set_count_running(1);
    j.set_count_queued(1);
    j.set_count_done(1);
    j.set_count_failed(1);
    j.set_storage_text(s(
        "Results are kept 7 days · 4 of 256 jobs · 412 MB of 8.0 GB",
    ));
    j.set_has_folder(true);
}

pub fn library(window: &AppWindow) {
    shell(window, 4);
    let l = window.global::<LibraryState>();
    l.set_loaded(true);
    l.set_has_library(true);
    l.set_path(s("D:\\Gems\\facet_diagrams.sqlite"));
    l.set_designs_text(s("4,812"));
    l.set_read_only(true);
}

pub fn library_rendering_only(window: &AppWindow) {
    shell(window, 4);
    let l = window.global::<LibraryState>();
    l.set_loaded(true);
    l.set_has_library(false);
    l.set_restart_pending(true);
    l.set_pending_text(s("no library"));
}

pub fn log(window: &AppWindow) {
    shell(window, 6);
    let l = window.global::<LogState>();
    l.set_loaded(true);
    let row = |time: &str, level: i32, message: &str| LogRow {
        time: s(time),
        level,
        message: s(message),
    };
    l.set_rows(model(vec![
        row("14:02:11", 2, "Coordinator started on 192.168.178.40:7878"),
        row("14:02:12", 2, "Anna's phone connected"),
        row("14:05:40", 1, "garage-rig answered slowly"),
        row("14:07:03", 0, "A render failed: out of memory"),
    ]));
    l.set_total_lines(1284);
    l.set_count_text(s("showing 4 of 1,284 lines · Info and above"));
    l.set_kept_text(s("Times in UTC · Kept for 14 days · 3.4 MB"));
}

/// Opens the Settings page on `section`.
pub fn settings_at(window: &AppWindow, section: i32) {
    shell(window, 5);
    let t = window.global::<SettingsState>();
    t.set_loaded(true);
    t.set_section(section);
    t.set_name(s("Studio coordinator"));
    t.set_start_at_login(true);
    t.set_keep_awake(true);
    t.set_update_check(true);
    t.set_listen(1);
    t.set_port(s("7878"));
    t.set_port_viewer_enroll(s("7879"));
    t.set_port_worker(s("7880"));
    t.set_port_worker_enroll(s("7881"));
    t.set_max_connections(64);
    t.set_max_per_address(8);
    t.set_discovery(true);
    t.set_net_profile(s("Private network"));
    t.set_net_profile_level(0);
    t.set_net_firewall(s("Pleochroma is allowed"));
    t.set_net_firewall_level(0);
    t.set_net_contact(s("Anna's phone, 5 min ago"));
    t.set_net_contact_level(0);
    t.set_allow_pairing(true);
    t.set_cert_names(s("studio.example.com"));
    t.set_job_memory(2048);
    t.set_whole_seconds(10);
    t.set_whole_megapixels(64);
    t.set_jobs_per_device(4);
    t.set_interactive_workers(2);
    t.set_compression(0);
    t.set_accept_workers(true);
    t.set_cpu_threads(0);
    t.set_retention_days(7);
    t.set_cache_mib(1024);
    t.set_data_folder(s(
        "C:\\Users\\Studio\\AppData\\Roaming\\Pleochroma Coordinator",
    ));
    t.set_jobs_folder(s(
        "C:\\Users\\Studio\\AppData\\Roaming\\Pleochroma Coordinator\\jobs",
    ));
    t.set_cache_folder(s(
        "C:\\Users\\Studio\\AppData\\Roaming\\Pleochroma Coordinator\\cache",
    ));
    t.set_log_folder(s(
        "C:\\Users\\Studio\\AppData\\Roaming\\Pleochroma Coordinator\\logs",
    ));
}

pub fn settings_security(window: &AppWindow) {
    settings_at(window, 2);
    let t = window.global::<SettingsState>();
    t.set_remote_admin(true);
    t.set_remote_admin_active(true);
    t.set_access_rows(model(vec![
        AccessRowData {
            name: s("Laptop 2"),
            access: s("Full administration"),
            seen: s("Today 09:12"),
            online: true,
            admin: true,
            fingerprint: s("d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3"),
        },
        AccessRowData {
            name: s("Office monitor"),
            access: s("Monitor only"),
            seen: s("Never"),
            online: false,
            admin: false,
            fingerprint: s("e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4"),
        },
    ]));
}

/// The Settings page on its last section with its dialog number `dialog` open.
pub fn settings_dialog(window: &AppWindow, dialog: i32) {
    settings_at(window, 5);
    window.global::<SettingsState>().set_dialog(dialog);
}

pub fn settings_code_dialog(window: &AppWindow) {
    settings_security(window);
    let t = window.global::<SettingsState>();
    t.set_code_for(s("Laptop 2"));
    t.set_code_access(s("Full administration"));
    t.set_code_link_shown(s(&masked_link(PeerRole::Admin, "192.168.178.40")));
    t.set_code_remaining(s("2:41"));
    t.set_dialog(4);
}

pub fn help_another(window: &AppWindow) {
    shell(window, 7);
    let w = window.global::<WorkerModeState>();
    w.set_loaded(true);
    w.set_link_state(1);
    w.set_link_message(s("link valid"));
    w.set_link_coordinator(s("Garage coordinator · 192.168.178.40:7880"));
    w.set_saved_text(s("Garage coordinator · 192.168.178.40:7880"));
    w.set_hardware(s("Radeon 780M · 16 threads"));
    w.set_cert_folder(s(
        "C:\\Users\\Studio\\AppData\\Roaming\\Pleochroma Coordinator\\worker",
    ));
}

pub fn tools(window: &AppWindow) {
    shell(window, 8);
    let t = window.global::<ToolsState>();
    t.set_loaded(true);
    t.set_scene_path(s("C:\\Scenes\\ring.json"));
    t.set_out_path(s("C:\\Scenes\\ring.png"));
    t.set_command(s(
        "pleochroma-worker --headless serve --listen 0.0.0.0 --port 7878 --library D:\\Gems\\facet_diagrams.sqlite",
    ));
}
