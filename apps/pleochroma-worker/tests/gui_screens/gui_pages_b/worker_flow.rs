//! Window checks of the order of things on the Help another coordinator page and of the pickers
//! that must not change a field under a running job: Run a coordinator here again, Connect, Stop,
//! the certificate folder, a restore under a running coordinator, the Tools pickers. They wire
//! the real pages and drive the real handlers; a join they control stands in for the real one
//! (`worker_mode::use_starter`), and a settings store in a temp folder takes the saves. They run in
//! the `gui_screens` harness (`cargo test -p pleochroma-worker --test gui_screens -- pagesb_flow_`).

use super::{running, start_feed};
use crate::gui_parts::{Check, expect, labelled, until, window};
use pleochroma_worker::{
    cli::JoinArgs,
    control::backend::{CoordinatorState, CoordinatorStatus},
    gui::{
        app::{
            ActiveBackend, AppWindow, SettingsState, ShellState, Theme, ToolsState, WorkerModeState,
        },
        pages::{
            settings_backup, tools,
            worker_mode::{self, JoinStarter, RunningJoin},
        },
    },
    join::{JoinPhase, JoinStatus, SlotPhase},
    settings::{self, CoordinatorSettings, RunMode},
    test_support::{TempDir, gui::FakeBackend},
};
use slint::ComponentHandle;
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};
use uiprobe::prelude::*;

/// Every check of this file, in the order it runs.
pub const CHECKS: [Check; 9] = [
    (
        "pagesb_flow_run_a_coordinator_again_presses_start_only_after_the_setting_is_saved",
        run_here_waits_for_the_save,
    ),
    (
        "pagesb_flow_run_a_coordinator_again_with_a_refused_save_starts_nothing",
        run_here_refused_save,
    ),
    (
        "pagesb_flow_connect_stops_the_coordinator_before_the_join_starts",
        connect_stops_first,
    ),
    (
        "pagesb_flow_connect_with_a_refused_save_starts_no_join",
        connect_refused_save,
    ),
    (
        "pagesb_flow_stop_keeps_the_join_until_it_ended_and_then_starts_the_coordinator",
        stop_waits_for_the_join,
    ),
    (
        "pagesb_flow_a_certificate_folder_is_refused_while_a_join_runs",
        folder_refused_under_a_join,
    ),
    (
        "pagesb_flow_a_tools_picker_answer_is_refused_while_a_render_runs",
        tools_picker_refused_while_rendering,
    ),
    (
        "pagesb_flow_a_restore_stops_swaps_reloads_and_starts_the_coordinator_again",
        restore_order,
    ),
    (
        "pagesb_flow_a_restore_of_a_stopped_coordinator_does_not_press_the_shell",
        restore_of_a_stopped_coordinator,
    ),
];

/// What the page says when the certificate folder cannot change.
const FOLDER_REFUSAL: &str = "Stop the connection first, then choose another certificate folder.";

/// A settings store in a temp folder, and the real joins, for one check. It puts both back when
/// it drops: the store to defaults, the page to real joins.
struct Fixture {
    dir: TempDir,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let dir = TempDir::new(label);
        let _ = settings::init(dir.join("coordinator.toml"));
        Self { dir }
    }

    /// Makes the next save fail: the settings file is a folder.
    fn refuse_saves(&self) -> Result<(), Finding> {
        let file = self.dir.join("coordinator.toml");
        let _ = std::fs::remove_file(&file);
        std::fs::create_dir(&file).map_err(|e| Finding::simple("pages", e.to_string()))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        worker_mode::use_real_joins();
        let _ = settings::init(self.dir.join("defaults.toml"));
    }
}

/// Changes the saved settings from the check itself.
fn save(change: impl FnOnce(&mut CoordinatorSettings)) -> Result<(), Finding> {
    settings::update(change).map_err(|e| Finding::simple("pages", e))
}

