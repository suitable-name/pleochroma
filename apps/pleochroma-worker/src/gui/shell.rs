//! The shell of the coordinator window: what one status snapshot changes in it.
//!
//! One status snapshot of the shown coordinator changes the top bar (the status pill and its
//! buttons), the sidebar counters, the banner, the tray's status line and the shader-cache
//! card.
//!
//! [`refresh`] is the receiver the window registers with the one status feed
//! ([`crate::gui::util::timer`]); it is given the snapshot and never asks a backend for one.
//! The tray speaks for this computer whichever coordinator is shown, so while the window is
//! hidden (the feed takes no snapshot then) [`start_tray_poll`] keeps the tray line, and the
//! local coordinator's own polling (a start that finishes, the keep-awake setting), going.
//!
//! The shell sets the banner only when its own text is what is showing, so a page's banner is
//! never wiped.
//!
//! # This computer runs no coordinator
//!
//! With the Run setting on Monitor or on Help another coordinator the shell shows no Start.
//! The status pill says what this computer does ([`mode_pill`]) and the top bar offers "Run a
//! coordinator here" ([`run_here_step`] decides what that does).

use crate::{
    control::backend::{
        AccessRole, Capabilities, CoordinatorBackend, CoordinatorEvent, CoordinatorState,
        CoordinatorStatus, EventReceiver,
    },
    gui::{
        app::{ActiveBackend, AppWindow, RunHereState, ShellState, Theme, WorkerModeState},
        local::LocalBackend,
        shader_cache,
        util::timer,
    },
    platform::tray::Tray,
    settings::{self, RunMode},
};
use pleochroma_net::admin::status::{ShaderCacheState, ShaderCacheStatus};
use slint::{ComponentHandle, SharedString, Timer, TimerMode};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// How often the tray line is refreshed while the window is hidden.
const TRAY_POLL: Duration = Duration::from_secs(1);

/// The banner the shell shows while the coordinator starts.
const STARTING_BANNER: &str = "Starting the coordinator. This can take a few seconds while the library opens and the graphics card is prepared.";

/// What a failed start adds when the reason is a port that is already in use.
const PORT_IN_USE_HINT: &str =
    " Another user on this computer may be running a coordinator on the same port.";

/// What the shell remembers between refreshes.
pub struct ShellTracker {
    /// The state shown last, so the banner changes only on a change of state.
    pub last: Option<CoordinatorState>,
    /// The banner text the shell put up itself, if it is still the one showing.
    pub own_banner: Option<SharedString>,
    /// The settings notice (a broken file was set aside), if it is still the banner. A start
    /// banner never replaces it; a problem does.
    pub notice: Option<SharedString>,
    /// The tray icon, kept alive here for the whole run.
    pub tray: Option<Tray>,
    /// The announcements of this computer's coordinator; a `SettingsChanged` among them means
    /// the settings the window follows are read again. Made at the first refresh.
    settings_events: Option<EventReceiver>,
    /// The settings the window follows have not been read yet.
    settings_unread: bool,
    /// What this computer does, as the settings said at the last read.
    run: RunMode,
    /// Which remote coordinator the banner was last made for (its name and access level), or
    /// `None` for this computer. A change starts the banner over.
    remote_key: Option<String>,
    /// The shader-cache card on the Overview page.
    pub shader_card: shader_cache::CardTracker,
}

impl Default for ShellTracker {
    fn default() -> Self {
        Self {
            last: None,
            own_banner: None,
            notice: None,
            tray: None,
            settings_events: None,
            settings_unread: true,
            run: RunMode::Here,
            remote_key: None,
            shader_card: shader_cache::CardTracker::default(),
        }
    }
}

/// What a refresh reads besides the snapshot it is given.
pub struct ShellEnv {
    /// This computer's coordinator (the tray speaks for it).
    pub local: Arc<LocalBackend>,
    /// The coordinator the pages show.
    pub backend: ActiveBackend,
}

