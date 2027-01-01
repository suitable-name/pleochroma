//! The coordinator window: start-up, shell wiring, the tray and the backend choice.
//!
//! This covers the wiring of the shell (Start/Stop, Run a coordinator here), the tray and the
//! one place that knows which backend the pages talk to. What the shell shows of a status
//! (pill, banner, counters) is in [`crate::gui::shell`].
//!
//! `slint::include_modules!()` below generates `AppWindow` and every exported global
//! (`ShellState` and each page's `<Page>State`); the page files import them from here
//! (`use crate::gui::app::{ActiveBackend, AppWindow, DevicesState};`).
//!
//! # Page contract
//!
//! Each page file has `pub fn wire(window: &AppWindow, backend: &ActiveBackend)`, called once
//! from [`run_with_instance`]. A page that needs the backend in a callback or a timer clones the
//! [`ActiveBackend`] (cheap) and calls [`ActiveBackend::get`] on every use, never keeping the
//! `Arc` it returned. A page that writes this computer's settings, or sends a coordinator
//! `apply_settings`, puts the write on a queue of [`ActiveBackend::writes`]
//! ([`crate::gui::util::write_queue`]), so writes land in the order they were made.
//!
//! # Shell
//!
//! The one status feed ([`crate::gui::util::timer`]) asks the shown coordinator for its state
//! four times a second and hands the snapshot to the shell ([`shell::refresh`]), which shows
//! it: the status pill (Starting…, Running, Stopping…, Stopped, Problem), Start/Stop and
//! Connect-a-phone enablement, the sidebar counters, the tray's status line, and a banner for
//! "starting" and for a failed start. The shell sets the banner only when its own text is what
//! is showing, so a page's banner is never wiped. While the window is hidden in the tray the
//! feed is paused; the tray line and this computer's own coordinator are polled by
//! [`shell::start_tray_poll`] meanwhile.
//!
//! # Coordinator switcher
//!
//! The sidebar's switcher ([`switcher::wire`]) selects the backend the pages talk to: this
//! computer's coordinator, or a saved remote one ([`crate::gui::remote::open`]). The shell then
//! shows the selected coordinator: its state in the status pill ("Running · remote"), its
//! counters, and a banner "Managing <name> remotely · Admin" (or "Monitor"). Start/Stop,
//! "Open data folder", Tools and "Help another coordinator" belong to this computer and give way
//! to a Disconnect button on a remote one. The tray always speaks for this computer: its
//! Connect a phone selects this computer first.
//!
//! # Settings
//!
//! [`settings::init`] reads the settings file at start. A broken file starts the window with
//! defaults and its notice shows in the banner. The coordinator starts only when this computer
//! runs one (`runs_here`); the arguments come from [`settings::CoordinatorSettings::serve_args`]
//! and a failure to build them shows as a problem in the banner. A computer set to monitor or to
//! help another coordinator shows no Start: its pill says what it does and "Run a coordinator
//! here" switches the setting back (after a question while a join is active). High contrast
//! follows the setting (read again when the coordinator announces a change of settings), and
//! the login entry follows "start at login" at start.
//!
//! # First run
//!
//! When [`CoordinatorFolder::is_first_run`] is true the shell opens the wizard
//! (`WizardState.open = true`; the wizard page covers the whole window) and starts no
//! coordinator. The wizard's Rust side writes the folder (see [`local::folder`]), makes the
//! settings live in the same step and closes the page. Its finish handler then runs the hook set
//! with [`pages::wizard::set_written_hook`], which follows the login choice and starts the
//! coordinator ([`start_after_wizard`]); no tick of the shell is involved.
//!
//! # Tray and closing
//!
//! With a tray (see [`TrayReach`]) closing the window hides it and the coordinator
//! keeps running; the first time, a note says so for a few seconds before the window hides.
//! Without a tray host closing minimizes the window, never hides it. The host is asked at every
//! close, not once at start, and the tray item exists from the start: a login start that runs
//! before the desktop's panel gets its icon, and its hiding close, when the panel appears. With "close to tray" off,
//! closing quits. "Quit" in the tray menu always quits. Quitting ends the event loop and runs
//! [`session_end::shut_down`]: it says that it is closing (a second start then waits instead of
//! being told "running"), cancels the pairing dialog's live code, stops a join, writes the queued
//! settings, lets go of the single-instance lock, then stops the coordinator (up to the shutdown
//! deadline) and ends the process.
//! The helper threads the window owned and the threads that belong to the program (the status
//! feed's snapshot requests and the clipboard thread) are stopped and joined in the same
//! sequence, before the coordinator stops.
//! A start that finds the coordinator's port still held by the run that is ending waits for it,
//! within a bound ([`start_wait`]).
//!
//! `--minimized` (what the login entry passes) starts with no window when there is a tray, and
//! with a minimized window when there is none. A second start of the program calls
//! [`InstanceGuard::listen`]'s callback, which brings this window forward.

