//! The connection thread of a remote coordinator: connect, run the session, back off, repeat.

use super::{
    Link, MESSAGE_TIMEOUT, READ_SLICE, STABLE_SESSION, SUBSCRIBED_LEVEL, Shared,
    connect::{ConnectFail, Tls, connect, discover_addresses, rediscover_and_connect},
    lock,
};
use pleochroma_net::{
    admin::protocol::{AdminPush, AdminRequest},
    framing, messages,
};
use std::{
    io::Write,
    sync::{
        Arc,
        atomic::Ordering,
        mpsc::{self, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

/// The connection thread: connect, run the session, back off, repeat until dropped.
pub(super) fn run(shared: &Arc<Shared>) {
    let mut attempt = 0_usize;
    let mut last_search: Option<Instant> = None;
    while !shared.stopped() {
        let reached = connect(shared).or_else(|fail| {
            // The coordinator may have moved: look for it and try what is found at once.
            rediscover_and_connect(shared, &fail, &mut last_search, &discover_addresses).ok_or(fail)
        });
        match reached {
            Ok(tls) => {
                if !run_session(shared, tls, &mut attempt) {
                    return;
                }
            }
            Err(fail) => {
                let known = lock(&shared.version).clone();
                shared.set_link(Link::Down(fail.text(&shared.name(), known.as_deref())));
            }
        }
        let wait = shared
            .timing
            .backoff
            .get(attempt)
            .or_else(|| shared.timing.backoff.last())
            .copied()
            .unwrap_or(Duration::from_secs(30));
        attempt += 1;
        shared.sleep(wait);
    }
}

/// Runs one connected session to its end and sets the link for what follows. Returns false
/// when the backend was dropped meanwhile.
fn run_session(shared: &Arc<Shared>, tls: Tls, attempt: &mut usize) -> bool {
    shared.mark_seen();
    tracing::info!("remote coordinator {}: connected", shared.name());
    let started = Instant::now();
    let end = session(shared, tls);
    shared.drop_session();
    tracing::info!(
        "remote coordinator {}: connection ended ({})",
        shared.name(),
        end.reason
    );
    if shared.stopped() {
        return false;
    }
    // A session that held for a while starts the waits over; one that was refused or dropped at
    // once keeps growing them, so a coordinator that says no is not asked again every second.
    if started.elapsed() >= STABLE_SESSION && !end.refused {
        *attempt = 0;
    }
    if end.refused {
        let known = lock(&shared.version).clone();
        let fail = ConnectFail::Refused(end.reason);
        shared.set_link(Link::Down(fail.text(&shared.name(), known.as_deref())));
    } else {
        shared.set_link(link_after_loss(
            &shared.name(),
            started.elapsed(),
            &end.reason,
        ));
    }
    true
}

/// The link after a session that was lost. One that held for a while is a plain loss: the
/// window says "Connecting" while it dials again. One that ended almost at once says why, so a
/// coordinator that connects and drops every time is not shown as "Connecting" forever.
pub(super) fn link_after_loss(name: &str, lasted: Duration, reason: &str) -> Link {
    if lasted >= STABLE_SESSION {
        Link::Connecting
    } else {
        Link::Down(format!(
            "{name} keeps ending the connection ({reason}). This computer tries again."
        ))
    }
}

/// How a connected session ended.
struct SessionEnd {
    /// Why, in words for the log (for a refusal, the coordinator's own plain words).
    reason: String,
    /// True when the coordinator refused the subscription.
    refused: bool,
}

impl SessionEnd {
    /// The link was lost or closed.
    fn lost(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            refused: false,
        }
    }
}

/// One connected session: subscribe, then read pushes and send commands until the link ends.
fn session(shared: &Arc<Shared>, mut tls: Tls) -> SessionEnd {
    let (command_tx, command_rx) = mpsc::channel::<AdminRequest>();
    let subscribe_id = shared.next_id.fetch_add(1, Ordering::SeqCst);
    let subscribe = AdminRequest::Subscribe {
        req_id: subscribe_id,
        status_ms: pleochroma_net::admin::protocol::MIN_STATUS_INTERVAL_MS,
        level: Some(SUBSCRIBED_LEVEL),
        // Only what came after the last line held: a reconnect does not send the backlog again.
        after: shared.log_cursor(),
    };
    if let Err(e) = send(&mut tls, &subscribe) {
        return SessionEnd::lost(e);
    }
    if tls.sock.set_read_timeout(Some(READ_SLICE)).is_err() {
        return SessionEnd::lost("the socket could not be set up");
    }
    *lock(&shared.sender) = Some(command_tx);
    // The link counts as connected only once the coordinator has answered the subscription or
    // pushed something, so a refusal never flashes "connected" on every retry.
    let mut announced = false;

    let mut last_push = Instant::now();
    loop {
        if shared.stopped() {
            return SessionEnd::lost("closed by this computer");
        }
        while let Ok(request) = command_rx.try_recv() {
            if let Err(e) = send(&mut tls, &request) {
                return SessionEnd::lost(e);
            }
        }
        match read_push(&mut tls, READ_SLICE) {
            Ok(Some(push)) => {
                last_push = Instant::now();
                if let Err(reason) = shared.handle_push(push, subscribe_id) {
                    return SessionEnd {
                        reason,
                        refused: true,
                    };
                }
                if !announced {
                    announced = true;
                    shared.set_link(Link::Connected);
                }
            }
            Ok(None) => {
                if let Err(end) = wait_for_command(shared, &command_rx, &mut tls) {
                    return end;
                }
            }
            Err(e) => return SessionEnd::lost(e),
        }
        if last_push.elapsed() > shared.timing.heartbeat_timeout {
            return SessionEnd::lost("the coordinator went silent");
        }
    }
}

/// Called when the socket had nothing to read. While no command waits for its answer, waits
/// here for the next command, which wakes the loop the moment it is sent (a command waits for
/// no poll), and looks at the socket again after `poll`. While a command waits for its answer
/// it returns at once, so the loop keeps reading the socket in short slices and the answer is
/// taken as soon as it arrives.
fn wait_for_command(
    shared: &Shared,
    commands: &mpsc::Receiver<AdminRequest>,
    tls: &mut Tls,
) -> Result<(), SessionEnd> {
    if !lock(&shared.pending).is_empty() {
        return Ok(());
    }
    match commands.recv_timeout(shared.timing.poll) {
        Ok(request) => send(tls, &request).map_err(SessionEnd::lost),
        Err(RecvTimeoutError::Timeout) => Ok(()),
        Err(RecvTimeoutError::Disconnected) => Err(SessionEnd::lost("closed by this computer")),
    }
}

/// Writes one request and flushes it.
fn send(tls: &mut Tls, request: &AdminRequest) -> Result<(), String> {
    messages::write_message(tls, request).map_err(|e| e.to_string())?;
    tls.flush().map_err(|e| e.to_string())
}

/// Waits up to `poll` for the next push. `Ok(None)` means nothing came in that time.
fn read_push(tls: &mut Tls, poll: Duration) -> Result<Option<AdminPush>, String> {
    // Once the first byte is in, the rest of the message is due without a long wait.
    // A reader of pushes from an admin server, not a server of viewers: no reply to send.
    let frame =
        crate::poll::poll_control_frame_unanswered(tls, poll, MESSAGE_TIMEOUT, |tls, timeout| {
            tls.sock.set_read_timeout(timeout)
        });
    let frame = match frame {
        Ok(Some(frame)) => frame,
        Ok(None) => return Ok(None),
        Err(framing::FramingError::Io(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
            return Err("the coordinator closed the connection".to_owned());
        }
        Err(e) => return Err(e.to_string()),
    };
    messages::decode_control_frame::<AdminPush>(&frame)
        .map(Some)
        .map_err(|e| e.to_string())
}
