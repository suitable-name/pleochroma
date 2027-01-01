//! Reading one library reply under a budget that follows the bytes received.
//!
//! A socket read timeout starts again at every successful read, so a peer that sends a few bytes
//! now and then is waited for without end. [`ReplyReader`] gives the whole reply one budget
//! instead, and waits in short slices so a cancel is seen during a transfer.

use crate::bridge::remote::remote_render::RemoteStream;
use pleochroma_net::framing::is_read_timeout;
use std::{
    io::{self, Read},
    time::{Duration, Instant},
};

/// How long the coordinator may take to begin its reply.
const REPLY_WAIT: Duration = Duration::from_secs(30);
/// The slowest transfer that is waited for: this many bytes buy one more second.
const BYTES_PER_SECOND: u64 = 16 * 1024;
/// How long one read waits before the budget and the cancel flag are looked at again.
const SLICE: Duration = Duration::from_millis(200);
/// The shortest wait a socket takes: it refuses a wait of zero.
const SHORTEST_WAIT: Duration = Duration::from_millis(1);

/// A stream whose read timeout can be set.
pub(super) trait ReadWait {
    /// Lets the next read wait at most `wait`.
    fn set_read_wait(&mut self, wait: Duration) -> io::Result<()>;
}

impl ReadWait for RemoteStream {
    fn set_read_wait(&mut self, wait: Duration) -> io::Result<()> {
        self.sock.set_read_timeout(Some(wait))
    }
}

/// What ends a reply early, apart from the stream itself.
#[derive(Clone, Copy)]
pub(super) struct Limits<'a> {
    /// The clock the budget is measured with.
    pub now: &'a dyn Fn() -> Instant,
    /// Whether the caller no longer wants the reply.
    pub cancelled: &'a dyn Fn() -> bool,
}

/// Reads one reply under a budget that follows the bytes received.
pub(super) struct ReplyReader<'a, S> {
    stream: &'a mut S,
    limits: Limits<'a>,
    started: Instant,
    received: u64,
}

impl<'a, S> ReplyReader<'a, S> {
    /// A reader for the reply that is about to begin on `stream`.
    pub(super) fn new(stream: &'a mut S, limits: Limits<'a>) -> Self {
        let started = (limits.now)();
        Self {
            stream,
            limits,
            started,
            received: 0,
        }
    }

    /// What is left of the budget; `None` when nothing is left.
    fn rest(&self) -> Option<Duration> {
        let earned =
            Duration::from_millis(self.received.saturating_mul(1000) / BYTES_PER_SECOND);
        let elapsed = (self.limits.now)().saturating_duration_since(self.started);
        REPLY_WAIT
            .saturating_add(earned)
            .checked_sub(elapsed)
            .filter(|left| !left.is_zero())
    }
}