use crate::{
    blocks::thread_start::ThreadStarter,
    cli::{GlobalFlags, ServeArgs},
    control::backend::{CoordinatorBackend, CoordinatorState, CoordinatorStatus},
    gui::{
        add_coordinator,
        local::{self, CoordinatorFolder, LocalBackend},
        pages, shader_cache,
        shell::{self, RunHereActions, ShellEnv, ShellTracker},
        switcher, tray_note,
        util::{
            lock, open_folder, timer,
            work::could_not_start,
            write_queue::{WindowWrites, WriteQueue, Writes},
        },
    },
    platform::{
        autostart,
        instance::{InstanceGuard, InstanceHandle},
    },
    settings::{self, RunMode},
};
use slint::{ComponentHandle, SharedString};
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};

slint::include_modules!();

/// How often the shell reads the coordinator's state.
const SHELL_REFRESH: Duration = Duration::from_millis(250);

/// The file in the data folder that remembers the first-close note was shown.
const TRAY_NOTE_MARKER: &str = "tray-note-shown";

/// The coordinator the pages talk to: the one in this process, or a saved remote one.
///
/// Cheap to clone; every clone sees [`Self::set`]. Pages call [`Self::get`] on every use, so a
/// switch of coordinator reaches all of them at once.
#[derive(Clone)]
pub struct ActiveBackend {
    current: Arc<RwLock<Arc<dyn CoordinatorBackend>>>,
    /// The settings writes of the window these pages belong to.
    writes: WindowWrites,
}

impl ActiveBackend {
    /// An active backend that starts with `backend`.
    #[must_use]
    pub fn new(backend: Arc<dyn CoordinatorBackend>) -> Self {
        Self {
            current: Arc::new(RwLock::new(backend)),
            writes: WindowWrites::new(),
        }
    }

    /// The queues every settings write of this window goes through.
    #[must_use]
    pub const fn writes(&self) -> &WindowWrites {
        &self.writes
    }

    /// The selected backend. Call it on every use; do not keep the result.
    #[must_use]
    pub fn get(&self) -> Arc<dyn CoordinatorBackend> {
        Arc::clone(&crate::blocks::lock::read(&self.current))
    }

    /// Selects another backend for every page.
    pub fn set(&self, backend: Arc<dyn CoordinatorBackend>) {
        *crate::blocks::lock::write(&self.current) = backend;
    }
}

/// What the command line asked of the window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuiOptions {
    /// `--minimized`: start in the tray (or with the window minimized when there is no tray).
    pub minimized: bool,
    /// `--config <file>`: the settings file (its folder is then the data folder).
    pub config: Option<PathBuf>,
}

impl From<&GlobalFlags> for GuiOptions {
    fn from(flags: &GlobalFlags) -> Self {
        Self {
            minimized: flags.minimized,
            config: flags.config.clone(),
        }
    }
}

/// Why the window did not open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuiError {
    /// No display, or the windowing backend could not start (the detail names which).
    /// The program prints the "No display found" hint and exits with status 2.
    NoDisplay(String),
    /// Anything else, in plain words. The program exits with status 1.
    Failed(String),
}

