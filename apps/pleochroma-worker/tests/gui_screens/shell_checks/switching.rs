//! Window checks of the coordinator switcher: the first list comes from a helper thread, a new
//! choice drops an open that is still on its way, and a real switch starts the shader card over.
//! They wire the switcher the way the program does, over a saved list and backends of their own.

use super::{DISMISS, STEPS, building, press_labelled};
use crate::gui_parts::{expect, labelled, until, window};
use pleochroma_worker::{
    blocks::lock::lock,
    control::backend::{
        AccessRole, Capabilities, CoordinatorBackend, CoordinatorState, CoordinatorStatus,
    },
    gui::{
        app::{ActiveBackend, AppWindow, ShaderCardState, ShellState, SwitcherState},
        local::LocalBackend,
        shader_cache,
        shell::{self, ShellEnv, ShellTracker},
        switcher::{self, Apply, SavedSource, Sources},
    },
    settings::remotes::{RemoteEntry, RemoteId},
    test_support::gui::FakeBackend,
};
use slint::{ComponentHandle, Model};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use uiprobe::prelude::*;

/// How long a check waits, in real time, for a helper thread.
const WAIT: Duration = Duration::from_secs(10);

/// A finding of these checks.
fn finding(what: &str) -> Finding {
    Finding::simple("switcher", what.to_owned())
}

/// A saved coordinator named "Garage", told apart from others by its id and address alone.
fn entry(id: &str, addresses: Vec<String>) -> RemoteEntry {
    RemoteEntry {
        id: RemoteId(id.to_owned()),
        name: "Garage".to_owned(),
        addresses,
        role: AccessRole::Admin,
        ca_fingerprint: "ab".repeat(32),
        last_seen: None,
    }
}

/// The ids of the switcher's rows (this computer's is empty).
fn row_ids(window: &AppWindow) -> Vec<String> {
    let rows = window.global::<SwitcherState>().get_rows();
    rows.iter().map(|row| row.id.to_string()).collect()
}

/// The id of the selected row.
fn selected_row(window: &AppWindow) -> Option<String> {
    let rows = window.global::<SwitcherState>().get_rows();
    rows.iter()
        .find(|row| row.selected)
        .map(|row| row.id.to_string())
}

/// What a check sees of a saved list whose first read is held.
struct HeldRead {
    entered: mpsc::Receiver<()>,
    release: mpsc::Sender<()>,
    on_ui: Arc<AtomicBool>,
}

/// A saved list whose first read waits to be released and then answers "old"; every later read
/// answers "new" at once. A first read on the caller's thread is noted and answers at once, so
/// the check fails instead of hanging.
fn held_first_read() -> (SavedSource, HeldRead) {
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel::<()>();
    let (entered_tx, release_rx) = (Mutex::new(entered_tx), Mutex::new(release_rx));
    let on_ui = Arc::new(AtomicBool::new(false));
    let noted = Arc::clone(&on_ui);
    let (ui, reads) = (thread::current().id(), AtomicUsize::new(0));
    let saved: SavedSource = Box::new(move || {
        if reads.fetch_add(1, Ordering::SeqCst) > 0 {
            return vec![entry("new", Vec::new())];
        }
        if thread::current().id() == ui {
            noted.store(true, Ordering::SeqCst);
        } else {
            let _ = lock(&entered_tx).send(());
            let _ = lock(&release_rx).recv_timeout(WAIT);
        }
        vec![entry("old", Vec::new())]
    });
    let held = HeldRead {
        entered,
        release,
        on_ui,
    };
    (saved, held)
}

/// A window wired over `saved` with the program's delivery; the receiver gets a message for
/// every answer that was queued for the window.
fn wired_over(saved: SavedSource) -> Result<(AppWindow, mpsc::Receiver<()>), Finding> {
    let window = window(0)?;
    let local = LocalBackend::new();
    let active = ActiveBackend::new(local.clone());
    let (queued_tx, queued) = mpsc::channel();
    let queued_tx = Mutex::new(queued_tx);
    let sources = Sources {
        saved,
        open: Box::new(|_| Arc::new(FakeBackend::new(CoordinatorState::Running))),
        deliver: Box::new(move |weak, apply| {
            let _ = weak.upgrade_in_event_loop(move |window| apply(Some(&window)));
            let _ = lock(&queued_tx).send(());
        }),
    };
    // The window's callbacks keep the switcher alive.
    let _ = switcher::wire_with(&window, &active, &local, sources);
    Ok((window, queued))
}

/// Waits until what was queued for the window before this call has run.
fn drained() -> Result<(), Finding> {
    let ran = Arc::new(AtomicBool::new(false));
    let mark = Arc::clone(&ran);
    slint::invoke_from_event_loop(move || mark.store(true, Ordering::SeqCst))
        .map_err(|error| finding(&format!("the marker was not queued: {error}")))?;
    until("the event loop runs a marker", || {
        ran.load(Ordering::SeqCst)
    })
}

