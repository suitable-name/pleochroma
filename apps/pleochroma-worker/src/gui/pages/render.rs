//! The Render computers page: fills `RenderState` from the coordinator status (the one status
//! feed, [`crate::gui::util::timer`], hands it a snapshot while the page is shown) and answers
//! its callbacks.
//!
//! The page has this computer's own render lane (the "Render on this computer" switch, the
//! GPU and CPU mode and the CPU threads), the render computers joined now (with Disconnect),
//! the render computers that are allowed to join, and the total capacity. The own lane's
//! controls build a [`SettingsPatch`] (`render_enabled`, `render_mode`, `render_threads`) and
//! Disconnect calls `disconnect_worker`. Both can take a moment, so they run off the UI thread
//! and report back to the window: the own lane's changes on the window's write queue
//! ([`crate::gui::util::write_queue`], in order with every other settings write), the rest one
//! after the other on a helper thread of the page. That helper thread belongs to the
//! window: the window's callbacks hold its owner ([`WindowWorker`]), which stops and joins it
//! when the window is destroyed, and the quit path stops and joins it too. Only what answers at
//! once is read on the
//! UI thread: the status snapshot, `capabilities()`, `status()` and the event queue of the
//! "Add a render computer" dialog; the clipboard has a thread of its own
//! ([`crate::gui::util::clipboard_thread`]). Times are relative ("Connected for 12 min"), so no
//! time zone is needed.
//!
//! The own lane's controls show the saved setting ([`super::restart_note::own_lane`]), never the
//! running value, so a change the owner made stays where it was put and a stopped coordinator
//! shows what is saved. A running coordinator takes the three settings at once; a setting that
//! still waits for a restart shows the note of [`super::restart_note`].
//!
//! "Add a render computer" is in [`super::render_add`], the rows and words in
//! [`super::render_rows`].

