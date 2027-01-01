//! Window-test helpers: a fake [`CoordinatorBackend`] and readers for what a page shows, so a
//! window test asserts values (a property, a text, a state, the rows of a model) and never
//! compares pixels.
//!
//! The window itself needs a Slint platform, which a test supplies the way
//! `tests/gui_screens/main.rs` does (the `uiprobe` harness). Nothing here opens a window.

use crate::{
    blocks::lock::lock,
    control::{
        backend::{
            Capabilities, CoordinatorBackend, CoordinatorEvent, CoordinatorState,
            CoordinatorStatus, EventReceiver, Fingerprint, IssuedToken, JobId, LogLine, PeerRole,
            SettingsPatch, TokenId,
        },
        events::{EventSender, event_channel},
        status::StartValues,
    },
};
use slint::{ComponentHandle, Model, ModelRc, SharedString};
use std::sync::{Mutex, MutexGuard};

/// What a [`FakeBackend`] holds.
struct Inner {
    status: CoordinatorStatus,
    capabilities: Capabilities,
    logs: Vec<LogLine>,
    /// When set, every command answers `Err` with this text.
    refusal: Option<String>,
    /// Every call so far, as `method` or `method:detail`, in order.
    calls: Vec<String>,
    senders: Vec<EventSender>,
    /// What the fake coordinator was started with (restart-only values).
    start_values: Option<StartValues>,
    /// When set, `issue_token` answers the asked name with this number appended, as a
    /// coordinator does for a name already in use.
    number_names: Option<u32>,
    /// The lifetime in seconds `issue_token` reports (0: the code is over as soon as it is
    /// looked at).
    code_lifetime_secs: u64,
    /// When set, `cancel_token` fails with this sentence (after it was noted).
    cancel_error: Option<String>,
    /// While set and closed, `status` waits (up to ten seconds) before it answers.
    status_gate: Option<StatusGate>,
    /// While set and closed, `apply_settings` waits (up to ten seconds) before it answers.
    apply_gate: Option<StatusGate>,
    /// What `is_remote` answers.
    remote: bool,
}

/// A door a test holds shut so that [`FakeBackend::status`] stays busy until the test opens
/// it: the proof that a caller does not wait for the status.
#[derive(Clone)]
pub struct StatusGate(std::sync::Arc<(Mutex<bool>, std::sync::Condvar)>);

impl StatusGate {
    fn shut() -> Self {
        Self(std::sync::Arc::new((
            Mutex::new(false),
            std::sync::Condvar::new(),
        )))
    }

    /// Opens the door: every waiting and later `status` answers at once.
    pub fn release(&self) {
        let (open, changed) = &*self.0;
        *lock(open) = true;
        changed.notify_all();
    }

    fn wait(&self) {
        let (open, changed) = &*self.0;
        let guard = lock(open);
        let _ = crate::blocks::lock::wait_timeout_while(
            changed,
            guard,
            std::time::Duration::from_secs(10),
            |open| !*open,
        );
    }
}

/// A [`CoordinatorBackend`] that answers from values the test sets and records every command it
/// is given. It touches no file, port or thread.
pub struct FakeBackend {
    inner: Mutex<Inner>,
}

impl FakeBackend {
    /// A backend in `state` that may do everything a local coordinator may.
    #[must_use]
    pub fn new(state: CoordinatorState) -> Self {
        Self::with_capabilities(state, Capabilities::local())
    }

    /// A backend in `state` with the given `capabilities` (for example
    /// [`Capabilities::monitor`] for a read-only page).
    #[must_use]
    pub fn with_capabilities(state: CoordinatorState, capabilities: Capabilities) -> Self {
        Self {
            inner: Mutex::new(Inner {
                status: CoordinatorStatus::minimal("Test", "0", 45, state),
                capabilities,
                logs: Vec::new(),
                refusal: None,
                calls: Vec::new(),
                senders: Vec::new(),
                start_values: None,
                number_names: None,
                code_lifetime_secs: 0,
                cancel_error: None,
                status_gate: None,
                apply_gate: None,
                remote: false,
            }),
        }
    }

    /// Sets what [`CoordinatorBackend::start_values`] returns (`None`: nothing runs here).
    pub fn set_start_values(&self, values: Option<StartValues>) {
        self.lock().start_values = values;
    }

    /// Makes `issue_token` number the name it is asked for ("Garage" becomes "Garage 2").
    pub fn number_issued_names(&self, number: Option<u32>) {
        self.lock().number_names = number;
    }

    /// Sets the lifetime, in seconds, `issue_token` reports for the codes it makes.
    pub fn set_code_lifetime(&self, secs: u64) {
        self.lock().code_lifetime_secs = secs;
    }

    /// Makes `cancel_token` fail with `sentence` (`None`: it works again).
    pub fn fail_cancel_with(&self, sentence: Option<&str>) {
        self.lock().cancel_error = sentence.map(str::to_owned);
    }

