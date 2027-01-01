//! The persistent connection lifecycle: one connection reused across many renders --
//! [`spawn_remote_connection`], its worker body `run_connection`, and the per-request
//! dispatch [`dispatch_render`] that drives it.

use super::{
    super::{
        commands::{ConnectionCommand, ConnectionCommands, RenderCommand},
        types::{
            Down, FailureCause, RemoteConnectionHandle, RemoteError, RemoteStream, RemoteUpdate,
        },
    },
    CurrentRequest,
    asset_upload::AssetAsk,
    check_capability,
    handshake::connect_while,
    link::{Link, payload_bound},
    stream_io::CoordinatorFrame,
};
use crate::{
    gui::{background::guarded, thread_start::start_thread},
    settings::WorkerSettings,
};
use pleochroma_net::messages::{ContentHash, EventPoll, StreamEvent, Welcome};
use std::{
    collections::VecDeque,
    io,
    sync::Arc,
    time::{Duration, Instant},
};

/// Spawns a background thread that owns one persistent mutual-TLS connection to `worker`, reused by
/// every [`RemoteConnectionHandle::render`] call on the returned handle.
///
/// See the "Two connection lifecycles" section of the parent module's docs.
///
/// Connects lazily, on the first render call, so a worker that is configured but never used
/// costs only an idle thread and channel.
pub fn spawn_remote_connection(
    worker: WorkerSettings,
    is_current: impl Fn() -> bool + Send + Sync + 'static,
) -> io::Result<RemoteConnectionHandle> {
    let commands = Arc::new(ConnectionCommands::new(is_current));
    let worker_for_thread = worker.clone();
    let commands_for_thread = Arc::clone(&commands);
    start_thread("live-remote", move || {
        serve(&commands_for_thread, || {
            run_connection(
                &worker_for_thread,
                &commands_for_thread,
                super::LIVENESS_TIMEOUT,
            );
        });
    })?;
    Ok(RemoteConnectionHandle { worker, commands })
}

/// Runs the body of the connection thread and closes its commands, also after a panic.
fn serve(commands: &ConnectionCommands, run: impl FnOnce()) {
    let _ = guarded("the remote connection", run);
    commands.close();
}

struct Transport {
    link: Link,
    welcome: Welcome,
}

/// A request on the wire whose `DONE` or `ERROR` has not arrived.
struct Owed {
    request_id: u32,
    /// The largest payload its pictures can have.
    max_payload: u32,
    cancel_sent_at: Option<Instant>,
}

/// Takes a terminal event into the list: its request and all older ones are over, because the
/// coordinator serves the requests of one connection in order. `true` when one was removed.
fn settle_owed(owed: &mut VecDeque<Owed>, event: &StreamEvent) -> bool {
    let ended = match event {
        StreamEvent::Done(done) => done.request_id,
        StreamEvent::Error(error) => match error.request_id {
            Some(id) => id,
            None => return false,
        },
        _ => return false,
    };
    let Some(at) = owed.iter().position(|entry| entry.request_id == ended) else {
        return false;
    };
    owed.drain(..=at);
    true
}

/// Whether a newer request may follow on the same connection: the cancel of the oldest request
/// is not yet [`super::LATE_CANCEL`] late.
fn keeps_transport(owed: &VecDeque<Owed>, now: Instant) -> bool {
    owed.front()
        .and_then(|entry| entry.cancel_sent_at)
        .is_none_or(|sent| now.saturating_duration_since(sent) <= super::LATE_CANCEL)
}

/// How long the cancel of the oldest request has waited, once that is too long.
fn overdue_cancel(owed: &VecDeque<Owed>, now: Instant) -> Option<Duration> {
    let sent = owed.front()?.cancel_sent_at?;
    super::cancel_ack_overdue(Some(sent), now, super::CANCEL_ACK_TIMEOUT)
        .then(|| now.saturating_duration_since(sent))
}