use super::{
    self as pages,
    render_add::{add_tick, wire_add_dialog},
    render_rows::{
        allowed_rows, capacity_text, connected_rows, fingerprint_of_row, logical_threads,
        mode_from_index, mode_index, own_state,
    },
    restart_note,
};
use crate::{
    control::{
        backend::{CoordinatorBackend, CoordinatorStatus, Fingerprint, SettingsPatch},
        status::unix_now,
    },
    gui::{
        app::{ActiveBackend, AppWindow, RcAllowedRow, RcConnectedRow, RenderState, ShellState},
        util::{
            rows::sync_rows, shown::ShownCoordinator, timer, window_worker::WindowWorker,
            write_queue::Writes,
        },
    },
    settings,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

thread_local! {
    /// The coordinator the page showed last: another one closes the Rename and Remove access
    /// dialogs, which are about a computer of the old one.
    static SHOWN: RefCell<ShownCoordinator> = const { RefCell::new(ShownCoordinator::new()) };

    /// How many changes of the own lane are still being applied. While it is not zero the
    /// refresh leaves the own lane's controls alone, so a click does not flicker back; when
    /// the last one is applied the controls show the saved value, which is the chosen one.
    static IN_FLIGHT: Cell<u32> = const { Cell::new(0) };
}

/// Something the helper thread does for the page.
enum Job {
    /// Apply a change of the own lane.
    Apply(SettingsPatch),
    /// Disconnect a joined render computer.
    Disconnect(Fingerprint),
    /// Rename an allowed render computer (addressed by fingerprint) to the new name.
    Rename(Fingerprint, String),
    /// Remove an allowed render computer's access (addressed by fingerprint).
    Revoke(Fingerprint),
}

/// A [`Job`] and the coordinator the window showed when it was clicked. The helper thread runs
/// it on that coordinator even when the window has switched to another one in the meantime.
struct Queued {
    backend: Arc<dyn CoordinatorBackend>,
    job: Job,
}

impl Queued {
    /// Runs the job on the coordinator taken at submit.
    fn run(self) -> Result<(), String> {
        match self.job {
            Job::Apply(patch) => self.backend.apply_settings(&patch),
            Job::Disconnect(fp) => self.backend.disconnect_worker(&fp),
            Job::Rename(fp, name) => self.backend.rename(&fp, &name),
            Job::Revoke(fp) => self.backend.revoke(&fp),
        }
    }
}

/// The row models of the page.
struct Models {
    /// Joined render computers.
    connected: Rc<VecModel<RcConnectedRow>>,
    /// Allowed render computers.
    allowed: Rc<VecModel<RcAllowedRow>>,
}

/// Connects the Render computers page of `window` to `backend`: shows the current state at
/// once, refreshes it every second, and wires the own lane's controls and Disconnect.
pub fn wire(window: &AppWindow, backend: &ActiveBackend) {
    let state = window.global::<RenderState>();
    let models = Models {
        connected: Rc::new(VecModel::default()),
        allowed: Rc::new(VecModel::default()),
    };
    state.set_connected(ModelRc::from(Rc::clone(&models.connected)));
    state.set_allowed(ModelRc::from(Rc::clone(&models.allowed)));
    state.set_max_threads(logical_threads());

    let jobs = spawn_helper(window);
    wire_own_lane(window, backend, &jobs);
    wire_remote_computers(window, backend, &jobs);
    wire_add_dialog(window, backend);

    refresh(window, backend, &backend.get().status(), &models);
    // The one status feed hands the page a snapshot, and only while the page is shown.
    let weak = window.as_weak();
    let backend = backend.clone();
    timer::register_page(
        pages::RENDER,
        Rc::new(move |status: &CoordinatorStatus| {
            if let Some(window) = weak.upgrade() {
                refresh(&window, &backend, status, &models);
                add_tick(&window);
            }
        }),
    );
}

/// Wires this computer's render switch, mode and thread count to the write queue.
fn wire_own_lane(window: &AppWindow, backend: &ActiveBackend, jobs: &Rc<WindowWorker<Queued>>) {
    let state = window.global::<RenderState>();
    state.on_set_enabled({
        let jobs = Rc::clone(jobs);
        let weak = window.as_weak();
        let backend = backend.clone();
        move |on| {
            submit(
                &weak,
                &jobs,
                &backend,
                Job::Apply(SettingsPatch {
                    render_enabled: Some(on),
                    ..SettingsPatch::default()
                }),
            );
        }
    });
    state.on_set_mode({
        let jobs = Rc::clone(jobs);
        let weak = window.as_weak();
        let backend = backend.clone();
        move |index| {
            submit(
                &weak,
                &jobs,
                &backend,
                Job::Apply(SettingsPatch {
                    render_mode: Some(mode_from_index(index)),
                    ..SettingsPatch::default()
                }),
            );
        }
    });
    state.on_set_threads({
        let jobs = Rc::clone(jobs);
        let weak = window.as_weak();
        let backend = backend.clone();
        move |threads| {
            submit(
                &weak,
                &jobs,
                &backend,
                Job::Apply(SettingsPatch {
                    render_threads: Some(u32::try_from(threads).unwrap_or(0)),
                    ..SettingsPatch::default()
                }),
            );
        }
    });
}

/// Connected and allowed computers go to the page's helper thread.
fn wire_remote_computers(
    window: &AppWindow,
    backend: &ActiveBackend,
    jobs: &Rc<WindowWorker<Queued>>,
) {
    let state = window.global::<RenderState>();
    state.on_disconnect({
        let weak = window.as_weak();
        let jobs = Rc::clone(jobs);
        let backend = backend.clone();
        move |id| {
            // Id 0 is this computer's own lane, which is never disconnected. The row's id
            // names the row; the command names the computer by its certificate
            // fingerprint, because a label is not unique.
            let fingerprint = u32::try_from(id)
                .ok()
                .filter(|id| *id != 0)
                .and_then(|id| fingerprint_of_row(&backend.get().status(), id));
            let Some(fingerprint) = fingerprint else {
                if let Some(window) = weak.upgrade() {
                    window
                        .global::<RenderState>()
                        .set_error("That render computer is not valid.".into());
                }
                return;
            };
            submit(&weak, &jobs, &backend, Job::Disconnect(fingerprint));
        }
    });
    state.on_rename_allowed({
        let weak = window.as_weak();
        let jobs = Rc::clone(jobs);
        let backend = backend.clone();
        move |hex, name| match parse_fingerprint(hex.as_str()) {
            Ok(fingerprint) => submit(
                &weak,
                &jobs,
                &backend,
                Job::Rename(fingerprint, name.trim().to_owned()),
            ),
            Err(reason) => show_error(&weak, reason),
        }
    });
    state.on_remove_allowed({
        let weak = window.as_weak();
        let jobs = Rc::clone(jobs);
        let backend = backend.clone();
        move |hex| match parse_fingerprint(hex.as_str()) {
            Ok(fingerprint) => submit(&weak, &jobs, &backend, Job::Revoke(fingerprint)),
            Err(reason) => show_error(&weak, reason),
        }
    });
}

/// Parses the 64-character hex fingerprint a row carries.
fn parse_fingerprint(hex: &str) -> Result<Fingerprint, String> {
    pleochroma_net::tls::fingerprint_from_hex(hex)
        .ok_or_else(|| "That render computer's fingerprint is not valid.".to_string())
}

/// Shows `text` as the page's error.
fn show_error(weak: &slint::Weak<AppWindow>, text: String) {
    if let Some(window) = weak.upgrade() {
        window.global::<RenderState>().set_error(text.into());
    }
}

/// How many Render page helper threads have been joined by their window's close so far.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn joined_helpers_for_test() -> u64 {
    crate::gui::util::window_worker::joined_threads()
}

