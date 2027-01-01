//! A coordinator viewer connection between requests.
//!
//! Waiting for the next message while telling the viewer about capacity changes
//! (`CAPABILITY_CHANGED`, sent between requests, never inside one, and only on a connection
//! that has made a stream request: a library session or a one-shot request expects a single
//! reply and must not find an event in its place).

use super::{Subscription, ViewerSession, viewer_render_capability};
use crate::stream_emit::{FRAME_REMAINDER_TIMEOUT, TimeoutCache, TimeoutRead};
use pleochroma_net::{
    framing::FramingError,
    messages::{ClientMessage, NetError, RenderCapability, StreamEvent},
};
use std::{
    io::{Read, Write},
    sync::Arc,
    time::{Duration, Instant},
};

/// How often an idle viewer connection looks for capacity changes.
const IDLE_POLL: Duration = Duration::from_millis(250);

/// Watches the registry's capacity for one viewer connection and re-advertises its
/// render capability when it changes.
///
/// The watch starts silent: until [`Self::start_listening`] is called it only remembers that
/// the capacity changed. The dispatcher starts it when the connection makes a request that
/// is answered with `StreamEvent`s (a render stream, a final image, a batch or a live pass),
/// never for a request with a single reply (the library, tilt curves, an RI
/// range, a job).
pub struct CapabilityWatch {
    /// Capacity changes of the worker registry (`None` without a worker port).
    changes: Option<Subscription>,
    registry: Option<Arc<super::Registry>>,
    coordinator: Arc<super::Coordinator>,
    /// The own lane's capability as the watch last read it.
    own: Option<RenderCapability>,
    /// The own lane's generation `own` was read at (`None`: not read yet).
    seen_lane: Option<u64>,
    advertised: Option<RenderCapability>,
    /// The coordinator keeps an HDR asset cache (it holds HDR jobs' maps for joined
    /// workers).
    holds_assets: bool,
    /// The connection has made a stream request, so it reads `StreamEvent`s and may be told
    /// of a change.
    listening: bool,
    /// The capacity changed since the last time the viewer was told.
    pending: bool,
}

impl CapabilityWatch {
    /// A watch for `session`, or `None` when the coordinator has neither a worker port nor an
    /// own lane that can be switched while it runs (its capability can never change).
    #[must_use]
    pub fn new(session: &ViewerSession) -> Option<Self> {
        let registry = session.coordinator.registry().cloned();
        if registry.is_none() && !session.coordinator.own_slot().is_switchable() {
            return None;
        }
        Some(Self {
            changes: registry.as_ref().map(|registry| registry.subscribe()),
            registry,
            coordinator: Arc::clone(&session.coordinator),
            own: session.own_capability.clone(),
            seen_lane: session.own_generation,
            advertised: session.advertised.clone(),
            holds_assets: session.coordinator.assets().is_some(),
            listening: false,
            pending: false,
        })
    }

    /// Lets [`Self::flush`] send from now on: the connection has made a request that is
    /// answered with `StreamEvent`s. A change that came earlier counts.
    pub const fn start_listening(&mut self) {
        self.listening = true;
    }

    /// Drains pending capacity notifications and, once the connection is listening, if what
    /// `WELCOME.render` would say now differs from what the viewer was last told, sends
    /// `CAPABILITY_CHANGED`. Before that it sends nothing and keeps the change for later.
    ///
    /// # Errors
    ///
    /// [`NetError`] if the write fails.
    pub fn flush<S: Write>(&mut self, stream: &mut S) -> Result<(), NetError> {
        while self
            .changes
            .as_ref()
            .is_some_and(|changes| changes.try_recv().is_ok())
        {
            self.pending = true;
        }
        self.follow_own_lane();
        if !self.listening || !self.pending {
            return Ok(());
        }
        self.pending = false;
        let render = viewer_render_capability(
            self.own.as_ref(),
            self.registry.as_ref().map(|registry| registry.capacity()),
            self.holds_assets,
        );
        if render == self.advertised {
            return Ok(());
        }
        tracing::debug!("coordinator: telling a viewer its render capability is now {render:?}");
        pleochroma_net::messages::write_stream_event(
            stream,
            &StreamEvent::CapabilityChanged {
                render: render.clone(),
            },
            None,
        )?;
        self.advertised = render;
        Ok(())
    }

