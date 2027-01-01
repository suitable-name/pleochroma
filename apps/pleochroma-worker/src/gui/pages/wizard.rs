//! The first-run wizard's driver.
//!
//! The Slint side (`ui/wizard.slint`, `WizardPage` and the `WizardState` global) draws the six
//! steps and keeps the owner's choices in `WizardState`. This file fills the defaults, runs
//! the two pickers and, when the last step's button is pressed, reads the choices back as a
//! [`WizardChoices`] and closes the page.
//!
//! On finish it writes `coordinator.toml` and the certificates (`pki/`: CA, server
//! certificate and key) into [`local::folder`] all or nothing (see [`super::wizard_setup`]),
//! then closes the page and runs the hook set with [`set_written_hook`], which is where the
//! shell starts the coordinator and applies the "start at login" choice, which is stored in the
//! settings. The settings are validated, written and made live in one step under the settings
//! store's writer lock ([`settings::create_from_wizard`]). What happens next depends on the choice
//! ([`next_step`]): "run a coordinator on this computer" opens the pairing dialog on the phone
//! tab, "only monitor or manage others" opens the dialog that adds a coordinator.

use crate::{
    blocks::thread_start::spawn_named,
    control::status::default_display_name,
    gui::{
        add_coordinator,
        app::{AppWindow, PairState, ShellState, WizardState},
        local,
        pages::{
            library,
            picker::{self, Kind, Request},
            wizard_setup::{self, Setup},
        },
        util::{
            work::{could_not_start, off_ui_thread},
            write_queue::WriteQueue,
        },
    },
    settings,
    settings::model::{CoordinatorSettings, Listen, MAX_NAME_CHARS, RenderChoice, RunMode},
};
use slint::{ComponentHandle, SharedString};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

/// What runs on the UI thread when the wizard's setup has been written and is live.
type WrittenHook = Rc<dyn Fn()>;

thread_local! {
    /// The hook of [`set_written_hook`].
    static WRITTEN: RefCell<Option<WrittenHook>> = const { RefCell::new(None) };
}

/// Sets what runs on the UI thread right after a finished wizard has written its setup (the
/// settings are live then): the shell starts the coordinator from it. A second call replaces
/// the first.
pub fn set_written_hook(hook: impl Fn() + 'static) {
    WRITTEN.with(|slot| *slot.borrow_mut() = Some(Rc::new(hook)));
}

/// Where the coordinator's library comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryChoice {
    /// A library file picked by the owner.
    File(PathBuf),
    /// "Rendering only (no library)".
    NoLibrary,
    /// An existing coordinator folder (a headless setup moved over, keeping every paired
    /// device and the keys in its `pki/` folder).
    ExistingFolder(PathBuf),
}

/// Everything the wizard asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WizardChoices {
    /// [`RunMode::Here`]: run a coordinator on this computer. [`RunMode::Monitor`]: only
    /// monitor or manage others (every field below is then unset: defaults).
    pub run: RunMode,
    /// The coordinator's name, at most 64 characters.
    pub name: String,
    /// The library.
    pub library: LibraryChoice,
    /// [`Listen::Network`]: devices on the network may connect ("Devices on my network").
    /// [`Listen::ThisComputer`]: only this computer.
    pub listen: Listen,
    /// How this computer renders.
    pub render: RenderChoice,
    /// "Start when I log in", off by default. It is applied right after the wizard finishes
    /// (`gui::app` writes the login entry then); the coordinator then runs only while this
    /// user is logged in.
    pub start_at_login: bool,
    /// "Keep this computer awake while devices are connected or jobs run", on by default.
    pub keep_awake: bool,
}

/// What the window does right after a finished wizard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextStep {
    /// The pairing dialog opens on the phone tab, once the coordinator reports Running and a
    /// phone can reach it.
    PairPhone,
    /// Nothing opens: the coordinator runs here but only this computer may connect, so there
    /// is no phone to pair.
    Nothing,
    /// The dialog that adds a coordinator to manage opens at once: this computer runs none,
    /// so there is nothing to pair a phone with.
    AddCoordinator,
}

