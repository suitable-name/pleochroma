//! The backend for a coordinator on another computer, managed over the administration
//! protocol ([`pleochroma_net::admin::protocol`]).
//!
//! [`open`] returns at once. A background thread connects to the saved addresses all at once,
//! sets up mutual TLS with the credentials in `remotes/<id>/` ([`crate::settings::remotes`]),
//! says HELLO as a monitor or administrator and subscribes. From then on every pushed status is
//! cached (so [`CoordinatorBackend::status`] never waits on the network), events fan out to the
//! receivers [`CoordinatorBackend::events`] handed out, and log lines go into a bounded cache.
//! A command sends an [`AdminRequest`] and waits up to ten seconds for the response with the
//! same `req_id`; a refusal comes back as the coordinator's own plain words.
//!
//! The link is watched: 45 seconds without any push (the coordinator sends a heartbeat every
//! 15) counts as lost. A lost or failed connection is retried after 1, 2, 5, 10 and then every 30
//! seconds. When no saved address answers, the coordinator is looked for on the network by its
//! certificate authority ([`pleochroma_net::discovery::browse`]); the saved addresses are
//! updated only after the coordinator has answered at the new ones.
//!
//! Until the session is up, the status says [`CoordinatorState::Starting`] (the window shows
//! "Connecting..."); after a round of failures it says `Error("Can't reach <name>")`, or a plain
//! sentence for a refusal or a different build. The last status that arrived is kept, so a page
//! can show it greyed while the link is down.
//!
//! The parts: `connect` (dialing, TLS, the search for a moved coordinator) and `session` (the
//! connection thread and one session). Nothing here logs or returns a key, a pairing code or a
//! token.

mod clock;
mod connect;
mod session;
#[cfg(test)]
mod stub;
#[cfg(test)]
mod tests;

use crate::{
    blocks::thread_start::{SystemThreads, ThreadStarter},
    control::{
        backend::{
            AccessRole, Capabilities, CoordinatorBackend, CoordinatorEvent, CoordinatorState,
            CoordinatorStatus, EventReceiver, Fingerprint, IssuedToken, JobId, LogCursor, LogLevel,
            LogLine, PeerRole, SettingsPatch, TokenId,
        },
        events::EventHub,
        status::unix_now,
    },
    gui::util::lock,
    settings::remotes::{self, RemoteEntry, RemoteId},
};
use pleochroma_net::{
    admin::protocol::{AdminPush, AdminReply, AdminRequest, HEARTBEAT_TIMEOUT},
    messages, tls,
};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// How long a command waits for its response.
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// The waits between connection attempts; the last one repeats.
const BACKOFF: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(30),
];

/// How long a session must last before the waits between attempts start over.
const STABLE_SESSION: Duration = Duration::from_secs(10);

/// How long one TCP connect to a saved address may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// How long the network is searched for a coordinator that moved.
const REDISCOVER_WAIT: Duration = Duration::from_secs(4);

/// The least time between two searches of the network.
const REDISCOVER_EVERY: Duration = Duration::from_secs(30);

/// How long the session loop waits for a command when the socket has nothing to read before it
/// looks at the socket again. A command wakes the loop at once, so it waits for no poll.
const POLL: Duration = Duration::from_millis(25);

/// How long one read of the connected socket waits for the first byte of a push. Short, so the
/// loop is back at the commands at once.
const READ_SLICE: Duration = Duration::from_millis(2);

/// How long the whole TLS handshake may take before the attempt counts as not answered.
const HANDSHAKE_DEADLINE: Duration = Duration::from_secs(10);

/// How long one read of the handshake waits before it looks at the deadline and at `stop`.
const HANDSHAKE_SLICE: Duration = Duration::from_millis(200);

/// How long the rest of a message may take once its first byte has arrived.
const MESSAGE_TIMEOUT: Duration = Duration::from_secs(10);

/// How many log lines are kept.
const LOG_CACHE: usize = 2000;

/// The log level the session subscribes at; lines more detailed than this are not pushed. It is
/// Debug so the Log page's "Details" switch shows more for a remote coordinator too.
const SUBSCRIBED_LEVEL: LogLevel = LogLevel::Debug;

