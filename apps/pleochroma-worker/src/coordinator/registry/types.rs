//! The plain types of the worker registry: the connection trait, the liveness schedule, what is
//! known about one connection, the capacity snapshot, the slot states and the join/leave events.
//! The table, the check-out and the change notices are in the parent module.

use pleochroma_net::{
    messages::{Backend, PayloadEncoding, RenderCapability},
    tls::Fingerprint,
};
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::Duration,
};

/// A joined worker's connection as the registry stores it.
///
/// A blocking byte stream the coordinator writes `ClientMessage`s to and reads
/// `StreamEvent`s from, with socket timeouts it can set. Implemented for the worker
/// port's TLS stream and, for tests, a plain `TcpStream`.
pub trait WorkerConn: Read + Write + Send {
    /// Sets the underlying socket's read and write timeouts (`None` = blocking).
    ///
    /// # Errors
    ///
    /// Whatever the socket's own timeout setters return.
    fn set_timeouts(
        &mut self,
        read: Option<Duration>,
        write: Option<Duration>,
    ) -> std::io::Result<()>;

    /// Arms the time remaining in a whole exchange. A TLS socket must also respect
    /// the absolute deadline across multiple raw operations within one rustls call.
    ///
    /// # Errors
    ///
    /// Whatever the socket's timeout setters return.
    fn arm_until(&mut self, _deadline: std::time::Instant, left: Duration) -> std::io::Result<()> {
        self.set_timeouts(Some(left), Some(left))
    }
}

impl WorkerConn for TcpStream {
    fn set_timeouts(
        &mut self,
        read: Option<Duration>,
        write: Option<Duration>,
    ) -> std::io::Result<()> {
        self.set_read_timeout(read)?;
        self.set_write_timeout(write)
    }
}

impl WorkerConn for crate::serve::TlsStream {
    fn arm_until(&mut self, deadline: std::time::Instant, _left: Duration) -> std::io::Result<()> {
        self.sock.set_deadline(deadline);
        Ok(())
    }

    fn set_timeouts(
        &mut self,
        read: Option<Duration>,
        write: Option<Duration>,
    ) -> std::io::Result<()> {
        self.sock.set_read_timeout(read)?;
        self.sock.set_write_timeout(write)
    }
}

/// When the liveness thread pings idle connections and when it gives up on them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LivenessConfig {
    /// Ping an idle connection after this long without traffic (default 10 s).
    pub ping_interval: Duration,
    /// Drop a connection after this long without traffic (default 30 s).
    pub dead_after: Duration,
    /// How often the liveness thread looks for due pings (default 1 s).
    pub tick: Duration,
}

impl LivenessConfig {
    /// How long without any traffic before a ping that is out counts as unanswered: the ping
    /// goes out after `ping_interval`, and one `tick` later its answer is overdue. The
    /// connection is dropped only at `dead_after`.
    #[must_use]
    pub fn answer_overdue_after(&self) -> Duration {
        self.ping_interval + self.tick
    }
}

impl Default for LivenessConfig {
    fn default() -> Self {
        Self {
            ping_interval: Duration::from_secs(10),
            dead_after: Duration::from_secs(30),
            tick: Duration::from_secs(1),
        }
    }
}

/// What the registry knows about one joined worker connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerInfo {
    /// The coordinator-assigned id (unique per coordinator process; also sent to the
    /// worker in `WELCOME.registration`).
    pub worker_id: u32,
    /// What the worker reported in its `HELLO`.
    pub capability: RenderCapability,
    /// Where the connection came from.
    pub peer: Option<SocketAddr>,
    /// The worker certificate's label (`<label>` of its `worker:<label>` Common Name,
    /// see `crate::pki::role`): the one identity that survives reconnects, shared by
    /// every `join --slots K` connection of that worker. `None` without TLS.
    pub label: Option<String>,
    /// The SHA-256 fingerprint of the worker's certificate: the identity of the computer. Two
    /// computers can carry the same label (the label is a name, not a key), so the rate book,
    /// the lane keys and the grouping of `join --slots K` connections go by this, and the label
    /// is only for display and `--pin-interactive-worker`. `None` without TLS.
    pub fingerprint: Option<Fingerprint>,
    /// The payload encoding negotiated for this connection: the worker encodes its
    /// `FRAME`s with it (each header still names its own encoding).
    pub payload_encoding: PayloadEncoding,
    /// Whether the worker runs the same version from another source tree
    /// ([`pleochroma_net::handshake::source_hashes_differ`] of the two `HELLO`s).
    pub source_differs: bool,
    /// The batch credits from the worker's `HELLO`, capped at `MAX_REPORTED_BATCH_CREDITS`.
    ///
    /// How many pictures the worker takes in flight over one held batch connection; 0 when
    /// it reports none.
    pub batch_credits: u16,
}

