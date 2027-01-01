//! The coordinator switcher: the list under the coordinator's name at the top of the sidebar.
//!
//! It lists "This computer" and every coordinator saved by [`crate::settings::remotes`], each
//! with its access level (Full administration or Monitor only) and whether it answers, and
//! offers "Add a coordinator…" (see [`crate::gui::add_coordinator`]) and a way to forget a saved
//! one. Picking a row selects the backend every page talks to ([`ActiveBackend::set`]): the
//! coordinator in this process, or the one [`crate::gui::remote::open`] returns. The pages call
//! [`ActiveBackend::get`] on every use, so one switch reaches all of them.
//!
//! The switcher also tells the shell which kind of coordinator is shown: `ShellState.remote`
//! hides what only the local coordinator can do (Stop, Open data folder, Tools, Help another
//! coordinator, the network and backup settings), and the top bar's Disconnect comes back to
//! this computer without forgetting the pairing.
//!
//! Everything that reads a file or opens a connection runs on a helper thread: the list of saved
//! coordinators (the first one too: the window shows this computer's row until it is read), and
//! the backend of the coordinator that is picked ([`Switcher::select_remote`]). The window only
//! applies the answer. A newer list replaces an older one that arrives late, and a newer choice
//! ("This computer", another coordinator, or the shown one again) drops an open that arrives
//! late.
//!
//! Whether a saved remote answers is found with a short TCP connect to its addresses on a thread
//! of its own each time the list opens; the remote that is shown reports its own state.

