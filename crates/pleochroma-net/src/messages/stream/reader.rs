//! [`StreamEventReader`]: one [`StreamEvent`] reply read in pieces.
//!
//! The reader keeps a half-read event in itself and makes at most one read per call, so the
//! loop that drives it can look at its commands and deadlines between two pieces, also while a
//! large picture is arriving. It needs no socket and takes the time as an argument.

use std::{
    io::{self, Read},
    time::{Duration, Instant},
};

use super::types::StreamEvent;
use crate::{
    framing::{
        self, FramingError, INITIAL_PAYLOAD_CAPACITY, LEN_PREFIX_BYTES, MAX_CONTROL_FRAME_LEN,
        RESERVE_SHARE_DIVISOR,
    },
    messages::codec::{NetError, decode_control_frame},
};

/// The most bytes one call asks of the reader.
const READ_SLICE: usize = 64 * 1024;

/// What one request allows: the largest payload, and the longest silence inside an event.
#[derive(Debug, Clone, Copy)]
pub struct ReadLimits {
    /// The largest payload an event may declare, in bytes.
    pub max_payload: u32,
    /// The longest time without a byte inside an event.
    pub gap: Duration,
}

/// What one [`StreamEventReader::poll`] found.
///
/// `Reading`: bytes arrived, the event is not complete. `Quiet`: no byte arrived.
#[derive(Debug)]
pub enum EventPoll {
    /// A whole event, with its payload when it carries one.
    Event(StreamEvent, Option<Vec<u8>>),
    /// Bytes arrived, the event is not complete.
    Reading,
    /// No byte arrived.
    Quiet,
}

/// A finished event with its payload, when it has one.
type FinishedEvent = (StreamEvent, Option<Vec<u8>>);

/// How far the current event has been read.
#[derive(Debug)]
enum Stage {
    /// The length prefix of the header frame.
    Prefix {
        bytes: [u8; LEN_PREFIX_BYTES],
        filled: usize,
    },
    /// The header frame of `want` bytes.
    Header { want: usize, bytes: Vec<u8> },
    /// The length prefix of the payload frame the header declared.
    PayloadPrefix {
        event: StreamEvent,
        declared: u32,
        bytes: [u8; LEN_PREFIX_BYTES],
        filled: usize,
    },
    /// The payload of `want` bytes.
    Payload {
        event: StreamEvent,
        want: usize,
        bytes: Vec<u8>,
    },
}

impl Stage {
    /// Between two events.
    const START: Self = Self::Prefix {
        bytes: [0; LEN_PREFIX_BYTES],
        filled: 0,
    };
}

/// Reads [`StreamEvent`] replies written by [`super::write_stream_event`] piece by piece.
///
/// An error ends the connection: bytes of the event may be consumed.
#[derive(Debug)]
pub struct StreamEventReader {
    limits: ReadLimits,
    stage: Stage,
    /// When the first and the latest byte of the current event arrived.
    begun: Option<(Instant, Instant)>,
}

impl StreamEventReader {
    /// A reader between two events.
    #[must_use]
    pub const fn new(limits: ReadLimits) -> Self {
        Self {
            limits,
            stage: Stage::START,
            begun: None,
        }
    }

    /// Sets the largest payload the next request allows.
    pub const fn set_max_payload(&mut self, max: u32) {
        self.limits.max_payload = max;
    }

    /// Makes at most one successful read on `reader` and reports what it gave.
    ///
    /// The time limits are checked after the read, never before it: the caller may have been
    /// busy while the bytes lay in the socket.
    ///
    /// # Errors
    ///
    /// [`FramingError::FrameTooLarge`] for a header or a declared payload over its bound,
    /// [`NetError::Postcard`] or [`NetError::TrailingBytes`] for a header that does not decode,
    /// [`NetError::FramePayloadLenMismatch`] for a payload prefix that differs from the header,
    /// [`FramingError::TruncatedFrame`] for a stream that ends inside an event,
    /// [`FramingError::Io`] for a stream that ends between events, for a failed read and for
    /// an event past its time limits (see [`Self::check_time`]).
    pub fn poll<R: Read>(&mut self, reader: &mut R, now: Instant) -> Result<EventPoll, NetError> {
        let got = self.read_once(reader)?;
        if got {
            let first = self.begun.map_or(now, |(first, _)| first);
            self.begun = Some((first, now));
            if let Some((event, payload)) = self.finish_stages()? {
                self.begun = None;
                return Ok(EventPoll::Event(event, payload));
            }
        }
        self.check_time(now)?;
        Ok(if got {
            EventPoll::Reading
        } else {
            EventPoll::Quiet
        })
    }

