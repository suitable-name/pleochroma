//! Window checks of the order of the settings writes: every write of this computer's settings
//! goes through one queue of the window, a remote coordinator's through another. They run in the
//! `gui_screens` harness (`cargo test -p pleochroma-worker --test gui_screens -- writes_`).

use super::{
    gui_parts::{Check, expect, until, window},
    s,
};
use pleochroma_worker::{
    blocks::{lock::lock, thread_start::spawn_named},
    control::backend::{CoordinatorBackend, CoordinatorState},
    gui::{
        app::{
            ActiveBackend, LibraryState, RenderState, SettingsState, ShellState, WorkerModeState,
            session_end, switch_to_here_with,
        },
        local::LocalBackend,
        pages::{
            library::{self, LibrarySaver},
            render, settings as settings_page, worker_mode,
        },
        util::write_queue::{WriteQueue, Writes},
    },
    settings::{self, CoordinatorSettings, RunMode},
    test_support::{TempDir, gui::FakeBackend, server::empty_library},
};
use slint::ComponentHandle;
use std::{
    cell::Cell,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use uiprobe::prelude::*;

/// Every check, in the order it runs.
pub const CHECKS: [Check; 6] = [
    (
        "writes_run_here_saves_the_mode_stops_the_join_and_starts",
        run_here_switches,
    ),
    (
        "writes_a_held_help_write_of_run_ends_before_run_here",
        held_run_write_ends_before_run_here,
    ),
    (
        "writes_every_page_writes_on_the_window_queue",
        every_page_uses_the_window_queue,
    ),
    (
        "writes_the_newest_library_choice_wins",
        newest_library_choice_wins,
    ),
    (
        "writes_a_held_remote_write_holds_back_no_local_one",
        held_remote_write_holds_back_nothing,
    ),
    (
        "writes_quit_writes_the_queued_local_change",
        quit_writes_the_local_queue,
    ),
];

/// A settings store on a file of its own; the defaults on another file afterwards.
pub struct Store(pub TempDir);

impl Store {
    pub(super) fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        let _ = settings::init(dir.join("coordinator.toml"));
        Self(dir)
    }

    /// What the settings file holds now.
    pub(super) fn on_disk(&self) -> CoordinatorSettings {
        CoordinatorSettings::load(&self.0.join("coordinator.toml")).settings
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = settings::init(self.0.join("defaults.toml"));
    }
}

pub fn save(change: impl FnOnce(&mut CoordinatorSettings)) -> Result<(), Finding> {
    settings::update(change).map_err(|e| Finding::simple("writes", e))
}

/// A fake coordinator of this computer, as the window's active one.
pub fn fake() -> (Arc<FakeBackend>, ActiveBackend) {
    let backend = Arc::new(FakeBackend::new(CoordinatorState::Running));
    let active = ActiveBackend::new(Arc::clone(&backend) as Arc<dyn CoordinatorBackend>);
    (backend, active)
}

/// Keeps `queue` busy until the returned sender sends (or ten seconds pass).
pub fn hold(queue: &WriteQueue) -> Result<mpsc::Sender<()>, Finding> {
    let (release, gate) = mpsc::channel::<()>();
    queue
        .write("held", move || {
            let _ = gate.recv_timeout(Duration::from_secs(10));
        })
        .map_err(|e| Finding::simple("writes", e.to_string()))?;
    Ok(release)
}

/// Whether the fake was given an `apply_settings`.
fn applied(backend: &FakeBackend) -> bool {
    backend
        .calls()
        .iter()
        .any(|call| call.starts_with("apply_settings:"))
}

/// Run a coordinator here saves this computer's mode, stops an active join, shows
/// Start again and starts. Fails when the mode is not switched or the join keeps running.
fn run_here_switches() -> Result<(), Finding> {
    let _store = Store::new("t7d-run-here");
    save(|s| s.run = RunMode::Monitor)?;
    let (_, active) = fake();
    let window = window(0)?;
    window.global::<ShellState>().set_runs_here(false);
    let worker = window.global::<WorkerModeState>();
    worker.set_phase(1);
    let stops = Rc::new(Cell::new(0));
    let counted = Rc::clone(&stops);
    worker.on_stop(move || counted.set(counted.get() + 1));
    let started = Arc::new(AtomicUsize::new(0));
    let starts = Arc::clone(&started);
    switch_to_here_with(&window, active.writes().local(), move || {
        starts.fetch_add(1, Ordering::SeqCst);
    });
    until("the start follows the save", || {
        started.load(Ordering::SeqCst) > 0
    })?;
    expect(settings::current().run == RunMode::Here, "run is not here")?;
    expect(
        window.global::<ShellState>().get_runs_here(),
        "Start is not back",
    )?;
    expect(stops.get() == 1, "the active join was not stopped")?;
    expect(started.load(Ordering::SeqCst) == 1, "not one start")
}