impl WizardChoices {
    /// Whether a coordinator runs on this computer.
    #[must_use]
    pub fn runs_here(&self) -> bool {
        self.run == RunMode::Here
    }
}

/// What follows a wizard finished with `choices`: the button of the last step says "Add a
/// coordinator" for the monitor choice, and that is what opens.
#[must_use]
pub fn next_step(choices: &WizardChoices) -> NextStep {
    if choices.runs_here() {
        if choices.listen == Listen::ThisComputer {
            NextStep::Nothing
        } else {
            NextStep::PairPhone
        }
    } else {
        NextStep::AddCoordinator
    }
}

/// `base` with the wizard's choices set: the eight wizard keys (`name`, `run`, `listen`,
/// `library`, `render`, `render_mode`, `keep_awake`, `start_at_login`). Every other setting
/// stays as it was, so running the setup again does not reset the rest of the file.
fn apply_choices(mut base: CoordinatorSettings, c: &WizardChoices) -> CoordinatorSettings {
    base.name.clone_from(&c.name);
    base.run = c.run;
    base.listen = c.listen;
    base.library = match &c.library {
        LibraryChoice::File(path) if !path.as_os_str().is_empty() => Some(path.clone()),
        // A taken-over folder brings its own library setting (see `base_settings`).
        LibraryChoice::ExistingFolder(_) => base.library.clone(),
        LibraryChoice::File(_) | LibraryChoice::NoLibrary => None,
    };
    base.wizard.render = c.runs_here();
    base.render_mode = c.render;
    base.wizard.keep_awake = c.keep_awake;
    base.wizard.start_at_login = c.start_at_login;
    base
}

/// The settings the choices are applied to: `current`, or, for an existing coordinator folder
/// that runs here, that folder's own settings file (library, ports, limits, everything), so the
/// folder is taken over whole together with its certificates and devices. A folder without a
/// usable settings file leaves `current` as it is. The other folder is only read.
fn base_settings(c: &WizardChoices, current: CoordinatorSettings) -> CoordinatorSettings {
    match &c.library {
        LibraryChoice::ExistingFolder(from) if c.runs_here() => {
            CoordinatorSettings::peek(&from.join(local::SETTINGS_FILE)).unwrap_or(current)
        }
        _ => current,
    }
}

/// The `pki/` folder whose certificates and devices are taken over: that of an existing
/// coordinator folder chosen for a coordinator that runs here.
fn take_over_source(c: &WizardChoices) -> Option<PathBuf> {
    match &c.library {
        LibraryChoice::ExistingFolder(from) if c.runs_here() => Some(from.join("pki")),
        _ => None,
    }
}

/// Writes the settings file (through [`CoordinatorSettings::save`], keeping every setting the
/// wizard does not ask) and, for a coordinator run here, the certificates.
fn write_setup(c: &WizardChoices) -> Result<(), String> {
    let folder = local::folder().ok_or("The coordinator folder is not known.")?;
    let settings = apply_choices(base_settings(c, settings::current()), c);
    let pki_dir = c.runs_here().then(|| folder.pki_dir());
    let take_over_from = take_over_source(c);
    let lan = pleochroma_net::netinfo::lan_ipv4();
    // The written file becomes the live settings in the same step, under the store's writer
    // lock, so the coordinator that starts next reads what the wizard chose, not the defaults
    // that were live before.
    settings::create_from_wizard(folder.settings_file().to_path_buf(), settings, |settings| {
        wizard_setup::write(&Setup {
            settings,
            settings_file: folder.settings_file(),
            pki_dir: pki_dir.as_deref(),
            take_over_from: take_over_from.as_deref(),
            lan: &lan,
        })
    })
}

/// What the finish button runs on a helper thread: it writes the setup for the choices.
pub type SetupWriter = Arc<dyn Fn(&WizardChoices) -> Result<(), String> + Send + Sync>;