/// Wiring the switcher shows this computer's row and returns while
/// the saved list is still being read on a helper thread; the saved row follows. A list asked
/// for later wins over the first one when the first answers last. Fails when the wiring reads
/// the list itself, never reads it, or lets the late first list replace the newer one.
pub(super) fn first_list_loads_off_the_window_thread() -> Result<(), Finding> {
    let (saved, held) = held_first_read();
    let (window, _queued) = wired_over(saved)?;
    expect(
        !held.on_ui.load(Ordering::SeqCst),
        "the first saved list was read on the window thread",
    )?;
    expect(
        row_ids(&window) == [""],
        "this computer's row is not there alone while the list is read",
    )?;
    held.entered
        .recv_timeout(WAIT)
        .map_err(|_| finding("the saved list was never read"))?;
    drained()?;
    held.release
        .send(())
        .map_err(|_| finding("the held read gave up"))?;
    until("the saved row appears", || row_ids(&window) == ["", "old"])?;

    let (saved, held) = held_first_read();
    let (window, queued) = wired_over(saved)?;
    held.entered
        .recv_timeout(WAIT)
        .map_err(|_| finding("the saved list was never read"))?;
    window.global::<SwitcherState>().invoke_opened();
    until("the newer list appears", || row_ids(&window) == ["", "new"])?;
    held.release
        .send(())
        .map_err(|_| finding("the held read gave up"))?;
    // The refresh, the probe and the held first list: three answers for the window.
    let mut answers = 0;
    until("the late first list is queued", || {
        answers += queued.try_iter().count();
        answers == 3
    })?;
    drained()?;
    expect(
        row_ids(&window) == ["", "new"],
        "the late first list replaced a newer one",
    )
}

/// Every backend a [`Rig`] opened, with the id it was opened for.
type Opened = Arc<Mutex<Vec<(String, Arc<FakeBackend>)>>>;

/// A window over two saved coordinators "a" and "b" that differ in id and address alone, with
/// every answer for the window held until the check applies it.
struct Rig {
    window: AppWindow,
    local: Arc<LocalBackend>,
    active: ActiveBackend,
    opened: Opened,
    held: mpsc::Receiver<Apply>,
}

impl Rig {
    fn new() -> Result<Self, Finding> {
        let window = window(0)?;
        let local = LocalBackend::new();
        let active = ActiveBackend::new(local.clone());
        let opened: Opened = Arc::default();
        let record = Arc::clone(&opened);
        let (held_tx, held) = mpsc::channel();
        let held_tx = Mutex::new(held_tx);
        let sources = Sources {
            saved: Box::new(|| {
                vec![
                    entry("a", vec!["10.0.0.1:7878".to_owned()]),
                    entry("b", vec!["10.0.0.2:7878".to_owned()]),
                ]
            }),
            open: Box::new(move |id| {
                let backend = Arc::new(FakeBackend::with_capabilities(
                    CoordinatorState::Running,
                    Capabilities::admin(),
                ));
                let mut status =
                    CoordinatorStatus::minimal("Garage", "0", 45, CoordinatorState::Running);
                status.shader_cache = building();
                backend.set_status(status);
                lock(&record).push((id.0.clone(), Arc::clone(&backend)));
                backend
            }),
            deliver: Box::new(move |_, apply| {
                let _ = lock(&held_tx).send(apply);
            }),
        };
        // The window's callbacks keep the switcher alive.
        let _ = switcher::wire_with(&window, &active, &local, sources);
        let rig = Self {
            window,
            local,
            active,
            opened,
            held,
        };
        // The first saved list.
        rig.apply_next()?;
        Ok(rig)
    }

    /// The next answer for the window.
    fn next(&self) -> Result<Apply, Finding> {
        self.held
            .recv_timeout(WAIT)
            .map_err(|_| finding("a helper thread did not answer"))
    }

    fn apply_next(&self) -> Result<(), Finding> {
        self.next()?(Some(&self.window));
        Ok(())
    }

    /// Picks the row `id` the way the list does.
    fn pick(&self, id: &str) {
        self.window
            .global::<SwitcherState>()
            .invoke_picked(id.into());
    }

    /// Picks `id` and applies the opened backend and the new list.
    fn install(&self, id: &str) -> Result<(), Finding> {
        self.pick(id);
        self.apply_next()?;
        self.apply_next()
    }