/// The waits and limits of one backend. Production values come from [`Timing::production`];
/// tests shorten them.
#[derive(Debug, Clone)]
struct Timing {
    /// How long the session loop waits for a command when the socket has nothing to read.
    poll: Duration,
    /// Silence after which the link counts as lost.
    heartbeat_timeout: Duration,
    /// How long a command waits for its response.
    request_timeout: Duration,
    /// Waits between connection attempts; the last one repeats.
    backoff: Vec<Duration>,
    /// How long one TCP connect may take.
    connect_timeout: Duration,
    /// How long the whole TLS handshake may take.
    handshake_deadline: Duration,
    /// Whether to search the network when no saved address answers.
    rediscover: bool,
}

impl Timing {
    /// The values the window runs with.
    fn production() -> Self {
        Self {
            poll: POLL,
            heartbeat_timeout: HEARTBEAT_TIMEOUT,
            request_timeout: REQUEST_TIMEOUT,
            backoff: BACKOFF.to_vec(),
            connect_timeout: CONNECT_TIMEOUT,
            handshake_deadline: HANDSHAKE_DEADLINE,
            rediscover: true,
        }
    }
}

/// Where the link stands.
#[derive(Debug, Clone)]
enum Link {
    /// Trying (the first time, or again after a loss).
    Connecting,
    /// A session is up.
    Connected,
    /// The last round of attempts failed; the text is the plain reason.
    Down(String),
}

/// What the connection thread and the callers share.
struct Shared {
    /// The saved entry; the name and addresses can change while running.
    entry: Mutex<RemoteEntry>,
    /// Where `ca.pem`, `client.pem` and `client.key` are.
    cert_dir: PathBuf,
    /// The settings folder to write changes of the entry to, if any.
    base: Option<PathBuf>,
    timing: Timing,
    link: Mutex<Link>,
    /// The last status the coordinator pushed.
    status: Mutex<Option<CoordinatorStatus>>,
    /// The coordinator's version from its last status.
    version: Mutex<Option<String>>,
    /// The window's event fan-out: a receiver that falls behind is told how many events it
    /// missed (see [`EventHub`]).
    events: EventHub,
    logs: Mutex<VecDeque<LogLine>>,
    /// Commands waiting for their response, by `req_id`.
    pending: Mutex<
        HashMap<u64, mpsc::Sender<Result<AdminReply, pleochroma_net::admin::protocol::AdminError>>>,
    >,
    /// Where commands go to reach the connection thread; `None` while not connected.
    sender: Mutex<Option<mpsc::Sender<AdminRequest>>>,
    next_id: AtomicU64,
    stop: AtomicBool,
}