/// Connects the wizard's pickers and its finish button, whose write goes on `writes` (the
/// window's queue of this computer's settings). The page stays closed until [`open`].
pub fn wire(window: &AppWindow, writes: &WriteQueue) {
    wire_queued(window, writes, Arc::new(write_setup));
}

/// [`wire`] with the writer of the setup given, so a window check can hold the write and see
/// that the finish button returns before it is done (and finish a wizard without writing the
/// coordinator folder).
pub fn wire_with(window: &AppWindow, writer: SetupWriter) {
    wire_queued(window, &WriteQueue::new("wizard-write"), writer);
}

/// [`wire`] with both the queue and the writer of the setup given.
fn wire_queued(window: &AppWindow, queue: &WriteQueue, writer: SetupWriter) {
    let state = window.global::<WizardState>();
    state.set_open(false);

    // Both dialogs run on a helper thread; the choice comes back to the UI thread.
    state.on_choose_library({
        let weak = window.as_weak();
        move || {
            let request = Request::new(Kind::OpenFile, "Choose your design library")
                .filter("Design library", &["sqlite", "db"]);
            let started = picker::pick(&weak, &request, |win, path| {
                apply_library_pick(win, &path);
            });
            show_picker_problem(&weak, started);
        }
    });

    state.on_choose_folder({
        let weak = window.as_weak();
        move || {
            let request = Request::new(Kind::Folder, "Choose the coordinator folder");
            let started = picker::pick(&weak, &request, |win, path| {
                apply_folder_pick(win, &path);
            });
            show_picker_problem(&weak, started);
        }
    });

    let queue = queue.clone();
    state.on_finished({
        let weak = window.as_weak();
        move || {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let state = win.global::<WizardState>();
            if state.get_working() {
                return;
            }
            let finished = choices(&win);
            // The write (copies, key generation, process starts, adapter scan) runs on a helper
            // thread; the page shows "Starting…" meanwhile and cannot be finished twice.
            state.set_working(true);
            let for_thread = finished.clone();
            let writer = Arc::clone(&writer);
            let started = queue.run(
                &weak,
                move || writer(&for_thread),
                move |win, result| after_write(win, &finished, result),
            );
            if let Err(error) = started {
                state.set_working(false);
                state.set_error(SharedString::from(could_not_start(&error)));
            }
        }
    });
}

/// What the finished write means for the page: the reason on a failure (the page stays open;
/// nothing was half-applied that matters), else the page closes and the next step opens
/// ([`next_step`]).
fn after_write(win: &AppWindow, finished: &WizardChoices, result: Result<(), String>) {
    let state = win.global::<WizardState>();
    state.set_working(false);
    if let Err(reason) = result {
        state.set_error(SharedString::from(reason));
        return;
    }
    state.set_error(SharedString::new());
    state.set_open(false);
    let hook = WRITTEN.with(|slot| slot.borrow().clone());
    if let Some(hook) = hook {
        hook();
    }
    match next_step(finished) {
        NextStep::PairPhone => open_pairing_when_ready(win),
        NextStep::AddCoordinator => add_coordinator::open(win),
        NextStep::Nothing => {}
    }
}

/// Takes in the library file the owner picked: the path on a good pick, otherwise the problem on
/// the Library step (`pick_error`, never the finish problem `error` of the last step).
///
/// The file is opened read-only on a helper thread and must be a design library, so a wrong
/// file is refused here with its reason and not at the first start of the coordinator.
pub fn apply_library_pick(window: &AppWindow, path: &std::path::Path) {
    let weak = window.as_weak();
    let path = path.to_path_buf();
    let started = spawn_named("wizard-library-check", {
        let weak = weak.clone();
        move || {
            let verdict = library::check_library_file(&path).map(|_| path.clone());
            // A closed window drops the answer.
            let _ = weak.upgrade_in_event_loop(move |win| show_library_verdict(&win, verdict));
        }
    });
    if let Err(e) = started
        && let Some(win) = weak.upgrade()
    {
        win.global::<WizardState>()
            .set_pick_error(SharedString::from(format!(
                "The file could not be checked: {e}"
            )));
    }
}

