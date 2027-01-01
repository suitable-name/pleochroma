//! Handle, command and error types shared by both connection lifecycles
//! ([`super::connection`]).
//!
//! These are [`RemoteError`], [`RemoteUpdate`], [`RemoteRenderHandle`],
//! [`RemoteRenderRequest`] and [`RemoteConnectionHandle`]. The command queues behind the
//! handles are in [`super::commands`]. See the parent module's docs.

use super::commands::{
    ConnectionCommand, ConnectionCommands, OneShotEnd, RemoteCommand, RenderCommand,
};
use crate::{bridge::remote::guard::RemoteRefusal, settings::WorkerSettings};
use glam::Vec3;
use pleochroma_net::{
    client::{Accumulator, ClientError, ConnectionInfo},
    messages::{NetError, error_codes},
    tls::TlsError,
};
use std::{
    fmt,
    io::{Read, Write},
    net::{Shutdown, TcpStream},
    ops::{Deref, DerefMut},
    sync::{Arc, Mutex},
    time::Duration,
};

/// Buffered TLS stream to a remote worker, closed cleanly when dropped.
///
/// Derefs to the `rustls::StreamOwned` it wraps (`.sock`, `.conn`), and reads and writes
/// through it. Dropping it closes the connection cleanly (see the `Drop` impl), so the peer
/// sees an orderly end rather than a reset.
pub struct RemoteStream(rustls::StreamOwned<rustls::ClientConnection, TcpStream>);

impl RemoteStream {
    /// Wraps a handshaken TLS stream.
    #[must_use]
    pub(super) const fn new(
        stream: rustls::StreamOwned<rustls::ClientConnection, TcpStream>,
    ) -> Self {
        Self(stream)
    }
}