impl Shared {
    fn new(entry: RemoteEntry, cert_dir: PathBuf, base: Option<PathBuf>, timing: Timing) -> Self {
        Self {
            entry: Mutex::new(entry),
            cert_dir,
            base,
            timing,
            link: Mutex::new(Link::Connecting),
            status: Mutex::new(None),
            version: Mutex::new(None),
            events: EventHub::new(),
            logs: Mutex::new(VecDeque::new()),
            pending: Mutex::new(HashMap::new()),
            sender: Mutex::new(None),
            next_id: AtomicU64::new(1),
            stop: AtomicBool::new(false),
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn name(&self) -> String {
        lock(&self.entry).name.clone()
    }

    fn set_link(&self, link: Link) {
        *lock(&self.link) = link;
    }

    /// Sleeps `total`, waking early when the backend is dropped.
    fn sleep(&self, total: Duration) {
        let end = Instant::now() + total;
        while !self.stopped() {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(Duration::from_millis(50)));
        }
    }

    /// Sends `event` to every receiver that still listens. A reader that fell behind is told
    /// how many events it missed before the next one; only a reader that is gone is forgotten.
    fn fan_out(&self, event: &CoordinatorEvent) {
        self.events.publish(event);
    }

    /// Ends the session's hold on the callers: no more commands, and waiting ones are released.
    fn drop_session(&self) {
        *lock(&self.sender) = None;
        lock(&self.pending).clear();
    }

    /// Adds a pushed log line to the cache. A line of another run of the coordinator (it
    /// restarted) starts the cache again; a line the cache already holds is not added twice.
    fn take_log(&self, line: LogLine) {
        let mut logs = lock(&self.logs);
        if let Some(last) = logs.back() {
            if last.run != line.run {
                logs.clear();
            } else if line.seq <= last.seq {
                return;
            }
        }
        if logs.len() >= LOG_CACHE {
            logs.pop_front();
        }
        logs.push_back(line);
    }

    /// The newest log line held, for a subscription to continue after.
    fn log_cursor(&self) -> Option<LogCursor> {
        lock(&self.logs).back().map(LogLine::cursor)
    }

    /// Takes in one message from the coordinator. An `Err` ends the session.
    fn handle_push(&self, push: AdminPush, subscribe_id: u64) -> Result<(), String> {
        match push {
            AdminPush::Status(status) => self.take_status(*status),
            AdminPush::Event(event) => self.fan_out(&event),
            AdminPush::Log(line) => self.take_log(line),
            AdminPush::Heartbeat => {}
            AdminPush::Response { req_id, result } => {
                if req_id == subscribe_id {
                    if let Err(refused) = result {
                        return Err(refused.message);
                    }
                } else {
                    let waiting = lock(&self.pending).remove(&req_id);
                    if let Some(waiting) = waiting {
                        // The caller may have given up already.
                        let _ = waiting.send(result);
                    }
                }
            }
        }
        Ok(())
    }

    /// Caches a pushed status and keeps the saved name in step with the coordinator's own.
    fn take_status(&self, status: CoordinatorStatus) {
        *lock(&self.version) = Some(status.version.clone());
        let renamed = {
            let mut entry = lock(&self.entry);
            if !status.name.trim().is_empty() && entry.name != status.name {
                entry.name.clone_from(&status.name);
                Some((entry.id.clone(), status.name.clone()))
            } else {
                None
            }
        };
        if let (Some((id, name)), Some(base)) = (renamed, &self.base) {
            remotes::update_in(base, &id, |e| e.name = name);
        }
        *lock(&self.status) = Some(status);
    }

    /// Writes "seen now" into the entry.
    fn mark_seen(&self) {
        let now = remotes::unix_now();
        let id = {
            let mut entry = lock(&self.entry);
            entry.last_seen = Some(now);
            entry.id.clone()
        };
        if let Some(base) = &self.base {
            remotes::update_in(base, &id, |e| e.last_seen = Some(now));
        }
    }
}

/// A coordinator on another computer, driven over the administration protocol.
pub struct RemoteBackend {
    shared: Arc<Shared>,
}

impl Drop for RemoteBackend {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
    }
}

/// Starts the connection to the saved coordinator `id` and returns at once.
///
/// `status()` says "Connecting..." until the session is up. An id that is not saved (or no
/// settings folder yet) gives a backend that only says so.
#[must_use]
pub fn open(id: &RemoteId) -> Arc<dyn CoordinatorBackend> {
    let found =
        remotes::base_dir().and_then(|base| remotes::find_in(&base, id).map(|entry| (base, entry)));
    found.map_or_else(
        || Arc::new(RemoteBackend::unavailable(id)),
        |(base, entry)| {
            let cert_dir = remotes::cert_dir_in(&base, id);
            RemoteBackend::start(entry, cert_dir, Some(base), Timing::production())
        },
    )
}

impl RemoteBackend {
    /// A backend whose connection thread is running.
    fn start(
        entry: RemoteEntry,
        cert_dir: PathBuf,
        base: Option<PathBuf>,
        timing: Timing,
    ) -> Arc<Self> {
        Self::start_with(&SystemThreads, entry, cert_dir, base, timing)
    }