/// Until when the connection may sleep when nothing has arrived; `None` without a limit.
/// `running` is the last sign of life and the silence allowed to the current request.
fn sleep_limit(
    running: Option<(Instant, Duration)>,
    cancel_sent_at: Option<Instant>,
    reading: Option<Instant>,
) -> Option<Instant> {
    match running {
        Some((last_event, silence)) => Some(super::next_look(
            last_event,
            silence,
            cancel_sent_at,
            reading,
        )),
        None => cancel_sent_at
            .map(|sent| sent + super::CANCEL_ACK_TIMEOUT)
            .into_iter()
            .chain(reading)
            .min(),
    }
}

struct Connection {
    transport: Option<Transport>,
    current: Option<CurrentRequest>,
    last_event: Instant,
    seen_first_event: bool,
    /// The requests the coordinator has not ended, oldest first.
    owed: VecDeque<Owed>,
}

impl Connection {
    fn new() -> Self {
        Self {
            transport: None,
            current: None,
            last_event: Instant::now(),
            seen_first_event: false,
            owed: VecDeque::new(),
        }
    }

    /// Closes the connection; nothing is owed on a closed one.
    fn drop_transport(&mut self) {
        self.transport = None;
        self.owed.clear();
    }

    fn fail(&mut self, error: &RemoteError) {
        self.drop_transport();
        fail_current(&mut self.current, error.cause(), error.to_string());
    }

    /// Bounds the next payload by the largest one any owed request can still send.
    fn allow_owed(&mut self) {
        let largest = self.owed.iter().map(|entry| entry.max_payload).max();
        if let Some(transport) = &mut self.transport {
            transport.link.allow(largest.unwrap_or(0));
        }
    }

    fn cancel_request(&mut self, request_id: u32) {
        if self
            .current
            .as_ref()
            .is_some_and(|cur| cur.request_id == request_id)
        {
            self.cancel();
        }
    }

    fn cancel(&mut self) {
        let Some(request_id) = self.current.as_ref().map(|cur| cur.request_id) else {
            return;
        };
        if self
            .owed
            .iter()
            .any(|entry| entry.request_id == request_id && entry.cancel_sent_at.is_some())
        {
            return;
        }
        let stream = self
            .transport
            .as_mut()
            .map(|transport| transport.link.stream());
        if cancel_current_with(&mut self.current, |request_id| {
            let stream = stream
                .ok_or_else(|| "The connection to the coordinator closed during the cancel.".to_owned())?;
            pleochroma_net::client::send_cancel(stream, request_id)
                .map_err(|error| error.to_string())
        }) {
            let now = Instant::now();
            if let Some(entry) = self
                .owed
                .iter_mut()
                .find(|entry| entry.request_id == request_id)
            {
                entry.cancel_sent_at.get_or_insert(now);
            }
        } else {
            self.drop_transport();
        }
    }

    /// Fails on a clock that has run out, else handles what has arrived; with nothing there it
    /// sleeps until data or a command comes, or the next clock runs out.
    fn read_event(&mut self, commands: &ConnectionCommands, liveness_timeout: Duration) {
        if let Some(waited) = overdue_cancel(&self.owed, Instant::now()) {
            self.fail(&RemoteError::CancelUnacknowledged(waited));
            return;
        }
        let deadline = super::liveness_deadline(self.seen_first_event, liveness_timeout);
        if super::check_liveness(
            &mut self.current,
            self.last_event,
            Instant::now(),
            deadline,
        ) {
            self.drop_transport();
            return;
        }
        let Some((event, payload)) = self.next_event(commands, deadline) else {
            return;
        };
        if commands.is_open_and_current() {
            self.take_event(&event, payload);
        }
    }

