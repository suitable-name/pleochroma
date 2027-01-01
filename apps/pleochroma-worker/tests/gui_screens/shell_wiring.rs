//! Window checks of the shell's wiring: what one status refresh shows, what a computer that
//! runs no coordinator offers, and the note of the first close to the tray. They run in the
//! `gui_screens` harness (`cargo test -p pleochroma-worker --test gui_screens -- shell_`).

use super::gui_parts::{Check, expect, labelled, window};
use pleochroma_net::{
    admin::status::{DeviceStatus, ShaderCacheState, ShaderCacheStatus},
    messages::PeerRole,
};
use pleochroma_worker::{
    control::backend::{CoordinatorState, CoordinatorStatus},
    gui::{
        app::{
            ActiveBackend, ShaderCardState, ShellState, Theme,
            tray_wire::{CloseEnv, install_close_handler_with},
        },
        local::LocalBackend,
        shader_cache,
        shell::{self, ShellEnv, ShellTracker},
        util::timer,
    },
    platform::tray::TrayReach,
    settings::{self, RunMode},
    test_support::{TempDir, gui::RecordingBackend},
};
use slint::{ComponentHandle, platform::WindowEvent};
use std::{
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};
use uiprobe::prelude::*;

/// Every check of this file, in the order it runs.
pub const CHECKS: [Check; 3] = [
    (
        "shell_shell_refresh_shows_pill_banner_counters_and_card",
        refresh_shows_the_snapshot,
    ),
    (
        "shell_monitor_mode_shows_no_start_and_keeps_tools_and_help",
        monitor_mode_and_high_contrast,
    ),
    (
        "shell_first_close_note_restores_the_banner_and_a_void_hide_never_fires",
        tray_note_restores_and_is_void,
    ),
];

/// What the first close says.
const NOTE: &str =
    "Pleochroma Coordinator is still running in the tray. Choose Quit in the tray menu to stop it.";

/// A settings store of its own for one check; the defaults are loaded again when it drops.
struct Store(TempDir);

impl Store {
    fn new(label: &str) -> Self {
        let dir = TempDir::new(label);
        let _ = settings::init(dir.join("coordinator.toml"));
        Self(dir)
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = settings::init(self.0.join("defaults.toml"));
    }
}

/// A status of "Garage" in `state` with one device online and a fresh shader build under way.
fn status(state: CoordinatorState) -> CoordinatorStatus {
    let mut status = CoordinatorStatus::minimal("Garage", "0", 45, state);
    let mut device = DeviceStatus::new("d", "ab".repeat(32), PeerRole::Viewer);
    device.online = true;
    status.devices.push(device);
    status.shader_cache = ShaderCacheStatus {
        state: ShaderCacheState::Running,
        done: 3,
        total: 40,
        fresh: true,
    };
    status
}

/// One refresh per state through the real shell: pill, counter, banner and shader card follow
/// the snapshot, a page's banner stays, a remote that went down shows its reason and no build,
/// and no tick asks the shown coordinator for another status.
fn refresh_shows_the_snapshot() -> Result<(), Finding> {
    let _store = Store::new("t7a-refresh");
    let window = window(0)?;
    let shown = Arc::new(RecordingBackend::new(CoordinatorState::Running));
    let env = ShellEnv {
        local: LocalBackend::new(),
        backend: ActiveBackend::new(shown.clone()),
    };
    let shell = window.global::<ShellState>();
    let card = window.global::<ShaderCardState>();
    let mut tracker = ShellTracker::default();
    let mut refresh = |state: CoordinatorState| {
        shell::refresh(&window, &env, &status(state), &mut tracker);
        pump(100);
    };

    refresh(CoordinatorState::Error("no free port".to_owned()));
    expect(
        shell.get_banner_text() == "The coordinator could not start: no free port",
        "a failed start has no banner",
    )?;
    expect(
        shell.get_status_text() == "Problem",
        "a failed start does not show in the pill",
    )?;

    refresh(CoordinatorState::Running);
    expect(
        shell.get_banner_text() == "",
        "the shell's banner was not taken down",
    )?;
    expect(
        shell.get_status_text() == shader_cache::PILL_TEXT && card.get_visible(),
        "a running build shows neither in the pill nor in the card",
    )?;
    expect(
        shell.get_devices_badge() == "1",
        "the sidebar does not count the device",
    )?;

    shell.set_banner_text("A page's words".into());
    refresh(CoordinatorState::Stopped);
    expect(
        shell.get_banner_text() == "A page's words",
        "a page's banner was wiped",
    )?;

    shell.set_remote(true);
    refresh(CoordinatorState::Running);
    expect(card.get_visible(), "the remote's build has no card")?;
    refresh(CoordinatorState::Error("Can't reach Garage".to_owned()));
    expect(
        shell.get_banner_text() == "Can't reach Garage",
        "the remote's reason is not the banner",
    )?;
    expect(
        !card.get_visible(),
        "a remote that went down still shows its build",
    )?;
    expect(
        shown.seen().iter().all(|(method, _)| *method != "status"),
        "a tick asked the coordinator for another status",
    )
}