/// The Help another coordinator page of a fresh window, with a stopped coordinator.
fn wired() -> Result<AppWindow, Finding> {
    let window = window(7)?;
    let active = ActiveBackend::new(running(|_| {}));
    worker_mode::wire(&window, &active);
    start_feed(&window, &active);
    let shell = window.global::<ShellState>();
    shell.set_running(false);
    shell.set_busy(false);
    Ok(window)
}

/// The events of a check, in the order they happened.
type Events = Rc<RefCell<Vec<String>>>;

/// How many times `event` happened.
fn count(events: &Events, event: &str) -> usize {
    events.borrow().iter().filter(|e| *e == event).count()
}

/// The shell's Start/Stop button records "press" with the answer to "does this computer run a
/// coordinator by the saved setting" at that moment.
fn record_presses(window: &AppWindow, events: &Events) {
    let events = Rc::clone(events);
    window.global::<ShellState>().on_stop_start(move || {
        let runs_here = settings::current().runs_here();
        events
            .borrow_mut()
            .push(format!("press runs_here={runs_here}"));
    });
}

/// A join that ends when the check says so.
struct FakeJoin {
    finished: Rc<Cell<bool>>,
    stops: Rc<Cell<u32>>,
}

impl RunningJoin for FakeJoin {
    fn status(&self) -> JoinStatus {
        JoinStatus {
            phase: JoinPhase::Joined,
            error: String::new(),
            slots: vec![SlotPhase::Idle],
            joined_address: String::new(),
            joined_for: None,
            adapter: String::new(),
        }
    }

    fn stop(&self) {
        self.stops.set(self.stops.get() + 1);
    }

    fn is_finished(&self) -> bool {
        self.finished.get()
    }
}

/// Puts a starter in place that notes "join" in `events` and hands out a [`FakeJoin`].
fn install_joins(events: &Events, finished: &Rc<Cell<bool>>, stops: &Rc<Cell<u32>>) {
    let starter: JoinStarter = Box::new({
        let (events, finished, stops) = (Rc::clone(events), Rc::clone(finished), Rc::clone(stops));
        move |_args: &JoinArgs| -> Box<dyn RunningJoin> {
            events.borrow_mut().push("join".to_owned());
            Box::new(FakeJoin {
                finished: Rc::clone(&finished),
                stops: Rc::clone(&stops),
            })
        }
    });
    worker_mode::use_starter(starter);
}

/// "Run a coordinator on this computer again" presses the shell's Start only after the
/// setting is saved as `here`. The shell's Start does nothing while the saved setting is
/// `worker`, so a press before the save is a press that starts nothing. Every press must see
/// `here`, and there is exactly one.
fn run_here_waits_for_the_save() -> Result<(), Finding> {
    let _fixture = Fixture::new("pagesb-flow-run-here");
    save(|s| s.run = RunMode::Worker)?;
    let window = wired()?;
    let events: Events = Rc::default();
    record_presses(&window, &events);
    window.global::<WorkerModeState>().invoke_run_here();
    until("the shell's Start is pressed", || {
        count(&events, "press runs_here=true") >= 1
    })?;
    pump(600);
    expect(
        *events.borrow() == ["press runs_here=true"],
        "the shell's Start was pressed before the setting was saved, or not exactly once",
    )?;
    expect(
        settings::current().run == RunMode::Here,
        "the setting did not go back to here",
    )
}

/// A refused save shows the problem and presses nothing; the setting stays `worker`.
fn run_here_refused_save() -> Result<(), Finding> {
    let fixture = Fixture::new("pagesb-flow-run-here-refused");
    save(|s| s.run = RunMode::Worker)?;
    fixture.refuse_saves()?;
    let window = wired()?;
    let events: Events = Rc::default();
    record_presses(&window, &events);
    let state = window.global::<WorkerModeState>();
    state.invoke_run_here();
    until("the page shows why nothing started", || {
        !state.get_page_error().is_empty()
    })?;
    pump(700);
    expect(
        events.borrow().is_empty(),
        "the shell's Start was pressed although the setting was not saved",
    )?;
    expect(
        settings::current().run == RunMode::Worker,
        "the setting changed although the save was refused",
    )
}

