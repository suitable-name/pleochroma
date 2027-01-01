//! Window checks of behaviour the other checks did not pin: work that leaves the UI thread, a
//! coordinator switch with the Add dialog open, the headless command, a window closed to the
//! tray, the stored name of a paired device and the states of the Library page. They wire the
//! real pages to fake coordinators and assert properties, threads and calls, never pixels.

use crate::{
    click_label,
    dialogs::wizard_at,
    gui_parts::{Check, expect, labelled, until, window},
};
use pleochroma_worker::{
    blocks::lock::lock,
    control::backend::{
        AccessRole, Capabilities, CoordinatorBackend, CoordinatorEvent, CoordinatorState,
        CoordinatorStatus, PeerRole, TokenId,
    },
    gui::{
        app::{
            ActiveBackend, AppWindow, LibraryState, PairState, RenderState, SettingsState,
            SwitcherState, ToolsState, WizardState,
            tray_wire::{CloseEnv, install_close_handler_with},
        },
        local::LocalBackend,
        pages::{
            self, library, pair, render, settings as settings_page, tools,
            wizard::{apply_folder_pick, apply_library_pick},
        },
        switcher::{self, SavedSource, Sources},
        util::timer,
    },
    platform::tray::TrayReach,
    settings::{
        self,
        remotes::{RemoteEntry, RemoteId},
    },
    test_support::{
        TempDir,
        gui::{FakeBackend, RecordingBackend},
    },
};
use slint::{ComponentHandle, platform::WindowEvent};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, ThreadId},
    time::Duration,
};
use uiprobe::prelude::*;

/// Every check of this file, in the order it runs.
pub const CHECKS: [Check; 12] = [
    (
        "switch_a_monitor_window_cannot_change_the_library_by_its_callbacks",
        library_callbacks_refuse_without_the_right,
    ),
    (
        "switch_an_expired_add_code_is_cancelled_on_its_issuer",
        expired_add_code_is_cancelled_on_its_issuer,
    ),
    (
        "switch_settings_writes_run_off_the_ui_thread",
        settings_write_is_off_the_ui_thread,
    ),
    (
        "switch_wizard_file_probes_run_off_the_ui_thread",
        wizard_probes_are_off_the_ui_thread,
    ),
    (
        "switch_the_render_file_check_runs_off_the_ui_thread",
        render_check_is_off_the_ui_thread,
    ),
    (
        "switch_a_coordinator_switch_closes_the_add_dialog_and_cancels_on_the_issuer",
        switch_closes_the_add_dialog,
    ),
    (
        "switch_the_saved_coordinators_file_is_read_off_the_ui_thread",
        remotes_file_is_read_off_the_ui_thread,
    ),
    (
        "switch_the_headless_command_is_rebuilt_only_after_a_settings_change",
        command_follows_the_settings_only,
    ),
    (
        "switch_a_window_closed_to_the_tray_stops_the_status_feed",
        closing_to_the_tray_pauses_the_feed,
    ),
    (
        "switch_the_paired_screen_shows_the_name_the_coordinator_stored",
        paired_screen_shows_the_stored_name,
    ),
    (
        "switch_the_library_page_tells_not_running_from_no_library_and_shows_the_open_problem",
        library_page_states,
    ),
    (
        "switch_back_and_next_clear_the_problem_of_a_picked_path",
        step_change_clears_the_pick_error,
    ),
];

fn finding(what: &str) -> Finding {
    Finding::simple("pages", what.to_owned())
}

/// A settings store in a temp folder; drops back to defaults.
struct Fixture {
    dir: TempDir,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let dir = TempDir::new(label);
        let _ = settings::init(dir.join("coordinator.toml"));
        Self { dir }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = settings::init(self.dir.join("defaults.toml"));
    }
}

fn settings_write_is_off_the_ui_thread() -> Result<(), Finding> {
    let backend = Arc::new(RecordingBackend::new(CoordinatorState::Running));
    let active = ActiveBackend::new(Arc::clone(&backend) as Arc<dyn CoordinatorBackend>);
    let window = window(5)?;
    settings_page::wire(&window, &active);
    backend.fake().refuse_with(Some("Refused."));
    let state = window.global::<SettingsState>();
    state.invoke_set_bool("allow_pairing".into(), false);
    let writers = || -> Vec<ThreadId> {
        backend
            .seen()
            .into_iter()
            .filter(|(method, _)| *method == "apply_settings")
            .map(|(_, thread)| thread)
            .collect()
    };
    until("the refusal is reported back", || {
        state.get_error().as_str() == "Refused."
    })?;
    expect(
        state.get_error().as_str() == "Refused.",
        "the outcome of the write was not reported back",
    )?;
    expect(
        !writers().is_empty() && writers().iter().all(|id| *id != thread::current().id()),
        "a setting was written on the UI thread",
    )
}

