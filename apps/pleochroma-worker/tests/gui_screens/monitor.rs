//! The screens of monitor-only access to a remote coordinator.

use super::{
    pages::{devices, jobs, library, overview, render_computers},
    s, shell_remote,
};
use pleochroma_worker::{
    control::backend::Capabilities,
    gui::app::{
        AppWindow, DevicesState, JobsState, LibraryState, OverviewState, RenderState, SettingsState,
    },
};
use slint::ComponentHandle;

pub fn monitor_overview(window: &AppWindow) {
    overview(window);
    shell_remote(window, 0);
    window.global::<OverviewState>().set_can_pair(false);
}

pub fn monitor_devices(window: &AppWindow) {
    devices(window);
    shell_remote(window, 1);
    let d = window.global::<DevicesState>();
    d.set_can_rename(false);
    d.set_can_remove(false);
    d.set_can_pair(false);
    d.set_denied_reason(s(Capabilities::monitor().denied_reason()));
}

pub fn monitor_render(window: &AppWindow) {
    render_computers(window);
    shell_remote(window, 2);
    let r = window.global::<RenderState>();
    r.set_can_change(false);
    r.set_can_disconnect(false);
    r.set_can_rename(false);
    r.set_can_remove(false);
    r.set_can_add(false);
    r.set_denied_reason(s(Capabilities::monitor().denied_reason()));
}

pub fn monitor_jobs(window: &AppWindow) {
    jobs(window);
    shell_remote(window, 3);
    let j = window.global::<JobsState>();
    j.set_can_cancel(false);
    j.set_can_delete(false);
    j.set_denied_reason(s(Capabilities::monitor().denied_reason()));
}

pub fn monitor_library(window: &AppWindow) {
    library(window);
    shell_remote(window, 4);
    let l = window.global::<LibraryState>();
    l.set_can_change(false);
    l.set_can_restart(false);
    l.set_denied_reason(s(
        "The library can only be changed on the computer that serves it.",
    ));
}

pub fn monitor_settings(window: &AppWindow) {
    shell_remote(window, 5);
    let t = window.global::<SettingsState>();
    t.set_loaded(true);
    t.set_remote_name(s("Garage coordinator"));
    t.set_remote_display_name(s("Garage coordinator"));
    t.set_remote_allow_pairing(true);
    t.set_remote_discovery(true);
    t.set_remote_can_change(false);
    t.set_remote_can_restart(false);
    t.set_remote_note(s(
        "You have monitor access. Settings can be read but not changed.",
    ));
}