use crate::{
    blocks::thread_start::spawn_named,
    control::backend::{AccessRole, CoordinatorBackend, CoordinatorState},
    gui::{
        add_coordinator,
        app::{
            ActiveBackend, AppWindow, PairState, SettingsState, ShellState, SwitcherRow,
            SwitcherState,
        },
        local::LocalBackend,
        remote, shell,
        util::lock,
    },
    settings::remotes::{self, RemoteId},
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{
    collections::HashMap,
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// How long the probe waits for one address of a saved remote.
const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);

/// The pages only the local coordinator has (`ShellState.page`): Help another coordinator and
/// Tools.
const LOCAL_ONLY_PAGES: [i32; 2] = [7, 8];

/// Where the switcher reads the saved coordinators.
pub type SavedSource = Box<dyn Fn() -> Vec<remotes::RemoteEntry> + Send + Sync>;

/// How the switcher opens the backend of a saved coordinator.
pub type OpenRemote = Box<dyn Fn(&RemoteId) -> Arc<dyn CoordinatorBackend> + Send + Sync>;

/// What a helper thread hands to the window to apply (on the window's thread, with the window
/// when there is one).
pub type Apply = Box<dyn FnOnce(Option<&AppWindow>) + Send>;

/// Hands an [`Apply`] to the window's thread: the event loop in the program; a test may apply
/// it at once or hold it back.
pub type Deliver = Box<dyn Fn(&slint::Weak<AppWindow>, Apply) + Send + Sync>;

/// The program's [`Deliver`]: runs the answer in the event loop; a window that is gone drops it.
fn via_event_loop(window: &slint::Weak<AppWindow>, apply: Apply) {
    let _ = window.upgrade_in_event_loop(move |window| apply(Some(&window)));
}

/// What the switcher works with besides the window and this computer's coordinator.
pub struct Sources {
    /// The saved coordinators.
    pub saved: SavedSource,
    /// Opens a saved coordinator's backend.
    pub open: OpenRemote,
    /// Hands a helper thread's answer to the window's thread.
    pub deliver: Deliver,
}

impl Sources {
    /// What the program uses: [`remotes::list`], [`remote::open`] and the event loop.
    #[must_use]
    pub fn program() -> Self {
        Self {
            saved: Box::new(remotes::list),
            open: Box::new(remote::open),
            deliver: Box::new(via_event_loop),
        }
    }
}

/// A saved coordinator the helper thread has opened, ready to be shown.
struct Opened {
    entry: remotes::RemoteEntry,
    backend: Arc<dyn CoordinatorBackend>,
    /// Why the backend refuses what it refuses (empty when it refuses nothing).
    reason: &'static str,
}

/// What the switcher and its probe threads share.
struct Shared {
    backend: ActiveBackend,
    local: Arc<LocalBackend>,
    /// The saved coordinators ([`remotes::list`] in the program).
    saved: SavedSource,
    /// Opens a saved coordinator's backend ([`remote::open`] in the program).
    open: OpenRemote,
    /// The id of the remote that is shown, `None` for this computer.
    active: Mutex<Option<String>>,
    /// Which saved remotes answered the last probe, by id.
    online: Mutex<HashMap<String, bool>>,
    /// The ticket of the newest row list asked for; only that one is shown, so a list that was
    /// slow to build never replaces a newer one.
    rows_epoch: AtomicU64,
    /// The ticket of the newest probe; the answers of an older one are dropped.
    probe_epoch: AtomicU64,
    /// How many choices of the coordinator to show were made; an answer of an older choice is
    /// dropped.
    switch_epoch: AtomicU64,
    /// The id of a coordinator paired again whose new backend is not installed yet: its running
    /// backend has the old access level, so choosing it opens it anew.
    outdated: Mutex<Option<String>>,
    deliver: Deliver,
}

/// Selects the coordinator the pages show. Cheap to clone; the clones share their state.
#[derive(Clone)]
pub struct Switcher {
    window: slint::Weak<AppWindow>,
    shared: Arc<Shared>,
}

/// Connects the sidebar's switcher and the top bar's Disconnect. `local` is the coordinator in
/// this process; it is what "This computer" selects.
#[must_use]
pub fn wire(window: &AppWindow, backend: &ActiveBackend, local: &Arc<LocalBackend>) -> Switcher {
    wire_with(window, backend, local, Sources::program())
}

/// [`wire`] with the saved list, the opener and the delivery taken from `sources`.
///
/// The window shows this computer's row when this returns; the saved coordinators follow from
/// a helper thread.
#[must_use]
pub fn wire_with(
    window: &AppWindow,
    backend: &ActiveBackend,
    local: &Arc<LocalBackend>,
    sources: Sources,
) -> Switcher {
    let switcher = Switcher::new_with(window.as_weak(), backend, local, sources);
    show_rows(window, local_rows(&switcher.shared));

    let state = window.global::<SwitcherState>();
    state.on_opened({
        let switcher = switcher.clone();
        move || {
            switcher.refresh_rows();
            switcher.probe();
        }
    });
    state.on_picked({
        let switcher = switcher.clone();
        move |id| switcher.pick(id.as_str())
    });
    state.on_add_requested({
        let switcher = switcher.clone();
        move || {
            if let Some(window) = switcher.window.upgrade() {
                add_coordinator::open(&window);
            }
        }
    });
    state.on_forget_confirmed({
        let switcher = switcher.clone();
        move || {
            if let Some(window) = switcher.window.upgrade() {
                let id = window.global::<SwitcherState>().get_forget_id();
                switcher.forget(id.as_str());
            }
        }
    });
    window.global::<ShellState>().on_disconnect({
        let switcher = switcher.clone();
        move || switcher.select_local()
    });
    switcher.refresh_rows();
    switcher
}

impl Switcher {
    /// A switcher over `window`, whose coordinators and answers come from `sources`.
    fn new_with(
        window: slint::Weak<AppWindow>,
        backend: &ActiveBackend,
        local: &Arc<LocalBackend>,
        sources: Sources,
    ) -> Self {
        let Sources {
            saved,
            open,
            deliver,
        } = sources;
        Self {
            window,
            shared: Arc::new(Shared {
                backend: backend.clone(),
                local: Arc::clone(local),
                saved,
                open,
                active: Mutex::new(None),
                online: Mutex::new(HashMap::new()),
                rows_epoch: AtomicU64::new(0),
                probe_epoch: AtomicU64::new(0),
                switch_epoch: AtomicU64::new(0),
                outdated: Mutex::new(None),
                deliver,
            }),
        }
    }

    /// A row was picked: the id of a saved remote, empty for this computer.
    fn pick(&self, id: &str) {
        if id.is_empty() {
            self.select_local();
        } else {
            self.select_remote(id);
        }
    }

    /// Shows the coordinator in this process again.
    pub fn select_local(&self) {
        // A coordinator that is still being opened is no longer wanted.
        self.shared.switch_epoch.fetch_add(1, Ordering::SeqCst);
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if lock(&self.shared.active).take().is_none() {
            return;
        }
        close_dialogs(&window);
        let local: Arc<dyn CoordinatorBackend> = self.shared.local.clone();
        self.shared.backend.set(local);
        let shell = window.global::<ShellState>();
        shell.set_remote(false);
        shell.set_coordinator_place("This computer".into());
        shell.set_denied_reason(SharedString::new());
        spawn_rows(&self.window, &self.shared);
    }

    /// Shows the saved coordinator with `id`. An id that is not saved changes nothing; the
    /// shown one keeps its backend. Either way an open that is still on its way is dropped.
    pub fn select_remote(&self, id: &str) {
        self.show_remote(id, false);
    }

    /// Shows the coordinator that was just paired under `id`. When it is the one already shown
    /// (pairing again with an administrator code, or after the addresses changed) its backend is
    /// opened anew, because the running one keeps the access level and the addresses it was
    /// opened with.
    pub fn show_paired(&self, id: &str) {
        self.show_remote(id, true);
    }

    /// Starts showing the saved coordinator `id`: the saved list is read and the backend opened
    /// on a helper thread, and the answer is applied on the window's thread ([`apply_opened`]).
    fn show_remote(&self, id: &str, reopen: bool) {
        // Every choice outdates the ones before it, also one that keeps the shown backend.
        let epoch = self.shared.switch_epoch.fetch_add(1, Ordering::SeqCst) + 1;
        let reopen = {
            let mut outdated = lock(&self.shared.outdated);
            if reopen {
                *outdated = Some(id.to_owned());
            }
            outdated.as_deref() == Some(id)
        };
        if !needs_switch(lock(&self.shared.active).as_deref(), id, reopen) {
            return;
        }
        let (shared, weak, id) = (Arc::clone(&self.shared), self.window.clone(), id.to_owned());
        let spawned = spawn_named("switcher-open", move || {
            let opened = open_saved(&shared, &id, epoch);
            let target = Arc::clone(&shared);
            let window = weak.clone();
            (shared.deliver)(
                &weak,
                Box::new(move |shown| apply_opened(&target, &window, shown, epoch, opened)),
            );
        });
        if let Err(e) = spawned {
            tracing::warn!("could not start opening a saved coordinator: {e}");
        }
    }

    /// Forgets the saved coordinator with `id`: back to this computer first when it is shown,
    /// then its credentials are deleted on a helper thread.
    fn forget(&self, id: &str) {
        if lock(&self.shared.active).as_deref() == Some(id) {
            self.select_local();
        }
        let id = RemoteId(id.to_owned());
        let weak = self.window.clone();
        let shared = Arc::clone(&self.shared);
        let spawned = spawn_named("remote-forget", move || {
            let result = remotes::remove(&id);
            if let Err(reason) = &result {
                tracing::warn!("{reason}");
            }
            lock(&shared.online).remove(&id.0);
            // The list is read here, on the helper thread, and only shown on the UI thread.
            publish_rows(&weak, &shared, next_rows_ticket(&shared));
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(window) = weak.upgrade() {
                    // A coordinator that could not be forgotten says so on the window: the
                    // person must not believe its access is gone.
                    if let Some((text, tone)) = forget_banner(&result) {
                        let shell = window.global::<ShellState>();
                        shell.set_banner_text(text.into());
                        shell.set_banner_tone(tone);
                    }
                }
            });
        });
        if let Err(e) = spawned {
            tracing::warn!("could not start forgetting a coordinator: {e}");
        }
    }

    /// Rebuilds the list from the saved coordinators and the last probe.
    fn refresh_rows(&self) {
        spawn_rows(&self.window, &self.shared);
    }

    /// Asks every saved remote that is not shown whether it answers, on a helper thread, and
    /// rebuilds the list when the answers are in.
    fn probe(&self) {
        let active = lock(&self.shared.active).clone();
        let shared = Arc::clone(&self.shared);
        let weak = self.window.clone();
        let ticket = shared.probe_epoch.fetch_add(1, Ordering::SeqCst) + 1;
        // The saved list is a file read and parse: it is read on the helper thread, never on
        // the window's.
        let spawned = spawn_named("remote-probe", move || {
            let targets: Vec<(String, Vec<String>)> = (shared.saved)()
                .into_iter()
                .filter(|e| active.as_deref() != Some(e.id.0.as_str()))
                .map(|e| (e.id.0, e.addresses))
                .collect();
            if targets.is_empty() {
                return;
            }
            let handles: Vec<_> = targets
                .into_iter()
                .filter_map(|(id, addresses)| {
                    spawn_named("remote-probe-address", move || (id, answers(&addresses)))
                        .map_err(|e| tracing::warn!("could not start a probe: {e}"))
                        .ok()
                })
                .collect();
            let mut answered = Vec::with_capacity(handles.len());
            for handle in handles {
                if let Ok(answer) = handle.join() {
                    answered.push(answer);
                }
            }
            if record_probe(&shared, ticket, answered) {
                publish_rows(&weak, &shared, next_rows_ticket(&shared));
            }
        });
        if let Err(e) = spawned {
            tracing::warn!("could not start the check for saved coordinators: {e}");
        }
    }
}