fn wizard_probes_are_off_the_ui_thread() -> Result<(), Finding> {
    let dir = TempDir::new("t7b-wizard-probes");
    let window = window(0)?;
    let state = window.global::<WizardState>();
    apply_folder_pick(&window, dir.path());
    expect(
        state.get_pick_error().is_empty(),
        "the folder was looked at before the pick handler returned",
    )?;
    until("the folder's problem arrives", || {
        !state.get_pick_error().is_empty()
    })?;
    state.set_pick_error("".into());
    apply_library_pick(&window, &dir.join("missing.sqlite"));
    expect(
        state.get_pick_error().is_empty(),
        "the library file was opened before the pick handler returned",
    )?;
    until("the library's problem arrives", || {
        !state.get_pick_error().is_empty()
    })?;
    expect(
        state.get_library_path().is_empty(),
        "a missing library file was taken",
    )
}

fn render_check_is_off_the_ui_thread() -> Result<(), Finding> {
    let dir = TempDir::new("t7b-render-check");
    let active = ActiveBackend::new(Arc::new(FakeBackend::new(CoordinatorState::Running)));
    let window = window(8)?;
    tools::wire(&window, &active);
    let state = window.global::<ToolsState>();
    state.set_scene_path(
        dir.join("missing.json")
            .to_string_lossy()
            .into_owned()
            .into(),
    );
    state.set_out_path(dir.join("out.png").to_string_lossy().into_owned().into());
    state.invoke_start_render();
    expect(
        state.get_error().is_empty(),
        "the files were looked at before the Render handler returned",
    )?;
    until("the missing scene is reported", || {
        state.get_error().as_str() == "The scene file cannot be found. Choose it again."
    })
}

/// A saved coordinator told apart by its id alone.
fn entry(id: &str) -> RemoteEntry {
    RemoteEntry {
        id: RemoteId(id.to_owned()),
        name: "Garage".to_owned(),
        addresses: vec!["10.0.0.1:7878".to_owned()],
        role: AccessRole::Admin,
        ca_fingerprint: "ab".repeat(32),
        last_seen: None,
    }
}

/// Wires the switcher of `window` over `saved`, opening `opened` for every saved coordinator.
fn wire_switcher(
    window: &AppWindow,
    active: &ActiveBackend,
    saved: SavedSource,
    opened: Arc<FakeBackend>,
) {
    let sources = Sources {
        saved,
        open: Box::new(move |_| Arc::clone(&opened) as Arc<dyn CoordinatorBackend>),
        deliver: Box::new(|weak, apply| {
            let _ = weak.upgrade_in_event_loop(move |window| apply(Some(&window)));
        }),
    };
    // The window's callbacks keep the switcher alive.
    let _ = switcher::wire_with(window, active, &LocalBackend::new(), sources);
}

fn cancels(backend: &FakeBackend) -> usize {
    backend
        .calls()
        .iter()
        .filter(|call| call.starts_with("cancel_token:"))
        .count()
}

fn switch_closes_the_add_dialog() -> Result<(), Finding> {
    let issuer = Arc::new(FakeBackend::new(CoordinatorState::Running));
    issuer.set_code_lifetime(180);
    let other = Arc::new(FakeBackend::new(CoordinatorState::Running));
    let active = ActiveBackend::new(Arc::clone(&issuer) as Arc<dyn CoordinatorBackend>);
    let window = window(2)?;
    let saved: SavedSource = Box::new(|| vec![entry("a")]);
    wire_switcher(&window, &active, saved, Arc::clone(&other));
    render::wire(&window, &active);
    let state = window.global::<RenderState>();
    state.invoke_add_requested();
    until("the Add dialog waits for the computer", || {
        state.get_add_phase() == 1
    })?;
    pump(300);
    expect(cancels(&issuer) == 0, "the code was cancelled too early")?;
    window.global::<SwitcherState>().invoke_picked("a".into());
    until("the switch closes the Add dialog", || !state.get_add_open())?;
    until("the code is cancelled", || cancels(&issuer) == 1)?;
    expect(!state.get_add_open(), "the switch left the Add dialog open")?;
    expect(cancels(&issuer) == 1, "the code was not cancelled once")?;
    expect(
        cancels(&other) == 0,
        "the code was cancelled on the coordinator that did not make it",
    )
}