/// The status pill's text, level, running and busy flags for a shown coordinator's state.
///
/// `remote` says the shown coordinator is another computer's.
#[must_use]
pub const fn pill(state: &CoordinatorState, remote: bool) -> (&'static str, i32, bool, bool) {
    match state {
        CoordinatorState::Starting if remote => ("Connecting…", 1, false, true),
        CoordinatorState::Starting => ("Starting…", 1, false, true),
        CoordinatorState::Running if remote => ("Running · remote", 0, true, false),
        CoordinatorState::Running => ("Running", 0, true, false),
        CoordinatorState::Stopping => ("Stopping…", 1, false, true),
        CoordinatorState::Stopped => ("Stopped", 3, false, false),
        CoordinatorState::Error(_) => ("Problem", 2, false, false),
    }
}

/// What the pill says when this computer runs no coordinator, and its level; `None` while it
/// does (the pill then shows the coordinator's state).
#[must_use]
pub const fn mode_pill(run: RunMode) -> Option<(&'static str, i32)> {
    match run {
        RunMode::Here => None,
        RunMode::Monitor => Some(("Monitoring only", 3)),
        RunMode::Worker => Some(("Helping another coordinator", 3)),
    }
}

/// What "Run a coordinator here" does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunHereStep {
    /// The setting already says so: only start the coordinator.
    AlreadyHere,
    /// Change the setting and start.
    SwitchNow,
    /// This computer is helping another coordinator right now: ask first.
    AskFirst,
}

/// Decides what "Run a coordinator here" does for the setting `run` and whether a join to
/// another coordinator is active.
#[must_use]
pub const fn run_here_step(run: RunMode, join_active: bool) -> RunHereStep {
    match run {
        RunMode::Here => RunHereStep::AlreadyHere,
        RunMode::Worker if join_active => RunHereStep::AskFirst,
        RunMode::Monitor | RunMode::Worker => RunHereStep::SwitchNow,
    }
}

/// What the "Run a coordinator here" button does now, and the name of the coordinator this
/// computer helps.
type RunHereStepFn = dyn Fn(&AppWindow) -> (RunHereStep, String);

/// What the shell's "Run a coordinator here" needs from the program.
pub struct RunHereActions {
    /// What the button does now, and the name of the coordinator this computer helps.
    pub step: Box<RunHereStepFn>,
    /// Ends a join that is active, sets this computer to run a coordinator and starts it.
    pub switch: Box<dyn Fn(&AppWindow)>,
    /// Only starts the coordinator.
    pub start: Box<dyn Fn()>,
}

/// Connects the top bar's "Run a coordinator here" and its confirm dialog.
///
/// The button asks first while a join is active (the dialog opens and nothing starts),
/// otherwise it acts at once; the dialog's confirmation switches.
pub fn wire_run_here(window: &AppWindow, actions: RunHereActions) {
    let actions = Rc::new(actions);
    let ask = (window.as_weak(), Rc::clone(&actions));
    window.global::<ShellState>().on_run_here(move || {
        let Some(window) = ask.0.upgrade() else {
            return;
        };
        let (step, helping) = (ask.1.step)(&window);
        match step {
            RunHereStep::AlreadyHere => {
                // A join being prepared has not saved its mode yet: drop it.
                window
                    .global::<WorkerModeState>()
                    .invoke_cancel_preparation();
                (ask.1.start)();
            }
            RunHereStep::SwitchNow => (ask.1.switch)(&window),
            RunHereStep::AskFirst => {
                let dialog = window.global::<RunHereState>();
                dialog.set_helping(helping.into());
                dialog.set_open(true);
            }
        }
    });
    let confirm = (window.as_weak(), actions);
    window.global::<RunHereState>().on_confirmed(move || {
        if let Some(window) = confirm.0.upgrade() {
            (confirm.1.switch)(&window);
        }
    });
}

/// Whether "Connect a phone" works on this computer: its coordinator runs and the caller may.
/// The tray belongs to this computer, so it asks this, never the coordinator that is shown.
#[must_use]
pub const fn tray_can_pair(own: &CoordinatorState, caps: &Capabilities) -> bool {
    own.is_running() && caps.issue_tokens()
}

/// Sets the window's high-contrast colors when they differ.
pub fn apply_high_contrast(window: &AppWindow, on: bool) {
    let theme = window.global::<Theme>();
    if theme.get_high_contrast() != on {
        theme.set_high_contrast(on);
    }
}

