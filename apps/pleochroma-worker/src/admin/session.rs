//! One remote administration session: the gate that lets it in and the loop that serves it.
//!
//! # The gate
//!
//! [`serve_connection`] runs for a monitor or admin certificate once the viewer port has
//! authenticated it (`crate::serve`). It reads the `HELLO`, applies the viewer port's rule for
//! remote administration (`crate::serve::handshake::check_role_with_admin`: the setting is on,
//! the `HELLO` role is the certificate's role and the certificate is on the role's allowlist,
//! read afresh for every connection) and answers a `WELCOME` or a plain refusal.
//!
//! # The loop
//!
//! [`run`] reads [`AdminRequest`]s and answers each with exactly one
//! [`AdminPush::Response`] (a run of them for `FetchResult`). Every request goes through, in
//! this order:
//!
//! 1. the permission table (`permissions::allowed`): a monitor may read, an administrator may
//!    do everything except make monitor and administrator codes;
//! 2. the limits (`validate::request`);
//! 3. the action, through the same control API the coordinator window uses
//!    ([`ServeCore`]'s methods, `ServeCore::apply_settings` for a settings change);
//! 4. for a command, the audit trail: a `CoordinatorEvent::AdminAction` for every subscriber
//!    (the coordinator's own window included) and one `info` log line,
//!    `admin action: <name> (<fingerprint>) <action> <target>`.
//!
//! What no request can do (network and port changes, the remote-administration switch,
//! resetting pairings, rotating the issuing secret, exporting a backup, stopping the
//! coordinator, making monitor and administrator codes) is not in the protocol at all: the
//! switch and the rest only exist on the coordinator's own computer, and the one request
//! that could reach a monitor or administrator code (`IssueToken`) is refused here twice.
//!
//! After `Subscribe` the session also pushes, on its own schedule: the status at most once
//! per requested interval (never faster than once a second) and only when it changed, every
//! coordinator event, the log lines at the subscribed level (none for a monitor, because a log
//! line can hold a local folder path), and a heartbeat every 15 seconds. A subscribed session is exempt from the idle close; an unsubscribed one ends
//! after five silent minutes.
//!
//! Nothing here writes a token, a pairing link or a key to a log: a code appears only in the
//! reply that carries it to the administrator who asked.

use super::{
    SessionIo,
    io::{Poll, ReadTimeout, poll_message},
    restart, results,
};
use crate::{
    control::{
        audit::{AdminActionKind, clean},
        events::EventReceiver,
        status,
        table::device_name_of_common_name,
    },
    pki::role::{allowlist_in, role_name, subject_common_name},
    serve::{
        ServeCore,
        handshake::{self, AdminPolicy, HelloCheck},
    },
    settings,
};
use pleochroma_net::{
    admin::{
        permissions::{self, NeverRemote, access_role_for, never_remote_denial},
        protocol::{
            AdminError, AdminPush, AdminReply, AdminRequest, HEARTBEAT_INTERVAL,
            MIN_STATUS_INTERVAL_MS, idle_close_applies,
        },
        status::{
            AccessRole, CoordinatorEvent, CoordinatorStatus, JobId, LogCursor, LogLevel, LogLine,
            SettingsPatch, fingerprint_short,
        },
        validate,
    },
    framing::{FramingError, IDLE_READ_TIMEOUT},
    handshake::UNKNOWN_BUILD_HASH,
    messages::{
        NetError, PayloadEncoding, PeerRole, Welcome, control_frame_refusal, error_codes,
        write_control_message,
    },
    tls::{Allowlist, Fingerprint, fingerprint, fingerprint_from_hex, fingerprint_to_hex},
};
use std::{
    collections::VecDeque,
    net::SocketAddr,
    sync::{Arc, mpsc::Receiver},
    time::{Duration, Instant},
};

/// How long the loop waits for the first byte of a request before it looks after the pushes.
const POLL: Duration = Duration::from_millis(100);

/// How long a write may take before the administrator is given up on.
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);

/// How many log lines a new subscriber gets from before it subscribed.
const LOG_BACKLOG: usize = 200;