fn expired_add_code_is_cancelled_on_its_issuer() -> Result<(), Finding> {
    let issuer = Arc::new(FakeBackend::new(CoordinatorState::Running));
    // Long enough to be seen waiting, short enough to run out within the check's deadline.
    issuer.set_code_lifetime(5);
    let other = Arc::new(FakeBackend::new(CoordinatorState::Running));
    let active = ActiveBackend::new(Arc::clone(&issuer) as Arc<dyn CoordinatorBackend>);
    let window = window(2)?;
    render::wire(&window, &active);
    pages::wire_page_source(&window);
    timer::start_feed(Duration::from_millis(200), &active);
    let state = window.global::<RenderState>();
    state.invoke_add_requested();
    until("the Add dialog waits for the computer", || {
        state.get_add_phase() == 1
    })?;
    active.set(Arc::clone(&other) as Arc<dyn CoordinatorBackend>);
    until("the code runs out", || state.get_add_phase() == 3)?;
    until("the run-out code is cancelled", || cancels(&issuer) == 1)?;
    expect(cancels(&issuer) == 1, "the run-out code was not cancelled")?;
    expect(
        cancels(&other) == 0,
        "the run-out code was cancelled on the coordinator that did not make it",
    )
}

fn remotes_file_is_read_off_the_ui_thread() -> Result<(), Finding> {
    let readers: Arc<Mutex<Vec<ThreadId>>> = Arc::default();
    let noted = Arc::clone(&readers);
    let saved: SavedSource = Box::new(move || {
        lock(&noted).push(thread::current().id());
        vec![entry("a")]
    });
    let other = Arc::new(FakeBackend::new(CoordinatorState::Running));
    let active = ActiveBackend::new(Arc::new(FakeBackend::new(CoordinatorState::Running)));
    let window = window(0)?;
    wire_switcher(&window, &active, saved, other);
    let state = window.global::<SwitcherState>();
    state.invoke_opened();
    state.invoke_picked("a".into());
    until("the saved list is read", || lock(&readers).len() >= 3)?;
    expect(
        lock(&readers)
            .iter()
            .all(|id| *id != thread::current().id()),
        "the saved coordinators were read on the UI thread",
    )
}

fn command_follows_the_settings_only() -> Result<(), Finding> {
    let _fixture = Fixture::new("t7b-command");
    let active = ActiveBackend::new(Arc::new(FakeBackend::new(CoordinatorState::Running)));
    let window = window(8)?;
    tools::wire(&window, &active);
    pages::wire_page_source(&window);
    timer::start_feed(Duration::from_millis(100), &active);
    let state = window.global::<ToolsState>();
    state.set_command("sentinel".into());
    pump(900);
    expect(
        state.get_command().as_str() == "sentinel",
        "the command was built again although no setting changed",
    )?;
    settings::update(|s| s.name = "Another name".into()).map_err(|e| finding(&e))?;
    until("the command follows the changed settings", || {
        state.get_command().as_str() != "sentinel"
    })?;
    expect(
        state.get_command().as_str() != "sentinel",
        "the changed settings did not rebuild the command",
    )
}

fn closing_to_the_tray_pauses_the_feed() -> Result<(), Finding> {
    let window = window(0)?;
    let env = CloseEnv {
        close_to_tray: || true,
        noted: true,
        marker: PathBuf::from("tray-note-marker-under-test"),
        write_marker: Arc::new(|_| {}),
    };
    install_close_handler_with(
        &window,
        TrayReach::following(Arc::new(AtomicBool::new(true))),
        env,
    );
    timer::resume();
    expect(!timer::is_paused(), "the feed was paused before the close")?;
    window.window().dispatch_event(WindowEvent::CloseRequested);
    let paused = timer::is_paused();
    timer::resume();
    expect(
        paused,
        "a window hidden to the tray kept the status feed running",
    )
}

