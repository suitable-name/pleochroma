//! Tests of the frame readers against readers that deliver a frame in pieces, fail
//! mid-frame, or time out: partial reads, truncation, [`poll_frame`] and the zeroizing
//! reader.

use super::*;
use std::io::Cursor;

/// A `Read` that only ever hands back a handful of bytes per call, however large
/// the caller's buffer is -- simulates a message arriving split across many small
/// reads (e.g. TCP segments), which the readers' internal loops must handle
/// transparently.
struct DribbleReader {
    data: Vec<u8>,
    pos: usize,
    chunk: usize,
}

impl Read for DribbleReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = self.data.len() - self.pos;
        let n = remaining.min(self.chunk).min(buf.len());
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

#[test]
fn survives_partial_reads_split_across_many_small_chunks() {
    let mut buf = Vec::new();
    write_frame(&mut buf, b"first-message").unwrap();
    write_frame(&mut buf, b"second-message-a-bit-longer").unwrap();

    for chunk in [1usize, 2, 3, 7] {
        let mut reader = DribbleReader {
            data: buf.clone(),
            pos: 0,
            chunk,
        };
        assert_eq!(
            read_frame(&mut reader).unwrap(),
            b"first-message",
            "chunk size {chunk}"
        );
        assert_eq!(
            read_frame(&mut reader).unwrap(),
            b"second-message-a-bit-longer",
            "chunk size {chunk}"
        );
    }
}

/// A reader that serves `data` and then fails with `error` instead of reporting the end.
struct FailingReader {
    data: Vec<u8>,
    pos: usize,
    error: io::ErrorKind,
}

impl Read for FailingReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.data.len() {
            return Err(io::Error::from(self.error));
        }
        let n = (self.data.len() - self.pos).min(buf.len());
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

fn failing(data: Vec<u8>, error: io::ErrorKind) -> FailingReader {
    FailingReader {
        data,
        pos: 0,
        error,
    }
}

/// A TLS stream that loses its connection without `close_notify` reports
/// `UnexpectedEof` as an error. Inside a frame that is a truncated frame, never the clean
/// close at a frame boundary.
/// `Io(UnexpectedEof)` reaches a caller only at a frame boundary, so taking it as
/// a clean end is correct.
#[test]
fn an_unexpected_eof_error_inside_a_frame_is_a_truncated_frame() {
    for prefix_bytes in 1..LEN_PREFIX_BYTES {
        let mut reader = failing(vec![9; prefix_bytes], io::ErrorKind::UnexpectedEof);
        let err = read_frame(&mut reader).unwrap_err();
        assert!(matches!(err, FramingError::TruncatedFrame), "{err:?}");
    }

    let mut framed = Vec::new();
    write_frame(&mut framed, b"0123456789").unwrap();
    framed.truncate(framed.len() - 4);
    let err = read_frame(&mut failing(framed.clone(), io::ErrorKind::UnexpectedEof)).unwrap_err();
    assert!(matches!(err, FramingError::TruncatedFrame), "{err:?}");
    let err = skip_frame_bounded(
        &mut failing(framed.clone(), io::ErrorKind::UnexpectedEof),
        64,
    )
    .unwrap_err();
    assert!(matches!(err, FramingError::TruncatedFrame), "{err:?}");
    let err = read_frame_continuing(
        &mut failing(framed[1..].to_vec(), io::ErrorKind::UnexpectedEof),
        &framed[..1],
        64,
    )
    .unwrap_err();
    assert!(matches!(err, FramingError::TruncatedFrame), "{err:?}");

    // Before the first byte it is still the clean close.
    let err = read_frame(&mut failing(Vec::new(), io::ErrorKind::UnexpectedEof)).unwrap_err();
    assert!(
        matches!(&err, FramingError::Io(e) if e.kind() == io::ErrorKind::UnexpectedEof),
        "{err:?}"
    );
}

/// A timeout inside a frame stays an I/O error of its own kind.
#[test]
fn a_timeout_inside_a_frame_is_an_io_error_of_that_kind() {
    let mut framed = Vec::new();
    write_frame(&mut framed, b"0123456789").unwrap();
    framed.truncate(framed.len() - 4);
    let err = read_frame(&mut failing(framed, io::ErrorKind::WouldBlock)).unwrap_err();
    assert!(
        matches!(&err, FramingError::Io(e) if e.kind() == io::ErrorKind::WouldBlock),
        "{err:?}"
    );
}

const POLL: Duration = Duration::from_millis(10);
const REST: Duration = Duration::from_secs(5);

/// `poll_frame` tells "nothing arrived" from a frame, with the timeouts it arms.
#[test]
fn poll_frame_reports_nothing_arrived_as_none_and_a_frame_whole() {
    let mut timeouts = Vec::new();
    let mut set = |t: Option<Duration>| {
        timeouts.push(t);
        Ok(())
    };
    let mut quiet = failing(Vec::new(), io::ErrorKind::TimedOut);
    assert!(
        poll_frame(&mut quiet, 64, POLL, REST, &mut set)
            .unwrap()
            .is_none()
    );

    let mut framed = Vec::new();
    write_frame(&mut framed, b"whole frame").unwrap();
    let mut reader = DribbleReader {
        data: framed,
        pos: 0,
        chunk: 3,
    };
    let got = poll_frame(&mut reader, 64, POLL, REST, &mut set).unwrap();
    assert_eq!(got.as_deref(), Some(&b"whole frame"[..]));
    assert_eq!(
        timeouts,
        [Some(POLL), Some(POLL), Some(REST)],
        "the poll timeout first, the remainder timeout once a byte arrived"
    );
}

