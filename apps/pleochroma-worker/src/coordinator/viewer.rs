//! A coordinator viewer connection between requests.
//!
//! Waiting for the next message while telling the viewer about capacity changes
//! (`CAPABILITY_CHANGED`, sent between requests, never inside one, and only on a connection
//! that has made a stream request: a library session or a one-shot request expects a single
//! reply and must not find an event in its place).

use super::{Capacity, ViewerSession, viewer_render_capability};
use crate::stream_emit::{FRAME_REMAINDER_TIMEOUT, TimeoutCache, TimeoutRead};
use pleochroma_net::{
    framing::{FramingError, IDLE_READ_TIMEOUT},
    messages::{ClientMessage, NetError, RenderCapability, StreamEvent},
};
use std::{
    io::{Read, Write},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

/// How often an idle viewer connection looks for capacity changes.
const IDLE_POLL: Duration = Duration::from_millis(250);

/// Watches the registry's capacity for one viewer connection and re-advertises its
/// render capability when it changes.
///
/// The watch starts silent: until [`Self::start_listening`] is called it only remembers that
/// the capacity changed. The dispatcher starts it when the connection makes a request that
/// is answered with `StreamEvent`s (a render stream, a final image, a batch, a live pass or
/// beam tiles), never for a request with a single reply (the library, tilt curves, an RI
/// range, a job).
pub struct CapabilityWatch {
    changes: mpsc::Receiver<Capacity>,
    registry: Arc<super::Registry>,
    own: Option<RenderCapability>,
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
    /// A watch for `session`, or `None` when the coordinator has no worker port (its
    /// capability can never change).
    #[must_use]
    pub fn new(session: &ViewerSession) -> Option<Self> {
        let registry = Arc::clone(session.coordinator.registry()?);
        Some(Self {
            changes: registry.subscribe(),
            registry,
            own: session.own_capability.clone(),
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
        while self.changes.try_recv().is_ok() {
            self.pending = true;
        }
        if !self.listening || !self.pending {
            return Ok(());
        }
        self.pending = false;
        let render = viewer_render_capability(
            self.own.as_ref(),
            Some(self.registry.capacity()),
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
}

/// Reads the viewer's next message, sending capability changes while it waits (see
/// [`CapabilityWatch::flush`]). `Ok(None)` on a clean close at a message boundary.
///
/// The first byte is awaited with `framing::poll_frame`, so a timeout can only land before a
/// message starts; the rest is read under [`FRAME_REMAINDER_TIMEOUT`], and is bounded by
/// `MAX_CONTROL_FRAME_LEN`. The read timeout is back to blocking when this returns.
///
/// # Errors
///
/// [`NetError`] for a transport or decoding failure, including a connection that ends
/// inside a frame. A viewer that sends nothing for [`IDLE_READ_TIMEOUT`] yields a
/// `TimedOut` I/O error, which the caller treats as an idle close.
pub fn read_message_watching<S: Read + Write + TimeoutRead>(
    stream: &mut S,
    watch: &mut CapabilityWatch,
) -> Result<Option<ClientMessage>, NetError> {
    let result = read_watching(stream, watch);
    let _ = stream.set_read_timeout(None);
    result
}

fn read_watching<S: Read + Write + TimeoutRead>(
    stream: &mut S,
    watch: &mut CapabilityWatch,
) -> Result<Option<ClientMessage>, NetError> {
    let waiting_since = Instant::now();
    let mut timeouts = TimeoutCache::new();
    loop {
        watch.flush(stream)?;
        if waiting_since.elapsed() >= IDLE_READ_TIMEOUT {
            return Err(NetError::Framing(FramingError::Io(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "idle timeout: the viewer sent no message",
            ))));
        }
        let frame = crate::poll::poll_control_frame(
            stream,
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