/// Whether a display is there to open a window on. Only Linux can lack one before the
/// windowing backend starts: it needs `DISPLAY` or `WAYLAND_DISPLAY`.
fn display_available() -> bool {
    if cfg!(target_os = "linux") {
        ["DISPLAY", "WAYLAND_DISPLAY"]
            .iter()
            .any(|key| std::env::var_os(key).is_some_and(|v| !v.is_empty()))
    } else {
        true
    }
}

/// Where the single-instance listener finds the window: empty while the window opens.
#[derive(Default)]
struct ActivateSlot {
    /// The window, once it exists.
    window: Option<slint::Weak<AppWindow>>,
    /// A second start asked before the window existed.
    asked: bool,
}

/// The settings the window itself follows.
struct WindowSettings {
    /// Whether the program starts at login.
    start_at_login: bool,
    /// Whether the window uses the high-contrast colors.
    high_contrast: bool,
    /// Whether closing the window leaves the coordinator running in the tray.
    close_to_tray: bool,
}

/// The live settings, reduced to what the window follows.
fn window_settings() -> WindowSettings {
    let current = settings::current();
    WindowSettings {
        start_at_login: current.wizard.start_at_login,
        high_contrast: current.general.high_contrast,
        close_to_tray: current.general.close_to_tray,
    }
}

/// Starts answering a second start of the program. The answers go to the window once it exists
/// (`slot`); a request that comes earlier is remembered and answered late.
fn listen_for_second_start(
    guard: InstanceGuard,
    slot: &Arc<Mutex<ActivateSlot>>,
) -> InstanceHandle {
    let slot = Arc::clone(slot);
    guard.listen(move || {
        let mut waiting = lock(&slot);
        if let Some(weak) = waiting.window.clone() {
            let _ = weak.upgrade_in_event_loop(|window| restore_window(&window));
        } else {
            waiting.asked = true;
        }
    })
}

/// Opens the coordinator window and runs until it quits, then stops the coordinator. With the
/// single-instance lock this process holds, a later start of the program brings this window
/// forward.
///
/// # Errors
///
/// [`GuiError::NoDisplay`] without a display or when the windowing backend cannot start;
/// [`GuiError::Failed`] when no folder for the settings can be found.
pub fn run_with_instance(
    options: &GuiOptions,
    instance: Option<InstanceGuard>,
) -> Result<(), GuiError> {
    // Answer a second start at once, so two starts that began together never both open a
    // window: the window itself is filled into the slot once it exists.
    let activate_slot = Arc::new(Mutex::new(ActivateSlot::default()));
    let instance_handle = instance.map(|guard| listen_for_second_start(guard, &activate_slot));
    let folder = CoordinatorFolder::locate(options.config.as_deref()).ok_or_else(|| {
        GuiError::Failed("could not find a folder for the coordinator's settings".to_owned())
    })?;
    local::set_folder(folder.clone());
    if !display_available() {
        return Err(GuiError::NoDisplay(
            "neither DISPLAY nor WAYLAND_DISPLAY is set".to_owned(),
        ));
    }
    let loaded = settings::init(folder.settings_file().to_path_buf());
    let window = AppWindow::new().map_err(|e| GuiError::NoDisplay(e.to_string()))?;
    let followed = window_settings();
    shell::apply_high_contrast(&window, followed.high_contrast);
    window
        .global::<ShellState>()
        .set_runs_here(settings::current().runs_here());
    let local = LocalBackend::new();
    let backend = ActiveBackend::new(local.clone());
    // The login entry starts the program with the same `--config` file as this run.
    autostart::set_config(options.config.as_deref());
    sync_autostart(backend.writes().local());

    wire_pages(&window, &backend);
    wire_wizard_start(&local, &folder, backend.writes());
    wire_shell(&window, &local, &folder, backend.writes().local());
    let switcher = switcher::wire(&window, &backend, &local);
    add_coordinator::wire(&window, &switcher);
    // A computer last set to help another coordinator rejoins it, also on a tray-only start.
    crate::gui::pages::worker_mode::resume_if_saved(&window);

    let mut tracker = ShellTracker::default();
    if let Some(notice) = &loaded.notice {
        let shell = window.global::<ShellState>();
        shell.set_banner_text(notice.as_str().into());
        shell.set_banner_tone(1);
        tracker.notice = Some(SharedString::from(notice.as_str()));
    }
    let first_run = folder.is_first_run();
    if first_run {
        crate::gui::pages::wizard::open(&window);
    } else {
        start_at_launch(&local, &folder, &start_wait::Launch::program(&local));
    }

    let tray_reach = tray_wire::install_tray(&window, &mut tracker, &switcher, &local);
    tray_wire::install_close_handler(&window, tray_reach.clone(), &folder);
    // The window exists now: a request that came while it was opening is answered late.
    {
        let mut waiting = lock(&activate_slot);
        let weak = window.as_weak();
        if waiting.asked {
            let _ = weak.upgrade_in_event_loop(|window| restore_window(&window));
        }
        waiting.window = Some(weak);
    }

    shader_cache::wire(&window, &tracker.shader_card);
    let tracker = Rc::new(RefCell::new(tracker));
    let tray_poll = shell::start_tray_poll(&local, &tracker);
    start_status_feed(&window, &local, &backend, &tracker);

    // The first run needs the wizard, so it never starts hidden.
    let start_hidden = options.minimized && tray_reach.is_up() && !first_run;
    if start_hidden {
        timer::pause();
    } else {
        window
            .show()
            .map_err(|e| GuiError::NoDisplay(e.to_string()))?;
        if options.minimized {
            window.window().set_minimized(true);
        }
    }
    let outcome = slint::run_event_loop_until_quit().map_err(|e| GuiError::Failed(e.to_string()));
    timer::stop_feed();
    drop(tray_poll);
    session_end::shut_down(instance_handle, &local, backend.writes());
    outcome
}