/// Puts the check's answer on the Library step: the path on a good file, else the reason.
fn show_library_verdict(window: &AppWindow, verdict: Result<PathBuf, String>) {
    let state = window.global::<WizardState>();
    match verdict {
        Ok(path) => {
            state.set_library_path(SharedString::from(&*path.to_string_lossy()));
            state.set_pick_error(SharedString::new());
        }
        Err(reason) => state.set_pick_error(SharedString::from(reason)),
    }
}

/// Takes in the coordinator folder the owner picked, like [`apply_library_pick`].
///
/// The folder is looked at on a helper thread (a network folder can take seconds); the answer
/// comes back through the event loop.
pub fn apply_folder_pick(window: &AppWindow, path: &std::path::Path) {
    let folder = path.to_path_buf();
    let started = off_ui_thread(
        &window.as_weak(),
        "wizard-folder-check",
        {
            let folder = folder.clone();
            move || check_coordinator_folder(&folder)
        },
        move |win, verdict| show_folder_verdict(win, &folder, verdict),
    );
    if let Err(error) = started {
        window
            .global::<WizardState>()
            .set_pick_error(SharedString::from(could_not_start(&error)));
    }
}

/// Puts the folder check's answer on the Library step: the path on a good folder, else why not.
fn show_folder_verdict(
    window: &AppWindow,
    folder: &std::path::Path,
    verdict: Result<(), &'static str>,
) {
    let state = window.global::<WizardState>();
    match verdict {
        Ok(()) => {
            state.set_folder_path(SharedString::from(&*folder.to_string_lossy()));
            state.set_pick_error(SharedString::new());
        }
        Err(reason) => state.set_pick_error(SharedString::from(reason)),
    }
}

/// Shows on the Library step why a file dialog could not open.
fn show_picker_problem(weak: &slint::Weak<AppWindow>, started: Result<(), String>) {
    if let (Err(reason), Some(win)) = (started, weak.upgrade()) {
        win.global::<WizardState>()
            .set_pick_error(SharedString::from(reason));
    }
}

/// Opens the wizard on its first step with fresh defaults (the computer's name, the address
/// phones would use). Only the first start calls this.
pub fn open(window: &AppWindow) {
    let state = window.global::<WizardState>();
    state.set_step(0);
    state.set_mode(0);
    // The computer's name and address are looked up on a helper thread (the adapter scan can
    // take a moment); the fields fill in when they arrive, unless the owner typed first.
    state.set_name(SharedString::new());
    state.set_library_kind(0);
    state.set_library_path(SharedString::new());
    state.set_folder_path(SharedString::new());
    state.set_network(0);
    state.set_network_address(SharedString::new());
    state.set_render_mode(0);
    state.set_start_at_login(false);
    state.set_keep_awake(true);
    state.set_pick_error(SharedString::new());
    state.set_error(SharedString::new());
    let gpu_build = cfg!(feature = "gpu");
    show_gpu_note(window, gpu_build, &GpuProbe::Checking);
    if gpu_build
        && off_ui_thread(
            &window.as_weak(),
            "wizard-gpu",
            probe_adapter,
            |win, probe| show_gpu_note(win, true, &probe),
        )
        .is_err()
    {
        show_gpu_note(window, true, &GpuProbe::Unchecked);
    }
    state.set_open(true);
    let started = off_ui_thread(
        &window.as_weak(),
        "wizard-defaults",
        || (default_display_name(), network_text()),
        |win, (name, address)| fill_defaults(win, &name, &address),
    );
    if started.is_err() {
        fill_defaults(window, "This computer", "");
    }
}

/// What the wizard knows about this computer's graphics card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GpuProbe {
    /// The adapter probe is still running.
    Checking,
    /// The probe found a usable adapter, with its name (may be empty).
    Found(String),
    /// The probe found no usable adapter.
    Missing,
    /// The probe thread could not start, so nothing is known.
    Unchecked,
}

