//! [`Link`]: one connection to the coordinator and the reply being read from it.
//!
//! All three loops (one-shot, live, preview batches) read through it, so a half-read picture is
//! kept between two polls and each loop looks at its commands and deadlines in between.
//!
//! A loop with a command queue attaches its [`Wake`]: a watcher thread then raises it when data
//! has arrived, [`Link::poll`] reads only then, and [`Link::wait`] sleeps until a command or
//! data comes. Without a watcher (preview batches, a refused thread) a poll is a timed read.

use super::super::{commands::Wake, types::RemoteStream};
use crate::gui::thread_start::start_thread;
use pleochroma_net::{
    framing::{FramingError, MAX_FRAME_LEN},
    messages::{EventPoll, NetError, ReadLimits, StreamEventReader},
    socket_watch::SocketWatch,
};
use std::{
    io,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// How long one read of a watched socket waits.
const WATCHED_READ: Duration = Duration::from_millis(10);

/// The read timeout while the watcher looks at the socket. The timeout belongs to the socket,
/// so the watcher's `peek` has it too: a short one would make the watcher spin.
const PARKED_READ: Duration = Duration::from_secs(2);

/// The fixed parts of a PNG of a tiny picture, added to every bound.
const PICTURE_OVERHEAD: u64 = 64 * 1024;

/// The most bytes per pixel of any reply: raw radiance.
const BYTES_PER_PIXEL: u64 = 12;

/// One connection with the reply that is being read from it.
pub(super) struct Link {
    /// Declared before `stream`: closing the stream makes the shared socket non-blocking, and
    /// the watcher must have lost its acknowledgement channel by then.
    watch: Option<SocketWatch>,
    /// The wake of the current owner, which the watcher raises.
    slot: Arc<Mutex<Option<Arc<Wake>>>>,
    /// A payload is arriving: the next poll reads on without the watcher.
    reading: bool,
    /// The reads of the socket.
    #[cfg(test)]
    reads: usize,
    stream: RemoteStream,
    reader: StreamEventReader,
}

impl Link {
    /// A connection without a request: it accepts no payload.
    pub(super) fn new(stream: RemoteStream) -> Self {
        Self {
            watch: None,
            slot: Arc::default(),
            reading: false,
            #[cfg(test)]
            reads: 0,
            stream,
            reader: StreamEventReader::new(ReadLimits {
                max_payload: 0,
                gap: super::FRAME_REMAINDER_TIMEOUT,
            }),
        }
    }

    /// The stream, for writes.
    pub(super) const fn stream(&mut self) -> &mut RemoteStream {
        &mut self.stream
    }

    /// Sets the bound of the request that is about to be sent.
    pub(super) const fn allow(&mut self, max_payload: u32) {
        self.reader.set_max_payload(max_payload);
    }

    /// Whether a payload is arriving.
    pub(super) const fn mid_payload(&self) -> bool {
        self.reader.mid_payload()
    }

    /// Makes `wake` the one the watcher raises, and starts the watcher when there is none. A
    /// pooled connection outlives its request, so each owner attaches its own. A refused
    /// watcher leaves the link with its timed reads.
    pub(super) fn attach(&mut self, wake: &Arc<Wake>) {
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(wake));
        if self.watch.is_none() {
            match self.start_watch() {
                Ok(watch) => self.watch = Some(watch),
                Err(error) => tracing::warn!("the connection is polled instead: {error}"),
            }
        }
    }

    fn start_watch(&self) -> io::Result<SocketWatch> {
        let socket = self.stream.sock.try_clone()?;
        socket.set_read_timeout(Some(PARKED_READ))?;
        let slot = Arc::clone(&self.slot);
        SocketWatch::start(
            socket,
            move || {
                if let Some(wake) = slot.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
                    wake.raise();
                }
                true
            },
            |work| start_thread("remote-readiness", work).map(drop),
        )
    }

    /// Reads once. Without a watcher it waits at most `wait` for bytes. With one it never
    /// waits for data: it reads only when data is there.
    ///
    /// # Errors
    ///
    /// As [`StreamEventReader::poll`], or the socket refusing the read timeout.
    pub(super) fn poll(&mut self, wait: Duration) -> Result<EventPoll, NetError> {
        if self.watch.is_none() {
            return self.read_once(wait);
        }
        let ready = self.watch.as_mut().is_some_and(SocketWatch::take_ready);
        if !ready && !self.reading && !self.has_decrypted() {
            // The clock of a half-read reply runs without a read.
            self.reader.check_time(Instant::now())?;
            return Ok(EventPoll::Quiet);
        }
        self.read_watched(WATCHED_READ)
    }

    /// Like [`Self::poll`], but it reads with a wait of 1 ms also when the watcher has reported
    /// nothing, because the watcher may not have had its turn yet.
    ///
    /// # Errors
    ///
    /// As [`Self::poll`].
    pub(super) fn poll_now(&mut self) -> Result<EventPoll, NetError> {
        let wait = Duration::from_millis(1);
        let Some(watch) = &mut self.watch else {
            return self.read_once(wait);
        };
        // A report that is there already is answered by this read.
        watch.take_ready();
        self.read_watched(wait)
    }

    /// One read of a watched socket; the watcher looks again once nothing is left to read.
    fn read_watched(&mut self, wait: Duration) -> Result<EventPoll, NetError> {
        let result = self.read_once(wait)?;
        self.reading = matches!(result, EventPoll::Reading) && self.reader.mid_payload();
        if !self.reading && !self.has_decrypted() {
            self.park()?;
        }
        Ok(result)
    }

    /// Sleeps until `wake` is raised or `until` has passed. Without a watcher nothing would
    /// raise it for data, so it returns at once.
    pub(super) fn wait(&self, wake: &Wake, until: Option<Instant>) {
        if self.watch.is_some() {
            wake.wait_until(until);
        }
    }

    /// When the reply that is half read runs out of time; `None` between two replies.
    pub(super) fn next_deadline(&self) -> Option<Instant> {
        self.reader.next_deadline()
    }

    fn read_once(&mut self, wait: Duration) -> Result<EventPoll, NetError> {
        // A zero timeout is an error of the socket.
        self.stream
            .sock
            .set_read_timeout(Some(wait.max(Duration::from_millis(1))))
            .map_err(FramingError::Io)?;
        #[cfg(test)]
        {
            self.reads += 1;
        }
        self.reader.poll(&mut self.stream, Instant::now())
    }

    /// Whether TLS holds decrypted bytes, which the watcher cannot see. An error counts as
    /// data, so that a read reports it.
    fn has_decrypted(&mut self) -> bool {
        !self
            .stream
            .conn
            .process_new_packets()
            .is_ok_and(|state| state.plaintext_bytes_to_read() == 0)
    }

    /// Lets the watcher look at the socket again.
    fn park(&mut self) -> Result<(), NetError> {
        self.stream
            .sock
            .set_read_timeout(Some(PARKED_READ))
            .map_err(FramingError::Io)?;
        if let Some(watch) = &mut self.watch {
            watch.acknowledge();
        }
        Ok(())
    }
}