/// The most pushes of one kind sent in one round, so a flood cannot starve the requests.
const PUSH_BURST: usize = 256;

/// The refusal for revoking the device that is asking.
const NOT_YOURSELF: &str = "You cannot remove the device you are connected with. Remove it on \
     the coordinator's own computer, or from another administrator.";

/// Whether the certificate `fingerprint` is on `role`'s allowlist in the coordinator's
/// certificate folder. Read from the file every time, so removing a device takes effect at its
/// next connection (and `revoke` closes the live ones).
pub(crate) fn is_listed(host: &ServeCore, role: PeerRole, fingerprint: &Fingerprint) -> bool {
    host.control.pki_dir().is_some_and(|dir| {
        Allowlist::load(&allowlist_in(&dir, role)).is_ok_and(|list| list.contains(fingerprint))
    })
}

/// The device name a certificate stands for: its Common Name without the role prefix, or the
/// short fingerprint when it has none. Control characters are dropped, so the name is safe in
/// a log line.
fn certificate_name(
    certificate: &rustls::pki_types::CertificateDer<'_>,
    fingerprint: &Fingerprint,
) -> String {
    subject_common_name(certificate.as_ref())
        .ok()
        .flatten()
        .map(|cn| device_name_of_common_name(&cn).to_owned())
        .map(|name| pleochroma_net::tls::sanitize_allowlist_label(&name))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| fingerprint_short(&fingerprint_to_hex(fingerprint)))
}

/// Runs the gate and then the session for one authenticated monitor or admin connection.
///
/// `certificate` is the peer's client certificate (always present over TLS). Anything the gate
/// refuses gets a plain `ErrorMsg` in place of `WELCOME`, and the connection ends. `admitted`
/// is called once the `WELCOME` is sent, which is when the connection counts as connected.
/// `timeouts.handshake` is the total time the `HELLO` may take
/// (`ConnectionTimeouts::handshake` of the listener the connection came in on).
///
/// # Errors
///
/// [`NetError`] for a transport failure while reading the `HELLO` or inside the session.
pub fn serve_connection<S: SessionIo + crate::blocks::deadline_stream::TimeoutWrite>(
    mut stream: S,
    role: PeerRole,
    certificate: Option<&rustls::pki_types::CertificateDer<'static>>,
    peer: Option<SocketAddr>,
    host: &Arc<ServeCore>,
    admitted: &dyn Fn(),
    timeouts: &crate::serve::ConnectionTimeouts,
) -> Result<(), NetError> {
    let Some(certificate) = certificate else {
        // Cannot happen over TLS (the server demands a client certificate).
        return Ok(());
    };
    let fingerprint = fingerprint(certificate);
    let name = certificate_name(certificate, &fingerprint);
    let policy = AdminPolicy {
        enabled: host.info.remote_admin && host.control.remote_admin(),
        listed: is_listed(host, role, &fingerprint),
    };
    let check =
        handshake::read_and_check_hello_admin(&mut stream, Some(role), policy, timeouts.handshake)?;
    match check {
        HelloCheck::Refused(refusal) => {
            handshake::send_refusal_to(&mut stream, &timeouts.standing_replies(), peer, &refusal);
            Ok(())
        }
        HelloCheck::Accepted(hello) if hello.role == role => {
            // The administrator needs the same protocol, not the same render build: the
            // `WELCOME` carries no build identity and no render capability.
            let welcome = Welcome::new(
                UNKNOWN_BUILD_HASH,
                UNKNOWN_BUILD_HASH,
                None,
                false,
                false,
                None,
                PayloadEncoding::Raw,
            );
            timeouts
                .standing_replies()
                .message(&mut stream, "admin WELCOME", &welcome)?;
            // Admitted: listed as connected from here on.
            admitted();
            tracing::info!(
                "admin session: {name} ({}) connected as {} from {}",
                fingerprint_short(&fingerprint_to_hex(&fingerprint)),
                role_name(role),
                peer.map_or_else(|| "an unknown address".to_owned(), |p| p.ip().to_string()),
            );
            let result = run(&mut stream, role, fingerprint, &name, host);
            tracing::info!(
                "admin session: {name} ({}) disconnected",
                fingerprint_short(&fingerprint_to_hex(&fingerprint))
            );
            result
        }
        HelloCheck::Accepted(_) => Ok(()),
    }
}