impl Deref for RemoteStream {
    type Target = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for RemoteStream {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Read for RemoteStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for RemoteStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// How many bytes the close reads away at most: the heartbeats and `DONE` of a finished
/// request that nobody read. More than that is a peer still streaming, which a close
/// cannot help.
const CLOSE_DRAIN_LIMIT: usize = 64 * 1024;

impl Drop for RemoteStream {
    /// Sends the TLS `close_notify` alert and a TCP FIN. Unread data from the peer is drained
    /// first, since closing a socket with unread data makes the OS send a reset. Never blocks:
    /// the socket is set non-blocking, and anything that cannot be written or read at once is
    /// given up.
    fn drop(&mut self) {
        let rustls::StreamOwned { conn, sock } = &mut self.0;
        if sock.set_nonblocking(true).is_err() {
            return;
        }
        conn.send_close_notify();
        while conn.wants_write() {
            match conn.write_tls(sock) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
        let _ = sock.shutdown(Shutdown::Write);
        let mut scratch = [0u8; 4096];
        let mut drained = 0;
        while drained < CLOSE_DRAIN_LIMIT {
            match sock.read(&mut scratch) {
                Ok(0) | Err(_) => break,
                Ok(read) => drained += read,
            }
        }
    }
}

/// Everything that can go wrong establishing or running a remote render, folded into
/// one type so [`super::connection::spawn_remote_render`]'s worker thread has a
/// single error path to report through [`RemoteUpdate::Failed`].
#[derive(Debug)]
pub enum RemoteError {
    Tls(TlsError),
    Io(std::io::Error),
    Client(ClientError),
    /// `WorkerSettings::address`'s host portion isn't a valid TLS server name (e.g.
    /// empty, or not parseable as a hostname/IP).
    InvalidServerName(String),
    /// The server connected and authenticated fine but advertises no render capacity
    /// (`Welcome::render` is `None`): a server that only shares its library, or a coordinator
    /// without a computer that renders. Distinct from every other variant here on purpose:
    /// nothing is broken, and saying so is more useful than a generic connection failure.
    NoRenderCapacity,
    /// The picture has more pixels than the remote's `WELCOME` allows
    /// (`RenderCapability::max_pixels`), so the request was not sent.
    PictureTooLarge { width: u32, height: u32 },
    /// [`super::connection::spawn_remote_render`]'s one-shot loop went longer than its
    /// liveness deadline (`super::connection::LIVENESS_TIMEOUT` by default) without a
    /// single `FRAME`/`PREVIEW`/`PROGRESS`/`DONE`/`ERROR` from the worker, with the
    /// request still in flight. Distinct from [`Self::Io`] on purpose: no I/O error
    /// actually occurred -- the read kept returning `WouldBlock`/`TimedOut` cleanly,
    /// which the reader takes as "nothing pending yet" -- the
    /// connection just stopped saying anything at all, which a bare I/O error would
    /// never distinguish from a worker legitimately taking its time on a slow tick.
    WorkerSilent(Duration),
    /// The scene is lit by an HDR map but the remote's `WELCOME` does not advertise HDR
    /// support (`RenderCapability::hdr`), so the request was not sent.
    HdrUnsupported,
    /// The remote asked for the scene's HDR map (`NEED_ASSET`) and it could not be sent
    /// (unknown hash, unreadable or changed file, or the upload failed).
    Asset(String),
    /// A `CANCEL` was written and the worker neither ended the request nor closed the
    /// stream within `super::connection::CANCEL_ACK_TIMEOUT`. Distinct from
    /// [`Self::WorkerSilent`] on purpose: a worker that keeps heartbeating resets the
    /// silence clock on every `PROGRESS`, so a wedged tracer that ignores the cancel
    /// would otherwise keep this one-shot thread alive for as long as the socket lives.
    CancelUnacknowledged(Duration),
    /// The scene's material has zones but the remote's `WELCOME` does not advertise the zoning
    /// capability, so the request was not sent: it would render as the base zone only. The
    /// picture renders locally.
    ZoningUnsupported,
    /// The peer reported a terminal result that could not establish sample coverage.
    UnverifiedCoverage(&'static str),
    /// The request was refused on this computer before a byte was written (the reason as a
    /// sentence); the connection is as good as before.
    RequestRefused(String),
    /// The coordinator gained its first worker or lost its last one since the caller asked
    /// what it is, so the request, shaped for the other kind, was not sent.
    BackendChanged,
}

/// What a failure says to a caller that decides whether to ask again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureCause {
    /// This scene cannot be rendered there. Asking again changes nothing.
    Refused(RemoteRefusal),
    /// The server is of no use right now, whatever the scene.
    Down(Down),
}

/// Why a server is of no use right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Down {
    /// No connection, a broken one or a silent one.
    NoAnswer,
    /// The server is there but has nothing to render with.
    NoCapacity,
    /// The server took the request and ended it with an error.
    Request,
}

impl RemoteError {
    /// What this failure says about asking again.
    #[must_use]
    pub const fn cause(&self) -> FailureCause {
        match self {
            Self::HdrUnsupported => FailureCause::Refused(RemoteRefusal::HdrEnvironment),
            Self::Asset(_) => FailureCause::Refused(RemoteRefusal::HdrNotTransferable),
            Self::ZoningUnsupported | Self::Client(ClientError::PeerLacksZoning) => {
                FailureCause::Refused(RemoteRefusal::NoZoningSupport)
            }
            Self::PictureTooLarge { .. } => {
                FailureCause::Refused(RemoteRefusal::PictureTooLarge)
            }
            Self::NoRenderCapacity => FailureCause::Down(Down::NoCapacity),
            Self::UnverifiedCoverage(_) | Self::RequestRefused(_) | Self::BackendChanged => {
                FailureCause::Down(Down::Request)
            }
            Self::Tls(_)
            | Self::Io(_)
            | Self::Client(_)
            | Self::InvalidServerName(_)
            | Self::WorkerSilent(_)
            | Self::CancelUnacknowledged(_) => FailureCause::Down(Down::NoAnswer),
        }
    }

    /// Whether the connection the error came from can be used further: the request was
    /// refused on this computer and nothing of it was written.
    #[must_use]
    pub const fn connection_is_intact(&self) -> bool {
        match self {
            Self::RequestRefused(_)
            | Self::NoRenderCapacity
            | Self::PictureTooLarge { .. }
            | Self::HdrUnsupported
            | Self::ZoningUnsupported
            | Self::BackendChanged => true,
            Self::Tls(_)
            | Self::Io(_)
            | Self::Client(_)
            | Self::InvalidServerName(_)
            | Self::WorkerSilent(_)
            | Self::Asset(_)
            | Self::CancelUnacknowledged(_)
            | Self::UnverifiedCoverage(_) => false,
        }
    }

    /// Whether the same request can only fail in the same way again.
    #[must_use]
    pub(in crate::bridge) const fn is_final(&self) -> bool {
        match self {
            Self::InvalidServerName(_)
            | Self::HdrUnsupported
            | Self::ZoningUnsupported
            | Self::PictureTooLarge { .. }
            | Self::RequestRefused(_)
            | Self::Client(ClientError::Incompatible(_) | ClientError::PeerLacksZoning) => true,
            Self::Client(ClientError::Refused(refusal)) => Self::code_is_final(refusal.code),
            // `ClientError` is non-exhaustive: what is not named above may pass.
            Self::Client(_)
            | Self::Tls(_)
            | Self::Io(_)
            | Self::NoRenderCapacity
            | Self::WorkerSilent(_)
            | Self::Asset(_)
            | Self::CancelUnacknowledged(_)
            | Self::UnverifiedCoverage(_)
            | Self::BackendChanged => false,
        }
    }

    /// The same question about the code of an `ERROR` from the server.
    #[must_use]
    pub(in crate::bridge) const fn code_is_final(code: u32) -> bool {
        matches!(
            code,
            error_codes::BUILD_MISMATCH
                | error_codes::VALIDATION_FAILED
                | error_codes::UNSUPPORTED_REQUEST
                | error_codes::ROLE_REFUSED
                | error_codes::PERMISSION_DENIED
        )
    }
}

impl fmt::Display for RemoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tls(e) => write!(f, "TLS error: {e}"),
            Self::Io(e) => write!(f, "connection error: {e}"),
            Self::Client(ClientError::Refused(refusal)) => {
                write!(f, "the coordinator refused the connection: {}", refusal.message)
            }
            Self::Client(e) => write!(f, "{e}"),
            Self::InvalidServerName(host) => {
                write!(f, "not a valid coordinator address: {host:?}")
            }
            Self::NoRenderCapacity => {
                f.write_str("this coordinator has no computer that can render right now")
            }
            Self::PictureTooLarge { width, height } => {
                write!(
                    f,
                    "the coordinator does not take a picture of {width} x {height} pixels"
                )
            }
            Self::WorkerSilent(elapsed) => {
                write!(f, "the coordinator was silent for {elapsed:.0?}")
            }
            Self::HdrUnsupported => {
                f.write_str("the coordinator cannot render with an HDR map")
            }
            Self::Asset(reason) | Self::RequestRefused(reason) => f.write_str(reason.as_str()),
            Self::CancelUnacknowledged(waited) => {
                write!(
                    f,
                    "the coordinator did not confirm the cancel within {waited:.0?}"
                )
            }
            Self::UnverifiedCoverage(reason) => f.write_str(reason),
            Self::ZoningUnsupported => {
                f.write_str("the coordinator cannot render a stone with color zones")
            }
            Self::BackendChanged => f.write_str("the coordinator's workers changed"),
        }
    }
}

