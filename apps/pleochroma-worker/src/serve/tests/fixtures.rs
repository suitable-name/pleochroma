//! Shared test fixtures for `serve`'s tests: scenes, the throwaway database builder, the
//! `Read + Write` test doubles (`DuplexHalf`/`BackpressureDuplex`), and the
//! `StreamConfig`/`StreamEvent` helpers every topic file in this folder uses.

use crate::{
    serve::library::LibraryHandle,
    stream_emit::TimeoutRead,
    test_support::{TempDir, server::empty_library},
};
use pleochroma_net::messages::StreamEvent;
use std::{
    io::{Cursor, Read, Write},
    ops::Deref,
    path::PathBuf,
};

/// A [`LibraryHandle`] over a throwaway database whose folder goes away with it: the handle is
/// closed first, then the folder is removed.
pub(super) struct TestLibrary {
    library: LibraryHandle,
    _dir: TempDir,
}

impl Deref for TestLibrary {
    type Target = LibraryHandle;

    fn deref(&self) -> &LibraryHandle {
        &self.library
    }
}

/// A [`TestLibrary`] around a fresh, empty database, just to satisfy `handle_connection`'s
/// signature -- none of these tests but `lazy_library`'s exercise the library protocol itself.
pub(super) fn test_db() -> TestLibrary {
    let dir = TempDir::new("serve-db");
    let path = empty_library(&dir, "library.sqlite");
    let text = path.to_str().expect("a temp path is UTF-8");
    let library = LibraryHandle::open(
        pleochroma_vault::db::sqlite::Database::new(Some(text)).expect("a fresh library opens"),
    );
    TestLibrary { library, _dir: dir }
}

/// A fresh, empty library database file in a folder of its own: the guard (which removes the
/// folder, hold it for the whole test) and the path. No handle is open, so a connection or a
/// `serve` can open the file itself.
pub(super) fn fresh_library_file() -> (TempDir, PathBuf) {
    let dir = TempDir::new("serve-db");
    let path = empty_library(&dir, "library.sqlite");
    (dir, path)
}

/// The shared client socket of the socket tests (fails instead of hanging).
pub(super) use crate::test_support::connect_client;

/// The shared test scenes: the 4x4 [`tiny_scene`] and the 24x24 [`heavier_scene`].
pub use crate::test_support::{heavier_scene, tiny_scene};

/// [`tiny_scene`] with dispersion removed: a Cauchy model with `b = c = 0` at
/// diamond's `n_d` (2.417), so every spectral channel refracts along the same
/// direction and no chromatic-termination decision can sit on the threshold of its
/// direction match (`directions_match`) -- see
/// `super::render_roundtrip::hybrid_gpu_and_cpu_split_sums_to_the_same_result_as_tracing_the_range_directly`.
pub(super) fn tiny_scene_without_dispersion() -> pleochroma_net::SceneState {
    let mut scene = tiny_scene();
    scene.material.dispersion = pleochroma::optics::dispersion::DispersionModel::Cauchy {
        a: 2.417,
        b: 0.0,
        c: 0.0,
    };
    scene
}

/// A `Read + Write` over two independent in-memory buffers, standing in for one end
/// of a duplex connection: writes go to `out`, reads come from `in_`. Lets
/// `handle_connection` be driven with hand-assembled request bytes, no networking.
///
/// `TimeoutRead`-aware, to exercise `stream_emit::poll_for_client_message`'s polling
/// loop: with no timeout set (the default), exhausting `in_` reports `Ok(0)` (EOF).
/// With a timeout set (as `run_stream`'s emitter does while streaming), exhausting
/// `in_` reports `WouldBlock` instead -- "nothing new yet", letting a test simulate
/// "connection still open, no `CANCEL` sent" by simply not writing one.
///
/// `closed` marks a peer that hung up: its end of the input then reports `Ok(0)` (EOF) even
/// while a timeout is set, which a bare `timeout_active` cannot tell from "nothing pending yet".
pub(super) struct DuplexHalf {
    in_: Cursor<Vec<u8>>,
    pub(super) out: Vec<u8>,
    /// Whether the last `set_read_timeout` call set a timeout (and not `None`).
    pub(super) timeout_active: bool,
    /// The peer has hung up.
    pub(super) closed: bool,
    /// Every value `set_write_timeout` was called with, in order, so a test can see which bound
    /// the connection holds at each point of its life.
    pub(super) write_timeouts: Vec<Option<std::time::Duration>>,
}

impl DuplexHalf {
    pub(super) const fn new(input: Vec<u8>) -> Self {
        Self {
            in_: Cursor::new(input),
            out: Vec::new(),
            timeout_active: false,
            closed: false,
            write_timeouts: Vec::new(),
        }
    }

    /// A peer that has already hung up: nothing to read, ever.
    pub(super) const fn hung_up() -> Self {
        let mut half = Self::new(Vec::new());
        half.closed = true;
        half
    }
}

impl Read for DuplexHalf {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.in_.read(buf)?;
        if n == 0 && self.timeout_active && !self.closed {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "DuplexHalf: no more scripted input (yet)",
            ));
        }
        Ok(n)
    }
}