/// Connect saves the setting, then stops the coordinator of this computer with one press
/// of the shell's Stop, and the join starts only once the coordinator has stopped.
fn connect_stops_first() -> Result<(), Finding> {
    let _fixture = Fixture::new("pagesb-flow-connect");
    let window = wired()?;
    let events: Events = Rc::default();
    let (finished, stops) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(0)));
    install_joins(&events, &finished, &stops);
    record_presses(&window, &events);
    let shell = window.global::<ShellState>();
    shell.set_running(true);
    let sentence = "The link works once. Connecting stops the coordinator on this computer; Stop starts it again.";
    expect(
        !labelled(&window, sentence).is_empty(),
        "the page does not say that Connect stops the coordinator",
    )?;
    worker_mode::show_join_check_passed();
    until("the shell's Stop is pressed", || {
        count(&events, "press runs_here=false") >= 1
    })?;
    pump(700);
    expect(
        count(&events, "join") == 0,
        "the join started while the coordinator of this computer still ran",
    )?;
    shell.set_running(false);
    until("the join starts after the coordinator stopped", || {
        count(&events, "join") >= 1
    })?;
    pump(700);
    expect(
        *events.borrow() == ["press runs_here=false", "join"],
        "Connect did not press Stop once, saved first, and start the join after the stop",
    )
}

/// A save that is refused starts no join and presses nothing; the page shows why and is
/// free again.
fn connect_refused_save() -> Result<(), Finding> {
    let fixture = Fixture::new("pagesb-flow-connect-refused");
    fixture.refuse_saves()?;
    let window = wired()?;
    let events: Events = Rc::default();
    install_joins(&events, &Rc::new(Cell::new(false)), &Rc::new(Cell::new(0)));
    record_presses(&window, &events);
    window.global::<ShellState>().set_running(true);
    let state = window.global::<WorkerModeState>();
    worker_mode::show_join_check_passed();
    until("the page shows why nothing started", || {
        !state.get_page_error().is_empty()
    })?;
    pump(700);
    expect(
        events.borrow().is_empty(),
        "a join started or the coordinator was stopped although the setting was not saved",
    )?;
    expect(!state.get_busy(), "the page stayed busy after the refusal")
}

/// After Stop the page keeps the join until it has ended and says "Stopping…",
/// is busy and refuses a new start; once the join ended the setting is saved as `here`, and only
/// then the shell's Start is pressed, once.
fn stop_waits_for_the_join() -> Result<(), Finding> {
    let _fixture = Fixture::new("pagesb-flow-stop");
    let window = wired()?;
    let events: Events = Rc::default();
    let (finished, stops) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(0)));
    install_joins(&events, &finished, &stops);
    record_presses(&window, &events);
    worker_mode::show_join_check_passed();
    until("the join starts", || count(&events, "join") == 1)?;
    let state = window.global::<WorkerModeState>();
    state.invoke_stop();
    expect(stops.get() == 1, "Stop did not ask the join to end")?;
    expect(
        state.get_busy() && state.get_status_text() == "Stopping\u{2026}",
        "the page does not say that the join is stopping",
    )?;
    state.invoke_start_saved();
    state.invoke_retry();
    state.invoke_connect();
    pump(800);
    expect(
        count(&events, "join") == 1,
        "a second join started beside the one that is stopping",
    )?;
    expect(
        !events.borrow().iter().any(|e| e.starts_with("press")),
        "the coordinator started before the join ended",
    )?;
    finished.set(true);
    until("the coordinator starts after the join ended", || {
        count(&events, "press runs_here=true") >= 1
    })?;
    pump(700);
    expect(
        count(&events, "press runs_here=true") == 1 && !state.get_busy(),
        "the page is not free after the stop, or Start was pressed more than once",
    )?;
    // The page let go of the join: Start now looks for a saved coordinator (there is none).
    state.invoke_start_saved();
    until("the page asks for a saved coordinator", || {
        state
            .get_page_error()
            .contains("No coordinator is saved yet")
    })
}