    /// Whether the event in progress has outlived one of its two time limits at `now`.
    ///
    /// Between two events it never has.
    ///
    /// # Errors
    ///
    /// [`FramingError::Io`] of kind `TimedOut`: no byte for more than the gap, or an event
    /// older than [`framing::payload_time_budget`] of its declared payload.
    pub fn check_time(&self, now: Instant) -> Result<(), NetError> {
        let Some((first, last)) = self.begun else {
            return Ok(());
        };
        let why = if now.saturating_duration_since(last) > self.limits.gap {
            "a reply stopped in the middle"
        } else if now.saturating_duration_since(first) > self.time_budget() {
            "a reply took too long to arrive"
        } else {
            return Ok(());
        };
        Err(FramingError::Io(io::Error::new(io::ErrorKind::TimedOut, why)).into())
    }

    /// Whether a payload event's header is decoded and its payload not yet complete.
    #[must_use]
    pub const fn mid_payload(&self) -> bool {
        matches!(
            self.stage,
            Stage::PayloadPrefix { .. } | Stage::Payload { .. }
        )
    }

    /// The earlier of the two time limits of the event in progress; `None` between two events.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        self.begun
            .map(|(first, last)| (last + self.limits.gap).min(first + self.time_budget()))
    }

    /// The total time of the event in progress, by the payload it declares (0 while none).
    fn time_budget(&self) -> Duration {
        let declared = match &self.stage {
            Stage::PayloadPrefix { declared, .. } => *declared,
            Stage::Payload { want, .. } => u32::try_from(*want).unwrap_or(u32::MAX),
            Stage::Prefix { .. } | Stage::Header { .. } => 0,
        };
        framing::payload_time_budget(declared)
    }

    /// The error of a stream that ended now.
    fn ended(&self) -> NetError {
        if self.begun.is_some() {
            FramingError::TruncatedFrame.into()
        } else {
            FramingError::Io(io::ErrorKind::UnexpectedEof.into()).into()
        }
    }

    /// One read into the current stage. `false` when no byte arrived.
    fn read_once<R: Read>(&mut self, reader: &mut R) -> Result<bool, NetError> {
        loop {
            let result = match &mut self.stage {
                Stage::Prefix { bytes, filled } | Stage::PayloadPrefix { bytes, filled, .. } => {
                    let read = reader.read(&mut bytes[*filled..]);
                    if let Ok(n) = &read {
                        *filled += *n;
                    }
                    read
                }
                Stage::Header { want, bytes } => read_tail(reader, bytes, *want),
                Stage::Payload { want, bytes, .. } => {
                    reserve(bytes, *want);
                    read_tail(reader, bytes, *want)
                }
            };
            match result {
                Ok(0) => return Err(self.ended()),
                Ok(_) => return Ok(true),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if framing::is_read_timeout(&e) => return Ok(false),
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Err(self.ended()),
                Err(e) => return Err(FramingError::Io(e).into()),
            }
        }
    }

    /// Finishes every stage that has all its bytes; the event once its last one has.
    fn finish_stages(&mut self) -> Result<Option<FinishedEvent>, NetError> {
        loop {
            match std::mem::replace(&mut self.stage, Stage::START) {
                Stage::Prefix { bytes, filled } if filled == LEN_PREFIX_BYTES => {
                    let len = u32::from_le_bytes(bytes);
                    if len > MAX_CONTROL_FRAME_LEN {
                        return Err(FramingError::FrameTooLarge {
                            len: u64::from(len),
                            max: MAX_CONTROL_FRAME_LEN,
                        }
                        .into());
                    }
                    self.stage = Stage::Header {
                        want: len as usize,
                        bytes: Vec::new(),
                    };
                }
                Stage::Header { want, bytes } if bytes.len() == want => {
                    let event: StreamEvent = decode_control_frame(&bytes)?;
                    let Some(declared) = event.payload_len() else {
                        return Ok(Some((event, None)));
                    };
                    self.check_declared(&event, declared)?;
                    self.stage = Stage::PayloadPrefix {
                        event,
                        declared,
                        bytes: [0; LEN_PREFIX_BYTES],
                        filled: 0,
                    };
                }
                Stage::PayloadPrefix {
                    event,
                    declared,
                    bytes,
                    filled,
                } if filled == LEN_PREFIX_BYTES => {
                    let actual = u32::from_le_bytes(bytes);
                    if actual != declared {
                        return Err(NetError::FramePayloadLenMismatch {
                            declared,
                            actual: actual as usize,
                        });
                    }
                    self.stage = Stage::Payload {
                        event,
                        want: declared as usize,
                        bytes: Vec::new(),
                    };
                }
                Stage::Payload { event, want, bytes } if bytes.len() == want => {
                    return Ok(Some((event, Some(bytes))));
                }
                unfinished => {
                    self.stage = unfinished;
                    return Ok(None);
                }
            }
        }
    }

    /// Refuses a declared payload over the smaller of the variant's and the request's bound.
    fn check_declared(&self, event: &StreamEvent, declared: u32) -> Result<(), NetError> {
        let max = event
            .max_payload_len()
            .map_or(self.limits.max_payload, |own| {
                own.min(self.limits.max_payload)
            });
        if declared > max {
            return Err(FramingError::FrameTooLarge {
                len: u64::from(declared),
                max,
            }
            .into());
        }
        Ok(())
    }
}