    /// Polls the link once, and sleeps when nothing was there.
    fn next_event(
        &mut self,
        commands: &ConnectionCommands,
        deadline: Duration,
    ) -> Option<(StreamEvent, Option<Vec<u8>>)> {
        let running = self.current.is_some().then_some((self.last_event, deadline));
        let cancel_sent_at = self.owed.front().and_then(|entry| entry.cancel_sent_at);
        let transport = self.transport.as_mut()?;
        match transport.link.poll(super::POLL_INTERVAL) {
            Ok(EventPoll::Event(event, payload)) => return Some((event, payload)),
            Ok(EventPoll::Reading) => {
                // Only a picture on its way counts as a sign of life.
                if transport.link.mid_payload() {
                    self.last_event = Instant::now();
                }
            }
            Ok(EventPoll::Quiet) => {
                let until = sleep_limit(running, cancel_sent_at, transport.link.next_deadline());
                transport.link.wait(commands.wake(), until);
            }
            Err(error) => self.fail(&RemoteError::from(error)),
        }
        None
    }

    fn take_event(&mut self, event: &StreamEvent, payload: Option<Vec<u8>>) {
        let current_id = self.current.as_ref().map(|cur| cur.request_id);
        let oldest_id = self.owed.front().map(|entry| entry.request_id);
        let is_of = |id: Option<u32>| id.is_some() && event.request_id() == id;
        // The oldest request is the one the coordinator works on.
        if is_of(oldest_id) || is_of(current_id) {
            self.last_event = Instant::now();
        }
        if is_of(current_id) {
            self.seen_first_event = true;
        }
        if settle_owed(&mut self.owed, event) {
            self.allow_owed();
            // The request before the current one ended: the current one's turn starts.
            if current_id.is_some() && self.owed.front().map(|entry| entry.request_id) == current_id
            {
                self.last_event = Instant::now();
            }
        }

        match event {
            StreamEvent::NeedAsset { content_hash } => self.need_asset(content_hash),
            // Capacity can change on an open coordinator connection; apply its build check
            // before reporting the change or using the new capability for a later request.
            StreamEvent::CapabilityChanged { render } => {
                let Some(transport) = self.transport.as_mut() else {
                    return;
                };
                match pleochroma_net::client::apply_capability_change(
                    &mut transport.welcome,
                    render.as_ref(),
                ) {
                    Ok(()) => super::route_event(&mut self.current, event, payload),
                    Err(error) => self.fail(&RemoteError::from(error)),
                }
            }
            // Nobody can tell which request such an error ended.
            StreamEvent::Error(error) if error.request_id.is_none() => {
                super::route_event(&mut self.current, event, payload);
                self.drop_transport();
            }
            _ => super::route_event(&mut self.current, event, payload),
        }
    }

    /// `NEED_ASSET` carries no request id and comes before every other event of its request,
    /// so it belongs to the oldest request that has not ended.
    fn need_asset(&mut self, content_hash: &ContentHash) {
        self.last_event = Instant::now();
        let oldest_id = self.owed.front().map(|entry| entry.request_id);
        let wanted = self
            .current
            .as_ref()
            .is_some_and(|cur| !cur.cancel_requested && oldest_id == Some(cur.request_id));
        let Some(transport) = self.transport.as_mut().filter(|_| wanted) else {
            // The server ends its wait when it reads the cancel or the next request.
            tracing::debug!("a request that is no longer wanted asked for the HDR map");
            return;
        };
        if !answer_need_asset(transport.link.stream(), content_hash, &mut self.current) {
            self.drop_transport();
        }
        self.last_event = Instant::now();
        self.seen_first_event = false;
    }
}