/// Starts the helper thread that runs the page's jobs one after the other, and returns the
/// worker that owns it. Each finished job clears or sets the page's error text. The window's
/// callbacks hold the worker alive: when the window is destroyed the worker stops and joins
/// the thread, and the quit path does the same through `window_worker::shutdown_all`.
fn spawn_helper(window: &AppWindow) -> Rc<WindowWorker<Queued>> {
    let weak = window.as_weak();
    let (worker, spawned) = WindowWorker::spawn("render-page", move |queued: Queued| {
        run_and_report(queued, weak.clone());
    });
    if let Err(e) = spawned {
        tracing::warn!("the render computers page could not start its helper: {e}");
    }
    worker
}

/// Runs `queued` on the calling (helper) thread and shows its outcome on the page.
fn run_and_report(queued: Queued, weak: slint::Weak<AppWindow>) {
    let applies = matches!(queued.job, Job::Apply(_));
    let result = queued.run();
    // The window may be gone already; then there is nothing to report.
    let _ = slint::invoke_from_event_loop(move || {
        if applies {
            change_applied();
        }
        if let Some(window) = weak.upgrade() {
            window
                .global::<RenderState>()
                .set_error(result.err().unwrap_or_default().into());
        }
        // The new list at once, not at the next tick.
        let _ = timer::refresh_now();
    });
}

/// A change of the own lane was handed to the helper thread.
fn change_sent() {
    IN_FLIGHT.with(|count| count.set(count.get() + 1));
}

/// A change of the own lane was applied (or could not be sent): one fewer is on its way.
fn change_applied() {
    IN_FLIGHT.with(|count| count.set(count.get().saturating_sub(1)));
}

/// True when no change of the own lane is on its way, so the controls may show the saved value
/// (while one is, they keep the value just chosen).
fn own_lane_is_settled() -> bool {
    IN_FLIGHT.with(Cell::get) == 0
}

/// Hands `job` to a helper thread together with the coordinator shown now: a change of the own
/// lane to the window's write queue of that coordinator (in order with its other settings
/// writes), the rest to the page's helper. If the thread is gone, says so on the page.
fn submit(
    weak: &slint::Weak<AppWindow>,
    jobs: &Rc<WindowWorker<Queued>>,
    backend: &ActiveBackend,
    job: Job,
) {
    let applies = matches!(job, Job::Apply(_));
    if applies {
        change_sent();
    }
    let queued = Queued {
        backend: backend.get(),
        job,
    };
    let sent = if applies {
        let queue = backend.writes().for_coordinator(&*queued.backend);
        let weak = weak.clone();
        queue
            .write("render-apply", move || run_and_report(queued, weak))
            .is_ok()
    } else {
        jobs.send(queued)
    };
    if !sent {
        if applies {
            change_applied();
        }
        if let Some(window) = weak.upgrade() {
            window
                .global::<RenderState>()
                .set_error("The change could not be sent. Close and reopen the window.".into());
        }
    }
}

/// Whether the allowed computer `fingerprint` is among `rows`.
fn is_listed(fingerprint: &str, rows: &[RcAllowedRow]) -> bool {
    rows.iter().any(|row| row.fingerprint == fingerprint)
}

/// Closes the Rename and Remove access dialogs whose computer left the list: they are about
/// the fingerprint captured when they opened, and that computer is gone.
fn close_dialogs_of_gone_computers(state: &RenderState<'_>, rows: &[RcAllowedRow]) {
    let rename = state.get_rename_fp();
    if !rename.is_empty() && !is_listed(rename.as_str(), rows) {
        state.set_rename_fp(SharedString::new());
    }
    let remove = state.get_remove_fp();
    if !remove.is_empty() && !is_listed(remove.as_str(), rows) {
        state.set_remove_fp(SharedString::new());
    }
}