/// Serves the requests of one admitted administrator until it disconnects.
///
/// `role` is `Monitor` or `Admin` (anything else ends at once); `fingerprint` and `name` name
/// the device in the audit trail. Ends `Ok` when the peer closes the connection, the idle
/// rule applies, or the connection is closed under it (the device was removed).
///
/// # Errors
///
/// [`NetError`] for a transport failure, a frame over the control limit or bytes that are no
/// request.
pub fn run<S: SessionIo>(
    stream: &mut S,
    role: PeerRole,
    fingerprint: Fingerprint,
    name: &str,
    host: &Arc<ServeCore>,
) -> Result<(), NetError> {
    let Some(access) = access_role_for(role) else {
        return Ok(());
    };
    // Best effort, like every socket tuning: without it a stalled peer is found by keepalive.
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    Session {
        stream,
        timeouts: ReadTimeout::default(),
        access,
        who: format!(
            "{name} ({})",
            fingerprint_short(&fingerprint_to_hex(&fingerprint))
        ),
        fingerprint,
        host,
        push: None,
        last_request: Instant::now(),
    }
    .serve()
}

/// Sends `push` through a session built around `stream`, the way the loop would (tests only).
#[cfg(test)]
pub(super) fn send_through<S: SessionIo>(
    stream: &mut S,
    host: &Arc<ServeCore>,
    push: &AdminPush,
) -> Result<(), NetError> {
    Session {
        stream,
        timeouts: ReadTimeout::default(),
        access: AccessRole::Admin,
        who: "Test (ab12cd34)".to_owned(),
        fingerprint: [0; 32],
        host,
        push: None,
        last_request: Instant::now(),
    }
    .send(push)
}

/// Runs a session on `stream` as if its last request came at `last_request`, so a test decides
/// how long the session has been quiet without waiting for it (tests only).
#[cfg(test)]
pub(super) fn serve_quiet_since<S: SessionIo>(
    stream: &mut S,
    host: &Arc<ServeCore>,
    last_request: Instant,
) -> Result<(), NetError> {
    Session {
        stream,
        timeouts: ReadTimeout::default(),
        access: AccessRole::Admin,
        who: "Test (ab12cd34)".to_owned(),
        fingerprint: [0; 32],
        host,
        push: None,
        last_request,
    }
    .serve()
}

/// What `Subscribe` switches on.
struct Push {
    /// The least time between two status pushes.
    every: Duration,
    /// When the next status is due.
    next_status: Instant,
    /// The last status sent, without the clock-driven fields (see [`stable_view`]).
    sent: Option<CoordinatorStatus>,
    /// The log level asked for; `None` sends no log lines.
    level: Option<LogLevel>,
    /// Log lines from before the subscription, sent first.
    backlog: VecDeque<LogLine>,
    /// Coordinator events from the subscription on.
    events: EventReceiver,
    /// Log lines from the subscription on.
    logs: Option<Receiver<LogLine>>,
    /// When the next heartbeat is due.
    next_heartbeat: Instant,
}

impl Push {
    /// Called after the events were drained: when the hub reported that this session missed
    /// some, the full status is due at once and goes out even if it looks unchanged, so the
    /// administrator's view is rebuilt from the coordinator. The gap itself is never sent on
    /// (it is no wire event). Returns whether events were missed.
    fn after_gap(&mut self, now: Instant) -> bool {
        if self.events.take_lagged().is_none() {
            return false;
        }
        self.next_status = now;
        self.sent = None;
        true
    }
}

struct Session<'a, S> {
    stream: &'a mut S,
    timeouts: ReadTimeout,
    access: AccessRole,
    /// "Laptop (ab12cd34)": who the audit trail names.
    who: String,
    fingerprint: Fingerprint,
    host: &'a Arc<ServeCore>,
    push: Option<Push>,
    last_request: Instant,
}