fn run_connection(
    worker: &WorkerSettings,
    commands: &ConnectionCommands,
    liveness_timeout: Duration,
) {
    let mut connection = Connection::new();
    loop {
        if !commands.is_current() {
            connection.cancel();
            return;
        }
        // A request is not written while a large picture is arriving: both sides could then
        // wait for each other to read.
        let render_allowed = connection
            .transport
            .as_ref()
            .is_none_or(|transport| !transport.link.mid_payload());
        match commands.next(render_allowed) {
            Ok(Some(ConnectionCommand::Render(cmd))) => {
                dispatch_render(worker, commands, &mut connection, *cmd);
            }
            Ok(Some(ConnectionCommand::Cancel { request_id })) => {
                connection.cancel_request(request_id);
            }
            Ok(None) if connection.transport.is_some() => {
                connection.read_event(commands, liveness_timeout);
            }
            // Without a transport nothing arrives: only a command ends the wait.
            Ok(None) => commands.wake().wait_until(None),
            Err(()) => {
                connection.cancel();
                return;
            }
        }
    }
}

fn fail_current(current: &mut Option<CurrentRequest>, cause: FailureCause, message: String) {
    if let Some(mut cur) = current.take() {
        (cur.on_update)(RemoteUpdate::Failed {
            request_id: cur.request_id,
            cause,
            message,
        });
    }
}

/// When cancellation cannot travel, retire the pending request along with its connection.
fn cancel_current_with(
    current: &mut Option<CurrentRequest>,
    send_cancel: impl FnOnce(u32) -> Result<(), String>,
) -> bool {
    let Some(cur) = current.as_mut() else {
        return true;
    };
    if cur.cancel_requested {
        return true;
    }
    match send_cancel(cur.request_id) {
        Ok(()) => {
            cur.cancel_requested = true;
            true
        }
        Err(error) => {
            fail_current(current, FailureCause::Down(Down::NoAnswer), error);
            false
        }
    }
}

/// Sends the HDR map a `NEED_ASSET` names (see `super::asset_upload`). On failure the
/// current request is failed with the reason and `false` tells the caller to drop the
/// connection.
fn answer_need_asset(
    stream: &mut RemoteStream,
    hash: &pleochroma_net::messages::ContentHash,
    current: &mut Option<CurrentRequest>,
) -> bool {
    let Some(cur) = current.as_mut() else {
        return true;
    };
    let Err(reason) = cur.asset.answer(stream, hash) else {
        return true;
    };
    if let Some(mut cur) = current.take() {
        (cur.on_update)(RemoteUpdate::failed(
            cur.request_id,
            &RemoteError::Asset(reason),
        ));
    }
    false
}

/// The live view's stream configuration: the worker's [`WorkerSettings::stream_config`] for
/// full-data transfer. With `display_only` (final-picture transfer) it keeps the same cadence
/// but uses `TransferMode::DisplayOnly` and no preview stream, since the display frames are
/// the preview.
pub(super) fn live_stream_config(
    worker: &WorkerSettings,
    min_cadence_ms: u32,
    width: u32,
    height: u32,
    display_only: bool,
) -> pleochroma_net::messages::StreamConfig {
    let mut config = worker.stream_config(min_cadence_ms, width, height);
    if display_only {
        config.transfer_mode = pleochroma_net::messages::TransferMode::DisplayOnly;
        config.preview = None;
    }
    config
}

/// Begins `request_id` on `accumulator` and declares the requested range too: a FRAME outside it
/// is a protocol bug and is never summed -- see `Accumulator::begin_request_for_range`. A plain
/// worker's frames are contiguous sub-ranges, so a repeated or reordered one is refused too; a
/// coordinator merges several workers' frames and keeps the plain range check.
fn begin_accumulating(
    accumulator: &std::sync::Mutex<pleochroma_net::client::Accumulator>,
    backend: &pleochroma_net::messages::Backend,
    request_id: u32,
    first_sample: u32,
    samples: u32,
) {
    let mut acc = accumulator
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if matches!(
        backend,
        pleochroma_net::messages::Backend::Coordinator { .. }
    ) {
        acc.begin_request_for_range(request_id, first_sample, samples);
    } else {
        acc.begin_request_contiguous(request_id, first_sample, samples);
    }
}