/// Hands the snapshots of the one status feed to the shell, and starts the feed.
fn start_status_feed(
    window: &AppWindow,
    local: &Arc<LocalBackend>,
    backend: &ActiveBackend,
    tracker: &Rc<RefCell<ShellTracker>>,
) {
    let env = ShellEnv {
        local: Arc::clone(local),
        backend: backend.clone(),
    };
    let weak = window.as_weak();
    let tracker = Rc::clone(tracker);
    timer::set_shell(Rc::new(move |status: &CoordinatorStatus| {
        if let Some(window) = weak.upgrade() {
            let mut tracker = tracker.borrow_mut();
            shell::refresh(&window, &env, status, &mut tracker);
        }
    }));
    timer::start_feed(SHELL_REFRESH, backend);
}

/// Brings the window back from the tray or from minimized, and the status feed with it.
fn restore_window(window: &AppWindow) {
    // A hide that was waiting for the note to be read is void now.
    tray_note::end(window);
    raise(window);
    timer::resume();
}

/// The steps that bring a window to the user.
trait Raise {
    /// Shows the window (a hidden one comes back).
    fn show_window(&self);
    /// Takes the window out of the minimized state.
    fn unminimize(&self);
    /// Asks the system to give the window the focus, which also raises it over a window that
    /// covers it.
    fn focus(&self);
}

impl Raise for AppWindow {
    fn show_window(&self) {
        if let Err(e) = self.show() {
            tracing::warn!("could not show the window: {e}");
        }
    }

    fn unminimize(&self) {
        self.window().set_minimized(false);
    }

    fn focus(&self) {
        use slint::winit_030::WinitWindowAccessor;
        // Without a winit window (another backend) there is nothing more to ask.
        let _ = self
            .window()
            .with_winit_window(slint::winit_030::winit::window::Window::focus_window);
    }
}

/// Brings `window` forward in this order: shown, not minimized, focused. A window that is only
/// shown stays behind the one that covers it; the focus step raises it.
fn raise(window: &impl Raise) {
    window.show_window();
    window.unminimize();
    window.focus();
}

/// Makes the login entry match the "start at login" setting, off the UI thread and in order
/// with the other writes of this computer. An entry that points at another program path or
/// settings file (the program was moved or updated) is written again.
fn sync_autostart(writes: &WriteQueue) {
    let queued = writes.write("autostart-sync", || {
        // Read here, after the writes queued before: an older choice is never written back.
        if let Err(e) = autostart::sync(window_settings().start_at_login) {
            tracing::warn!("could not update the start-at-login entry: {e}");
        }
    });
    if let Err(e) = queued {
        tracing::warn!("could not start the start-at-login check: {e}");
    }
}