/// The status without what changes with the clock alone (a device's "last seen" is the moment
/// of the snapshot while it is online), so an idle coordinator pushes nothing.
fn stable_view(status: &CoordinatorStatus) -> CoordinatorStatus {
    let mut view = status.clone();
    view.now = 0;
    for device in &mut view.devices {
        device.last_seen = None;
    }
    view
}

/// What an answer that does not fit one frame becomes.
const TOO_LARGE_ANSWER: &str = "The answer is too large to send in one message.";

/// The warning a status with cut lists carries.
const CUT_WARNING: &str = "This list is cut: there are too many entries to send at once.";

/// Cuts every list of `status` to half its length (adding [`CUT_WARNING`] the first time).
/// False when there is nothing left to cut.
fn shrink_status(status: &mut CoordinatorStatus) -> bool {
    fn halve<T>(list: &mut Vec<T>) -> bool {
        if list.is_empty() {
            return false;
        }
        list.truncate(list.len() / 2);
        true
    }
    let cut = [
        halve(&mut status.devices),
        halve(&mut status.jobs),
        halve(&mut status.render_computers),
        halve(&mut status.pending_tokens),
        halve(&mut status.renders),
    ]
    .contains(&true);
    if cut && !status.warnings.iter().any(|w| w == CUT_WARNING) {
        status.warnings.push(CUT_WARNING.to_owned());
    }
    cut
}

/// An operation that could not be done, as a reply (the sentence is plain words).
fn failed(message: String) -> AdminError {
    AdminError::new(error_codes::UNSUPPORTED_REQUEST, message)
}