    /// [`Self::start`] with the step that starts the connection thread given.
    fn start_with(
        starter: &impl ThreadStarter,
        entry: RemoteEntry,
        cert_dir: PathBuf,
        base: Option<PathBuf>,
        timing: Timing,
    ) -> Arc<Self> {
        let shared = Arc::new(Shared::new(entry, cert_dir, base, timing));
        let thread_shared = Arc::clone(&shared);
        let spawned = starter.start("remote-admin", move || session::run(&thread_shared));
        if spawned.is_err() {
            shared.set_link(Link::Down(
                "This computer could not start the connection. Close other programs and try again."
                    .to_owned(),
            ));
        }
        Arc::new(Self { shared })
    }

    /// A backend for an id that is not saved: it only reports that.
    fn unavailable(id: &RemoteId) -> Self {
        let entry = RemoteEntry {
            id: id.clone(),
            name: id.0.clone(),
            addresses: Vec::new(),
            role: AccessRole::Monitor,
            ca_fingerprint: String::new(),
            last_seen: None,
        };
        let shared = Shared::new(entry, PathBuf::new(), None, Timing::production());
        shared.set_link(Link::Down(
            "This coordinator is no longer saved on this computer.".to_owned(),
        ));
        Self {
            shared: Arc::new(shared),
        }
    }

    /// Sends one request and waits for the response with its `req_id`.
    fn request(&self, build: impl FnOnce(u64) -> AdminRequest) -> Result<AdminReply, String> {
        let shared = &self.shared;
        let name = shared.name();
        let not_connected = || format!("Not connected to {name} right now. Try again in a moment.");
        let id = shared.next_id.fetch_add(1, Ordering::SeqCst);
        let sender = lock(&shared.sender).clone().ok_or_else(not_connected)?;
        let (reply_tx, reply_rx) = mpsc::channel();
        lock(&shared.pending).insert(id, reply_tx);
        if sender.send(build(id)).is_err() {
            lock(&shared.pending).remove(&id);
            return Err(not_connected());
        }
        match reply_rx.recv_timeout(shared.timing.request_timeout) {
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(refused)) => Err(refused.message),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                lock(&shared.pending).remove(&id);
                Err(format!("{name} did not answer in time. Try again."))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(format!(
                "The connection to {name} was lost. Try again once it is back."
            )),
        }
    }

    /// [`Self::request`] for a command that answers `Done`.
    fn command(&self, build: impl FnOnce(u64) -> AdminRequest) -> Result<(), String> {
        if matches!(self.request(build)?, AdminReply::Done) {
            Ok(())
        } else {
            Err("The coordinator sent an answer this computer did not expect.".to_owned())
        }
    }
}

/// The longest a pairing code may claim to live: a small multiple of the coordinator's
/// own lifetime for one (a coordinator of another setting may allow somewhat longer).
const MAX_TOKEN_LIFETIME_SECS: u64 = 4 * crate::enroll::TOKEN_TTL_SECS;

/// Limits the lifetime a reply claims, where the reply enters this process: the dialogs add
/// it to `Instant::now()`, which panics on a huge value.
fn clamp_lifetime(mut token: IssuedToken) -> IssuedToken {
    token.expires_in_secs = token.expires_in_secs.min(MAX_TOKEN_LIFETIME_SECS);
    token
}

impl CoordinatorBackend for RemoteBackend {
    fn status(&self) -> CoordinatorStatus {
        let shared = &self.shared;
        let link = lock(&shared.link).clone();
        let cached = lock(&shared.status)
            .clone()
            .map(|status| clock::with_clock_warning(status, unix_now()));
        let placeholder = |state| {
            CoordinatorStatus::minimal(
                shared.name(),
                env!("CARGO_PKG_VERSION"),
                messages::PROTOCOL_VERSION,
                state,
            )
        };
        match link {
            Link::Connected => cached.unwrap_or_else(|| placeholder(CoordinatorState::Starting)),
            Link::Connecting => {
                let mut status = cached.unwrap_or_else(|| placeholder(CoordinatorState::Starting));
                status.state = CoordinatorState::Starting;
                status
            }
            Link::Down(text) => {
                let state = CoordinatorState::Error(text);
                let mut status = cached.unwrap_or_else(|| placeholder(state.clone()));
                status.state = state;
                status
            }
        }
    }