/// Reads once into the tail of `bytes`, at most [`READ_SLICE`] bytes and never past `want`.
/// `bytes` holds what arrived and nothing else, also after an error.
fn read_tail<R: Read>(reader: &mut R, bytes: &mut Vec<u8>, want: usize) -> io::Result<usize> {
    let old = bytes.len();
    bytes.resize(old + want.saturating_sub(old).min(READ_SLICE), 0);
    let read = reader.read(&mut bytes[old..]);
    bytes.truncate(old + *read.as_ref().unwrap_or(&0));
    read
}

/// The reservation rule of the framing module's payload reads: a first block at once, the whole
/// declared length once a share of it has arrived.
fn reserve(bytes: &mut Vec<u8>, want: usize) {
    if bytes.capacity() == 0 {
        bytes.reserve_exact(want.min(INITIAL_PAYLOAD_CAPACITY));
    } else if bytes.capacity() < want
        && bytes.len() >= (want / RESERVE_SHARE_DIVISOR).max(INITIAL_PAYLOAD_CAPACITY)
    {
        bytes.reserve_exact(want - bytes.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        framing::write_frame,
        messages::{
            BatchItemDoneHeader, FrameHeader, LostLight, MAX_BATCH_PICTURE_LEN, Progress,
            write_control_message, write_stream_event,
        },
    };
    use std::collections::VecDeque;

    const GAP: Duration = Duration::from_secs(5);

    /// Each `read` takes the next entry (bytes over the buffer go back to the front); an empty
    /// script gives `WouldBlock`.
    struct Script(VecDeque<io::Result<Vec<u8>>>);

    impl Read for Script {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.0.pop_front() {
                None => Err(io::ErrorKind::WouldBlock.into()),
                Some(Err(e)) => Err(e),
                Some(Ok(mut bytes)) => {
                    let n = bytes.len().min(buf.len());
                    buf[..n].copy_from_slice(&bytes[..n]);
                    if n < bytes.len() {
                        self.0.push_front(Ok(bytes.split_off(n)));
                    }
                    Ok(n)
                }
            }
        }
    }

    fn reader(max_payload: u32) -> StreamEventReader {
        StreamEventReader::new(ReadLimits {
            max_payload,
            gap: GAP,
        })
    }

    fn frame_event(len: usize) -> (StreamEvent, Vec<u8>) {
        let payload: Vec<u8> = (0..len)
            .map(|i| u8::try_from(i % 251).unwrap())
            .collect();
        let header = FrameHeader::for_payload_sized(7, 0, 3, (1, 1), &payload);
        (StreamEvent::Frame(header), payload)
    }

    const fn progress() -> StreamEvent {
        StreamEvent::Progress(Progress {
            request_id: 7,
            samples_done: 3,
            rows_done: 0,
        })
    }

    fn header_bytes(event: &StreamEvent) -> Vec<u8> {
        let mut wire = Vec::new();
        write_control_message(&mut wire, event).unwrap();
        wire
    }

    fn event_bytes(event: &StreamEvent, payload: Option<&[u8]>) -> Vec<u8> {
        let mut wire = Vec::new();
        write_stream_event(&mut wire, event, payload).unwrap();
        wire
    }

    fn script(entries: impl IntoIterator<Item = io::Result<Vec<u8>>>) -> Script {
        Script(entries.into_iter().collect())
    }

    /// Polls until an event or an error.
    fn drive(
        reader: &mut StreamEventReader,
        script: &mut Script,
        now: Instant,
    ) -> Result<(StreamEvent, Option<Vec<u8>>), NetError> {
        loop {
            if let EventPoll::Event(event, payload) = reader.poll(script, now)? {
                return Ok((event, payload));
            }
        }
    }

    fn timed_out(result: Result<EventPoll, NetError>) -> String {
        match result {
            Err(NetError::Framing(FramingError::Io(e))) => {
                assert_eq!(e.kind(), io::ErrorKind::TimedOut);
                e.to_string()
            }
            other => panic!("expected a timeout, got {other:?}"),
        }
    }

    #[test]
    fn an_event_read_in_pieces_survives_every_timeout() {
        let (frame, payload) = frame_event(40);
        let mut wire = event_bytes(&frame, Some(&payload));
        let header_len = header_bytes(&frame).len();
        let frame_len = wire.len();
        wire.extend(event_bytes(&progress(), None));
        let mut source = script(
            wire.iter()
                .flat_map(|&byte| {
                    [
                        Ok(vec![byte]),
                        Err(io::Error::from(io::ErrorKind::WouldBlock)),
                    ]
                }),
        );
        let t0 = Instant::now();
        let mut reader = reader(40);
        assert_eq!(reader.next_deadline(), None);
        let mut events = Vec::new();
        let mut bytes_read = 0;
        while events.len() < 2 {
            let next_is_byte = matches!(source.0.front(), Some(Ok(_)));
            match reader.poll(&mut source, t0).unwrap() {
                EventPoll::Event(event, payload) => {
                    assert!(next_is_byte);
                    bytes_read += 1;
                    assert_eq!(reader.next_deadline(), None);
                    events.push((event, payload));
                }
                EventPoll::Reading => {
                    assert!(next_is_byte);
                    bytes_read += 1;
                }
                EventPoll::Quiet => assert!(!next_is_byte),
            }
            let in_payload = bytes_read >= header_len && bytes_read < frame_len;
            assert_eq!(reader.mid_payload(), in_payload, "after {bytes_read} bytes");
        }
        assert_eq!(events[0], (frame, Some(payload)));
        assert_eq!(events[1], (progress(), None));
    }

    #[test]
    fn a_payload_over_the_requests_bound_is_refused_before_it_is_read() {
        const MARKER: [u8; 8] = [0xAB; 8];
        let (frame, _) = frame_event(1000);
        let oversize_batch = StreamEvent::BatchItemDone(BatchItemDoneHeader {
            request_id: 1,
            item_id: 1,
            samples_done: 1,
            payload_len: MAX_BATCH_PICTURE_LEN + 1,
            lost: LostLight::NONE,
        });
        let t0 = Instant::now();
        let refused = |event: &StreamEvent, max_payload: u32| {
            let mut source = script([Ok(header_bytes(event)), Ok(MARKER.to_vec())]);
            let mut reader = reader(max_payload);
            let error = drive(&mut reader, &mut source, t0).unwrap_err();
            let left: Vec<u8> = source.0.into_iter().flat_map(Result::unwrap).collect();
            assert_eq!(left, MARKER);
            let NetError::Framing(FramingError::FrameTooLarge { len, max }) = error else {
                panic!("expected a refusal, got {error:?}");
            };
            (len, max)
        };
        assert_eq!(refused(&frame, 999), (1000, 999));
        assert_eq!(
            refused(&oversize_batch, u32::MAX),
            (u64::from(MAX_BATCH_PICTURE_LEN) + 1, MAX_BATCH_PICTURE_LEN)
        );
        // A reader that was never given a bound takes no payload.
        assert_eq!(refused(&frame_event(1).0, 0), (1, 0));

        // Equal to the bound is allowed.
        let mut source = script([Ok(header_bytes(&frame))]);
        let mut reader = reader(1000);
        while !reader.mid_payload() {
            assert!(matches!(
                reader.poll(&mut source, t0),
                Ok(EventPoll::Reading)
            ));
        }
    }

    #[test]
    fn a_picture_over_its_kinds_limit_is_refused_before_it_is_read() {
        let t0 = Instant::now();
        // The header frame and the payload prefix; no payload byte follows.
        let read = |payload_len: u32| {
            let event = StreamEvent::BatchItemDone(BatchItemDoneHeader {
                request_id: 1,
                item_id: 0,
                samples_done: 1,
                payload_len,
                lost: LostLight::NONE,
            });
            let mut wire = header_bytes(&event);
            let header_len = u64::try_from(wire.len()).unwrap();
            wire.extend(payload_len.to_le_bytes());
            let mut source = io::Cursor::new(wire);
            let mut events = reader(u32::MAX);
            let error = loop {
                match events.poll(&mut source, t0) {
                    Ok(EventPoll::Reading) => {}
                    Ok(other) => panic!("expected an error, got {other:?}"),
                    Err(error) => break error,
                }
            };
            (error, source.position(), header_len)
        };

        let (error, position, header_len) = read(MAX_BATCH_PICTURE_LEN + 1);
        let NetError::Framing(FramingError::FrameTooLarge { len, max }) = error else {
            panic!("expected a refusal, got {error:?}");
        };
        assert_eq!(
            (len, max),
            (u64::from(MAX_BATCH_PICTURE_LEN) + 1, MAX_BATCH_PICTURE_LEN)
        );
        assert_eq!(position, header_len, "nothing behind the header was read");

        let (error, ..) = read(MAX_BATCH_PICTURE_LEN);
        assert!(
            matches!(error, NetError::Framing(FramingError::TruncatedFrame)),
            "{error:?}"
        );
    }

    #[test]
    fn a_header_with_bytes_after_it_ends_the_connection() {
        let mut header = postcard::to_allocvec(&progress()).unwrap();
        header.push(0);
        let mut wire = Vec::new();
        write_frame(&mut wire, &header).unwrap();
        let error = drive(&mut reader(0), &mut script([Ok(wire)]), Instant::now()).unwrap_err();
        assert!(
            matches!(error, NetError::TrailingBytes { extra: 1 }),
            "{error:?}"
        );
    }

    #[test]
    fn a_trickled_payload_ends_at_its_time_budget_and_a_silent_one_after_the_gap() {
        let secs = Duration::from_secs;
        let (frame, _) = frame_event(1000);
        let t0 = Instant::now();
        assert_eq!(framing::payload_time_budget(1000), secs(31));
        // The header and the payload prefix are in at `t0`; only payload bytes are left.
        let at_payload = || {
            let mut reader = reader(1000);
            let mut source = script([
                Ok(header_bytes(&frame)),
                Ok(1000_u32.to_le_bytes().to_vec()),
            ]);
            while !source.0.is_empty() {
                reader.poll(&mut source, t0).unwrap();
            }
            reader
        };

        // One byte every 4 s: each arrives inside the gap, the whole never inside its budget.
        let mut reader_a = at_payload();
        for step in 1..=7_u64 {
            let mut one = script([Ok(vec![0])]);
            assert!(matches!(
                reader_a.poll(&mut one, t0 + secs(step * 4)),
                Ok(EventPoll::Reading)
            ));
            if step == 1 {
                assert_eq!(reader_a.next_deadline(), Some(t0 + secs(9)));
            }
        }
        assert_eq!(reader_a.next_deadline(), Some(t0 + secs(31)));
        let mut one = script([Ok(vec![0])]);
        assert_eq!(
            timed_out(reader_a.poll(&mut one, t0 + secs(32))),
            "a reply took too long to arrive"
        );

        // No byte at all.
        let mut reader_b = at_payload();
        let mut silent = script([]);
        assert!(matches!(
            reader_b.poll(&mut silent, t0 + GAP),
            Ok(EventPoll::Quiet)
        ));
        let late = t0 + GAP + Duration::from_millis(1);
        assert_eq!(
            timed_out(reader_b.poll(&mut silent, late)),
            "a reply stopped in the middle"
        );
        assert!(reader_b.check_time(late).is_err());

        // Between two events there is no limit.
        let mut reader_c = reader(0);
        assert!(reader_c.check_time(t0 + secs(3600)).is_ok());
        assert!(matches!(
            reader_c.poll(&mut silent, t0 + secs(3600)),
            Ok(EventPoll::Quiet)
        ));
    }

    #[test]
    fn the_end_of_the_stream_is_told_apart_inside_and_between_events() {
        let (frame, payload) = frame_event(40);
        let wire = event_bytes(&frame, Some(&payload));
        let header_len = header_bytes(&frame).len();
        let t0 = Instant::now();
        // Before the first byte, inside the prefix, inside the header, between header and
        // payload prefix, inside the payload.
        let cuts = [0, 2, 6, header_len, header_len + LEN_PREFIX_BYTES + 10];
        for cut in cuts {
            let ends = [
                Ok(Vec::new()),
                Err(io::Error::from(io::ErrorKind::UnexpectedEof)),
            ];
            for end in ends {
                let before = (cut > 0).then(|| Ok(wire[..cut].to_vec()));
                let mut source = script(before.into_iter().chain([end]));
                let error = drive(&mut reader(40), &mut source, t0).unwrap_err();
                if cut == 0 {
                    assert!(
                        matches!(&error, NetError::Framing(FramingError::Io(e))
                            if e.kind() == io::ErrorKind::UnexpectedEof),
                        "{error:?}"
                    );
                } else {
                    assert!(
                        matches!(error, NetError::Framing(FramingError::TruncatedFrame)),
                        "cut {cut}: {error:?}"
                    );
                }
            }
        }

        let mut source = script([
            Err(io::Error::from(io::ErrorKind::Interrupted)),
            Ok(event_bytes(&progress(), None)),
        ]);
        let mut fresh = reader(0);
        assert!(matches!(
            fresh.poll(&mut source, t0),
            Ok(EventPoll::Reading)
        ));
        assert_eq!(drive(&mut fresh, &mut source, t0).unwrap().0, progress());

        let mut reset = script([Err(io::Error::from(io::ErrorKind::ConnectionReset))]);
        let error = reader(0).poll(&mut reset, t0).unwrap_err();
        assert!(
            matches!(&error, NetError::Framing(FramingError::Io(e))
                if e.kind() == io::ErrorKind::ConnectionReset),
            "{error:?}"
        );
    }

    #[test]
    fn an_oversize_header_a_wrong_payload_length_and_an_empty_payload() {
        let t0 = Instant::now();
        let prefix = (MAX_CONTROL_FRAME_LEN + 1).to_le_bytes().to_vec();
        let error = drive(&mut reader(0), &mut script([Ok(prefix)]), t0).unwrap_err();
        assert!(
            matches!(
                error,
                NetError::Framing(FramingError::FrameTooLarge {
                    len: 1_048_577,
                    max: 1_048_576
                })
            ),
            "{error:?}"
        );

        let (frame, _) = frame_event(40);
        for wrong in [39_u32, 41] {
            let mut source = script([
                Ok(header_bytes(&frame)),
                Ok(wrong.to_le_bytes().to_vec()),
                Ok(vec![0; 8]),
            ]);
            let error = drive(&mut reader(40), &mut source, t0).unwrap_err();
            assert!(
                matches!(error, NetError::FramePayloadLenMismatch { declared: 40, actual }
                    if actual == wrong as usize),
                "{error:?}"
            );
            assert_eq!(source.0.len(), 1, "no payload byte was read");
        }

        let (empty, _) = frame_event(0);
        let mut source = script([Ok(event_bytes(&empty, Some(&[])))]);
        let mut reader = reader(0);
        let event = drive(&mut reader, &mut source, t0).unwrap();
        assert_eq!(event, (empty, Some(Vec::new())));
        assert!(source.0.is_empty());
    }

    #[test]
    fn one_poll_reads_once_and_a_large_payload_comes_in_slices() {
        /// Always has one more byte of `wire`, and counts its calls.
        struct OneByte {
            wire: VecDeque<u8>,
            calls: usize,
        }
        impl Read for OneByte {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.calls += 1;
                buf[0] = self.wire.pop_front().unwrap_or(0);
                Ok(1)
            }
        }
        /// Fills each buffer from `wire` and records the largest one offered.
        struct Filling {
            wire: io::Cursor<Vec<u8>>,
            largest: usize,
        }
        impl Read for Filling {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.largest = self.largest.max(buf.len());
                self.wire.read(buf)
            }
        }

        let t0 = Instant::now();
        let (frame, payload) = frame_event(40);
        let mut source = OneByte {
            wire: event_bytes(&frame, Some(&payload)).into(),
            calls: 0,
        };
        let total = source.wire.len();
        let mut small = reader(40);
        for poll in 1..=total {
            small.poll(&mut source, t0).unwrap();
            assert_eq!(source.calls, poll);
        }
        assert_eq!(small.next_deadline(), None, "the event is complete");

        let (big, payload) = frame_event(3 * 1024 * 1024);
        let mut source = Filling {
            wire: io::Cursor::new(event_bytes(&big, Some(&payload))),
            largest: 0,
        };
        let mut reader = reader(u32::MAX);
        let got = loop {
            if let EventPoll::Event(_, payload) = reader.poll(&mut source, t0).unwrap() {
                break payload;
            }
        };
        assert_eq!(got, Some(payload));
        assert!(source.largest <= 65_536, "{}", source.largest);
    }
}