impl<S: SessionIo> Session<'_, S> {
    fn serve(&mut self) -> Result<(), NetError> {
        loop {
            let polled =
                match poll_message::<S, AdminRequest>(self.stream, POLL, &mut self.timeouts) {
                    Ok(polled) => polled,
                    Err(error) => {
                        self.refuse_oversized_frame(&error);
                        return Err(error);
                    }
                };
            match polled {
                Poll::Closed => return Ok(()),
                Poll::Message(request) => {
                    self.last_request = Instant::now();
                    self.handle(&request)?;
                }
                Poll::Pending => {}
            }
            if self.push.is_some() {
                self.pump()?;
            }
            if idle_close_applies(self.push.is_some())
                && self.last_request.elapsed() >= IDLE_READ_TIMEOUT
            {
                tracing::info!(
                    "admin session: closing {}, which sent nothing for {} s (idle timeout)",
                    self.who,
                    IDLE_READ_TIMEOUT.as_secs()
                );
                return Ok(());
            }
        }
    }

    /// Tells the administrator why its connection ends when `error` is a request frame over the
    /// control limit: an error answer (request 0, no request was read) naming the size it claimed
    /// and the limit, written before the caller closes the connection. Any other error writes
    /// nothing. The frame's bytes were never read, so the session cannot go on after this. A
    /// failed write is only logged: the connection is closing either way.
    fn refuse_oversized_frame(&mut self, error: &NetError) {
        let NetError::Framing(framing_error) = error else {
            return;
        };
        let Some(refusal) = control_frame_refusal(framing_error) else {
            return;
        };
        let reply = AdminPush::err(0, AdminError::invalid(refusal.message));
        if let Err(write_error) = write_control_message(&mut *self.stream, &reply) {
            tracing::debug!(
                "admin session: could not tell {} its request was too large: {write_error}",
                self.who
            );
        }
    }

    /// Writes one push. One longer than the control bound (nothing is written then; the
    /// administrator's reader would close on it) never costs the connection: a status is sent
    /// with its lists cut and a warning, an answer becomes an error answer, and a log line or an
    /// event that is too large is left out.
    fn send(&mut self, push: &AdminPush) -> Result<(), NetError> {
        match write_control_message(&mut *self.stream, push) {
            Err(NetError::Framing(FramingError::FrameTooLarge { .. })) => self.send_reduced(push),
            other => other,
        }
    }

    /// The fallback of [`Self::send`] for a push that does not fit one frame.
    fn send_reduced(&mut self, push: &AdminPush) -> Result<(), NetError> {
        let (req_id, mut status) = match push {
            AdminPush::Status(status) => (None, status.clone()),
            AdminPush::Response {
                req_id,
                result: Ok(AdminReply::Status(status)),
            } => (Some(*req_id), status.clone()),
            AdminPush::Response { req_id, .. } => {
                tracing::warn!(
                    "admin session: an answer for {} was too large to send",
                    self.who
                );
                return self.send(&AdminPush::err(
                    *req_id,
                    failed(TOO_LARGE_ANSWER.to_owned()),
                ));
            }
            AdminPush::Log(_) | AdminPush::Event(_) | AdminPush::Heartbeat => {
                tracing::warn!(
                    "admin session: a push for {} was too large to send",
                    self.who
                );
                return Ok(());
            }
        };
        tracing::warn!(
            "admin session: the status for {} was too large and is cut",
            self.who
        );
        while shrink_status(&mut status) {
            let reduced = req_id.map_or_else(
                || AdminPush::Status(status.clone()),
                |req_id| AdminPush::ok(req_id, AdminReply::Status(status.clone())),
            );
            match write_control_message(&mut *self.stream, &reduced) {
                Err(NetError::Framing(FramingError::FrameTooLarge { .. })) => {}
                other => return other,
            }
        }
        req_id.map_or(Ok(()), |req_id| {
            self.send(&AdminPush::err(req_id, failed(TOO_LARGE_ANSWER.to_owned())))
        })
    }

    /// Answers one request.
    fn handle(&mut self, request: &AdminRequest) -> Result<(), NetError> {
        let req_id = request.req_id();
        if let Err(denied) = permissions::allowed(self.access, request) {
            self.host.audit_denied(&self.who, request.action());
            return self.send(&AdminPush::err(req_id, denied));
        }
        if let Err(reason) = validate::request(request) {
            return self.send(&AdminPush::err(req_id, AdminError::invalid(reason)));
        }
        match request {
            AdminRequest::Subscribe {
                status_ms,
                level,
                after,
                ..
            } => {
                self.subscribe(*status_ms, *level, *after);
                self.send(&AdminPush::ok(req_id, AdminReply::Done))
            }
            AdminRequest::Status { .. } => {
                let status = presented(self.access, status::status(self.host));
                self.send(&AdminPush::ok(req_id, AdminReply::Status(Box::new(status))))
            }
            AdminRequest::FetchResult { job, .. } => self.fetch(req_id, *job),
            _ => {
                let answer = self.command(request);
                self.send(&match answer {
                    Ok(reply) => AdminPush::ok(req_id, reply),
                    Err(error) => AdminPush::err(req_id, error),
                })
            }
        }
    }

    /// Does one command. The control API audits it under this session's name (see
    /// [`crate::control::audit`]); a refusal made here, before the API is reached, is audited
    /// through the same helper.
    fn command(&self, request: &AdminRequest) -> Result<AdminReply, AdminError> {
        self.act(request)
    }

    /// Audits a command this session refused itself.
    fn refused(&self, kind: AdminActionKind, target: &str, error: AdminError) -> AdminError {
        let outcome = Err::<(), _>(error.message.clone());
        self.host.audit(&self.who, kind, target, &outcome);
        error
    }

    /// The action itself, through the control API.
    fn act(&self, request: &AdminRequest) -> Result<AdminReply, AdminError> {
        let host = self.host;
        let who = self.who.as_str();
        let done = |result: Result<(), String>| result.map(|()| AdminReply::Done).map_err(failed);
        match request {
            AdminRequest::IssueToken { role, name, .. } => {
                // Refused by the permission table already; refused again here, because a code
                // for a monitor or an administrator must never be made over the network.
                if matches!(role, PeerRole::Monitor | PeerRole::Admin) {
                    let target = format!("{} code for {}", role_name(*role), clean(name));
                    return Err(self.refused(
                        AdminActionKind::MakeCode,
                        &target,
                        never_remote_denial(NeverRemote::PrivilegedToken),
                    ));
                }
                host.issue_token_as(who, *role, name)
                    .map(AdminReply::Token)
                    .map_err(failed)
            }
            AdminRequest::CancelToken { id, .. } => {
                host.cancel_token_as(who, *id);
                Ok(AdminReply::Done)
            }
            AdminRequest::Revoke { fingerprint, .. } => {
                let fp = parse_fingerprint(fingerprint)?;
                if fp == self.fingerprint {
                    return Err(self.refused(
                        AdminActionKind::RemoveAccess,
                        "this session's own device",
                        AdminError::invalid(NOT_YOURSELF),
                    ));
                }
                done(host.revoke_as(who, &fp))
            }
            AdminRequest::Rename {
                fingerprint, name, ..
            } => {
                let fp = parse_fingerprint(fingerprint)?;
                done(host.rename_as(who, &fp, name))
            }
            AdminRequest::CancelJob { id, .. } => done(host.cancel_job_as(*id, who)),
            AdminRequest::DeleteJob { id, .. } => done(host.delete_job_as(*id, who)),
            AdminRequest::DisconnectWorker { fingerprint, .. } => {
                let fp = parse_fingerprint(fingerprint)?;
                done(host.disconnect_worker_as(&fp, who))
            }
            AdminRequest::ApplySettings { patch, .. } => done(apply_settings(host, who, patch)),
            AdminRequest::Restart { .. } => {
                let outcome = restart::schedule();
                host.audit(who, AdminActionKind::Restart, "the coordinator", &outcome);
                done(outcome)
            }
            AdminRequest::Subscribe { .. }
            | AdminRequest::Status { .. }
            | AdminRequest::FetchResult { .. } => Err(AdminError::invalid(
                "That request does not change anything.",
            )),
        }
    }

    /// Switches the push stream on (or replaces it).
    ///
    /// A monitor gets no log lines at all, whatever level it asks for: a log line can hold a
    /// local folder path or a device name, and a monitor sees the status without such paths
    /// (`CoordinatorStatus::for_monitor`). An administrator gets the log as asked.
    ///
    /// `after` is the last log line the administrator already holds: the backlog is only what
    /// came after it (the whole backlog when it is from another run of this process).
    fn subscribe(&mut self, status_ms: u32, level: Option<LogLevel>, after: Option<LogCursor>) {
        let now = Instant::now();
        let level = level.filter(|_| self.access != AccessRole::Monitor);
        let (backlog, logs) = level.map_or((Vec::new(), None), |level| {
            let (backlog, receiver) =
                settings::log::subscribe_with_backlog(level.into(), LOG_BACKLOG, after);
            (backlog, Some(receiver))
        });
        self.push = Some(Push {
            every: Duration::from_millis(u64::from(status_ms.max(MIN_STATUS_INTERVAL_MS))),
            // The first status goes out with the next round.
            next_status: now,
            sent: None,
            level,
            backlog: backlog.into(),
            events: self.host.events(),
            logs,
            next_heartbeat: now + HEARTBEAT_INTERVAL,
        });
    }

    /// Sends what is due: logs, events, the status when it changed, the heartbeat.
    fn pump(&mut self) -> Result<(), NetError> {
        let host = self.host;
        let access = self.access;
        let mut out: Vec<AdminPush> = Vec::new();
        {
            let Some(push) = self.push.as_mut() else {
                return Ok(());
            };
            while let Some(line) = push.backlog.pop_front() {
                out.push(AdminPush::Log(line));
            }
            for _ in 0..PUSH_BURST {
                let Ok(event) = push.events.try_recv() else {
                    break;
                };
                out.push(AdminPush::Event(event));
            }
            push.after_gap(Instant::now());
            if let Some(logs) = &push.logs {
                for _ in 0..PUSH_BURST {
                    let Ok(line) = logs.try_recv() else {
                        break;
                    };
                    if push.level.is_none_or(|min| line.level.passes(min)) {
                        out.push(AdminPush::Log(line));
                    }
                }
            }
            let now = Instant::now();
            if now >= push.next_status {
                push.next_status = now + push.every;
                let status = presented(access, status::latest(host));
                let view = stable_view(&status);
                if push.sent.as_ref() != Some(&view) {
                    push.sent = Some(view);
                    out.push(AdminPush::Status(Box::new(status)));
                }
            }
            if now >= push.next_heartbeat {
                push.next_heartbeat = now + HEARTBEAT_INTERVAL;
                out.push(AdminPush::Heartbeat);
            }
        }
        for push in &out {
            self.send(push)?;
        }
        Ok(())
    }

    /// Streams a finished job's picture.
    fn fetch(&mut self, req_id: u64, job: JobId) -> Result<(), NetError> {
        let png = match results::load(self.host, job) {
            Ok(png) => png,
            Err(message) => return self.send(&AdminPush::err(req_id, failed(message))),
        };
        tracing::info!(
            "admin session: {} fetched the picture of job {}",
            self.who,
            fingerprint_short(&job.to_hex())
        );
        for reply in results::chunk_replies(job, &png) {
            self.send(&AdminPush::ok(req_id, reply))?;
        }
        Ok(())
    }
}