    fn events(&self) -> EventReceiver {
        self.shared.events.subscribe()
    }

    fn logs(&self, min: tracing::Level, limit: usize) -> Vec<LogLine> {
        let min = LogLevel::from(min);
        let mut newest: Vec<LogLine> = lock(&self.shared.logs)
            .iter()
            .rev()
            .filter(|line| line.level.passes(min))
            .take(limit)
            .cloned()
            .collect();
        newest.reverse();
        newest
    }

    fn logs_after(
        &self,
        min: tracing::Level,
        after: Option<LogCursor>,
        limit: usize,
    ) -> Vec<LogLine> {
        let min = LogLevel::from(min);
        let mut newest: Vec<LogLine> = {
            let logs = lock(&self.shared.logs);
            // Only the lines of the cursor's run that are newer than it, newest first; a cursor
            // of another run (the coordinator restarted) or none takes the newest lines as
            // they are.
            let same_run = after.filter(|c| logs.back().is_some_and(|last| last.run == c.run));
            logs.iter()
                .rev()
                .take_while(|line| same_run.is_none_or(|c| line.seq > c.seq))
                .filter(|line| line.level.passes(min))
                .take(limit)
                .cloned()
                .collect()
        };
        newest.reverse();
        newest
    }

    fn issue_token(&self, role: PeerRole, default_name: &str) -> Result<IssuedToken, String> {
        let reply = self.request(|req_id| AdminRequest::IssueToken {
            req_id,
            role,
            name: default_name.to_owned(),
        })?;
        if let AdminReply::Token(token) = reply {
            Ok(clamp_lifetime(token))
        } else {
            Err("The coordinator sent an answer this computer did not expect.".to_owned())
        }
    }

    fn cancel_token(&self, id: TokenId) -> Result<(), String> {
        // No answer is awaited, and a stale code expires by itself. The response to an
        // unknown `req_id` is ignored. A request that could not be sent is told.
        const GONE: &str =
            "The connection to the coordinator is gone, so the code runs out by itself.";
        let sender = lock(&self.shared.sender)
            .clone()
            .ok_or_else(|| GONE.to_owned())?;
        let req_id = self.shared.next_id.fetch_add(1, Ordering::SeqCst);
        sender
            .send(AdminRequest::CancelToken { req_id, id })
            .map_err(|_| GONE.to_owned())
    }

    fn revoke(&self, fp: &Fingerprint) -> Result<(), String> {
        let fingerprint = tls::fingerprint_to_hex(fp);
        self.command(|req_id| AdminRequest::Revoke {
            req_id,
            fingerprint,
        })
    }

    fn rename(&self, fp: &Fingerprint, name: &str) -> Result<(), String> {
        let fingerprint = tls::fingerprint_to_hex(fp);
        self.command(|req_id| AdminRequest::Rename {
            req_id,
            fingerprint,
            name: name.to_owned(),
        })
    }

    fn cancel_job(&self, id: JobId) -> Result<(), String> {
        self.command(|req_id| AdminRequest::CancelJob { req_id, id })
    }

    fn delete_job(&self, id: JobId) -> Result<(), String> {
        self.command(|req_id| AdminRequest::DeleteJob { req_id, id })
    }

    fn disconnect_worker(&self, fp: &Fingerprint) -> Result<(), String> {
        let fingerprint = tls::fingerprint_to_hex(fp);
        self.command(|req_id| AdminRequest::DisconnectWorker {
            req_id,
            fingerprint,
        })
    }

    fn apply_settings(&self, patch: &SettingsPatch) -> Result<(), String> {
        let patch = patch.clone();
        self.command(|req_id| AdminRequest::ApplySettings { req_id, patch })
    }

    fn is_remote(&self) -> bool {
        true
    }

    fn restart(&self) -> Result<(), String> {
        self.command(|req_id| AdminRequest::Restart { req_id })
    }

    fn capabilities(&self) -> Capabilities {
        let role = lock(&self.shared.entry).role;
        match role {
            AccessRole::Admin => Capabilities::admin(),
            AccessRole::Monitor | AccessRole::Local => Capabilities::monitor(),
        }
    }
}