/// The most bytes one picture of `width x height` can take in any reply.
pub(super) fn payload_bound(width: u32, height: u32) -> u32 {
    let bytes = u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(BYTES_PER_PIXEL)
        .saturating_add(PICTURE_OVERHEAD);
    u32::try_from(bytes).map_or(MAX_FRAME_LEN, |bytes| bytes.min(MAX_FRAME_LEN))
}

#[cfg(test)]
mod tests {
    use super::{super::handshake::connect_and_handshake, *};
    use crate::{
        bridge::remote::scripted_peer::{PeerStream, ScriptedPeer, welcome_as},
        harness_support::refuse_next_thread,
    };
    use pleochroma_net::messages::{Backend, StreamEvent, Welcome, write_stream_event};
    use std::{io::Write as _, sync::mpsc, thread};

    /// A peer whose script writes one `PONG` for each signal of the sender.
    fn ponging_peer() -> (ScriptedPeer, mpsc::Sender<()>) {
        let (signal, signals) = mpsc::channel::<()>();
        let signals = Mutex::new(signals);
        let peer = ScriptedPeer::start(
            |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
            move |_, stream: &mut PeerStream| {
                let signals = signals.lock().unwrap_or_else(PoisonError::into_inner);
                while signals.recv().is_ok() {
                    let pong = StreamEvent::Pong { nonce: 9 };
                    write_stream_event(&mut *stream, &pong, None).expect("the pong is written");
                    stream.flush().expect("the pong is sent");
                }
            },
        );
        (peer, signal)
    }