/// Keeps the answers of the probe `ticket`, unless a newer probe was started meanwhile.
/// Returns whether they were kept.
fn record_probe(shared: &Shared, ticket: u64, answered: Vec<(String, bool)>) -> bool {
    let mut online = lock(&shared.online);
    if shared.probe_epoch.load(Ordering::SeqCst) != ticket {
        return false;
    }
    online.extend(answered);
    true
}

/// Reads the saved list and opens the backend of the coordinator `id` (on a helper thread).
/// Nothing is opened for an id that is not saved or when a newer choice (`epoch` is no longer
/// the newest) was made meanwhile.
fn open_saved(shared: &Shared, id: &str, epoch: u64) -> Option<Opened> {
    let entry = (shared.saved)().into_iter().find(|e| e.id.0 == id)?;
    if shared.switch_epoch.load(Ordering::SeqCst) != epoch {
        return None;
    }
    let backend = (shared.open)(&entry.id);
    let reason = backend.capabilities().denied_reason();
    Some(Opened {
        entry,
        backend,
        reason,
    })
}

/// Shows what the helper thread opened (on the window's thread), unless a newer choice was made
/// meanwhile. `shown` is the window; a test without one only switches the backend.
fn apply_opened(
    shared: &Arc<Shared>,
    window: &slint::Weak<AppWindow>,
    shown: Option<&AppWindow>,
    epoch: u64,
    opened: Option<Opened>,
) {
    if shared.switch_epoch.load(Ordering::SeqCst) != epoch {
        return;
    }
    let Some(opened) = opened else {
        return;
    };
    if let Some(win) = shown {
        close_dialogs(win);
    }
    let Opened {
        entry,
        backend,
        reason,
    } = opened;
    shared.backend.set(backend);
    *lock(&shared.active) = Some(entry.id.0.clone());
    lock(&shared.outdated).take_if(|id| *id == entry.id.0);
    let Some(win) = shown else {
        return;
    };
    let shell = win.global::<ShellState>();
    shell.set_remote(true);
    shell.set_coordinator_name(entry.name.as_str().into());
    shell.set_coordinator_place(format!("Remote · {}", first_host(&entry.addresses)).into());
    shell.set_denied_reason(reason.into());
    if LOCAL_ONLY_PAGES.contains(&shell.get_page()) {
        shell.set_page(0);
    }
    spawn_rows(window, shared);
}