/// A certificate folder chosen while a join runs is refused with words and not saved.
fn folder_refused_under_a_join() -> Result<(), Finding> {
    let _fixture = Fixture::new("pagesb-flow-folder");
    let window = wired()?;
    let events: Events = Rc::default();
    install_joins(&events, &Rc::new(Cell::new(false)), &Rc::new(Cell::new(0)));
    worker_mode::show_join_check_passed();
    until("the join starts", || count(&events, "join") == 1)?;
    let before = settings::current().worker_cert_dir;
    worker_mode::show_folder_chosen(PathBuf::from("another-certificate-folder"));
    let state = window.global::<WorkerModeState>();
    expect(
        state.get_page_error() == FOLDER_REFUSAL,
        "the page does not say why the folder cannot change",
    )?;
    pump(700);
    expect(
        state.get_page_error() == FOLDER_REFUSAL && state.get_error().is_empty(),
        "a tick of the running connection erased or moved the page's own problem",
    )?;
    expect(
        settings::current().worker_cert_dir == before,
        "the certificate folder was saved under a running join",
    )
}

/// A file chosen in a Tools dialog while a render runs is refused and changes no field;
/// with no render it is taken over.
fn tools_picker_refused_while_rendering() -> Result<(), Finding> {
    let window = window(8)?;
    let active = ActiveBackend::new(running(|_| {}));
    tools::wire(&window, &active);
    let state = window.global::<ToolsState>();
    state.set_rendering(true);
    state.set_scene_path("kept-scene.json".into());
    state.set_out_path("kept-picture.png".into());
    tools::scene_picked(&window, Path::new("other-scene.json"));
    expect(
        state.get_scene_path() == "kept-scene.json"
            && state.get_error().contains("A render is running"),
        "a scene chosen during a render changed the scene or was not refused",
    )?;
    state.set_error("".into());
    tools::out_picked(&window, Path::new("other-picture.png"));
    expect(
        state.get_out_path() == "kept-picture.png"
            && state.get_error().contains("A render is running"),
        "a picture path chosen during a render changed the field or was not refused",
    )?;
    state.set_rendering(false);
    tools::out_picked(&window, Path::new("other-picture.png"));
    expect(
        state.get_out_path().ends_with("other-picture.png"),
        "a picture path chosen with no render was not taken over",
    )
}

/// The key file of the restore checks.
const KEY_FILE: &str = "pki/ca.key";

/// Writes the files of a certificate folder in `dir` (a certificate and a key with `key`).
fn write_pki(dir: &TempDir, key: &str) -> Result<(), Finding> {
    let io = |e: std::io::Error| Finding::simple("pages", e.to_string());
    std::fs::create_dir_all(dir.join("pki")).map_err(io)?;
    std::fs::write(dir.join("pki/ca.pem"), "CA CERT").map_err(io)?;
    std::fs::write(dir.join(KEY_FILE), key).map_err(io)
}

/// A backup of the store of `fixture` (slots 5, high contrast, the key "BACKED UP KEY"), taken and
/// then changed again (slots 2, no high contrast, the key "NEWER KEY"). Returns its file.
fn backup_then_change(fixture: &Fixture) -> Result<PathBuf, Finding> {
    write_pki(&fixture.dir, "BACKED UP KEY")?;
    save(|s| {
        // Reinitializing the shared store keeps its previous default data folder.
        // Export and restore must both use this check's certificate directory.
        s.data_folder = Some(fixture.dir.path().to_path_buf());
        s.worker_slots = 5;
        s.general.high_contrast = true;
    })?;
    let file = fixture.dir.join("check.pleobackup");
    settings::backup::export_backup(&file, "a password of enough characters")
        .map_err(|e| Finding::simple("pages", e))?;
    write_pki(&fixture.dir, "NEWER KEY")?;
    save(|s| {
        s.worker_slots = 2;
        s.general.high_contrast = false;
    })?;
    Ok(file)
}