/// A capacity snapshot over every registered connection (idle, busy or being pinged).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Capacity {
    /// Registered worker connections.
    pub workers: u32,
    /// CPU tracer threads across them (`Backend::Cpu`, plus nested coordinators' counts).
    pub threads: u32,
    /// GPU adapters across them (`Backend::Gpu`, plus nested coordinators' counts).
    pub gpus: u32,
    /// The largest `max_pixels` any of them accepts (0 with no workers).
    pub max_pixels: u32,
    /// How many of them render HDR environments (`RenderCapability::hdr`: their asset
    /// cache opened) -- only these take part in HDR jobs.
    pub hdr_workers: u32,
}

/// The most CPU threads one joined worker is credited with. The figure is self-reported
/// in the worker's `HELLO`, so it is capped before it enters a sum.
const MAX_REPORTED_THREADS: u32 = 1024;

/// The most GPU adapters one joined worker is credited with (self-reported, capped like the
/// threads).
const MAX_REPORTED_GPUS: u32 = 64;

/// The most batch credits one joined worker is credited with. The figure is self-reported
/// in the worker's `HELLO`, so it is capped before the registry stores it.
pub(in crate::coordinator) const MAX_REPORTED_BATCH_CREDITS: u16 = 256;

impl Capacity {
    /// Adds one worker's self-reported capability. Saturating throughout: the inputs are
    /// peer-supplied, and a wrapped sum would under-report capacity (or panic in debug).
    pub(super) fn add(&mut self, capability: &RenderCapability) {
        self.workers = self.workers.saturating_add(1);
        self.hdr_workers = self.hdr_workers.saturating_add(u32::from(capability.hdr));
        match &capability.backend {
            Backend::Cpu { threads } => {
                self.threads = self
                    .threads
                    .saturating_add((*threads).min(MAX_REPORTED_THREADS));
            }
            Backend::Gpu { .. } => self.gpus = self.gpus.saturating_add(1),
            // A worker port refuses this backend at its role gate (`listener`); a nested
            // coordinator's counts are capped like any other self-reported figure all the same.
            Backend::Coordinator { threads, gpus, .. } => {
                self.threads = self
                    .threads
                    .saturating_add((*threads).min(MAX_REPORTED_THREADS));
                self.gpus = self.gpus.saturating_add((*gpus).min(MAX_REPORTED_GPUS));
            }
        }
        self.max_pixels = self.max_pixels.max(capability.max_pixels);
    }
}

/// What a registered connection is doing, as the status tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotState {
    /// Waiting for a job.
    Idle,
    /// The liveness thread is pinging it: not working, only not available for a moment.
    Checking,
    /// Being pinged and the answer is overdue ([`LivenessConfig::answer_overdue_after`] without
    /// traffic): still not working, but the computer is not answering.
    NotAnswering,
    /// A job holds it.
    Busy,
}

/// A render computer arriving or leaving, as the registry's observer function is told.
///
/// A `join --slots K` computer opens K connections that share one certificate: it is
/// reported once, when its first connection registers and when its last one goes. A connection
/// without a certificate fingerprint is a computer of its own, and two computers that carry
/// the same label are two.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerEvent {
    /// The computer joined (its first connection registered).
    Joined(WorkerInfo),
    /// The computer left (its last connection was removed).
    Left(WorkerInfo),
}

/// A certificate fingerprint made from a label, for tests that name computers by label: the
/// same label gives the same fingerprint, another label another.
#[cfg(test)]
#[must_use]
pub fn test_fingerprint(label: &str) -> Fingerprint {
    let mut fingerprint = [0_u8; 32];
    for (slot, byte) in fingerprint.iter_mut().zip(label.bytes()) {
        *slot = byte;
    }
    fingerprint
}