/// Whether showing the saved coordinator `id` has anything to do: it is not the one shown, or
/// the caller asks for its backend to be opened anew (`reopen`).
fn needs_switch(shown: Option<&str>, id: &str, reopen: bool) -> bool {
    reopen || shown != Some(id)
}

/// The banner a failed "forget" shows: its plain-words reason, in the error tone (2); nothing
/// when the coordinator was forgotten.
fn forget_banner(result: &Result<(), String>) -> Option<(String, i32)> {
    result.as_ref().err().map(|reason| (reason.clone(), 2))
}

/// This computer's row alone, shown until the saved list is read. It reads no file.
fn local_rows(shared: &Shared) -> Vec<SwitcherRow> {
    let local = shared.local.as_ref();
    build_rows(local, local, None, &HashMap::new(), &[])
}

/// Puts built `rows` into the switcher's state.
fn show_rows(window: &AppWindow, rows: Vec<SwitcherRow>) {
    window
        .global::<SwitcherState>()
        .set_rows(ModelRc::new(VecModel::from(rows)));
}

/// The ticket of a row list asked for now: it outdates every list asked for before.
fn next_rows_ticket(shared: &Shared) -> u64 {
    shared.rows_epoch.fetch_add(1, Ordering::SeqCst) + 1
}

/// Builds the rows on a helper thread (the saved coordinators are read from files) and shows
/// them on the UI thread: the handler that asked returns first.
fn spawn_rows(window: &slint::Weak<AppWindow>, shared: &Arc<Shared>) {
    let ticket = next_rows_ticket(shared);
    let (weak, shared) = (window.clone(), Arc::clone(shared));
    let spawned = spawn_named("switcher-rows", move || {
        publish_rows(&weak, &shared, ticket);
    });
    if let Err(e) = spawned {
        tracing::warn!("could not start reading the saved coordinators: {e}");
    }
}

/// Builds the rows on this (helper) thread and shows them on the UI thread, unless a list was
/// asked for after `ticket`.
fn publish_rows(window: &slint::Weak<AppWindow>, shared: &Arc<Shared>, ticket: u64) {
    let built = rows(shared);
    let current = Arc::clone(shared);
    (shared.deliver)(
        window,
        Box::new(move |shown| {
            if let Some(window) = shown
                && current.rows_epoch.load(Ordering::SeqCst) == ticket
            {
                show_rows(window, built);
            }
        }),
    );
}