impl<S: Read + ReadWait> Read for ReplyReader<'_, S> {
    // Never answers `ErrorKind::Interrupted`: the frame reader takes it as "read again".
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if (self.limits.cancelled)() {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "cancelled",
                ));
            }
            let Some(rest) = self.rest() else {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "the coordinator stopped answering",
                ));
            };
            self.stream
                .set_read_wait(SLICE.min(rest).max(SHORTEST_WAIT))?;
            match self.stream.read(buf) {
                Ok(read) => {
                    let bytes = u64::try_from(read).unwrap_or(u64::MAX);
                    self.received = self.received.saturating_add(bytes);
                    return Ok(read);
                }
                Err(error)
                    if is_read_timeout(&error) || error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, collections::VecDeque, io::ErrorKind, rc::Rc};

    /// A clock that moves only when a scripted read moves it.
    struct Clock(Cell<Instant>);

    impl Clock {
        fn new() -> Self {
            Self(Cell::new(Instant::now()))
        }

        fn now(&self) -> Instant {
            self.0.get()
        }

        fn advance(&self, seconds: f64) {
            self.0.set(self.0.get() + Duration::from_secs_f64(seconds));
        }
    }

    /// What one scripted read answers.
    enum Step {
        Bytes(Vec<u8>),
        Silence,
        Fails(ErrorKind),
        End,
    }

    /// A stream that answers from a script; each step takes its seconds off the clock.
    struct Script<'a> {
        clock: &'a Clock,
        steps: VecDeque<(Step, f64)>,
        waits: Vec<Duration>,
        reads: Rc<Cell<usize>>,
        wait_fails: Option<ErrorKind>,
    }

    impl<'a> Script<'a> {
        fn new(clock: &'a Clock, steps: impl IntoIterator<Item = (Step, f64)>) -> Self {
            Self {
                clock,
                steps: steps.into_iter().collect(),
                waits: Vec::new(),
                reads: Rc::new(Cell::new(0)),
                wait_fails: None,
            }
        }
    }

    impl Read for Script<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.reads.set(self.reads.get() + 1);
            let (step, seconds) = self.steps.pop_front().unwrap_or((Step::Silence, 0.2));
            self.clock.advance(seconds);
            match step {
                Step::Bytes(mut bytes) => {
                    let read = bytes.len().min(buf.len());
                    buf[..read].copy_from_slice(&bytes[..read]);
                    if read < bytes.len() {
                        let rest = bytes.split_off(read);
                        self.steps.push_front((Step::Bytes(rest), 0.0));
                    }
                    Ok(read)
                }
                Step::Silence => Err(ErrorKind::WouldBlock.into()),
                Step::Fails(kind) => Err(kind.into()),
                Step::End => Ok(0),
            }
        }
    }

    impl ReadWait for Script<'_> {
        fn set_read_wait(&mut self, wait: Duration) -> io::Result<()> {
            self.waits.push(wait);
            self.wait_fails.map_or(Ok(()), |kind| Err(kind.into()))
        }
    }

    /// One read of a reply from `script`, with `cancelled` as the cancel question.
    fn read_once(script: &mut Script<'_>, cancelled: &dyn Fn() -> bool) -> io::Result<usize> {
        let clock = script.clock;
        let now = || clock.now();
        let mut reader = ReplyReader::new(
            script,
            Limits {
                now: &now,
                cancelled,
            },
        );
        reader.read(&mut [0; 4])
    }

    #[test]
    fn a_trickled_reply_ends_with_the_budget() {
        let clock = Clock::new();
        let mut script = Script::new(&clock, (0..5).map(|_| (Step::Bytes(vec![1]), 29.0)));
        let now = || clock.now();
        let cancelled = || false;
        let mut reader = ReplyReader::new(
            &mut script,
            Limits {
                now: &now,
                cancelled: &cancelled,
            },
        );
        let mut buf = [0; 4];

        assert_eq!(reader.read(&mut buf).unwrap(), 1);
        assert_eq!(reader.read(&mut buf).unwrap(), 1);
        let error = reader.read(&mut buf).unwrap_err();

        assert_eq!(error.kind(), ErrorKind::TimedOut);
        assert_eq!(error.to_string(), "the coordinator stopped answering");
        assert_eq!(script.reads.get(), 2);
    }

    #[test]
    fn a_slow_reply_is_read_to_its_end() {
        let clock = Clock::new();
        let start = clock.now();
        let now = || clock.now();
        let cancelled = || false;
        let limits = Limits {
            now: &now,
            cancelled: &cancelled,
        };
        let steps = (0..100)
            .map(|_| (Step::Bytes(vec![0; 16 * 1024]), 1.0))
            .chain([(Step::End, 0.0)]);
        let mut script = Script::new(&clock, steps);
        let mut reply = Vec::new();

        ReplyReader::new(&mut script, limits)
            .read_to_end(&mut reply)
            .unwrap();

        assert_eq!(reply.len(), 1_638_400);
        assert_eq!(clock.now() - start, Duration::from_secs(100));

        let start = clock.now();
        let mut script = Script::new(&clock, [(Step::Bytes(vec![0; 16 * 1024]), 0.0)]);
        let mut reader = ReplyReader::new(&mut script, limits);
        let mut buf = vec![0; 16 * 1024];
        assert_eq!(reader.read(&mut buf).unwrap(), 16 * 1024);
        let error = loop {
            if let Err(error) = reader.read(&mut buf) {
                break error;
            }
        };

        assert_eq!(error.kind(), ErrorKind::TimedOut);
        let waited = clock.now() - start;
        assert!(
            waited >= Duration::from_secs(31) && waited <= Duration::from_millis(31_200),
            "{waited:?}"
        );
    }

    #[test]
    fn the_reply_may_begin_within_thirty_seconds_and_not_later() {
        let clock = Clock::new();
        for (silence, answered) in [(29.0, true), (29.999, true), (30.0, false), (31.0, false)] {
            let steps = [(Step::Silence, silence), (Step::Bytes(vec![7]), 0.0)];
            let result = read_once(&mut Script::new(&clock, steps), &|| false);
            if answered {
                assert_eq!(result.unwrap(), 1, "after {silence} s");
            } else {
                assert_eq!(result.unwrap_err().kind(), ErrorKind::TimedOut, "{silence} s");
            }
        }
        for kind in [ErrorKind::TimedOut, ErrorKind::WriteZero] {
            let steps = [(Step::Fails(kind), 1.0), (Step::Bytes(vec![7]), 0.0)];
            let result = read_once(&mut Script::new(&clock, steps), &|| false);
            assert_eq!(result.unwrap(), 1, "{kind:?}");
        }
    }

    #[test]
    fn a_reply_is_read_in_slices() {
        let clock = Clock::new();
        let steps = [
            (Step::Silence, 29.9),
            (Step::Silence, 0.0995),
            (Step::Silence, 0.2),
        ];
        let mut script = Script::new(&clock, steps);

        let error = read_once(&mut script, &|| false).unwrap_err();

        assert_eq!(error.kind(), ErrorKind::TimedOut);
        assert_eq!(script.reads.get(), 3);
        assert_eq!(script.waits.len(), 3);
        assert_eq!(script.waits[0], Duration::from_millis(200));
        assert!(script.waits[1].abs_diff(Duration::from_millis(100)) <= Duration::from_millis(1));
        assert_eq!(script.waits[2], Duration::from_millis(1));
    }

    #[test]
    fn the_reader_hands_on_what_is_no_timeout_and_stops_for_a_cancel() {
        let clock = Clock::new();
        let end = read_once(&mut Script::new(&clock, [(Step::End, 0.0)]), &|| false);
        assert_eq!(end.unwrap(), 0);

        let reset = [(Step::Fails(ErrorKind::ConnectionReset), 0.0)];
        let error = read_once(&mut Script::new(&clock, reset), &|| false).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::ConnectionReset);

        let mut script = Script::new(&clock, []);
        script.wait_fails = Some(ErrorKind::NotConnected);
        let error = read_once(&mut script, &|| false).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotConnected);
        assert_eq!(script.reads.get(), 0);

        let mut script = Script::new(&clock, []);
        let reads = Rc::clone(&script.reads);
        let error = read_once(&mut script, &move || reads.get() >= 3).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::ConnectionAborted);
        assert_eq!(error.to_string(), "cancelled");
        assert_eq!(script.reads.get(), 3);

        let mut script = Script::new(&clock, []);
        let error = read_once(&mut script, &|| true).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::ConnectionAborted);
        assert_eq!(script.reads.get(), 0);
    }
}