    fn linked(peer: &ScriptedPeer) -> (Link, Welcome) {
        let (stream, welcome) = connect_and_handshake(peer.worker()).expect("the handshake");
        (Link::new(stream), welcome)
    }

    fn next_event(link: &mut Link, wake: &Wake) -> StreamEvent {
        loop {
            match link.poll(Duration::from_millis(100)).expect("no poll fails") {
                EventPoll::Event(event, _) => return event,
                EventPoll::Quiet => link.wait(wake, None),
                // A wait here could sleep over bytes that are decrypted already.
                EventPoll::Reading => {}
            }
        }
    }

    #[test]
    fn an_idle_connection_reads_nothing_and_its_next_event_is_read() {
        let (peer, signal) = ponging_peer();
        let (mut link, _welcome) = linked(&peer);
        let wake = Arc::new(Wake::default());
        link.attach(&wake);
        for _ in 0..5 {
            assert!(matches!(
                link.poll(Duration::from_millis(100)),
                Ok(EventPoll::Quiet)
            ));
        }
        assert_eq!(link.reads, 0);
        signal.send(()).expect("the script listens");
        let event = next_event(&mut link, &wake);
        assert_eq!(event, StreamEvent::Pong { nonce: 9 });
        assert!(link.reads >= 2, "{}", link.reads);
    }

    #[test]
    fn the_wait_of_a_link_ends_for_a_command_and_for_data() {
        let (peer, signal) = ponging_peer();
        let (mut link, _welcome) = linked(&peer);
        let wake = Arc::new(Wake::default());
        link.attach(&wake);
        thread::scope(|scope| {
            scope.spawn(|| wake.raise());
            link.wait(&wake, None);
        });
        assert_eq!(link.reads, 0);
        signal.send(()).expect("the script listens");
        assert_eq!(next_event(&mut link, &wake), StreamEvent::Pong { nonce: 9 });

        let (unwatched, _welcome) = linked(&peer);
        unwatched.wait(&wake, None);
    }

    #[test]
    fn a_refused_watcher_falls_back_to_the_timed_read() {
        let (peer, signal) = ponging_peer();
        let (mut link, _welcome) = linked(&peer);
        let wake = Arc::new(Wake::default());
        let fault = refuse_next_thread("remote-readiness");
        link.attach(&wake);
        assert!(fault.reached());
        assert!(link.watch.is_none());
        signal.send(()).expect("the script listens");
        assert_eq!(next_event(&mut link, &wake), StreamEvent::Pong { nonce: 9 });
        link.attach(&wake);
        assert!(link.watch.is_some());
    }

    #[test]
    fn the_bound_of_a_picture_covers_raw_radiance_and_a_tiny_png() {
        assert_eq!(payload_bound(0, 0), 65_536);
        assert_eq!(payload_bound(1, 1), 65_548);
        assert_eq!(payload_bound(1920, 1080), 24_948_736);
        assert_eq!(payload_bound(u32::MAX, u32::MAX), MAX_FRAME_LEN);
    }
}