/// The rows: this computer, then every saved remote.
fn rows(shared: &Shared) -> Vec<SwitcherRow> {
    let active = lock(&shared.active).clone();
    let online = lock(&shared.online).clone();
    let shown = shared.backend.get();
    build_rows(
        shared.local.as_ref(),
        shown.as_ref(),
        active.as_deref(),
        &online,
        &(shared.saved)(),
    )
}

/// The rows for `local` (this computer's coordinator), `shown` (the coordinator the pages
/// show; only asked when a saved remote is `active`), the probe answers `online` and the
/// `saved` coordinators. Each coordinator's status is built once per call: it is a full
/// snapshot, so one row rebuild must not take two of the same coordinator.
fn build_rows(
    local: &dyn CoordinatorBackend,
    shown: &dyn CoordinatorBackend,
    active: Option<&str>,
    online: &HashMap<String, bool>,
    saved: &[remotes::RemoteEntry],
) -> Vec<SwitcherRow> {
    let local_status = local.status();
    let (tag, level) = local_tag(&local_status.state);
    let mut rows = vec![SwitcherRow {
        id: SharedString::new(),
        name: local_status.name.as_str().into(),
        place: "This computer".into(),
        tag: tag.into(),
        level,
        selected: active.is_none(),
        remote: false,
    }];
    // The shown coordinator is a remote only while one is selected; otherwise it is the local one
    // whose status was just taken.
    let shown_state = if active.is_some() {
        shown.status().state
    } else {
        local_status.state.clone()
    };
    for entry in saved {
        let selected = active == Some(entry.id.0.as_str());
        let (tag, level) = if selected {
            match shown_state {
                CoordinatorState::Running => ("Online", 0),
                CoordinatorState::Starting => ("Connecting…", 1),
                _ => ("Offline", 3),
            }
        } else {
            match online.get(&entry.id.0) {
                Some(true) => ("Online", 0),
                Some(false) => ("Offline", 3),
                None => ("Checking…", 1),
            }
        };
        rows.push(SwitcherRow {
            id: entry.id.0.as_str().into(),
            name: entry.name.as_str().into(),
            place: format!("Remote · {}", access_label(entry.role)).into(),
            tag: tag.into(),
            level,
            selected,
            remote: true,
        });
    }
    rows
}

/// The tag and level of this computer's row: the words of the status pill, so the row and the
/// pill agree.
const fn local_tag(state: &CoordinatorState) -> (&'static str, i32) {
    let (text, level, ..) = shell::pill(state, false);
    (text, level)
}

/// Closes the dialogs that talk to the backend that is about to change, so a code is cancelled
/// on the coordinator that made it.
fn close_dialogs(window: &AppWindow) {
    let pair = window.global::<PairState>();
    if pair.get_open() {
        pair.invoke_close_requested();
    }
    let settings = window.global::<SettingsState>();
    if settings.get_dialog() == 4 {
        settings.invoke_close_code();
    }
    window.global::<SwitcherState>().set_forget_open(false);
    // Every dialog of a page (`Modal`) closes itself when the epoch moves.
    let shell = window.global::<ShellState>();
    shell.set_coordinator_epoch(shell.get_coordinator_epoch().wrapping_add(1));
}

/// "Full administration" or "Monitor only".
#[must_use]
pub const fn access_label(role: AccessRole) -> &'static str {
    match role {
        AccessRole::Admin => "Full administration",
        AccessRole::Monitor => "Monitor only",
        AccessRole::Local => "This computer",
    }
}

/// The host of the first address of a saved remote (no port), or "unknown address".
fn first_host(addresses: &[String]) -> String {
    addresses.first().map_or_else(
        || "unknown address".to_owned(),
        |a| {
            a.rsplit_once(':')
                .map_or(a.as_str(), |(host, _)| host)
                .to_owned()
        },
    )
}

/// True when one of `addresses` (`ip:port`) accepts a connection within the probe timeout.
fn answers(addresses: &[String]) -> bool {
    addresses.iter().any(|text| {
        text.to_socket_addrs()
            .ok()
            .and_then(|mut found| found.next())
            .is_some_and(|addr: SocketAddr| {
                TcpStream::connect_timeout(&addr, PROBE_TIMEOUT).is_ok()
            })
    })
}

#[cfg(test)]
mod tests;