/// Calls every page's `wire` once. It is public so the window checks can wire a window the
/// way the program does.
pub fn wire_pages(window: &AppWindow, backend: &ActiveBackend) {
    pages::wire_page_source(window);
    pages::overview::wire(window, backend);
    pages::devices::wire(window, backend);
    pages::render::wire(window, backend);
    pages::jobs::wire(window, backend);
    pages::library::wire(window, backend);
    pages::log::wire(window, backend);
    pages::settings::wire(window, backend);
    pages::worker_mode::wire(window, backend);
    pages::tools::wire(window, backend);
    pages::wizard::wire(window, backend.writes().local());
    pages::pair::wire(window, backend);
}

/// Connects the top bar, the wizard hand-off and the "More" menu.
fn wire_shell(
    window: &AppWindow,
    local: &Arc<LocalBackend>,
    folder: &CoordinatorFolder,
    writes: &WriteQueue,
) {
    let shell = window.global::<ShellState>();

    let toggle_local = Arc::clone(local);
    let toggle_folder = folder.clone();
    shell.on_stop_start(move || match toggle_local.state() {
        CoordinatorState::Running => toggle_local.stop(),
        CoordinatorState::Stopped | CoordinatorState::Error(_) => {
            start_local(&toggle_local, &toggle_folder);
        }
        CoordinatorState::Starting | CoordinatorState::Stopping => {}
    });
    wire_run_here(window, local, folder, writes);

    // The Devices page's "Connect a device" opens the pairing dialog on the phone tab.
    let weak = window.as_weak();
    window.global::<DevicesState>().on_connect_device(move || {
        if let Some(window) = weak.upgrade()
            && window.global::<ShellState>().get_can_pair()
        {
            window.global::<PairState>().invoke_open_requested(0);
        }
    });

    let data_dir = folder.data_dir().to_path_buf();
    shell.on_open_data_folder(move || open_folder(&data_dir));
    // The More menu's Quit ends the event loop like the tray's Quit; the coordinator is
    // stopped after the loop returns, with the window already gone.
    let quit_weak = window.as_weak();
    shell.on_quit(move || quit(&quit_weak));
}

/// Connects the top bar's "Run a coordinator here" and its confirm dialog.
fn wire_run_here(
    window: &AppWindow,
    local: &Arc<LocalBackend>,
    folder: &CoordinatorFolder,
    writes: &WriteQueue,
) {
    let (switch_local, switch_folder) = (Arc::clone(local), folder.clone());
    let writes = writes.clone();
    let (start_backend, start_folder) = (Arc::clone(local), folder.clone());
    shell::wire_run_here(
        window,
        RunHereActions {
            step: Box::new(|window| {
                let current = settings::current();
                let joined = window.global::<WorkerModeState>().get_phase() > 0;
                (
                    shell::run_here_step(current.run, joined),
                    current.worker_coordinator_name,
                )
            }),
            switch: Box::new(move |window| {
                let (local, folder) = (Arc::clone(&switch_local), switch_folder.clone());
                switch_to_here_with(window, &writes, move || {
                    start_local_once_stopped(&local, &folder);
                });
            }),
            start: Box::new(move || start_local_once_stopped(&start_backend, &start_folder)),
        },
    );
}

/// [`start_local`], after a stop that is going on: a join that was being prepared may just
/// have stopped the coordinator.
fn start_local_once_stopped(local: &Arc<LocalBackend>, folder: &CoordinatorFolder) {
    let folder = folder.clone();
    local.launch_once_stopped(move |local| start_local(local, &folder));
}