/// The shell's Start/Stop button of a restore check records what it saw at each press (the
/// saved slots and the key file), and a press while `stop_it` is set makes the fake coordinator
/// report that it stopped.
fn record_restore_presses(
    window: &AppWindow,
    backend: &Arc<FakeBackend>,
    dir: &Rc<PathBuf>,
    events: &Events,
) {
    let (backend, dir, events) = (Arc::clone(backend), Rc::clone(dir), Rc::clone(events));
    window.global::<ShellState>().on_stop_start(move || {
        let key = std::fs::read_to_string(dir.join(KEY_FILE)).unwrap_or_default();
        let slots = settings::current().worker_slots;
        let first = events.borrow().is_empty();
        events
            .borrow_mut()
            .push(format!("press slots={slots} key={key}"));
        if first {
            backend.set_status(CoordinatorStatus::minimal(
                "Garage",
                "0",
                45,
                CoordinatorState::Stopped,
            ));
        }
    });
}

/// A restore under a running coordinator presses the shell's Stop first (the key and the
/// settings are still the old ones then), imports the backup, shows the restored values on the
/// pages (the theme and the Help another coordinator choices), and only then presses the shell's
/// Start (the restored settings are live then).
fn restore_order() -> Result<(), Finding> {
    let fixture = Fixture::new("pagesb-flow-restore");
    let file = backup_then_change(&fixture)?;
    let backend = running(|_| {});
    let window = window(5)?;
    let active = ActiveBackend::new(backend.clone());
    worker_mode::wire(&window, &active);
    let dir = Rc::new(fixture.dir.path().to_path_buf());
    let events: Events = Rc::default();
    record_restore_presses(&window, &backend, &dir, &events);
    settings_backup::restore_chosen(&window, &active, file, "a password of enough characters");
    until("the shell's Start is pressed again", || {
        events.borrow().len() >= 2
    })?;
    pump(300);
    expect(
        *events.borrow()
            == [
                "press slots=2 key=NEWER KEY".to_owned(),
                "press slots=5 key=BACKED UP KEY".to_owned(),
            ],
        "the restore did not stop, swap the certificates and start again, in that order",
    )?;
    expect(
        window.global::<Theme>().get_high_contrast(),
        "the theme does not show the restored setting",
    )?;
    expect(
        window.global::<SettingsState>().get_high_contrast(),
        "the Settings page does not show the restored setting",
    )?;
    until(
        "the Help another coordinator page shows the restored slots",
        || window.global::<WorkerModeState>().get_slots() == 5,
    )?;
    expect(
        window
            .global::<SettingsState>()
            .get_dialog_done()
            .starts_with("Restored. The coordinator is starting again"),
        "the dialog does not say that the coordinator starts again",
    )
}

/// A restore of a coordinator that does not run presses the shell's button never (it
/// stays stopped) and still shows the restored values.
fn restore_of_a_stopped_coordinator() -> Result<(), Finding> {
    let fixture = Fixture::new("pagesb-flow-restore-stopped");
    let file = backup_then_change(&fixture)?;
    let backend = Arc::new(FakeBackend::new(CoordinatorState::Stopped));
    backend.set_status(CoordinatorStatus::minimal(
        "Garage",
        "0",
        45,
        CoordinatorState::Stopped,
    ));
    let window = window(5)?;
    let active = ActiveBackend::new(backend);
    worker_mode::wire(&window, &active);
    let events: Events = Rc::default();
    record_presses(&window, &events);
    settings_backup::restore_chosen(&window, &active, file, "a password of enough characters");
    until("the restored settings are shown", || {
        window.global::<Theme>().get_high_contrast()
    })?;
    pump(600);
    expect(
        events.borrow().is_empty(),
        "the restore pressed the shell's button of a coordinator that was stopped",
    )?;
    expect(
        window
            .global::<SettingsState>()
            .get_dialog_done()
            .starts_with("Restored. Start the coordinator"),
        "the dialog does not tell the owner to start the coordinator",
    )
}