impl From<TlsError> for RemoteError {
    fn from(e: TlsError) -> Self {
        Self::Tls(e)
    }
}
impl From<std::io::Error> for RemoteError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<ClientError> for RemoteError {
    fn from(e: ClientError) -> Self {
        Self::Client(e)
    }
}
impl From<NetError> for RemoteError {
    fn from(e: NetError) -> Self {
        Self::Client(e.into())
    }
}

/// One update passed to the caller's `on_update` callback as a remote render progresses.
///
/// It carries no accumulated data: the caller reads the shared `Arc<Mutex<Accumulator>>` under its
/// own lock. The update only says that something changed.
///
/// Every variant carries `request_id` (see [`Self::request_id`]), so a consumer that
/// supersedes requests (`gui::remote::orchestrator`) can ignore stale updates. The
/// accumulator's epoch check already stops stale replies from corrupting it. This field is
/// the matching guard for side effects in `on_update`, which the accumulator cannot gate.
#[derive(Debug, Clone)]
pub enum RemoteUpdate {
    /// The handshake completed; streaming is about to begin. Corresponds to
    /// `bridge::remote::handoff::HandoffEvent::RemoteStreamStarted`.
    Connected {
        request_id: u32,
        info: ConnectionInfo,
    },
    Frame {
        request_id: u32,
        samples_done: u32,
    },
    Preview {
        request_id: u32,
    },
    Progress {
        request_id: u32,
        samples_done: u32,
        /// Image rows finished inside the pictures being traced; never falls.
        rows_done: u64,
    },
    /// The server's graphics card is building its shader cache, so the request has no
    /// samples yet (`StreamEvent::Preparing`). `done` of `total` build steps; `total == 0`
    /// means unknown. Counts as liveness like `Progress`.
    Preparing {
        request_id: u32,
        done: u32,
        total: u32,
    },
    Done {
        request_id: u32,
        cancelled: bool,
    },
    /// The attempt failed for any reason -- connection, handshake, a transport error
    /// mid-stream, or a server `ERROR` (including a coordinator's `ALL_WORKERS_LOST`,
    /// whose message then reads "All remote workers were lost"). Corresponds to
    /// `bridge::remote::handoff::HandoffEvent::RemoteFailed`.
    Failed {
        request_id: u32,
        /// Whether to ask again, decided where the error is known.
        cause: FailureCause,
        /// The error in words, for the log and the cutter.
        message: String,
    },
    /// The server answered `ERROR { code: UNSUPPORTED_REQUEST }`: a plain worker that does not
    /// implement what was asked (a `FinalImageRequest`, or a `TransferMode::DisplayOnly`
    /// render). Terminal for the request, but not a broken server: callers fall back to
    /// full-data transfer.
    Unsupported {
        request_id: u32,
        message: String,
    },
    /// A `DISPLAY_FRAME` (a finished, denoised 8-bit picture) replaced the accumulator's
    /// `last_display_frame`; `samples_done` is what it reflects.
    DisplayFrame {
        request_id: u32,
        samples_done: u32,
    },
    /// The request's `FINAL_IMAGE` is in the accumulator's `final_image`; `Done` follows.
    FinalImage {
        request_id: u32,
    },
    /// The server's render capability changed since its `WELCOME` (a coordinator gained or
    /// lost workers). Not tied to the request; it carries the current request id only so
    /// the usual staleness check applies.
    CapabilityChanged {
        request_id: u32,
        render: Option<pleochroma_net::messages::RenderCapability>,
    },
}

