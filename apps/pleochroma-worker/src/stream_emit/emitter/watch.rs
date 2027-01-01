//! The emitter's one wait: a watcher thread turns "the peer sent something" into a wake-up on
//! the channel the producer's progress signals already use, so a pass blocks on that channel
//! alone and ends at once on whichever comes first (a client message, a producer event, or the
//! next deadline).
//!
//! The watcher thread itself, and why it is one, is
//! [`pleochroma_net::socket_watch::SocketWatch`]: [`TimeoutRead::readiness_socket`] hands out
//! the second handle of the raw socket it peeks on, and its wake-up is a message on the
//! request's channel. Bytes TLS has already decrypted are invisible to `peek`; the pass asks
//! [`TimeoutRead::has_buffered_input`] before it waits. A connection keeps at most one
//! watcher: one still parked when the request ends exits at the connection's next byte or its
//! close, and the next request starts after that byte.

use crate::stream_emit::TimeoutRead;
#[cfg(test)]
use std::net::TcpStream;
use std::{sync::mpsc, time::Duration};

/// The emitter's end of a request's socket watcher.
pub(super) struct SocketWatch(pleochroma_net::socket_watch::SocketWatch);

impl SocketWatch {
    /// Starts the watcher of `stream`, which wakes the emitter through `wake`; `None` when the
    /// stream has no socket handle (a test double) or the operating system refuses the thread,
    /// and the emitter then polls the stream with a timeout instead.
    pub(super) fn start<S: TimeoutRead + ?Sized>(
        stream: &S,
        wake: mpsc::Sender<()>,
    ) -> Option<Self> {
        let socket = stream.readiness_socket()?;
        pleochroma_net::socket_watch::SocketWatch::start(
            socket,
            move || wake.send(()).is_ok(),
            |work| crate::blocks::thread_start::spawn_named("stream-watch", work).map(drop),
        )
        .ok()
        .map(Self)
    }

    /// Whether the socket became readable since the last call (and clears it).
    pub(super) fn take_ready(&mut self) -> bool {
        self.0.take_ready()
    }

    /// Tells the watcher the emitter has read what made the socket readable, so it peeks again;
    /// a no-op when the watcher reported nothing since the last call.
    pub(super) fn acknowledge(&mut self) {
        self.0.acknowledge();
    }
}

/// The one wait of an emitter pass with a watcher: returns at once when input is ready (the
/// socket became readable, or the transport already holds decrypted bytes), else blocks on the
/// producer's channel for at most `bound` (the next tick, heartbeat or stall deadline; a zero
/// bound does not wait) and reports whether input is ready by then. A producer event ends the
/// wait early with `false`: the pass handles the producer and comes back.
pub(super) fn await_input<S: TimeoutRead + ?Sized>(
    stream: &mut S,
    watch: &mut SocketWatch,
    events: &mpsc::Receiver<()>,
    bound: Duration,
) -> bool {
    if watch.take_ready() || stream.has_buffered_input() {
        return true;
    }
    if !bound.is_zero() {
        let _ = events.recv_timeout(bound);
    }
    watch.take_ready() || stream.has_buffered_input()
}

/// A connected loopback pair `(server side, client side)` on a port the system chose.
#[cfg(test)]
pub(super) fn loopback_pair() -> (TcpStream, TcpStream) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let client = TcpStream::connect(listener.local_addr().expect("an address")).expect("connects");
    let (server, _) = listener.accept().expect("accepts");
    (server, client)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A parked watcher ends at the connection's next byte or at its close, and not before: it
    /// reports the readiness once, waits for the acknowledgement, and exits when the emitter's
    /// end is dropped (its wake-up sender is then the last one gone, which the test sees as a
    /// disconnected channel).
    #[test]
    fn a_parked_watcher_ends_at_the_connections_next_byte_or_close() {
        for close in [false, true] {
            let (server, mut client) = loopback_pair();
            let (wake, woken) = mpsc::channel();
            let mut watch = SocketWatch::start(&server, wake).expect("a TCP stream has a socket");
            assert!(!watch.take_ready(), "nothing was sent yet");

            if close {
                drop(client);
            } else {
                client.write_all(b"x").expect("the byte is sent");
            }
            woken
                .recv()
                .expect("the byte or the close wakes the watcher");
            assert!(watch.take_ready());

            // Without an acknowledgement it peeks no more; dropping the emitter's end ends it.
            drop(watch);
            assert!(
                woken.recv().is_err(),
                "the watcher ended and dropped its wake-up sender"
            );
        }
    }

    /// A watcher parked in `peek` holds a duplicate of the socket, so closing the
    /// worker's own handle sends no FIN. The connection's `CloseOnDrop` shuts the socket down
    /// for every handle, and the peer sees the end without sending anything. The read timeout is
    /// only the bound a hung test fails at.
    #[test]
    fn the_close_guard_ends_a_connection_whose_watcher_is_still_parked() {
        use crate::stream_emit::CloseOnDrop;
        use std::io::Read;

        let (server, mut client) = loopback_pair();
        let (wake, _woken) = mpsc::channel();
        let watch = SocketWatch::start(&server, wake).expect("a TCP stream has a socket");
        let guard = CloseOnDrop::of(&server);
        // The worker lets go of its handle; the parked watcher keeps the socket open.
        drop(server);
        client
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .expect("the bound is set");
        drop(guard);

        let mut byte = [0_u8; 1];
        assert_eq!(
            client
                .read(&mut byte)
                .expect("the peer sees the end, not a hang"),
            0,
            "an end of stream, with no byte sent by the peer"
        );
        drop(watch);
    }

    /// A stream without a socket handle (a test double) gets no watcher: the emitter polls it.
    #[test]
    fn a_stream_without_a_socket_has_no_watcher() {
        struct Double;
        impl TimeoutRead for Double {
            fn set_read_timeout(
                &mut self,
                _duration: Option<std::time::Duration>,
            ) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (wake, _woken) = mpsc::channel();
        assert!(SocketWatch::start(&Double, wake).is_none());
    }
}