/// What the Rendering step says under "Graphics card and processor".
///
/// A build without the graphics card renderer says that the processor does the work; a build
/// with it says what the adapter probe has found so far: checking, the card's name, or that
/// there is none and the processor renders.
#[must_use]
pub fn gpu_note(gpu_build: bool, probe: &GpuProbe) -> String {
    if !gpu_build {
        return "This build has no graphics card renderer: the processor does the work".to_owned();
    }
    match probe {
        GpuProbe::Checking => "Checking for a graphics card\u{2026}".to_owned(),
        GpuProbe::Found(name) if name.is_empty() => "A graphics card was found".to_owned(),
        GpuProbe::Found(name) => format!("Graphics card found: {name}"),
        GpuProbe::Missing => {
            "No usable graphics card was found: the processor does the work".to_owned()
        }
        GpuProbe::Unchecked => {
            "The graphics card could not be checked: the processor does the work until it is"
                .to_owned()
        }
    }
}

/// Puts the note for `probe` into the Rendering step.
pub fn show_gpu_note(window: &AppWindow, gpu_build: bool, probe: &GpuProbe) {
    window
        .global::<WizardState>()
        .set_gpu_note(SharedString::from(gpu_note(gpu_build, probe)));
}

/// Asks the graphics card driver for the adapter the render lane would use (the probe the shader
/// warm-up uses too). It can take a moment: call it on a helper thread only. The process asks
/// once; every later call returns that answer.
#[cfg(feature = "gpu")]
fn probe_adapter() -> GpuProbe {
    static ANSWER: std::sync::OnceLock<GpuProbe> = std::sync::OnceLock::new();
    ANSWER
        .get_or_init(|| {
            pleochroma::renderer::gpu_backend::GpuBackend::acquire()
                .adapter_label()
                .map_or(GpuProbe::Missing, GpuProbe::Found)
        })
        .clone()
}

/// A build without the graphics card renderer has no adapter to ask about.
#[cfg(not(feature = "gpu"))]
const fn probe_adapter() -> GpuProbe {
    GpuProbe::Missing
}

/// Puts the looked-up name and address into the first step, where the owner has typed nothing.
fn fill_defaults(window: &AppWindow, name: &str, address: &str) {
    let state = window.global::<WizardState>();
    if state.get_name().is_empty() {
        state.set_name(SharedString::from(name));
    }
    if state.get_network_address().is_empty() {
        state.set_network_address(SharedString::from(address));
    }
}

/// The owner's choices as they stand now.
#[must_use]
fn choices(window: &AppWindow) -> WizardChoices {
    let state = window.global::<WizardState>();
    let run = if state.get_mode() == 0 {
        RunMode::Here
    } else {
        RunMode::Monitor
    };
    let library = match state.get_library_kind() {
        1 => LibraryChoice::NoLibrary,
        2 => LibraryChoice::ExistingFolder(PathBuf::from(state.get_folder_path().as_str())),
        _ => LibraryChoice::File(PathBuf::from(state.get_library_path().as_str())),
    };
    let render = match state.get_render_mode() {
        1 => RenderChoice::Gpu,
        2 => RenderChoice::Cpu,
        _ => RenderChoice::GpuAndCpu,
    };
    WizardChoices {
        run,
        name: state
            .get_name()
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_NAME_CHARS)
            .collect(),
        library,
        listen: if state.get_network() == 0 {
            Listen::Network
        } else {
            Listen::ThisComputer
        },
        render,
        start_at_login: state.get_start_at_login(),
        keep_awake: state.get_keep_awake(),
    }
}

/// "192.168.178.20 · Wi-Fi": the address phones would use, the default-route adapter first.
/// Empty when the computer has no network address.
fn network_text() -> String {
    pleochroma_net::netinfo::lan_ipv4()
        .first()
        .map_or_default(|a| format!("{} · {}", a.addr, a.interface))
}