impl RemoteUpdate {
    /// The failure of `request_id` with the cause and the words of `error`.
    #[must_use]
    pub fn failed(request_id: u32, error: &RemoteError) -> Self {
        Self::Failed {
            request_id,
            cause: error.cause(),
            message: error.to_string(),
        }
    }

    /// The request this update pertains to -- see this type's own doc comment for why
    /// every variant carries one.
    #[must_use]
    pub const fn request_id(&self) -> u32 {
        match self {
            Self::Connected { request_id, .. }
            | Self::Frame { request_id, .. }
            | Self::Preview { request_id }
            | Self::Progress { request_id, .. }
            | Self::Preparing { request_id, .. }
            | Self::Done { request_id, .. }
            | Self::Failed { request_id, .. }
            | Self::Unsupported { request_id, .. }
            | Self::DisplayFrame { request_id, .. }
            | Self::FinalImage { request_id }
            | Self::CapabilityChanged { request_id, .. } => *request_id,
        }
    }
}

/// How [`RemoteRenderHandle::cancel`] reaches the worker thread that owns the
/// connection -- a one-shot thread only ever has one request to cancel, while a
/// [`RemoteConnectionHandle`]'s persistent thread may have moved on to a later request
/// by the time an older handle's `cancel()` is called; the `request_id` carried here
/// lets that thread tell "cancel my still-current request" apart from "cancel one
/// I've already superseded" (a harmless no-op). See [`ConnectionCommand::Cancel`].
pub(super) enum HandleKind {
    OneShot(OneShotEnd),
    Connection {
        request_id: u32,
        commands: Arc<ConnectionCommands>,
    },
}

/// Handle returned by [`super::connection::spawn_remote_render`] and
/// [`RemoteConnectionHandle::render`].
///
/// Cancelling is fire-and-forget: the worker's own `DONE { cancelled: true }`, reported
/// through `on_update`, confirms it. This matches `bridge::export_thread::ExportHandle`.
pub struct RemoteRenderHandle(pub(super) HandleKind);

impl RemoteRenderHandle {
    /// Requests cancellation; the running job stops at its next check.
    pub fn cancel(&self) {
        match &self.0 {
            HandleKind::OneShot(commands) => {
                commands.0.push(RemoteCommand::Cancel);
            }
            HandleKind::Connection {
                request_id,
                commands,
            } => {
                let _ = commands.push(ConnectionCommand::Cancel {
                    request_id: *request_id,
                });
            }
        }
    }

    /// Uploads `sum` (the viewer's own float-XYZ radiance sum) as one `CONTRIBUTION` for the
    /// in-flight `FinalImageRequest`, for exports whose last samples are rendered locally.
    /// Returns `true` once the one-shot worker thread has the upload queued. Returns `false`
    /// on a persistent connection, which never sends a `FinalImageRequest` with
    /// `viewer_samples > 0`.
    #[must_use]
    pub fn contribute(&self, sum: Vec<Vec3>) -> bool {
        match &self.0 {
            HandleKind::OneShot(commands) => commands.0.push(RemoteCommand::Contribute(sum)),
            HandleKind::Connection { .. } => false,
        }
    }
}