    /// Shuts the door of [`CoordinatorBackend::status`]: it waits until the returned gate is
    /// released.
    pub fn hold_status(&self) -> StatusGate {
        let gate = StatusGate::shut();
        self.lock().status_gate = Some(gate.clone());
        gate
    }

    /// Shuts the door of [`CoordinatorBackend::apply_settings`], like [`Self::hold_status`];
    /// the call is recorded once it has passed.
    pub fn hold_apply(&self) -> StatusGate {
        let gate = StatusGate::shut();
        self.lock().apply_gate = Some(gate.clone());
        gate
    }

    /// Makes the fake a coordinator on another computer (or this one again).
    pub fn set_remote(&self, remote: bool) {
        self.lock().remote = remote;
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        lock(&self.inner)
    }

    /// Replaces the snapshot [`CoordinatorBackend::status`] returns.
    pub fn set_status(&self, status: CoordinatorStatus) {
        self.lock().status = status;
    }

    /// Replaces the log lines [`CoordinatorBackend::logs`] returns.
    pub fn set_logs(&self, logs: Vec<LogLine>) {
        self.lock().logs = logs;
    }

    /// Makes every command answer `Err(reason)` (`None`: they succeed again).
    pub fn refuse_with(&self, reason: Option<&str>) {
        self.lock().refusal = reason.map(str::to_owned);
    }

    /// Sends `event` to every receiver [`CoordinatorBackend::events`] handed out.
    pub fn push_event(&self, event: &CoordinatorEvent) {
        self.lock()
            .senders
            .retain(|sender| sender.send(event.clone()));
    }

    /// Tells every receiver [`CoordinatorBackend::events`] handed out that `missed` events
    /// were lost (what a stalled window sees after the hub skipped some).
    pub fn push_lagged(&self, missed: u64) {
        self.lock()
            .senders
            .retain(|sender| sender.send_lagged(missed));
    }

    /// Every command received so far, in order, as `method` or `method:detail`
    /// (`cancel_job:<hex id>`, `rename:<name>`, `disconnect_worker:<hex fingerprint>`, ...).
    #[must_use]
    pub fn calls(&self) -> Vec<String> {
        self.lock().calls.clone()
    }

    /// Records `call` and answers the command: `Err` while a refusal is set.
    fn command(&self, call: String) -> Result<(), String> {
        let mut inner = self.lock();
        inner.calls.push(call);
        inner.refusal.clone().map_or(Ok(()), Err)
    }
}

impl CoordinatorBackend for FakeBackend {
    fn status(&self) -> CoordinatorStatus {
        let gate = self.lock().status_gate.clone();
        if let Some(gate) = gate {
            gate.wait();
        }
        self.lock().status.clone()
    }

    fn events(&self) -> EventReceiver {
        let (sender, receiver) = event_channel();
        self.lock().senders.push(sender);
        receiver
    }

    fn logs(&self, _min: tracing::Level, limit: usize) -> Vec<LogLine> {
        let inner = self.lock();
        let skip = inner.logs.len().saturating_sub(limit);
        inner.logs.iter().skip(skip).cloned().collect()
    }

    fn issue_token(&self, role: PeerRole, default_name: &str) -> Result<IssuedToken, String> {
        self.command(format!("issue_token:{role:?}:{default_name}"))?;
        let name = self.lock().number_names.map_or_else(
            || default_name.to_owned(),
            |n| format!("{default_name} {n}"),
        );
        Ok(IssuedToken {
            id: TokenId(1),
            token: "test-token".to_owned(),
            link: "test-link".to_owned(),
            name,
            expires_in_secs: self.lock().code_lifetime_secs,
        })
    }

    fn cancel_token(&self, id: TokenId) -> Result<(), String> {
        let mut state = self.lock();
        state.calls.push(format!("cancel_token:{}", id.0));
        state.cancel_error.clone().map_or(Ok(()), Err)
    }

    fn revoke(&self, fp: &Fingerprint) -> Result<(), String> {
        self.command(format!(
            "revoke:{}",
            pleochroma_net::tls::fingerprint_to_hex(fp)
        ))
    }

    fn rename(&self, fp: &Fingerprint, name: &str) -> Result<(), String> {
        self.command(format!(
            "rename:{}:{name}",
            pleochroma_net::tls::fingerprint_to_hex(fp)
        ))
    }

    fn cancel_job(&self, id: JobId) -> Result<(), String> {
        self.command(format!("cancel_job:{id}"))
    }

    fn delete_job(&self, id: JobId) -> Result<(), String> {
        self.command(format!("delete_job:{id}"))
    }

    fn disconnect_worker(&self, fp: &Fingerprint) -> Result<(), String> {
        self.command(format!(
            "disconnect_worker:{}",
            pleochroma_net::tls::fingerprint_to_hex(fp)
        ))
    }

    fn apply_settings(&self, patch: &SettingsPatch) -> Result<(), String> {
        let gate = self.lock().apply_gate.clone();
        if let Some(gate) = gate {
            gate.wait();
        }
        self.command(format!("apply_settings:{patch:?}"))
    }

