//! Reading a connection until the peer ends it, and the scripted cases of that read.

use std::{
    io::{self, ErrorKind, Read},
    time::{Duration, Instant},
};

/// How the peer ended the connection.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PeerEnd {
    /// The end of the stream.
    Closed,
    /// The connection was reset.
    Reset,
}

/// Why no end of the connection was seen.
#[derive(Debug)]
pub(super) enum NotEnded {
    /// A read waited out its timeout: the connection is open.
    Open(io::Error),
    /// The read failed in a way that says nothing about the peer.
    Unexpected(io::Error),
    /// The time budget ran out while data or interruptions kept coming.
    Deadline,
}

/// Reads `reader` until the peer ends the connection, within `budget` by the clock `now`.
///
/// `arm` bounds the next read by what is left of the budget. Only an end of stream and a reset
/// count as the peer's end; an interrupted read is tried again.
pub(super) fn read_to_peer_end<R: Read>(
    reader: &mut R,
    budget: Duration,
    mut now: impl FnMut() -> Instant,
    mut arm: impl FnMut(&mut R, Duration) -> io::Result<()>,
) -> Result<PeerEnd, NotEnded> {
    let deadline = now() + budget;
    let mut sink = [0_u8; 4096];
    loop {
        let left = deadline.saturating_duration_since(now());
        if left.is_zero() {
            return Err(NotEnded::Deadline);
        }
        // macOS answers `InvalidInput` to a socket option once the peer has shut the socket
        // down; the read that follows then returns at once.
        if let Err(error) = arm(reader, left)
            && error.kind() != ErrorKind::InvalidInput
        {
            return Err(NotEnded::Unexpected(error));
        }
        match reader.read(&mut sink) {
            Ok(0) => return Ok(PeerEnd::Closed),
            Ok(_) => {}
            Err(error) => match error.kind() {
                ErrorKind::Interrupted => {}
                ErrorKind::ConnectionReset => return Ok(PeerEnd::Reset),
                ErrorKind::WouldBlock | ErrorKind::TimedOut => return Err(NotEnded::Open(error)),
                _ => return Err(NotEnded::Unexpected(error)),
            },
        }
    }
}

/// One scripted answer of a read.
#[derive(Clone, Copy)]
enum Step {
    Data,
    Eof,
    Fail(ErrorKind),
}

/// A reader that answers from a script, then with `then` for ever.
struct Script {
    steps: Vec<Step>,
    then: Option<Step>,
    reads: usize,
}

impl Read for Script {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let step = self.steps.get(self.reads).copied().or(self.then);
        self.reads += 1;
        match step.expect("no more reads than the script holds") {
            Step::Data => {
                buf[0] = 1;
                Ok(1)
            }
            Step::Eof => Ok(0),
            Step::Fail(kind) => Err(kind.into()),
        }
    }
}

/// What the read says about `steps`, and how many reads it made.
fn outcome(steps: &[Step]) -> (Result<PeerEnd, NotEnded>, usize) {
    let mut script = Script {
        steps: steps.to_vec(),
        then: None,
        reads: 0,
    };
    let start = Instant::now();
    let result = read_to_peer_end(&mut script, Duration::from_secs(1), || start, |_, _| Ok(()));
    (result, script.reads)
}

/// Fails when an interrupted read counts as the peer's end.
#[test]
fn an_interrupted_read_and_data_do_not_hide_an_open_connection() {
    let (result, reads) = outcome(&[
        Step::Fail(ErrorKind::Interrupted),
        Step::Data,
        Step::Fail(ErrorKind::TimedOut),
    ]);
    assert!(
        matches!(&result, Err(NotEnded::Open(error)) if error.kind() == ErrorKind::TimedOut),
        "{result:?}"
    );
    assert_eq!(reads, 3);
}

/// Fails when a timeout counts as the peer's end.
#[test]
fn a_read_timeout_is_an_open_connection() {
    for kind in [ErrorKind::TimedOut, ErrorKind::WouldBlock] {
        let (result, reads) = outcome(&[Step::Fail(kind)]);
        assert!(
            matches!(&result, Err(NotEnded::Open(error)) if error.kind() == kind),
            "{kind:?}: {result:?}"
        );
        assert_eq!(reads, 1);
    }
}

/// Fails when a local read failure counts as the peer's end.
#[test]
fn an_unrelated_read_error_is_no_closure() {
    for kind in [
        ErrorKind::Other,
        ErrorKind::ConnectionAborted,
        ErrorKind::PermissionDenied,
        ErrorKind::NotConnected,
    ] {
        let (result, reads) = outcome(&[Step::Fail(kind)]);
        assert!(
            matches!(&result, Err(NotEnded::Unexpected(error)) if error.kind() == kind),
            "{kind:?}: {result:?}"
        );
        assert_eq!(reads, 1);
    }
}

/// The passing controls, each ending for its own reason.
#[test]
fn an_end_of_stream_or_a_reset_is_the_peers_end() {
    for (steps, end, wanted_reads) in [
        (&[Step::Data, Step::Eof][..], PeerEnd::Closed, 2),
        (
            &[Step::Fail(ErrorKind::Interrupted), Step::Eof][..],
            PeerEnd::Closed,
            2,
        ),
        (
            &[Step::Fail(ErrorKind::ConnectionReset)][..],
            PeerEnd::Reset,
            1,
        ),
    ] {
        let (result, reads) = outcome(steps);
        assert!(
            matches!(&result, Ok(found) if *found == end),
            "{end:?}: {result:?}"
        );
        assert_eq!(reads, wanted_reads);
    }
}

/// Fails when repeated interruption ignores the deadline. The clock moves
/// one second per look and each read is given what is left of the budget.
#[test]
fn endless_interruptions_stop_at_the_deadline() {
    let mut script = Script {
        steps: Vec::new(),
        then: Some(Step::Fail(ErrorKind::Interrupted)),
        reads: 0,
    };
    let start = Instant::now();
    let mut looks = 0;
    let mut armed = Vec::new();
    let result = read_to_peer_end(
        &mut script,
        Duration::from_secs(4),
        || {
            let now = start + Duration::from_secs(looks);
            looks += 1;
            now
        },
        |_, left| {
            armed.push(left.as_secs());
            Ok(())
        },
    );
    assert!(matches!(result, Err(NotEnded::Deadline)), "{result:?}");
    assert_eq!(script.reads, 3);
    assert_eq!(armed, [3, 2, 1]);
}