/// Shows the snapshot `status` of the shown coordinator in the shell.
pub fn refresh(
    window: &AppWindow,
    env: &ShellEnv,
    status: &CoordinatorStatus,
    tracker: &mut ShellTracker,
) {
    follow_settings(window, env, tracker);
    let caps = env.backend.get().capabilities();
    let shell = window.global::<ShellState>();
    let remote = shell.get_remote();
    show_pill(
        &shell,
        status,
        caps,
        remote,
        mode_pill(tracker.run).filter(|_| !remote),
    );
    show_name_and_counters(&shell, status, caps, remote);
    let own = drive_local(env, status, remote);
    show_tray(tracker, env, own.as_ref().unwrap_or(status));
    follow_remote(&shell, tracker, caps, remote);
    let subject = if remote {
        shell.get_coordinator_name().to_string()
    } else {
        "This computer".to_string()
    };
    shader_cache::apply(
        window,
        &mut tracker.shader_card,
        card_status(status),
        &subject,
        Instant::now(),
    );
    show_banner(&shell, tracker, status, caps, remote);
}

/// Whether `events` hold a `SettingsChanged`, or lost some events (one of them may have been
/// the announcement, so the settings are read again); every event waiting is taken.
fn settings_announced(events: &EventReceiver) -> bool {
    let announced = events
        .try_iter()
        .filter(|event| matches!(event, CoordinatorEvent::SettingsChanged { .. }))
        .count()
        > 0;
    let lost = events.take_lagged().is_some();
    announced | lost
}

/// Reads the settings the window follows (the high-contrast colors and what this computer
/// does) at the first refresh and whenever the coordinator announces a change of settings.
fn follow_settings(window: &AppWindow, env: &ShellEnv, tracker: &mut ShellTracker) {
    let events = tracker
        .settings_events
        .get_or_insert_with(|| env.local.events());
    let announced = settings_announced(events);
    if !announced && !tracker.settings_unread {
        return;
    }
    tracker.settings_unread = false;
    let current = settings::current();
    apply_high_contrast(window, current.general.high_contrast);
    tracker.run = current.run;
    window
        .global::<ShellState>()
        .set_runs_here(current.runs_here());
}

