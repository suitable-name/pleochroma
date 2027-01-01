//! One poll of the viewer runs under the total poll budget.

use super::*;
use crate::stream_emit::FRAME_REMAINDER_TIMEOUT;

/// A viewer that sends the first byte of a message and then nothing, and keeps every read
/// timeout it was asked to arm.
struct HalfMessage {
    asked: Vec<Option<Duration>>,
    reads: u32,
}

impl Read for HalfMessage {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.reads += 1;
        if self.reads == 1 {
            buf[0] = 4;
            Ok(1)
        } else {
            Err(std::io::ErrorKind::TimedOut.into())
        }
    }
}

impl Write for HalfMessage {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for HalfMessage {
    fn set_read_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        self.asked.push(duration);
        Ok(())
    }
}

impl TimeoutWrite for HalfMessage {
    fn set_write_timeout(&mut self, _: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

/// The rest of a started message is awaited for no longer than what is left of the poll's
/// budget, which is less than the per-read remainder timeout. Fails when `poll_viewer` hands
/// the viewer's stream to `poll_for_cancel` without the budget.
#[test]
fn a_poll_of_the_viewer_never_waits_longer_than_the_poll_budget() {
    let mut stream = HalfMessage {
        asked: Vec::new(),
        reads: 0,
    };
    let viewer = RefCell::new(&mut stream);
    let link = ViewerLink::default();
    let replies = crate::serve::ConnectionTimeouts::default().standing_replies();
    assert!(poll_viewer(&viewer, &link, 9, &replies));
    assert!(link.is_gone());
    let asked: Vec<Duration> = stream.asked.iter().flatten().copied().collect();
    assert!(
        asked.iter().any(|wait| *wait > Duration::from_secs(4)),
        "the rest of the message was awaited: {asked:?}"
    );
    assert!(
        asked.iter().all(|wait| *wait < FRAME_REMAINDER_TIMEOUT),
        "cut to what is left of the budget: {asked:?}"
    );
}