/// Applies a settings change from a remote administrator.
///
/// What happens depends on the coordinator's own settings sink
/// ([`ServeCore::settings_sink`]), not on the process. With the saved sink it is validated and
/// saved like the window does; the whole-image knobs and the jobs per device take effect at
/// once, the rest at the next restart. A live-only coordinator (headless) has nothing to save
/// to: a patch that sets only the knobs a
/// running coordinator can take is applied live (and answers Ok whether or not a value
/// changed), and a patch that sets anything else is refused whole, in plain words, so nothing
/// is half applied.
///
/// A live change is announced here as a `SettingsChanged` event; a saved change is announced by
/// the settings store's change hook, which the window's backend registers (it also owns the
/// restart hook).
fn apply_settings(host: &ServeCore, who: &str, patch: &SettingsPatch) -> Result<(), String> {
    // The coordinator this session serves says where its settings go, not the process.
    if host.settings_sink() == crate::serve::SettingsSink::LiveOnly {
        let outcome = apply_live_only(host, patch);
        host.audit(who, AdminActionKind::ApplySettings, "settings", &outcome);
        return outcome;
    }
    // A saved change is announced by the settings store's change hook (the window registers it),
    // with the summary of that change; nothing here announces it a second time. The call
    // audits it under `who`.
    host.apply_settings_as(who, patch)
}