/// A write of `run` that the Help page queued earlier and that is still waiting does not land
/// after "Run here". Fails when the switch writes on the UI thread or on another queue.
fn held_run_write_ends_before_run_here() -> Result<(), Finding> {
    let store = Store::new("t7d-held-run");
    let (_, active) = fake();
    let window = window(0)?;
    let release = hold(active.writes().local())?;
    active
        .writes()
        .local()
        .write("help-write", || {
            let _ = settings::update(|s| s.run = RunMode::Worker);
        })
        .map_err(|e| Finding::simple("writes", e.to_string()))?;
    let started = Arc::new(AtomicUsize::new(0));
    let starts = Arc::clone(&started);
    switch_to_here_with(&window, active.writes().local(), move || {
        starts.fetch_add(1, Ordering::SeqCst);
    });
    pump(200);
    expect(
        started.load(Ordering::SeqCst) == 0,
        "the coordinator was started before the mode was saved",
    )?;
    let _ = release.send(());
    until("the switch is done", || started.load(Ordering::SeqCst) == 1)?;
    expect(
        store.on_disk().run == RunMode::Here,
        "the older write of the Help page landed last",
    )
}

/// Settings, Help, Library and the own lane of Render computers all wait behind a write held
/// on the window's queue. Fails when one of them writes on a thread or queue of its own.
fn every_page_uses_the_window_queue() -> Result<(), Finding> {
    let store = Store::new("t7d-one-queue");
    let library_file = empty_library(&store.0, "library.sqlite");
    save(|s| {
        s.library = Some(library_file.clone());
        s.general.close_to_tray = true;
        s.worker_slots = 2;
    })?;
    let (backend, active) = fake();
    let settings_window = window(5)?;
    settings_page::wire(&settings_window, &active);
    let help_window = window(7)?;
    worker_mode::wire(&help_window, &active);
    let library_window = window(4)?;
    library::wire(&library_window, &active);
    let render_window = window(2)?;
    render::wire(&render_window, &active);
    let release = hold(active.writes().local())?;
    settings_window
        .global::<SettingsState>()
        .invoke_set_bool(s("close_to_tray"), false);
    help_window.global::<WorkerModeState>().invoke_set_slots(5);
    library_window
        .global::<LibraryState>()
        .invoke_clear_library();
    render_window
        .global::<RenderState>()
        .invoke_set_enabled(true);
    pump(300);
    let held = store.on_disk();
    expect(
        held.general.close_to_tray && held.worker_slots == 2 && held.library.is_some(),
        "a page wrote past the held queue",
    )?;
    expect(
        !applied(&backend),
        "the own lane was applied past the held queue",
    )?;
    let _ = release.send(());
    until("every held write lands", || {
        let now = store.on_disk();
        !now.general.close_to_tray
            && now.worker_slots == 5
            && now.library.is_none()
            && applied(&backend)
    })
}

/// "Rendering only" then a picked library ends with the library, and a library picked before
/// "Rendering only", whose check still runs, is not saved over it. Fails when the saves race.
fn newest_library_choice_wins() -> Result<(), Finding> {
    let store = Store::new("t7d-library-order");
    let library_file = empty_library(&store.0, "library.sqlite");
    let calls = Arc::new(Mutex::new(Vec::<Option<PathBuf>>::new()));
    let seen = Arc::clone(&calls);
    let saver: LibrarySaver = Arc::new(move |choice| {
        lock(&seen).push(choice.clone());
        settings::update(move |s| s.library = choice)
    });
    let (_, active) = fake();
    let window = window(4)?;
    library::wire_with(&window, &active, Arc::clone(&saver));
    let state = window.global::<LibraryState>();
    let release = hold(active.writes().local())?;
    state.invoke_clear_library();
    library::check_then_save(&window, &active, library_file.clone(), &saver);
    let _ = release.send(());
    until("both choices are saved", || lock(&calls).len() == 2)?;
    expect(
        store.on_disk().library == Some(library_file.clone()),
        "Rendering only landed after the picked library",
    )?;
    lock(&calls).clear();
    library::check_then_save(&window, &active, library_file, &saver);
    state.invoke_clear_library();
    until("Rendering only is saved", || !lock(&calls).is_empty())?;
    // Time for the older check to come back.
    for _ in 0..20 {
        pump(10);
        thread::sleep(Duration::from_millis(10));
    }
    expect(
        *lock(&calls) == [None] && store.on_disk().library.is_none(),
        "the older pick was saved over Rendering only",
    )
}