    fn is_remote(&self) -> bool {
        self.lock().remote
    }

    fn restart(&self) -> Result<(), String> {
        self.command("restart".to_owned())
    }

    fn set_accept_any_certificate(&self, on: bool) -> Result<bool, String> {
        self.command(format!("set_accept_any_certificate:{on}"))
            .map(|()| true)
    }

    fn start_values(&self) -> Option<StartValues> {
        self.lock().start_values.clone()
    }

    fn capabilities(&self) -> Capabilities {
        self.lock().capabilities
    }
}

/// A [`FakeBackend`] that also records the method and thread of every backend call.
///
/// That is, for every call of the [`CoordinatorBackend`] trait, the method and the thread that made it (the reads `FakeBackend::calls` leaves out included), to
/// prove which thread a page asks what.
pub struct RecordingBackend {
    inner: FakeBackend,
    seen: Mutex<Vec<(&'static str, std::thread::ThreadId)>>,
}

impl RecordingBackend {
    /// A recording backend in `state` that may do everything a local coordinator may.
    #[must_use]
    pub fn new(state: CoordinatorState) -> Self {
        Self {
            inner: FakeBackend::new(state),
            seen: Mutex::new(Vec::new()),
        }
    }

    /// The fake underneath, to set what it answers.
    #[must_use]
    pub const fn fake(&self) -> &FakeBackend {
        &self.inner
    }

    /// Every call so far: the method and the thread that made it, in order.
    #[must_use]
    pub fn seen(&self) -> Vec<(&'static str, std::thread::ThreadId)> {
        lock(&self.seen).clone()
    }

    fn note(&self, method: &'static str) {
        lock(&self.seen).push((method, std::thread::current().id()));
    }
}

impl CoordinatorBackend for RecordingBackend {
    fn status(&self) -> CoordinatorStatus {
        self.note("status");
        self.inner.status()
    }

    fn events(&self) -> EventReceiver {
        self.note("events");
        self.inner.events()
    }

    fn logs(&self, min: tracing::Level, limit: usize) -> Vec<LogLine> {
        self.note("logs");
        self.inner.logs(min, limit)
    }

    fn issue_token(&self, role: PeerRole, default_name: &str) -> Result<IssuedToken, String> {
        self.note("issue_token");
        self.inner.issue_token(role, default_name)
    }

    fn cancel_token(&self, id: TokenId) -> Result<(), String> {
        self.note("cancel_token");
        self.inner.cancel_token(id)
    }

    fn revoke(&self, fp: &Fingerprint) -> Result<(), String> {
        self.note("revoke");
        self.inner.revoke(fp)
    }

    fn rename(&self, fp: &Fingerprint, name: &str) -> Result<(), String> {
        self.note("rename");
        self.inner.rename(fp, name)
    }

    fn cancel_job(&self, id: JobId) -> Result<(), String> {
        self.note("cancel_job");
        self.inner.cancel_job(id)
    }

    fn delete_job(&self, id: JobId) -> Result<(), String> {
        self.note("delete_job");
        self.inner.delete_job(id)
    }

    fn disconnect_worker(&self, fp: &Fingerprint) -> Result<(), String> {
        self.note("disconnect_worker");
        self.inner.disconnect_worker(fp)
    }

    fn apply_settings(&self, patch: &SettingsPatch) -> Result<(), String> {
        self.note("apply_settings");
        self.inner.apply_settings(patch)
    }

    fn restart(&self) -> Result<(), String> {
        self.note("restart");
        self.inner.restart()
    }

    fn set_accept_any_certificate(&self, on: bool) -> Result<bool, String> {
        self.note("set_accept_any_certificate");
        self.inner.set_accept_any_certificate(on)
    }

    fn start_values(&self) -> Option<StartValues> {
        self.note("start_values");
        self.inner.start_values()
    }

    fn capabilities(&self) -> Capabilities {
        self.note("capabilities");
        self.inner.capabilities()
    }

    fn is_remote(&self) -> bool {
        self.inner.is_remote()
    }
}

/// Lets timers and animations that are due run, so what a page shows is current.
pub fn settle() {
    slint::platform::update_timers_and_animations();
}

/// Reads one value of a window (a global's property, a page's text or state) after [`settle`].
///
/// ```text
/// let page = read(&window, |w| w.global::<ShellState>().get_page());
/// ```
pub fn read<W: ComponentHandle, T>(window: &W, getter: impl FnOnce(&W) -> T) -> T {
    settle();
    getter(window)
}

/// Every row of `model`, in order.
#[must_use]
pub fn rows<T: Clone + 'static>(model: &ModelRc<T>) -> Vec<T> {
    (0..model.row_count())
        .filter_map(|row| model.row_data(row))
        .collect()
}

/// Every row of a text model, as plain strings.
#[must_use]
pub fn texts(model: &ModelRc<SharedString>) -> Vec<String> {
    rows(model).iter().map(ToString::to_string).collect()
}