/// A coordinator folder is one with a `pki` folder inside: the keys a headless setup made.
fn check_coordinator_folder(path: &std::path::Path) -> Result<(), &'static str> {
    if !path.is_dir() {
        Err("That folder cannot be opened. Pick another one.")
    } else if !path.join("pki").is_dir() {
        Err(
            "This folder has no pki folder, so it is not a coordinator folder. Pick the folder that contains it.",
        )
    } else {
        Ok(())
    }
}

/// How often the wizard looks whether the coordinator is up.
const READY_POLL: Duration = Duration::from_millis(250);

/// How many looks pass before the wizard gives up (about 30 seconds); the owner can still open
/// the pairing dialog from the Devices page.
const READY_LOOKS: u32 = 120;

/// What to do at one look at the shell after the wizard closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    /// Open the pairing dialog now.
    Open,
    /// Look again.
    Wait,
    /// Stop looking.
    GiveUp,
}

/// The pairing dialog opens when the coordinator reports Running and a phone can reach it (the
/// same condition as the Devices button), and never opens by a clock.
const fn look_at_shell(running: bool, can_pair: bool, looks_made: u32) -> Look {
    if running && can_pair {
        Look::Open
    } else if looks_made >= READY_LOOKS {
        Look::GiveUp
    } else {
        Look::Wait
    }
}

thread_local! {
    /// The timer that waits for the coordinator; it lives for the UI thread.
    static READY_TIMER: std::cell::RefCell<Option<slint::Timer>> =
        const { std::cell::RefCell::new(None) };
}

/// Opens the pairing dialog on the phone tab as soon as the coordinator reports Running and a
/// phone can reach it. If it never does, nothing opens; if it is not up when the dialog opens
/// the dialog says so and offers "Try again".
fn open_pairing_when_ready(window: &AppWindow) {
    let weak = window.as_weak();
    let mut looks = 0_u32;
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, READY_POLL, move || {
        let Some(win) = weak.upgrade() else {
            stop_waiting();
            return;
        };
        let shell = win.global::<ShellState>();
        match look_at_shell(shell.get_running(), shell.get_can_pair(), looks) {
            Look::Open => {
                stop_waiting();
                win.global::<PairState>().invoke_open_requested(0);
            }
            Look::GiveUp => stop_waiting(),
            Look::Wait => looks += 1,
        }
    });
    READY_TIMER.with(|slot| *slot.borrow_mut() = Some(timer));
}