fn dispatch_render(
    worker: &WorkerSettings,
    commands: &ConnectionCommands,
    connection: &mut Connection,
    mut cmd: RenderCommand,
) {
    connection.cancel();
    // The superseded request's callback and accumulator are not touched again. Its events
    // still arrive on this connection and are dropped by the accumulator's epoch check.
    connection.current = None;
    if !keeps_transport(&connection.owed, Instant::now()) {
        connection.drop_transport();
    }
    let request_id = cmd.request.request_id;
    if commands.superseded_while_dialing(request_id) {
        (cmd.on_update)(RemoteUpdate::Done {
            request_id,
            cancelled: true,
        });
        return;
    }
    if connection.transport.is_none() {
        match connect_while(worker, || commands.is_open_and_current()) {
            Ok((stream, welcome)) => {
                let mut link = Link::new(stream);
                link.attach(commands.wake());
                connection.transport = Some(Transport { link, welcome });
            }
            Err(error) => {
                (cmd.on_update)(RemoteUpdate::failed(request_id, &error));
                return;
            }
        }
    }
    if commands.superseded_while_dialing(request_id) {
        (cmd.on_update)(RemoteUpdate::Done {
            request_id,
            cancelled: true,
        });
        return;
    }
    let transport = connection.transport.as_mut().expect("connected above");
    let max_payload = payload_bound(cmd.request.scene.width, cmd.request.scene.height);
    let (result, transport_failed) =
        send_render(&transport.welcome, transport.link.stream(), commands, cmd);
    if let Some(sent) = &result {
        connection.owed.push_back(Owed {
            request_id: sent.request_id,
            max_payload,
            cancel_sent_at: None,
        });
    }
    connection.current = result;
    if transport_failed {
        connection.drop_transport();
    }
    connection.allow_owed();
    connection.last_event = Instant::now();
    connection.seen_first_event = false;
}

fn send_render(
    welcome: &Welcome,
    writer: &mut impl io::Write,
    commands: &ConnectionCommands,
    mut cmd: RenderCommand,
) -> (Option<CurrentRequest>, bool) {
    let request_id = cmd.request.request_id;
    (cmd.on_update)(RemoteUpdate::Connected {
        request_id,
        info: welcome.clone().into(),
    });
    let capability = match check_capability(welcome, &cmd.request.scene) {
        Ok(capability) => capability,
        Err(error) => {
            (cmd.on_update)(RemoteUpdate::failed(request_id, &error));
            return (None, false);
        }
    };
    let RenderCommand {
        request,
        accumulator,
        mut on_update,
    } = cmd;
    let mut stream = live_stream_config(
        &request.worker,
        capability.min_cadence_ms,
        request.width,
        request.height,
        request.display_only,
    );
    let coordinator_frame = CoordinatorFrame::for_render(
        &capability.backend,
        &mut stream,
        request.first_sample,
        request.samples,
    );
    let asset = AssetAsk::for_scene(&request.scene);
    let render_request = pleochroma_net::messages::RenderRequest {
        request_id,
        scene: Arc::unwrap_or_clone(request.scene),
        first_sample: request.first_sample,
        samples: request.samples,
        stream,
        intent: request.intent,
    };
    begin_accumulating(
        &accumulator,
        &capability.backend,
        request_id,
        request.first_sample,
        request.samples,
    );
    if commands.superseded_while_dialing(request_id) {
        on_update(RemoteUpdate::Done {
            request_id,
            cancelled: true,
        });
        return (None, false);
    }
    match pleochroma_net::client::send_render_request_for_peer(
        writer,
        &render_request,
        welcome.zoning,
    ) {
        Ok(()) => (
            Some(CurrentRequest {
                request_id,
                accumulator,
                on_update,
                coordinator_frame,
                cancel_requested: false,
                asset,
            }),
            false,
        ),
        Err(error) => {
            on_update(RemoteUpdate::failed(request_id, &RemoteError::from(error)));
            (None, true)
        }
    }
}

#[cfg(test)]
mod tests;