/// The status pill, the Start/Stop state and Connect a phone. `mode` is what the pill says
/// when this computer runs no coordinator.
fn show_pill(
    shell: &ShellState<'_>,
    status: &CoordinatorStatus,
    caps: Capabilities,
    remote: bool,
    mode: Option<(&'static str, i32)>,
) {
    let (text, level, running, busy) = pill(&status.state, remote);
    // While the graphics card builds its shader cache the pill says so, whichever page is shown.
    if let Some((words, mode_level)) = mode {
        shell.set_status_text(words.into());
        shell.set_status_level(mode_level);
    } else if shader_cache::building(status) {
        shell.set_status_text(shader_cache::PILL_TEXT.into());
        shell.set_status_level(1);
    } else {
        shell.set_status_text(text.into());
        shell.set_status_level(level);
    }
    shell.set_running(running);
    shell.set_busy(busy);
    shell.set_can_pair(running && caps.issue_tokens());
}

/// The coordinator's name, what a refused action says and the sidebar counters.
fn show_name_and_counters(
    shell: &ShellState<'_>,
    status: &CoordinatorStatus,
    caps: Capabilities,
    remote: bool,
) {
    if remote {
        // A remote coordinator keeps the name the switcher gave it until its status has one.
        if !status.name.trim().is_empty() {
            shell.set_coordinator_name(status.name.as_str().into());
        }
        shell.set_denied_reason(caps.denied_reason().into());
    } else {
        shell.set_coordinator_name(status.name.as_str().into());
    }
    shell.set_devices_badge(badge(status.devices_online()).into());
    shell.set_jobs_badge(badge(status.jobs_running() + status.jobs_queued()).into());
}

/// What this computer's own coordinator needs on every tick, whichever coordinator is shown: a
/// finished start moves on from `Starting`, and the sleep blocker follows its status. Returns
/// the own status when it had to be read for that (a remote is shown); otherwise `status` is
/// the own one.
fn drive_local(
    env: &ShellEnv,
    status: &CoordinatorStatus,
    remote: bool,
) -> Option<CoordinatorStatus> {
    if remote {
        let own = env.local.status();
        env.local.follow_status(&own);
        Some(own)
    } else {
        env.local.follow_status(status);
        None
    }
}

/// The tray's status line and its Connect a phone entry, from this computer's own status.
fn show_tray(tracker: &ShellTracker, env: &ShellEnv, own: &CoordinatorStatus) {
    if tracker.tray.is_some() {
        show_tray_line(tracker, own, env.local.capabilities());
    }
}

/// Puts the status line and the entry's enablement of this computer's `own` status into the
/// tray.
fn show_tray_line(tracker: &ShellTracker, own: &CoordinatorStatus, caps: Capabilities) {
    if let Some(tray) = &tracker.tray {
        let (text, ..) = pill(&own.state, false);
        tray.set_status(
            &tray_status_line(text, own.devices_online()),
            tray_can_pair(&own.state, &caps),
        );
    }
}

/// Keeps the tray line and this computer's coordinator polled while the window is hidden, when
/// the status feed takes no snapshot. The returned timer stops when dropped.
pub fn start_tray_poll(local: &Arc<LocalBackend>, tracker: &Rc<RefCell<ShellTracker>>) -> Timer {
    let timer = Timer::default();
    let local = Arc::clone(local);
    let tracker = Rc::clone(tracker);
    timer.start(TimerMode::Repeated, TRAY_POLL, move || {
        // While the window is shown the shell's own refresh keeps the tray.
        if !timer::is_paused() {
            return;
        }
        let status = local.status();
        local.follow_status(&status);
        let caps = local.capabilities();
        if let Ok(tracker) = tracker.try_borrow() {
            show_tray_line(&tracker, &status, caps);
        }
    });
    timer
}

/// What tells one shown remote coordinator from another: the epoch the switcher bumps each time
/// the shown coordinator changes, so two remotes with the same name and access level differ.
#[must_use]
pub fn remote_key(epoch: i32, name: &str, role: AccessRole) -> String {
    format!("{epoch}|{name}|{role:?}")
}

/// The shader-cache state the card follows.
///
/// It is the coordinator's own while it runs, otherwise no build. A remote coordinator that went down keeps its last pushed status, so the card would
/// otherwise stay frozen at the last step.
#[must_use]
pub const fn card_status(status: &CoordinatorStatus) -> ShaderCacheStatus {
    if status.state.is_running() {
        status.shader_cache
    } else {
        ShaderCacheStatus {
            state: ShaderCacheState::Idle,
            done: 0,
            total: 0,
            fresh: false,
        }
    }
}

/// Starts the banner and the shader card over when another coordinator (or another access level
/// of it) is shown.
fn follow_remote(
    shell: &ShellState<'_>,
    tracker: &mut ShellTracker,
    caps: Capabilities,
    remote: bool,
) {
    let key = remote.then(|| {
        remote_key(
            shell.get_coordinator_epoch(),
            &shell.get_coordinator_name(),
            caps.role,
        )
    });
    if tracker.remote_key != key {
        tracker.remote_key = key;
        tracker.last = None;
        clear_own_banner(shell, tracker);
        // Another coordinator has its own build: the card starts over.
        tracker.shader_card.reset();
    }
}

/// The banner of the shown coordinator, on a change of its state.
fn show_banner(
    shell: &ShellState<'_>,
    tracker: &mut ShellTracker,
    status: &CoordinatorStatus,
    caps: Capabilities,
    remote: bool,
) {
    if tracker.last.as_ref() == Some(&status.state) {
        return;
    }
    if remote {
        let name = shell.get_coordinator_name().to_string();
        remote_banner(shell, tracker, &name, caps.role, &status.state);
    } else {
        match &status.state {
            CoordinatorState::Starting => set_own_banner(shell, tracker, STARTING_BANNER, 0),
            CoordinatorState::Error(reason) => {
                let mut text = format!("The coordinator could not start: {reason}");
                if port_in_use(reason) {
                    text.push_str(PORT_IN_USE_HINT);
                }
                set_own_banner(shell, tracker, &text, 2);
            }
            CoordinatorState::Running | CoordinatorState::Stopping | CoordinatorState::Stopped => {
                clear_own_banner(shell, tracker);
            }
        }
    }
    tracker.last = Some(status.state.clone());
}

/// The banner while a remote coordinator is shown: who is managed and with which access level,
/// or why it is not reachable.
fn remote_banner(
    shell: &ShellState<'_>,
    tracker: &mut ShellTracker,
    name: &str,
    role: AccessRole,
    state: &CoordinatorState,
) {
    let (text, tone) = remote_banner_line(name, role, state);
    set_own_banner(shell, tracker, &text, tone);
}

/// The text and tone of the remote banner. A failure shows the backend's reason alone: it
/// already names the coordinator ("Can't reach X", "X runs a different build ...").
#[must_use]
pub fn remote_banner_line(name: &str, role: AccessRole, state: &CoordinatorState) -> (String, i32) {
    match state {
        CoordinatorState::Starting => (format!("Connecting to {name}…"), 0),
        CoordinatorState::Running => (format!("Managing {name} remotely · {}", role_word(role)), 0),
        CoordinatorState::Error(reason) => (reason.clone(), 2),
        CoordinatorState::Stopping | CoordinatorState::Stopped => {
            (format!("{name} is not running."), 1)
        }
    }
}

/// "Admin" or "Monitor", the word the remote banner ends with.
#[must_use]
pub const fn role_word(role: AccessRole) -> &'static str {
    match role {
        AccessRole::Admin => "Admin",
        AccessRole::Monitor => "Monitor",
        AccessRole::Local => "This computer",
    }
}

