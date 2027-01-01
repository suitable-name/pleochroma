//! The byte stream of an administration session and the way it is polled.
//!
//! A session sends pushes on its own schedule while it waits for the next request, on one
//! stream that cannot be split (a TLS stream has one owner). So the session polls: it waits
//! a short time for the first byte of a request and, once a byte has arrived, reads the rest
//! of that frame under a longer, bounded timeout. A poll that finds nothing is not an error.

use pleochroma_net::{framing::FramingError, messages::NetError};
use serde::de::DeserializeOwned;
use std::{
    io::{self, Read, Write},
    net::TcpStream,
    time::Duration,
};

/// How long the rest of a request may take once its first byte has arrived. A frame that
/// stalls in the middle is a broken peer, not a quiet one.
pub const FRAME_REMAINDER_TIMEOUT: Duration = Duration::from_secs(10);

/// A stream an administration session can run on: readable and writable, with timeouts the
/// session sets itself. Implemented for the accepted TLS stream and for a plain `TcpStream`.
pub trait SessionIo: Read + Write {
    /// Sets how long a read waits (`None` waits forever).
    ///
    /// # Errors
    ///
    /// The operating system's refusal.
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()>;

    /// Sets how long a write waits (`None` waits forever).
    ///
    /// # Errors
    ///
    /// The operating system's refusal.
    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()>;
}

impl SessionIo for TcpStream {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        Self::set_read_timeout(&*self, timeout)
    }

    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        Self::set_write_timeout(&*self, timeout)
    }
}

impl SessionIo for crate::serve::TlsStream {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        // Also ends the pre-`HELLO` deadline of the accepted socket (the session has taken the
        // timeouts over).
        self.sock.set_read_timeout(timeout)
    }

    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        self.sock.set_write_timeout(timeout)
    }
}

impl SessionIo for rustls::StreamOwned<rustls::ClientConnection, TcpStream> {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_read_timeout(&self.sock, timeout)
    }

    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_write_timeout(&self.sock, timeout)
    }
}

/// Remembers the read timeout last set, so a poll every 100 ms does not make a system call
/// every time.
#[derive(Debug, Default)]
pub struct ReadTimeout {
    current: Applied,
}

/// The read timeout last set on the stream.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Applied {
    /// Nothing set yet.
    #[default]
    Unset,
    /// Blocking reads (no timeout).
    Blocking,
    /// This timeout.
    After(Duration),
}

impl From<Option<Duration>> for Applied {
    fn from(timeout: Option<Duration>) -> Self {
        timeout.map_or(Self::Blocking, Self::After)
    }
}

impl ReadTimeout {
    /// Sets `timeout` on `stream` unless it is already in force.
    fn apply<S: SessionIo>(&mut self, stream: &mut S, timeout: Option<Duration>) -> io::Result<()> {
        let wanted = Applied::from(timeout);
        if self.current != wanted {
            stream.set_read_timeout(timeout)?;
            self.current = wanted;
        }
        Ok(())
    }
}

/// What one poll of the stream found.
#[derive(Debug, PartialEq, Eq)]
pub enum Poll<T> {
    /// Nothing arrived within the poll window.
    Pending,
    /// The peer closed the connection (cleanly or not).
    Closed,
    /// One whole message.
    Message(T),
}

/// Whether `error` means the peer is gone.
fn is_disconnect(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::UnexpectedEof
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::NotConnected
    )
}