impl Write for DuplexHalf {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.out.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for DuplexHalf {
    fn set_read_timeout(&mut self, duration: Option<std::time::Duration>) -> std::io::Result<()> {
        self.timeout_active = duration.is_some();
        Ok(())
    }
}

/// Records the call: `DuplexHalf::write` goes to an unbounded `Vec` and can never actually
/// block. See [`BackpressureDuplex`] below for a double that genuinely models a peer
/// who stops draining.
impl crate::stream_emit::TimeoutWrite for DuplexHalf {
    fn set_write_timeout(&mut self, duration: Option<std::time::Duration>) -> std::io::Result<()> {
        self.write_timeouts.push(duration);
        Ok(())
    }
}

/// A `Read + Write` double modeling a peer that stops draining: `write()` succeeds
/// while `out` stays within `capacity`, then returns [`std::io::ErrorKind::TimedOut`]
/// as if a write-timeout deadline had already elapsed, so a test doesn't need a real
/// multi-second sleep. Only enforced while a write timeout is set
/// (`write_timeout_active`): the `WELCOME` handshake write always succeeds regardless
/// of `capacity`, like a real unbounded-by-default socket.
///
/// [`DuplexHalf`]'s unbounded-`Vec` `Write` side can never model this backpressure, so
/// it can't reproduce the emitter blocking inside an unbounded `write()` against
/// real sockets. `BackpressureDuplex` closes that gap deterministically.
pub(super) struct BackpressureDuplex {
    in_: Cursor<Vec<u8>>,
    pub(super) out: Vec<u8>,
    capacity: usize,
    read_timeout_active: bool,
    write_timeout_active: bool,
    /// The `io::ErrorKind` a write past `capacity` reports once `write_timeout_active`.
    /// Defaults to `TimedOut` (a raw socket's kind) via [`Self::new`]; see
    /// [`Self::new_with_kind`] to simulate rustls' `WriteZero` instead (see
    /// `pleochroma_net::framing::is_read_timeout`).
    timeout_kind: std::io::ErrorKind,
}

impl BackpressureDuplex {
    pub(super) const fn new(input: Vec<u8>, capacity: usize) -> Self {
        Self::new_with_kind(input, capacity, std::io::ErrorKind::TimedOut)
    }

    /// Like [`Self::new`], but a write past `capacity` reports `kind` instead of always
    /// `TimedOut` -- lets a test simulate rustls' `WriteZero`-on-timeout behavior too.
    pub(super) const fn new_with_kind(
        input: Vec<u8>,
        capacity: usize,
        kind: std::io::ErrorKind,
    ) -> Self {
        Self {
            in_: Cursor::new(input),
            out: Vec::new(),
            capacity,
            read_timeout_active: false,
            write_timeout_active: false,
            timeout_kind: kind,
        }
    }
}

impl Read for BackpressureDuplex {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.in_.read(buf)?;
        if n == 0 && self.read_timeout_active {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "BackpressureDuplex: no more scripted input (yet)",
            ));
        }
        Ok(n)
    }
}

impl Write for BackpressureDuplex {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.write_timeout_active && self.out.len() + buf.len() > self.capacity {
            return Err(std::io::Error::new(
                self.timeout_kind,
                "BackpressureDuplex: peer isn't draining -- write timed out",
            ));
        }
        self.out.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for BackpressureDuplex {
    fn set_read_timeout(&mut self, duration: Option<std::time::Duration>) -> std::io::Result<()> {
        self.read_timeout_active = duration.is_some();
        Ok(())
    }
}

impl crate::stream_emit::TimeoutWrite for BackpressureDuplex {
    fn set_write_timeout(&mut self, duration: Option<std::time::Duration>) -> std::io::Result<()> {
        self.write_timeout_active = duration.is_some();
        Ok(())
    }
}

pub(super) const fn live_progressive(cadence_ms: u32) -> pleochroma_net::messages::StreamConfig {
    pleochroma_net::messages::StreamConfig {
        transfer_mode: pleochroma_net::messages::TransferMode::LiveProgressive,
        cadence_ms,
        preview: None,
    }
}

pub const fn final_only(cadence_ms: u32) -> pleochroma_net::messages::StreamConfig {
    pleochroma_net::messages::StreamConfig {
        transfer_mode: pleochroma_net::messages::TransferMode::FinalOnly,
        cadence_ms,
        preview: None,
    }
}

/// Reads [`pleochroma_net::messages::StreamEvent`]s from `reader` (pairing each with
/// its raw payload, for `Frame`/`Preview`) until -- and including -- a `Done` or
/// `Error`, the two terminal variants for one `RENDER` reply.
pub(super) fn read_stream_until_done<R: Read>(
    reader: &mut R,
) -> Vec<(pleochroma_net::messages::StreamEvent, Option<Vec<u8>>)> {
    let mut events = Vec::new();
    loop {
        let (event, payload) = pleochroma_net::messages::read_stream_event(reader).unwrap();
        let terminal = matches!(
            event,
            pleochroma_net::messages::StreamEvent::Done(_)
                | pleochroma_net::messages::StreamEvent::Error(_)
        );
        events.push((event, payload));
        if terminal {
            break;
        }
    }
    events
}

/// The `request_id` carried by one `StreamEvent` -- every variant but `Error`
/// carries one; see `pleochroma_net::messages`' docs on why that's what makes a stale
/// reply mechanically identifiable.
pub(super) fn event_request_id(event: &StreamEvent) -> u32 {
    event
        .request_id()
        .unwrap_or_else(|| panic!("unexpected request-less StreamEvent: {event:?}"))
}