fn paired_screen_shows_the_stored_name() -> Result<(), Finding> {
    let backend = Arc::new(FakeBackend::new(CoordinatorState::Running));
    backend.set_code_lifetime(180);
    // The coordinator numbers the name it is asked for, so the stored name differs from it.
    backend.number_issued_names(Some(2));
    backend.set_status(CoordinatorStatus::minimal(
        "Garage",
        "0",
        45,
        CoordinatorState::Running,
    ));
    let active = ActiveBackend::new(Arc::clone(&backend) as Arc<dyn CoordinatorBackend>);
    let window = window(0)?;
    pair::wire(&window, &active);
    let state = window.global::<PairState>();
    state.invoke_open_requested(0);
    until("the pairing dialog waits for the phone", || {
        state.get_phase() == 1
    })?;
    backend.push_event(&CoordinatorEvent::TokenClaimed {
        id: Some(TokenId(1)),
        role: PeerRole::Viewer,
        fingerprint: "cd".repeat(32),
        peer: "10.0.0.2:5000"
            .parse()
            .map_err(|_| finding("a bad peer address"))?,
    });
    until("the paired screen shows", || state.get_phase() == 2)?;
    expect(
        state.get_device_name().as_str() == "Phone 1 2",
        "the paired screen shows another name than the coordinator stored",
    )
}

/// The Library page wired over a coordinator in `state` whose status `edit` changed.
fn library_page(
    state: CoordinatorState,
    edit: impl FnOnce(&mut CoordinatorStatus),
) -> Result<AppWindow, Finding> {
    let backend = Arc::new(FakeBackend::new(state.clone()));
    let mut status = CoordinatorStatus::minimal("Garage", "0", 45, state);
    edit(&mut status);
    backend.set_status(status);
    let active = ActiveBackend::new(backend);
    let window = window(4)?;
    library::wire(&window, &active);
    pump(300);
    Ok(window)
}

const NOT_RUNNING: &str = "The coordinator is not running, so it cannot say which library it uses. \
                           The library shows here when it runs.";
const NO_LIBRARY: &str = "This coordinator has no design library. Rendering still works.";

fn library_page_states() -> Result<(), Finding> {
    let stopped = library_page(CoordinatorState::Stopped, |_| {})?;
    expect(
        !stopped.global::<LibraryState>().get_running()
            && !labelled(&stopped, NOT_RUNNING).is_empty(),
        "a stopped coordinator does not say that it is not running",
    )?;
    expect(
        labelled(&stopped, NO_LIBRARY).is_empty(),
        "a stopped coordinator is shown as one without a library",
    )?;
    let running = library_page(CoordinatorState::Running, |status| {
        status.library.problem = Some("the file is locked".to_owned());
    })?;
    expect(
        !labelled(
            &running,
            "The configured library could not be opened: the file is locked",
        )
        .is_empty(),
        "the page does not show why the library did not open",
    )?;
    expect(
        labelled(&running, NOT_RUNNING).is_empty(),
        "a running coordinator is shown as not running",
    )
}

fn library_callbacks_refuse_without_the_right() -> Result<(), Finding> {
    let backend = Arc::new(FakeBackend::with_capabilities(
        CoordinatorState::Running,
        Capabilities::monitor(),
    ));
    let saved = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&saved);
    let active = ActiveBackend::new(backend);
    let window = window(4)?;
    library::wire_with(
        &window,
        &active,
        Arc::new(move |_| {
            seen.store(true, Ordering::SeqCst);
            Ok(())
        }),
    );
    let state = window.global::<LibraryState>();
    state.invoke_clear_library();
    pump(300);
    expect(
        !state.get_error().is_empty() && !saved.load(Ordering::SeqCst),
        "Rendering only was saved although the coordinator does not allow it",
    )?;
    state.set_error("".into());
    state.invoke_choose_library();
    expect(
        !state.get_error().is_empty(),
        "Choose a library did not refuse the change",
    )
}

fn step_change_clears_the_pick_error() -> Result<(), Finding> {
    let window = window(0)?;
    wizard_at(&window, 2, 0);
    pump(300);
    let state = window.global::<WizardState>();
    for button in ["Next", "Back"] {
        state.set_pick_error("The picked folder is not usable.".into());
        let before = state.get_step();
        click_label(&window, button)?;
        pump(300);
        expect(
            state.get_step() != before,
            "the button did not change the step",
        )?;
        expect(
            state.get_pick_error().is_empty(),
            "a step change left the problem of the picked path",
        )?;
    }
    state.set_pick_error("The picked folder is not usable.".into());
    state.invoke_select_library(1);
    expect(
        state.get_pick_error().is_empty(),
        "another library choice left the problem of the picked path",
    )
}