/// The settings of a coordinator that has no file to save to.
fn apply_live_only(host: &ServeCore, patch: &SettingsPatch) -> Result<(), String> {
    if patch.sets_restart_fields() {
        return Err(NO_SETTINGS_FILE.to_owned());
    }
    if host.apply_live_checked(patch)? {
        announce_settings_changed(host, "performance".to_owned());
    }
    Ok(())
}

/// What a coordinator without a settings file answers to a patch it cannot apply live.
pub(super) const NO_SETTINGS_FILE: &str = "This coordinator runs without a settings file, so only the whole-picture limits, the jobs per device and the render settings of this computer can be changed from here. Restart it with new options for the rest.";

/// Tells every subscriber that the settings changed.
fn announce_settings_changed(host: &ServeCore, summary: String) {
    host.control
        .hub()
        .publish(&CoordinatorEvent::SettingsChanged { summary });
}

/// The status as `access` may see it: a monitor gets no local folder paths.
fn presented(access: AccessRole, status: CoordinatorStatus) -> CoordinatorStatus {
    if access == AccessRole::Monitor {
        status.for_monitor()
    } else {
        status
    }
}

/// A device fingerprint as 64 hex characters, or the validation error naming it.
fn parse_fingerprint(hex: &str) -> Result<Fingerprint, AdminError> {
    fingerprint_from_hex(hex)
        .ok_or_else(|| AdminError::invalid("A device fingerprint is 64 hexadecimal characters."))
}

#[cfg(test)]
mod tests;
