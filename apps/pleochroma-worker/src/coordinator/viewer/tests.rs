//! `read_message_watching` on a scripted viewer wire: what it leaves behind for the
//! payload frame the caller reads next.

use super::{CapabilityWatch, read_message_watching};
use crate::{
    coordinator::{Coordinator, LivenessConfig, Registry, ViewerSession},
    stream_emit::TimeoutRead,
};
use pleochroma_net::{
    framing::FramingError,
    messages::{
        AssetError, AssetHeader, ClientMessage, PayloadEncoding, read_asset_payload, write_message,
    },
};
use std::{
    io::{Cursor, Read, Write},
    sync::Arc,
    time::Duration,
};

const IDLE: Duration = Duration::from_secs(300);

/// A viewer wire that holds the bytes of its first messages and then stalls: a read with a
/// timeout set times out, a read without one would block for ever, which the test turns into a
/// panic instead of a hang.
struct Stalling {
    input: Cursor<Vec<u8>>,
    timeout: Option<Duration>,
}

impl Read for Stalling {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.input.read(buf)?;
        if n > 0 {
            return Ok(n);
        }
        assert!(
            self.timeout.is_some(),
            "a blocking read on a viewer that stalled: it would pin the connection thread"
        );
        Err(std::io::ErrorKind::TimedOut.into())
    }
}

impl Write for Stalling {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl crate::blocks::deadline_stream::TimeoutWrite for Stalling {
    fn set_write_timeout(&mut self, _: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for Stalling {
    fn set_read_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        self.timeout = duration;
        Ok(())
    }
}

fn session() -> ViewerSession {
    let registry = Registry::new(LivenessConfig::default());
    ViewerSession {
        coordinator: Arc::new(Coordinator::new(Some(registry), None, 0, 1 << 30)),
        viewer: Arc::from("laptop"),
        payload_encoding: PayloadEncoding::Raw,
        link: None,
        advertised: None,
        own_capability: None,
        own_generation: None,
        timeouts: crate::serve::ConnectionTimeouts::default(),
    }
}

/// A coordinator with a worker port reads the next message through the watch, which
/// waits by looping; the socket must not be left blocking when the message is an `ASSET` nobody
/// asked for, whose payload the caller then discards or reads. A viewer that stalls after the
/// header ends the read as `TimedOut` instead of pinning the connection thread.
///
/// Fails when `read_message_watching` returns with the read timeout cleared: the payload read
/// then blocks (the wire panics at a blocking read).
#[test]
fn a_viewer_that_stalls_after_an_asset_header_ends_the_payload_read_timed_out() {
    let header = AssetHeader {
        content_hash: [3; 32],
        len: 16,
    };
    let mut bytes = Vec::new();
    write_message(&mut bytes, &ClientMessage::Asset(header)).expect("the header encodes");
    let mut wire = Stalling {
        input: Cursor::new(bytes),
        timeout: None,
    };
    let mut watch = CapabilityWatch::new(&session()).expect("a worker port gives a watch");
    let message = read_message_watching(
        &mut wire,
        &mut watch,
        IDLE,
        &crate::serve::ConnectionTimeouts::default().standing_replies(),
    )
    .expect("the header is read")
    .expect("a message");
    assert_eq!(message, ClientMessage::Asset(header));
    assert_eq!(wire.timeout, Some(IDLE), "the next read is bounded");
    let error = read_asset_payload(&mut wire, &header).expect_err("the payload never comes");
    let AssetError::Framing(FramingError::Io(io)) = error else {
        panic!("a read error, got {error:?}");
    };
    assert_eq!(io.kind(), std::io::ErrorKind::TimedOut);
}