/// Extracts the host portion of a `host:port` address (whatever follows the last `:` is
/// the port, matching `WorkerSettings::address`'s plain `host:port` convention), with the
/// brackets of an IPv6 literal removed -- the one shared rule,
/// [`pleochroma_net::tls::host_for_server_name`]. Falls back to the whole string if
/// there's no `:` at all, so a malformed address still produces some `ServerName` attempt
/// and a clear TLS-layer error rather than silently doing nothing.
#[must_use]
pub(super) fn host_from_address(address: &str) -> &str {
    pleochroma_net::tls::host_for_server_name(address).unwrap_or(address)
}

/// Everything [`super::connection::spawn_remote_render`] needs for one `RenderRequest`, grouped to
/// keep the parameter lists short.
///
/// `width` and `height` are the session's render size, not a per-worker setting.
pub struct RemoteRenderRequest {
    /// Connection settings of the remote worker.
    pub worker: WorkerSettings,
    /// Identifier correlating replies with this request.
    pub request_id: u32,
    /// Scene state sent to the worker. The chunks of one live epoch share it, and the
    /// connection thread makes the copy the message needs.
    pub scene: Arc<pleochroma_net::SceneState>,
    /// Index of the first sample in this chunk.
    pub first_sample: u32,
    /// Number of samples in this chunk.
    pub samples: u32,
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Why the request is made: `Interactive` for the live viewport, `Batch` for exports,
    /// tilt videos and batch previews. A coordinator uses it to pick lanes; a plain worker
    /// ignores it.
    pub intent: pleochroma_net::messages::RequestIntent,
    /// Final-picture live transfer, live view only: ask for finished, denoised display frames
    /// (`TransferMode::DisplayOnly`, no preview stream) instead of float deltas. Only
    /// the persistent live connection honours it; every other caller passes `false`.
    pub display_only: bool,
}

/// Everything [`super::connection::spawn_final_image_request`] needs for ONE
/// `FinalImageRequest` ("final picture only" transfer for the still export
/// and the tilt video): the remote renders the whole range and replies with one PNG.
pub struct RemoteFinalImageRequest {
    /// The remote to connect to.
    pub worker: WorkerSettings,
    /// Epoch id, echoed on every reply.
    pub request_id: u32,
    /// The fully resolved scene; its `width`/`height` are the output size.
    pub scene: pleochroma_net::SceneState,
    /// First absolute sample index.
    pub first_sample: u32,
    /// Number of samples (the tone-mapping divisor).
    pub samples: u32,
    /// The color space the remote tone-maps into.
    pub color_space: pleochroma::color::ColorSpace,
    /// The last `viewer_samples` of `[first_sample, first_sample + samples)`, reserved for
    /// the viewer's own local render. `0` makes the server render the whole range. See
    /// `pleochroma_net::messages::FinalImageRequest::viewer_samples`.
    pub viewer_samples: u32,
}

impl RemoteFinalImageRequest {
    /// `(first, count)` of the tail the viewer renders itself, `None` when none is reserved.
    #[must_use]
    pub const fn reserved_range(&self) -> Option<(u32, u32)> {
        pleochroma_net::messages::reserved_tail(
            self.first_sample,
            self.samples,
            self.viewer_samples,
        )
    }
}

/// A handle to one persistent, mutual-TLS connection to a remote worker.
///
/// The connection is reused across the settles of a live viewport session instead of a fresh
/// TCP+TLS+HELLO/WELCOME handshake each time. Owned by `gui::remote::orchestrator`: exactly
/// one live handle per worker in use, created lazily by
/// [`super::connection::spawn_remote_connection`]. A connection belongs to one endpoint
/// revision: saving or removing the coordinator raises the revision and the orchestrator
/// drops the handle (tearing the connection down), so one that was authenticated with the
/// old certificates is never used again.
///
/// # Reconnection
///
/// The background thread's connection will eventually die on its own (worker restarts,
/// laptop sleeps, a NAT entry expires) with nothing this side did wrong. [`Self::render`]
/// never surfaces that as a render failure on its own: the next call after a dead
/// connection is noticed transparently reconnects first (a full mutual-TLS handshake,
/// never a shortcut) before sending that request. Only if the reconnect itself fails
/// does the request end in [`RemoteUpdate::Failed`].
///
/// A newer request is otherwise sent on the same connection, right behind the cancel of the
/// older one. The connection is dialed again when it broke, or when an earlier cancel is more
/// than 2 seconds late.
///
/// # Not used for the design-library protocol or for exports
///
/// The design-library client (`bridge::library::client`, `LibrarySession`) reuses its own
/// connection, and a shared connection would couple two features with different lifetimes.
/// Exports (`bridge::export_thread::remote`) use the one-shot form, since they dispatch only a
/// few requests per user action.
pub struct RemoteConnectionHandle {
    pub(super) worker: WorkerSettings,
    pub(super) commands: Arc<ConnectionCommands>,
}