/// Every error of `poll_frame` means the connection is to be closed.
#[test]
fn poll_frame_treats_a_timeout_inside_a_frame_and_every_close_as_an_error() {
    let ok = |_: Option<Duration>| Ok(());

    // One byte, then a timeout: the frame is half consumed, so this is an error.
    let mut half = failing(vec![5], io::ErrorKind::TimedOut);
    let err = poll_frame(&mut half, 64, POLL, REST, ok).unwrap_err();
    assert!(
        matches!(&err, FramingError::Io(e) if e.kind() == io::ErrorKind::TimedOut),
        "{err:?}"
    );

    // A close before any byte is the clean close.
    let mut closed = Cursor::new(Vec::new());
    let err = poll_frame(&mut closed, 64, POLL, REST, ok).unwrap_err();
    assert!(
        matches!(&err, FramingError::Io(e) if e.kind() == io::ErrorKind::UnexpectedEof),
        "{err:?}"
    );

    // A close after one byte is a truncated frame.
    let mut cut = Cursor::new(vec![5]);
    let err = poll_frame(&mut cut, 64, POLL, REST, ok).unwrap_err();
    assert!(matches!(err, FramingError::TruncatedFrame), "{err:?}");

    // An oversized prefix is refused.
    let mut big = Cursor::new(100u32.to_le_bytes().to_vec());
    let err = poll_frame(&mut big, 64, POLL, REST, ok).unwrap_err();
    assert!(
        matches!(err, FramingError::FrameTooLarge { len: 100, max: 64 }),
        "{err:?}"
    );

    // A failing `set_timeout` is an error, not "nothing arrived".
    let mut any = Cursor::new(Vec::new());
    let err = poll_frame(&mut any, 64, POLL, REST, |_| {
        Err(io::Error::other("no timeout"))
    })
    .unwrap_err();
    assert!(matches!(err, FramingError::Io(_)), "{err:?}");
}

/// A frame past the first share is reserved in one step, and still reads back exactly.
#[test]
fn a_frame_larger_than_the_eighth_share_round_trips_and_truncation_is_caught() {
    let len = INITIAL_PAYLOAD_CAPACITY * 9 + 5;
    let payload: Vec<u8> = (0..len).map(|i| u8::try_from(i % 249).unwrap()).collect();
    let mut buf = Vec::new();
    write_frame(&mut buf, &payload).unwrap();
    assert_eq!(read_frame(&mut Cursor::new(buf.clone())).unwrap(), payload);
    buf.truncate(buf.len() - 1);
    assert!(matches!(
        read_frame(&mut Cursor::new(buf)),
        Err(FramingError::TruncatedFrame)
    ));
}

/// The zeroizing reader keeps the bound and the truncation rule of the plain one.
#[test]
fn read_frame_bounded_zeroizing_reads_the_same_frame_and_keeps_the_bound() {
    let mut buf = Vec::new();
    write_frame(&mut buf, b"a secret frame").unwrap();
    let frame = read_frame_bounded_zeroizing(&mut Cursor::new(buf.clone()), 64).unwrap();
    assert_eq!(frame.as_slice(), b"a secret frame");
    assert!(matches!(
        read_frame_bounded_zeroizing(&mut Cursor::new(buf.clone()), 4),
        Err(FramingError::FrameTooLarge { len: 14, max: 4 })
    ));
    buf.truncate(buf.len() - 1);
    assert!(matches!(
        read_frame_bounded_zeroizing(&mut Cursor::new(buf), 64),
        Err(FramingError::TruncatedFrame)
    ));
}

/// Prefix and a small payload go out in one write.
#[test]
fn write_frame_sends_prefix_and_small_payload_in_one_write() {
    struct CountingWriter {
        writes: usize,
        bytes: Vec<u8>,
    }
    impl Write for CountingWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.writes += 1;
            self.bytes.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut writer = CountingWriter {
        writes: 0,
        bytes: Vec::new(),
    };
    write_frame(&mut writer, b"small").unwrap();
    assert_eq!(writer.writes, 1);
    let mut expected = Vec::new();
    expected.extend_from_slice(&5u32.to_le_bytes());
    expected.extend_from_slice(b"small");
    assert_eq!(writer.bytes, expected);
}

/// the one timeout predicate, as a table over the io error kinds. It runs without the
/// worker feature; the worker's poll loops call this same function.
#[test]
fn is_read_timeout_accepts_exactly_the_three_timeout_kinds() {
    let table = [
        (io::ErrorKind::TimedOut, true),
        (io::ErrorKind::WouldBlock, true),
        (io::ErrorKind::WriteZero, true),
        (io::ErrorKind::Interrupted, false),
        (io::ErrorKind::UnexpectedEof, false),
        (io::ErrorKind::ConnectionReset, false),
        (io::ErrorKind::BrokenPipe, false),
        (io::ErrorKind::InvalidData, false),
        (io::ErrorKind::Other, false),
    ];
    for (kind, expected) in table {
        assert_eq!(
            is_read_timeout(&io::Error::new(kind, "scripted")),
            expected,
            "{kind:?}"
        );
    }
}

#[test]
fn one_byte_reads_still_round_trip_a_frame() {
    let mut buf = Vec::new();
    write_frame(&mut buf, b"exactly-one-byte-at-a-time").unwrap();
    let mut reader = DribbleReader {
        data: buf,
        pos: 0,
        chunk: 1,
    };
    assert_eq!(
        read_frame(&mut reader).unwrap(),
        b"exactly-one-byte-at-a-time"
    );
}