/// Waits up to `poll` for the first byte of a message and reads the whole message when one
/// comes.
///
/// The first byte is awaited with `framing::poll_frame`, so a timeout can only land before
/// any byte of a new message has arrived; after that the rest is read under
/// [`FRAME_REMAINDER_TIMEOUT`].
///
/// # Errors
///
/// [`NetError`] for a transport failure inside a frame, a frame over the control limit or
/// bytes that do not decode as `T`.
pub fn poll_message<S: SessionIo, T: DeserializeOwned>(
    stream: &mut S,
    poll: Duration,
    timeouts: &mut ReadTimeout,
) -> Result<Poll<T>, NetError> {
    // The admin protocol has its own handling of an over-size frame: no viewer reply.
    let frame = crate::poll::poll_control_frame_unanswered(
        stream,
        poll,
        FRAME_REMAINDER_TIMEOUT,
        |stream, timeout| timeouts.apply(stream, timeout),
    );
    match frame {
        Ok(None) => Ok(Poll::Pending),
        Ok(Some(payload)) => Ok(Poll::Message(
            pleochroma_net::messages::decode_control_frame(&payload)?,
        )),
        Err(FramingError::Io(e)) if is_disconnect(&e) => Ok(Poll::Closed),
        Err(e) => Err(NetError::Framing(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_net::{admin::protocol::AdminRequest, framing::MAX_CONTROL_FRAME_LEN};
    use std::net::TcpListener;

    fn pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        (server, client)
    }

    #[test]
    fn a_quiet_stream_is_pending_a_message_arrives_whole_and_a_close_is_seen() {
        let (mut server, mut client) = pair();
        let mut timeouts = ReadTimeout::default();
        let poll = Duration::from_millis(30);

        assert_eq!(
            poll_message::<_, AdminRequest>(&mut server, poll, &mut timeouts).unwrap(),
            Poll::Pending
        );

        let request = AdminRequest::Status { req_id: 7 };
        pleochroma_net::messages::write_message(&mut client, &request).unwrap();
        assert_eq!(
            poll_message::<_, AdminRequest>(&mut server, Duration::from_secs(2), &mut timeouts)
                .unwrap(),
            Poll::Message(request)
        );

        drop(client);
        assert_eq!(
            poll_message::<_, AdminRequest>(&mut server, Duration::from_secs(2), &mut timeouts)
                .unwrap(),
            Poll::Closed
        );
    }

    #[test]
    fn a_message_split_across_two_writes_is_still_one_message() {
        let (server, mut client) = pair();
        let mut timeouts = ReadTimeout::default();
        let request = AdminRequest::Status { req_id: 9 };
        let mut wire = Vec::new();
        pleochroma_net::messages::write_message(&mut wire, &request).unwrap();

        // The second half is written only after the reader has switched to the frame-remainder
        // timeout, which it does when (and only when) the first byte of a message has arrived:
        // so the frame is certainly in two parts as the reader sees it, with no sleep.
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let writer = crate::blocks::thread_start::spawn_named("split-write-test", move || {
            client.write_all(&wire[..2]).unwrap();
            client.flush().unwrap();
            wait.recv().expect("the reader took the first bytes");
            client.write_all(&wire[2..]).unwrap();
            client.flush().unwrap();
            client
        })
        .expect("the writer thread starts");
        let mut gated = Gated { inner: server, go };
        let got =
            poll_message::<_, AdminRequest>(&mut gated, Duration::from_secs(2), &mut timeouts)
                .unwrap();
        assert_eq!(got, Poll::Message(request));
        drop(writer.join().unwrap());
    }

    /// A stream that signals when the reader asks for the frame-remainder timeout.
    struct Gated {
        inner: TcpStream,
        go: std::sync::mpsc::Sender<()>,
    }

    impl Read for Gated {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.inner.read(buf)
        }
    }

    impl Write for Gated {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.inner.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.inner.flush()
        }
    }

    impl SessionIo for Gated {
        fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
            if timeout == Some(FRAME_REMAINDER_TIMEOUT) {
                let _ = self.go.send(());
            }
            self.inner.set_read_timeout(timeout)
        }

        fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
            self.inner.set_write_timeout(timeout)
        }
    }

    /// A stream whose every read fails with one error kind.
    struct FailingRead(io::ErrorKind);

    impl Read for FailingRead {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(self.0.into())
        }
    }

    impl Write for FailingRead {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl SessionIo for FailingRead {
        fn set_read_timeout(&mut self, _timeout: Option<Duration>) -> io::Result<()> {
            Ok(())
        }

        fn set_write_timeout(&mut self, _timeout: Option<Duration>) -> io::Result<()> {
            Ok(())
        }
    }

    /// The admin session and the stream emitter agree on what a read timeout
    /// is: `WouldBlock`, `TimedOut` and `WriteZero` (what a TLS stream reports for one) all
    /// mean "nothing arrived yet", through the one `framing::poll_frame`; a reset is a close.
    #[test]
    fn write_zero_counts_as_a_poll_timeout_like_would_block_and_timed_out() {
        for kind in [
            io::ErrorKind::WouldBlock,
            io::ErrorKind::TimedOut,
            io::ErrorKind::WriteZero,
        ] {
            let mut timeouts = ReadTimeout::default();
            let polled = poll_message::<_, AdminRequest>(
                &mut FailingRead(kind),
                Duration::from_millis(5),
                &mut timeouts,
            );
            assert_eq!(polled.unwrap(), Poll::Pending, "{kind:?}");
            // The emitter exists only in the `worker` build; the admin half above holds in both.
            #[cfg(feature = "worker")]
            assert!(
                pleochroma_net::framing::is_read_timeout(&io::Error::from(kind)),
                "{kind:?}"
            );
        }
        let mut timeouts = ReadTimeout::default();
        let polled = poll_message::<_, AdminRequest>(
            &mut FailingRead(io::ErrorKind::ConnectionReset),
            Duration::from_millis(5),
            &mut timeouts,
        );
        assert_eq!(polled.unwrap(), Poll::Closed);
    }

    #[test]
    fn an_oversized_frame_is_refused_before_it_is_read() {
        let (mut server, mut client) = pair();
        let mut timeouts = ReadTimeout::default();
        client
            .write_all(&(MAX_CONTROL_FRAME_LEN + 1).to_le_bytes())
            .unwrap();
        let result =
            poll_message::<_, AdminRequest>(&mut server, Duration::from_secs(2), &mut timeouts);
        assert!(result.is_err());
    }
}