/// A computer set to monitor shows no Start, says so in the pill, offers Run a coordinator here
/// and keeps Tools and Help another coordinator; high contrast follows the announced change of
/// the settings.
fn monitor_mode_and_high_contrast() -> Result<(), Finding> {
    let _store = Store::new("t7a-monitor");
    settings::update(|s| s.run = RunMode::Monitor).map_err(|e| Finding::simple("t7a", e))?;
    let window = window(0)?;
    let env = ShellEnv {
        local: LocalBackend::new(),
        backend: ActiveBackend::new(Arc::new(RecordingBackend::new(CoordinatorState::Stopped))),
    };
    let mut tracker = ShellTracker::default();
    let stopped = CoordinatorStatus::minimal("x", "0", 45, CoordinatorState::Stopped);
    shell::refresh(&window, &env, &stopped, &mut tracker);
    pump(300);

    let shell = window.global::<ShellState>();
    expect(
        shell.get_status_text() == "Monitoring only",
        "the pill does not say what this computer does",
    )?;
    expect(
        labelled(&window, "Start").is_empty()
            && !labelled(&window, "Run a coordinator here").is_empty(),
        "a monitoring computer offers Start",
    )?;
    expect(
        !labelled(&window, "Tools").is_empty()
            && !labelled(&window, "Help another coordinator").is_empty(),
        "Tools or Help another coordinator is gone on a monitoring computer",
    )?;

    let theme = window.global::<Theme>();
    expect(!theme.get_high_contrast(), "high contrast is on by itself")?;
    settings::update(|s| s.general.high_contrast = true).map_err(|e| Finding::simple("t7a", e))?;
    shell::refresh(&window, &env, &stopped, &mut tracker);
    expect(
        theme.get_high_contrast(),
        "the announced change of the settings did not reach the colors",
    )
}

/// The first close shows the note in place of the banner; a second close gives the banner back
/// and hides at once, and the first hide never fires afterwards (mock time).
fn tray_note_restores_and_is_void() -> Result<(), Finding> {
    let window = window(0)?;
    let shell = window.global::<ShellState>();
    let problem = "The coordinator could not start: port in use";
    shell.set_banner_text(problem.into());
    shell.set_banner_tone(2);
    install_close_handler_with(
        &window,
        TrayReach::following(Arc::new(AtomicBool::new(true))),
        CloseEnv {
            close_to_tray: || true,
            noted: false,
            marker: PathBuf::from("t7a-tray-note-marker"),
            write_marker: Arc::new(|_| {}),
        },
    );

    window.window().dispatch_event(WindowEvent::CloseRequested);
    pump(100);
    expect(
        shell.get_banner_text() == NOTE && window.window().is_visible(),
        "the first close does not show the note",
    )?;
    window.window().dispatch_event(WindowEvent::CloseRequested);
    pump(100);
    // The second close paused the status feed, which later checks use.
    timer::resume();
    expect(
        shell.get_banner_text() == problem && shell.get_banner_tone() == 2,
        "the banner the note replaced did not come back",
    )?;
    expect(
        !window.window().is_visible(),
        "the second close does not hide the window",
    )?;

    window
        .show()
        .map_err(|e| Finding::simple("t7a", e.to_string()))?;
    // Well past the note's four seconds.
    pump(6000);
    expect(
        window.window().is_visible(),
        "a hide that was void still hid the window",
    )
}