/// "Run a coordinator here": ends a join that is active or being prepared, saves that this
/// computer runs a coordinator (after the writes queued before) and then calls `start`, which
/// starts it.
///
/// A save that fails starts nothing and shows in the banner. Public so a window check can run
/// it with its own start step.
pub fn switch_to_here_with(
    window: &AppWindow,
    writes: &WriteQueue,
    start: impl FnOnce() + Send + 'static,
) {
    let worker = window.global::<WorkerModeState>();
    // The newest choice wins: what the Help page was preparing is dropped.
    worker.invoke_cancel_preparation();
    if worker.get_phase() > 0 {
        worker.invoke_stop();
    }
    let queued = writes.run(
        &window.as_weak(),
        || settings::update(|s| s.run = RunMode::Here),
        move |window, saved| match saved {
            Ok(()) => {
                window.global::<ShellState>().set_runs_here(true);
                start();
            }
            Err(e) => show_not_switched(window, &e),
        },
    );
    if let Err(e) = queued {
        show_not_switched(window, &could_not_start(&e));
    }
}

/// The banner of a "Run a coordinator here" that could not be saved.
fn show_not_switched(window: &AppWindow, reason: &str) {
    let shell = window.global::<ShellState>();
    shell.set_banner_text(
        format!("This computer could not be set to run a coordinator: {reason}").into(),
    );
    shell.set_banner_tone(2);
}

/// Quits the program: the window goes first, so it does not sit frozen while the coordinator
/// shuts down (up to the shutdown deadline) after the event loop ends.
fn quit(window: &slint::Weak<AppWindow>) {
    if let Some(window) = window.upgrade()
        && let Err(e) = window.hide()
    {
        tracing::warn!("could not hide the window: {e}");
    }
    let _ = slint::quit_event_loop();
}

/// Starts the local coordinator with the current settings, unless this computer is set to help
/// another coordinator (or to monitor) instead. Settings that cannot start a coordinator put
/// the backend into the problem state, so the banner says why; a failure to start shows there
/// too.
fn start_local(local: &LocalBackend, folder: &CoordinatorFolder) {
    start_with(local, folder, |args| local.start(args));
}

/// The start the window makes when it opens without the wizard. This run may have taken the
/// single-instance lock while the one before it still stops its coordinator, so the start waits
/// for a held port ([`start_wait`]).
fn start_at_launch<T: ThreadStarter>(
    local: &LocalBackend,
    folder: &CoordinatorFolder,
    launch: &start_wait::Launch<T>,
) {
    start_with(local, folder, |args| {
        start_wait::start_behind_previous_run(launch, args);
    });
}

/// [`start_local`] with the step that starts the coordinator given `launch`, which gets the
/// arguments built from the settings.
fn start_with(local: &LocalBackend, folder: &CoordinatorFolder, launch: impl FnOnce(ServeArgs)) {
    let current = settings::current();
    if !current.runs_here() {
        tracing::info!(
            "this computer runs no coordinator (monitor or help mode): not starting one"
        );
        return;
    }
    launch_prepared(local, current.serve_args(folder.data_dir()), launch);
}

/// Launches with the arguments that were built, or puts the reason they could not be built
/// where the banner shows it.
fn launch_prepared(
    local: &LocalBackend,
    prepared: Result<ServeArgs, String>,
    launch: impl FnOnce(ServeArgs),
) {
    match prepared {
        Ok(args) => launch(args),
        Err(e) => {
            tracing::error!("could not prepare the coordinator's start: {e}");
            local.fail_start(e);
        }
    }
}

/// After the wizard has written its setup (the settings are live then): follows its login
/// choice and starts the coordinator.
fn start_after_wizard(local: &LocalBackend, folder: &CoordinatorFolder, writes: &WriteQueue) {
    sync_autostart(writes);
    start_local(local, folder);
}

/// Makes a finished wizard start the coordinator: the finish handler runs the hook once the
/// setup is written.
fn wire_wizard_start(local: &Arc<LocalBackend>, folder: &CoordinatorFolder, writes: &WindowWrites) {
    let (local, folder) = (Arc::clone(local), folder.clone());
    let writes = writes.local().clone();
    pages::wizard::set_written_hook(move || start_after_wizard(&local, &folder, &writes));
}

// The tray icon's wiring and what closing the window does.
pub mod tray_wire;
// The quit sequence that runs after the event loop.
pub mod session_end;
// Starting the coordinator behind a run that is still shutting down.
mod start_wait;

#[cfg(test)]
mod tests;