/// A change of a remote coordinator that waits for its answer holds back no write of this
/// computer. Fails when both share a queue.
fn held_remote_write_holds_back_nothing() -> Result<(), Finding> {
    let store = Store::new("t7d-held-remote");
    save(|s| s.general.close_to_tray = true)?;
    let (backend, active) = fake();
    backend.set_remote(true);
    let gate = backend.hold_apply();
    let render_window = window(2)?;
    render::wire(&render_window, &active);
    let settings_window = window(5)?;
    settings_page::wire(&settings_window, &active);
    render_window
        .global::<RenderState>()
        .invoke_set_enabled(true);
    settings_window
        .global::<SettingsState>()
        .invoke_set_bool(s("close_to_tray"), false);
    let local = until("the local write lands", || {
        !store.on_disk().general.close_to_tray
    });
    let remote_waits = !applied(&backend);
    gate.release();
    local?;
    expect(remote_waits, "the remote call was not waiting")?;
    until("the remote change arrives", || applied(&backend))
}

/// Closing writes what is queued for this computer, while a remote call still waits, and the
/// quit sequence does so before it returns. Fails when a queued write is dropped at close or
/// the close waits for the remote computer first.
fn quit_writes_the_local_queue() -> Result<(), Finding> {
    let store = Store::new("t7d-quit-writes");
    save(|s| {
        s.general.close_to_tray = true;
        s.general.update_check = true;
    })?;
    let (backend, active) = fake();
    backend.set_remote(true);
    let gate = backend.hold_apply();
    let render_window = window(2)?;
    render::wire(&render_window, &active);
    render_window
        .global::<RenderState>()
        .invoke_set_enabled(true);
    let local = active.writes().local();
    let release = hold(local)?;
    local
        .write("queued", || {
            let _ = settings::update(|s| s.general.close_to_tray = false);
        })
        .map_err(|e| Finding::simple("writes", e.to_string()))?;
    let releaser = spawn_named("releaser", move || {
        thread::sleep(Duration::from_millis(200));
        let _ = release.send(());
        // The remote call is let go of well after the local queue has been written.
        thread::sleep(Duration::from_secs(1));
        gate.release();
    })
    .expect("the system starts the thread");
    active.writes().close_local();
    let written = !store.on_disk().general.close_to_tray;
    let remote_waited = !applied(&backend);
    session_end::shut_down(None, &LocalBackend::new(), active.writes());
    let sent = applied(&backend);
    let _ = releaser.join();
    expect(
        written,
        "a queued local write was not on disk after the close",
    )?;
    expect(remote_waited, "the local close waited for the remote call")?;
    expect(sent, "the quit did not send the queued remote change")?;
    quit_sequence_writes_what_is_queued(&store)
}

/// The second half: the quit sequence itself writes a local change that is still queued.
fn quit_sequence_writes_what_is_queued(store: &Store) -> Result<(), Finding> {
    let (_, active) = fake();
    let release = hold(active.writes().local())?;
    active
        .writes()
        .local()
        .write("queued", || {
            let _ = settings::update(|s| s.general.update_check = false);
        })
        .map_err(|e| Finding::simple("writes", e.to_string()))?;
    let releaser = spawn_named("releaser", move || {
        thread::sleep(Duration::from_millis(200));
        let _ = release.send(());
    })
    .expect("the system starts the thread");
    session_end::shut_down(None, &LocalBackend::new(), active.writes());
    let written = !store.on_disk().general.update_check;
    let _ = releaser.join();
    expect(
        written,
        "the quit returned before the queued write was on disk",
    )
}