    /// The backend opened for `id`, which must have been opened exactly once.
    fn backend(&self, id: &str) -> Result<Arc<dyn CoordinatorBackend>, Finding> {
        let mut found: Vec<_> = lock(&self.opened)
            .iter()
            .filter(|(for_id, _)| for_id == id)
            .map(|(_, backend)| Arc::clone(backend))
            .collect();
        let (Some(backend), true) = (found.pop(), found.is_empty()) else {
            return Err(finding(&format!("{id} was not opened exactly once")));
        };
        Ok(backend)
    }

    /// Fails unless the pages, the shell and the list show the coordinator "a".
    fn shows_a(&self) -> Result<(), Finding> {
        expect(
            Arc::ptr_eq(&self.active.get(), &self.backend("a")?),
            "the pages no longer talk to the first backend of a",
        )?;
        let shell = self.window.global::<ShellState>();
        expect(
            shell.get_coordinator_name() == "Garage"
                && shell.get_coordinator_place() == "Remote \u{b7} 10.0.0.1",
            "the shell does not name a",
        )?;
        expect(
            selected_row(&self.window).as_deref() == Some("a"),
            "the row of a is not selected",
        )
    }
}

/// With "a" shown, "b" picked and opened but not yet applied, a new
/// pick of "a" or of this computer wins: the late "b" changes nothing and "a" is not opened
/// again. Without the second pick "b" is installed. Fails when picking the shown row does not
/// outdate the pending open, or when the late answer is applied all the same.
pub(super) fn picking_the_shown_coordinator_drops_a_pending_open() -> Result<(), Finding> {
    let rig = Rig::new()?;
    rig.install("a")?;
    let dialogs = rig.window.global::<SwitcherState>();
    dialogs.set_forget_open(true);
    let shell = rig.window.global::<ShellState>();
    let epoch = shell.get_coordinator_epoch();
    rig.pick("b");
    let late = rig.next()?;
    rig.pick("a");
    late(Some(&rig.window));
    rig.shows_a()?;
    rig.backend("b")?;
    expect(
        dialogs.get_forget_open() && shell.get_coordinator_epoch() == epoch,
        "the dropped answer closed the dialogs",
    )?;

    let rig = Rig::new()?;
    rig.install("a")?;
    rig.pick("b");
    let late = rig.next()?;
    rig.pick("");
    late(Some(&rig.window));
    rig.apply_next()?;
    let local: Arc<dyn CoordinatorBackend> = rig.local.clone();
    expect(
        Arc::ptr_eq(&rig.active.get(), &local),
        "the late answer replaced this computer",
    )?;
    expect(
        selected_row(&rig.window).as_deref() == Some(""),
        "this computer's row is not selected",
    )?;

    let rig = Rig::new()?;
    rig.install("a")?;
    rig.install("b")?;
    expect(
        Arc::ptr_eq(&rig.active.get(), &rig.backend("b")?),
        "a pick that nothing outdated did not install b",
    )
}

/// Refreshes the shell with the shown coordinator's snapshot and says whether the card is up.
fn card_after_refresh(rig: &Rig, env: &ShellEnv, tracker: &mut ShellTracker) -> bool {
    shell::refresh(&rig.window, env, &rig.active.get().status(), tracker);
    pump(150);
    rig.window.global::<ShaderCardState>().get_visible()
}

/// A card dismissed on coordinator "a" stays down there,
/// and is up again at the first look at "b", which has the same name, access level and build,
/// with no idle status in between. Fails when the shell's tracker is not reset on a switch, or
/// when `remote_key` does not tell the two apart by the switcher's epoch.
pub(super) fn a_real_switch_starts_the_shader_card_over() -> Result<(), Finding> {
    let rig = Rig::new()?;
    let env = ShellEnv {
        local: Arc::clone(&rig.local),
        backend: rig.active.clone(),
    };
    let mut tracker = ShellTracker::default();
    shader_cache::wire(&rig.window, &tracker.shader_card);

    rig.install("a")?;
    expect(
        card_after_refresh(&rig, &env, &mut tracker),
        "the build of a does not put the card up",
    )?;
    press_labelled(&rig.window, DISMISS)?;
    for _ in 0..2 {
        expect(
            !card_after_refresh(&rig, &env, &mut tracker),
            "the dismissed card of a came back",
        )?;
    }

    rig.install("b")?;
    expect(
        Arc::ptr_eq(&rig.active.get(), &rig.backend("b")?),
        "b is not shown",
    )?;
    expect(
        card_after_refresh(&rig, &env, &mut tracker),
        "b started with the card dismissed on a",
    )?;
    expect(
        rig.window.global::<ShaderCardState>().get_progress_text() == "3 of 40"
            && !labelled(&rig.window, STEPS).is_empty(),
        "the card of b does not show its progress",
    )?;
    press_labelled(&rig.window, DISMISS)?;
    expect(
        !card_after_refresh(&rig, &env, &mut tracker),
        "dismiss does not work for b",
    )
}