/// A sidebar counter's text: empty (hidden) for zero.
#[must_use]
pub fn badge(count: usize) -> String {
    if count == 0 {
        String::new()
    } else {
        count.to_string()
    }
}

/// The tray menu's status line: the state, and while running how many devices are online.
#[must_use]
pub fn tray_status_line(state: &str, devices: usize) -> String {
    match (state, devices) {
        (_, 0) => state.to_owned(),
        (_, 1) => format!("{state} · 1 device online"),
        (_, n) => format!("{state} · {n} devices online"),
    }
}

/// Whether a failed start's reason says a port is already in use.
#[must_use]
pub fn port_in_use(reason: &str) -> bool {
    let reason = reason.to_lowercase();
    [
        "address already in use",
        "address in use",
        "os error 10048",
        "only one usage of each socket",
    ]
    .iter()
    .any(|needle| reason.contains(needle))
}

/// Puts the shell's own banner up. A start banner leaves a settings notice standing; a
/// problem replaces it.
pub fn set_own_banner(shell: &ShellState<'_>, tracker: &mut ShellTracker, text: &str, tone: i32) {
    let mut banner = Banner {
        text: shell.get_banner_text(),
        tone: shell.get_banner_tone(),
    };
    if put_own_banner(&mut banner, tracker, text, tone) {
        shell.set_banner_text(banner.text);
        shell.set_banner_tone(banner.tone);
    }
}

/// Takes the shell's own banner down, unless something else has replaced it.
pub fn clear_own_banner(shell: &ShellState<'_>, tracker: &mut ShellTracker) {
    if take_own_banner(&shell.get_banner_text(), tracker) {
        shell.set_banner_text(SharedString::new());
    }
}

/// The banner as the window shows it: its text and its tone.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Banner {
    /// The words; empty means no banner.
    text: SharedString,
    /// 0 information, 1 caution, 2 problem.
    tone: i32,
}

/// Puts `text` into `banner` as the shell's own. Returns false, and changes nothing, when a
/// start banner (tone below 2) would replace the settings notice that is showing.
fn put_own_banner(banner: &mut Banner, tracker: &mut ShellTracker, text: &str, tone: i32) -> bool {
    if tone < 2 && tracker.notice.as_ref() == Some(&banner.text) {
        return false;
    }
    let text = SharedString::from(text);
    banner.text = text.clone();
    banner.tone = tone;
    tracker.own_banner = Some(text);
    true
}

/// Forgets the shell's own banner. Returns true when `showing` is that banner, so the caller
/// empties it; false when there was none or something else has replaced it.
fn take_own_banner(showing: &SharedString, tracker: &mut ShellTracker) -> bool {
    tracker.own_banner.take().is_some_and(|own| *showing == own)
}

#[cfg(test)]
mod tests;