impl RemoteConnectionHandle {
    /// The settings each request of this connection is sent with.
    #[must_use]
    pub const fn worker(&self) -> &WorkerSettings {
        &self.worker
    }

    /// Whether a thread still takes commands.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.commands.is_open()
    }

    /// Dispatches `request` onto this persistent connection.
    ///
    /// If a previous request is still in flight (no terminal [`RemoteUpdate`] observed
    /// yet), it is superseded: a best-effort `CANCEL` is sent for it, then its
    /// `on_update` callback and accumulator are dropped without being touched again. The new
    /// request follows on the same connection without waiting for that cancel.
    /// Any reply for the superseded request already in flight on the wire is guarded
    /// against by [`pleochroma_net::client::Accumulator::apply`]'s own epoch check
    /// (this new request's `accumulator` only ever begins its own epoch) -- that, not
    /// the best-effort `CANCEL`, is the actual correctness mechanism.
    ///
    /// Connects (or reconnects, after a dead connection) on demand, on the background
    /// thread, so this call itself never blocks.
    pub fn render(
        &self,
        request: RemoteRenderRequest,
        accumulator: Arc<Mutex<Accumulator>>,
        on_update: impl FnMut(RemoteUpdate) + Send + 'static,
    ) -> Option<RemoteRenderHandle> {
        let request_id = request.request_id;
        self.commands
            .push(ConnectionCommand::Render(Box::new(RenderCommand {
                request,
                accumulator,
                on_update: Box::new(on_update),
            })))
            .then(|| {
                RemoteRenderHandle(HandleKind::Connection {
                    request_id,
                    commands: Arc::clone(&self.commands),
                })
            })
    }
}

impl Drop for RemoteConnectionHandle {
    fn drop(&mut self) {
        self.commands.close();
    }
}

#[cfg(test)]
impl RemoteConnectionHandle {
    /// A connection whose commands nobody serves, with the queue they stand in. The queue
    /// outlives the handle.
    #[must_use]
    pub fn unserved(worker: WorkerSettings) -> (Self, SentQueue) {
        let commands = Arc::new(ConnectionCommands::new(|| true));
        let queue = SentQueue(Arc::clone(&commands));
        (Self { worker, commands }, queue)
    }
}

/// The command queue of an unserved connection, read in place of a connection thread.
#[cfg(test)]
pub struct SentQueue(Arc<ConnectionCommands>);

#[cfg(test)]
impl SentQueue {
    /// The commands waiting, oldest first; none once the queue is closed.
    #[must_use]
    pub fn take(&self) -> Vec<SentCommand> {
        let mut sent = Vec::new();
        while let Ok(Some(command)) = self.0.next(true) {
            sent.push(match command {
                ConnectionCommand::Render(render) => {
                    let RenderCommand {
                        request,
                        accumulator,
                        ..
                    } = *render;
                    SentCommand::Render(Box::new(SentRender {
                        request,
                        accumulator,
                    }))
                }
                ConnectionCommand::Cancel { request_id } => SentCommand::Cancel(request_id),
            });
        }
        sent
    }

    /// What a connection thread does when it ends.
    pub fn close(&self) {
        self.0.close();
    }

    /// Whether the queue still takes commands.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.0.is_open_and_current()
    }
}

/// One command taken from a [`SentQueue`].
#[cfg(test)]
pub enum SentCommand {
    /// A render request.
    Render(Box<SentRender>),
    /// The cancel of the request with this id.
    Cancel(u32),
}

/// A render request as the connection thread would get it.
#[cfg(test)]
pub struct SentRender {
    /// What was asked for.
    pub request: RemoteRenderRequest,
    /// Where the replies belong.
    pub accumulator: Arc<Mutex<Accumulator>>,
}

#[cfg(test)]
mod tests;
