//! An in-memory connection for tests of the request loop: it reads a script, then end of file,
//! and keeps everything written to it.

use crate::stream_emit::{TimeoutRead, TimeoutWrite};
use pleochroma_net::messages::{
    ClientMessage, ReplyFrame, SingleReply, StreamEvent, read_single_reply_frame,
};
use std::{
    io::{self, Cursor, Read, Write},
    time::Duration,
};

/// Reads the next frame of `reader` as the single reply of family `T`, the way a viewer does
/// (the family tag decides).
///
/// # Panics
///
/// When the frame cannot be read, or is a stream event or a reply of another family.
#[must_use]
pub fn read_reply<R: Read, T: SingleReply>(reader: &mut R) -> T {
    match read_single_reply_frame::<R, T>(reader).expect("one single reply") {
        ReplyFrame::Reply(reply) => reply,
        ReplyFrame::Stream(event) => panic!("a stream event where a reply was expected: {event:?}"),
    }
}

/// Reads the scripted messages, then reports end of file (or, [`Self::kept_open`], nothing yet);
/// every write is kept in [`Self::out`].
pub struct ScriptedWire {
    input: Cursor<Vec<u8>>,
    /// The peer stays connected after its script: an exhausted script reads as `WouldBlock`.
    open: bool,
    /// Everything written so far.
    pub out: Vec<u8>,
}

impl ScriptedWire {
    /// A connection whose peer sends `script` and then closes.
    ///
    /// A request the script ends with sees the peer gone while it streams, so it ends without
    /// its `DONE`, as it would on a real connection.
    ///
    /// # Panics
    ///
    /// When a message of the script cannot be encoded.
    #[must_use]
    pub fn new(script: &[ClientMessage]) -> Self {
        let mut input = Vec::new();
        for message in script {
            pleochroma_net::messages::write_message(&mut input, message).unwrap();
        }
        Self {
            input: Cursor::new(input),
            open: false,
            out: Vec::new(),
        }
    }

    /// A connection whose peer sends `script` and then stays connected, sending nothing more:
    /// the last request is served to its end, and the wait after it reads as an idle peer.
    ///
    /// # Panics
    ///
    /// When a message of the script cannot be encoded.
    #[must_use]
    pub fn kept_open(script: &[ClientMessage]) -> Self {
        Self {
            open: true,
            ..Self::new(script)
        }
    }

    /// The `StreamEvent`s written so far, in order.
    ///
    /// # Panics
    ///
    /// When what was written is not a sequence of whole `StreamEvent` frames.
    #[must_use]
    pub fn events(&self) -> Vec<StreamEvent> {
        let mut frames = Cursor::new(self.out.as_slice());
        let mut events = Vec::new();
        while usize::try_from(frames.position()).unwrap() < self.out.len() {
            events.push(
                pleochroma_net::messages::read_stream_event(&mut frames)
                    .unwrap()
                    .0,
            );
        }
        events
    }
}

/// A peer that sends `bytes` and then either stalls (`end` is a read-timeout kind such as
/// `TimedOut`) or closes (`end` is `None`: end of file). Everything written is kept in `out`.
pub struct EndingWire {
    input: Cursor<Vec<u8>>,
    end: Option<io::ErrorKind>,
    /// Everything written so far.
    pub out: Vec<u8>,
}

impl EndingWire {
    /// A peer that sends `bytes`, then fails every read with `end`, or closes when `None`.
    #[must_use]
    pub const fn new(bytes: Vec<u8>, end: Option<io::ErrorKind>) -> Self {
        Self {
            input: Cursor::new(bytes),
            end,
            out: Vec::new(),
        }
    }
}

impl Read for EndingWire {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.input.read(buf)? {
            0 => self.end.map_or(Ok(0), |kind| Err(kind.into())),
            n => Ok(n),
        }
    }
}

impl Write for EndingWire {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.out.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for EndingWire {
    fn set_read_timeout(&mut self, _duration: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}

impl TimeoutWrite for EndingWire {
    fn set_write_timeout(&mut self, _duration: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}

impl Read for ScriptedWire {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.input.read(buf)? {
            0 if self.open && !buf.is_empty() => Err(io::ErrorKind::WouldBlock.into()),
            n => Ok(n),
        }
    }
}

impl Write for ScriptedWire {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.out.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for ScriptedWire {
    fn set_read_timeout(&mut self, _duration: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}

impl TimeoutWrite for ScriptedWire {
    fn set_write_timeout(&mut self, _duration: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}