    /// Reads the own lane again when it changed since the last look (switched on or off, other
    /// engines or threads), and counts that as a change of capability like a registry change.
    /// What the viewer was told is compared in [`Self::flush`], so a change that leaves
    /// `WELCOME.render` as it was sends nothing.
    fn follow_own_lane(&mut self) {
        let lane = self.coordinator.own_slot().state();
        let first_look = self.seen_lane.is_none();
        if self.seen_lane == Some(lane.generation) {
            return;
        }
        self.seen_lane = Some(lane.generation);
        if first_look {
            // No baseline came with the session: the lane as it is now is the baseline.
            return;
        }
        self.own = lane.enabled.then(|| RenderCapability {
            hdr: self.holds_assets,
            ..crate::serve::local_render_capability(&lane.setup.gpu, lane.setup.threads)
        });
        self.pending = true;
    }
}

/// The marker inside the I/O error of a viewer that sent nothing for the idle bound: it
/// tells an idle connection from a read that timed out inside a frame (a failure).
#[derive(Debug)]
struct IdleTimeout;

impl std::fmt::Display for IdleTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("idle timeout: the viewer sent no message")
    }
}

impl std::error::Error for IdleTimeout {}

/// True if `error` is the idle timeout [`read_message_watching`] reports, as opposed to a read
/// that timed out inside a frame.
#[must_use]
pub fn is_idle_timeout(error: &std::io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(<dyn std::error::Error + Send + Sync>::is::<IdleTimeout>)
}

/// Reads the viewer's next message, sending capability changes while it waits (see
/// [`CapabilityWatch::flush`]). `Ok(None)` on a clean close at a message boundary.
///
/// The first byte is awaited with `framing::poll_frame`, so a timeout can only land before a
/// message starts; the rest is read under [`FRAME_REMAINDER_TIMEOUT`], and is bounded by
/// `MAX_CONTROL_FRAME_LEN`. The read timeout is `idle` (the connection's
/// `ConnectionTimeouts::idle_read`) when this returns, never blocking.
///
/// # Errors
///
/// [`NetError`] for a transport or decoding failure, including a connection that ends
/// inside a frame. A viewer that sends nothing for `idle` yields a
/// `TimedOut` I/O error marked as such ([`is_idle_timeout`]), which the caller treats as an idle
/// close; any other timeout is a failure inside a frame.
pub fn read_message_watching<S: Read + Write + TimeoutRead + crate::stream_emit::TimeoutWrite>(
    stream: &mut S,
    watch: &mut CapabilityWatch,
    idle: Duration,
    replies: &crate::serve::ReplyWrites,
) -> Result<Option<ClientMessage>, NetError> {
    let result = read_watching(stream, watch, idle, replies);
    // Not blocking: a payload frame the caller reads next (an asset, a job upload) must not hang
    // on a viewer that stalls.
    let _ = stream.set_read_timeout(Some(idle));
    result
}

fn read_watching<S: Read + Write + TimeoutRead + crate::stream_emit::TimeoutWrite>(
    stream: &mut S,
    watch: &mut CapabilityWatch,
    idle: Duration,
    replies: &crate::serve::ReplyWrites,
) -> Result<Option<ClientMessage>, NetError> {
    let waiting_since = Instant::now();
    let mut timeouts = TimeoutCache::new();
    loop {
        watch.flush(stream)?;
        if waiting_since.elapsed() >= idle {
            return Err(NetError::Framing(FramingError::Io(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                IdleTimeout,
            ))));
        }
        let frame = crate::poll::poll_control_frame(
            stream,
            replies,
            IDLE_POLL,
            FRAME_REMAINDER_TIMEOUT,
            |stream, timeout| timeouts.apply(stream, timeout),
        );
        match frame {
            Ok(None) => {}
            Ok(Some(payload)) => {
                return Ok(Some(pleochroma_net::messages::decode_control_frame(
                    &payload,
                )?));
            }
            Err(FramingError::Io(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                return Ok(None);
            }
            Err(e) => return Err(NetError::Framing(e)),
        }
    }
}

#[cfg(test)]
mod tests;