/// Takes the status snapshot of the feed, reads the permissions and updates the page state and
/// rows.
fn refresh(
    window: &AppWindow,
    backend: &ActiveBackend,
    status: &CoordinatorStatus,
    models: &Models,
) {
    let backend = backend.get();
    let caps = backend.capabilities();
    let now = unix_now();
    let state = window.global::<RenderState>();
    let remote = window.global::<ShellState>().get_remote();
    // This computer's own coordinator may be stopped: its status then carries no saved
    // settings, and the settings file is what the controls show.
    let saved = (!remote).then(settings::current);

    // The own lane's controls keep the value the owner just chose until it is applied; then
    // they show the saved setting, the one the owner chose.
    if own_lane_is_settled() {
        let own = restart_note::own_lane(status, saved.as_ref());
        state.set_own_enabled(own.enabled);
        state.set_own_mode(mode_index(own.mode));
        state.set_own_threads(i32::try_from(own.threads).unwrap_or(0));
    }
    let waiting = restart_note::labels(&restart_note::own_lane_fields(&status.settings_differ));
    state.set_restart_note(restart_note::restart_note(&status.name, &waiting).into());
    let (level, text) = own_state(status);
    state.set_own_level(level);
    state.set_own_state(text.into());
    state.set_own_hardware(status.own_render.hardware.as_str().into());
    state.set_capacity(capacity_text(&status.capacity).into());
    state.set_can_change(caps.apply_settings());
    state.set_can_disconnect(caps.disconnect_workers());
    state.set_can_add(caps.issue_tokens());
    state.set_can_rename(caps.rename());
    state.set_can_remove(caps.revoke());
    state.set_denied_reason(
        if caps.apply_settings() && caps.disconnect_workers() && caps.rename() && caps.revoke() {
            SharedString::new()
        } else {
            caps.denied_reason().into()
        },
    );

    sync_rows(&models.connected, connected_rows(status, now), |row| row.id);
    let allowed = allowed_rows(status, now);
    if SHOWN.with(|shown| shown.borrow_mut().changed(&backend)) {
        // Another coordinator: an old error or dialog is not about its computers.
        state.set_error(SharedString::new());
        state.set_rename_fp(SharedString::new());
        state.set_remove_fp(SharedString::new());
    }
    close_dialogs_of_gone_computers(&state, &allowed);
    sync_rows(&models.allowed, allowed, |row| row.fingerprint.clone());
    state.set_loaded(true);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The own lane's controls follow the saved value only while no change is on its
    /// way. Fails if a change in flight does not hold the controls (they would flicker back),
    /// if the count never returns to settled, or if an extra "applied" (a failed send after an
    /// applied one) underflows and leaves the page stuck as unsettled.
    #[test]
    fn the_own_lane_follows_the_saved_value_only_when_no_change_is_on_its_way() {
        assert!(own_lane_is_settled(), "nothing was sent yet");
        change_sent();
        assert!(!own_lane_is_settled(), "a change is on its way");
        change_sent();
        change_applied();
        assert!(!own_lane_is_settled(), "one change is still on its way");
        change_applied();
        assert!(own_lane_is_settled(), "every change was applied");
        change_applied();
        assert!(own_lane_is_settled(), "an extra applied does not underflow");
        change_sent();
        assert!(!own_lane_is_settled(), "the count restarted from zero");
    }

    /// A click is queued on the coordinator shown at click time: after the window switched to
    /// another coordinator the revoke still reaches the first one and the second gets nothing.
    #[test]
    fn a_queued_job_runs_on_the_coordinator_shown_when_it_was_clicked() {
        use crate::{control::backend::CoordinatorState, test_support::gui::FakeBackend};
        let old = Arc::new(FakeBackend::new(CoordinatorState::Running));
        let new = Arc::new(FakeBackend::new(CoordinatorState::Running));
        let active = ActiveBackend::new(old.clone());
        let (queued_tx, queued_rx) = std::sync::mpsc::channel::<Queued>();
        let (worker, started) = WindowWorker::spawn("render-page-test", move |queued| {
            let _ = queued_tx.send(queued);
        });
        started.expect("the helper thread starts");
        let fingerprint = [7_u8; 32];
        submit(
            &slint::Weak::default(),
            &worker,
            &active,
            Job::Revoke(fingerprint),
        );
        active.set(new.clone());
        drop(worker);
        let queued = queued_rx.try_recv().expect("the job was queued");
        assert!(queued.run().is_ok());
        let hex = pleochroma_net::tls::fingerprint_to_hex(&fingerprint);
        assert_eq!(old.calls(), vec![format!("revoke:{hex}")]);
        assert!(new.calls().is_empty(), "{:?}", new.calls());
    }
}