/// Stops the timer of [`open_pairing_when_ready`].
fn stop_waiting() {
    READY_TIMER.with(|slot| slot.borrow_mut().take());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn a_folder_without_pki_is_refused_with_a_reason() {
        let dir = TempDir::new("wizard-no-pki");
        let reason = check_coordinator_folder(dir.path()).expect_err("no pki");
        assert!(reason.contains("pki"));
        let _ = dir.create_dir("pki");
        assert!(check_coordinator_folder(dir.path()).is_ok());
    }

    #[test]
    fn the_choices_change_only_the_wizard_keys() {
        let base = CoordinatorSettings {
            max_connections: 12,
            ..CoordinatorSettings::default()
        };
        // A file picker gives an absolute path; a saved library path must be one.
        let dir = TempDir::new("wizard-choices");
        let library = dir.path().join("lib.sqlite");
        let choices = WizardChoices {
            run: RunMode::Here,
            name: "Studio".to_owned(),
            library: LibraryChoice::File(library.clone()),
            listen: Listen::Network,
            render: RenderChoice::Cpu,
            start_at_login: true,
            keep_awake: false,
        };
        let done = apply_choices(base, &choices);
        assert_eq!(done.max_connections, 12, "other settings stay");
        assert_eq!(done.name, "Studio");
        assert_eq!(done.listen, Listen::Network);
        assert_eq!(done.library, Some(library));
        assert!(done.wizard.render && done.wizard.start_at_login && !done.wizard.keep_awake);
        assert_eq!(done.render_mode, RenderChoice::Cpu);
        assert_eq!(done.validate(), Ok(()));
    }

    fn choices_for(run: RunMode) -> WizardChoices {
        WizardChoices {
            run,
            name: "Studio".to_owned(),
            library: LibraryChoice::NoLibrary,
            listen: Listen::Network,
            render: RenderChoice::GpuAndCpu,
            start_at_login: false,
            keep_awake: true,
        }
    }

    #[test]
    fn a_finished_wizard_opens_what_its_choice_needs_next() {
        assert_eq!(
            next_step(&choices_for(RunMode::Here)),
            NextStep::PairPhone,
            "a coordinator here: pair a phone with it"
        );
        assert_eq!(
            next_step(&choices_for(RunMode::Monitor)),
            NextStep::AddCoordinator,
            "monitoring only: there is nothing here to pair, so add one to manage"
        );
        let this_computer_only = WizardChoices {
            listen: Listen::ThisComputer,
            ..choices_for(RunMode::Here)
        };
        assert_eq!(
            next_step(&this_computer_only),
            NextStep::Nothing,
            "only this computer: no phone can connect, so no pairing dialog"
        );
    }

    // The dialog waits for the coordinator itself, not for a clock.
    #[test]
    fn the_pairing_dialog_opens_when_the_coordinator_runs_and_a_phone_can_reach_it() {
        assert_eq!(look_at_shell(true, true, 0), Look::Open);
        assert_eq!(look_at_shell(true, true, READY_LOOKS + 5), Look::Open);
        assert_eq!(look_at_shell(false, false, 0), Look::Wait);
        assert_eq!(
            look_at_shell(true, false, 3),
            Look::Wait,
            "no phone can reach it"
        );
        assert_eq!(look_at_shell(false, true, 3), Look::Wait, "not running yet");
        assert_eq!(look_at_shell(false, false, READY_LOOKS), Look::GiveUp);
    }

    // An existing folder is taken over whole: its settings file is the base, and its
    // library setting survives; a folder without a usable file leaves the current settings.
    #[test]
    fn an_existing_folder_brings_its_settings_and_its_library() {
        let dir = TempDir::new("wizard-take-settings");
        let old = CoordinatorSettings {
            max_connections: 12,
            library: Some(PathBuf::from("/old-library.sqlite")),
            ..CoordinatorSettings::default()
        };
        old.save(&dir.join(local::SETTINGS_FILE))
            .expect("save the old file");
        let taken = WizardChoices {
            library: LibraryChoice::ExistingFolder(dir.path().to_path_buf()),
            ..choices_for(RunMode::Here)
        };
        let done = apply_choices(
            base_settings(&taken, CoordinatorSettings::default()),
            &taken,
        );
        assert_eq!(done.max_connections, 12, "the old settings come along");
        assert_eq!(done.library, Some(PathBuf::from("/old-library.sqlite")));
        assert_eq!(done.name, "Studio", "the wizard's own choices still apply");
        // Its certificates and paired devices come from its `pki/` folder, for a coordinator
        // run here only.
        assert_eq!(take_over_source(&taken), Some(dir.path().join("pki")));
        assert_eq!(
            take_over_source(&WizardChoices {
                run: RunMode::Monitor,
                ..taken
            }),
            None
        );

        let empty = TempDir::new("wizard-take-nothing");
        let without = WizardChoices {
            library: LibraryChoice::ExistingFolder(empty.path().to_path_buf()),
            ..choices_for(RunMode::Here)
        };
        let current = CoordinatorSettings {
            max_connections: 7,
            ..CoordinatorSettings::default()
        };
        assert_eq!(base_settings(&without, current.clone()), current);
        // A monitor-only setup never reads the folder.
        let monitor = WizardChoices {
            library: LibraryChoice::ExistingFolder(dir.path().to_path_buf()),
            ..choices_for(RunMode::Monitor)
        };
        assert_eq!(base_settings(&monitor, current.clone()), current);
    }

    #[test]
    fn a_missing_folder_is_refused() {
        let dir = TempDir::new("wizard-missing");
        assert!(check_coordinator_folder(&dir.join("missing")).is_err());
    }
}
