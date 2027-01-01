//! Per-socket plumbing shared by every listener (viewer, worker, enrollment) and by `join`'s
//! outbound connections.
//!
//! TCP tuning, the pre-protocol handshake deadline, the read-only library database opener, and the
//! payload-encoding preference.

use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::{Duration, Instant},
};

use pleochroma_vault::db::sqlite::{Database, LibraryTooNew};

use crate::{
    blocks::clock::{Clock, SystemClock},
    cli::ServeArgs,
};

/// A TOTAL deadline across however many logical reads a caller performs through this wrapper.
///
/// The per-read idle timeout of [`apply_handshake_timeout`] resets on every read, so it never fires
/// against a peer that keeps a connection alive by trickling data (see [`HANDSHAKE_TIMEOUT`]). The
/// deadline is checked before each underlying `read`, so such a peer is cut off once the whole
/// budget has elapsed.
///
/// Generic over any `Read`/`Write`, so it also works on in-memory streams. It is for streams
/// whose `read` is one socket read (plain TCP, in-memory): a TLS stream loops over socket reads
/// inside one `read`, so its deadline lives under it, in
/// [`super::pre_hello_socket::PreHelloSocket`]. A single underlying read that blocks past the
/// deadline is still bounded only by the timeout `inner` carries.
pub struct DeadlineIo<'a, S> {
    inner: &'a mut S,
    deadline: Instant,
    clock: &'a dyn Clock,
}

impl<'a, S> DeadlineIo<'a, S> {
    pub(crate) const fn new(inner: &'a mut S, deadline: Instant) -> Self {
        Self {
            inner,
            deadline,
            clock: &SystemClock,
        }
    }

    /// [`Self::new`] with the deadline read against `clock` (a test moves it by hand).
    pub(crate) const fn with_clock(
        inner: &'a mut S,
        deadline: Instant,
        clock: &'a dyn Clock,
    ) -> Self {
        Self {
            inner,
            deadline,
            clock,
        }
    }

    /// `Err(TimedOut)` once `deadline` has passed, without touching `inner` at all.
    fn check_deadline(&self) -> std::io::Result<()> {
        if self.clock.now() >= self.deadline {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "pre-HELLO handshake deadline exceeded",
            ));
        }
        Ok(())
    }
}

impl<S: Read> Read for DeadlineIo<'_, S> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.check_deadline()?;
        self.inner.read(buf)
    }
}

impl<S: Write> Write for DeadlineIo<'_, S> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Opens the design-library database this `serve` instance serves: `--db` if given,
/// else the default `facet_diagrams.sqlite` relative to the process's working directory.
///
/// Always opened READ-ONLY -- this phase never writes to the catalogue, so the open
/// returns a clear error if the database doesn't already exist rather than silently creating
/// an empty one. At start-up that error does not stop `serve`: it is logged and the
/// coordinator runs without a library (`library_available` in `serve`).
///
/// Called once at start-up to validate the path, and then by each connection's
/// [`super::library::LibraryHandle`] on its first library request (see
/// [`resolve_library_db_path`]), not opened once and shared: `rusqlite::Connection` is
/// `Send` but not `Sync`, and SQLite's concurrency model is many independent reader
/// connections.
///
/// # Errors
///
/// A human-readable message if the database can't be opened read-only (missing file,
/// permissions, not a valid SQLite database).
pub(super) fn open_library_database(path: &std::path::Path) -> Result<Database, String> {
    let path_str = path
        .to_str()
        .ok_or_else(|| format!("--db {}: path is not valid Unicode", path.display()))?;
    let db = Database::open_read_only(path_str).map_err(|e| {
        // A library written by a newer build is not served: its message names the cause and
        // what to do (update this program).
        if let Some(too_new) = e.downcast_ref::<LibraryTooNew>() {
            return format!(
                "the design library at {} cannot be served: {too_new}",
                path.display()
            );
        }
        format!(
            "failed to open the design-library database read-only at {}: {e:#}",
            path.display()
        )
    })?;
    // `open_read_only` runs no migration: a library of an older schema is refused here, at start
    // and at every open, with the reason, instead of failing each request that needs a newer
    // column with a generic error.
    db.check_serving_schema().map_err(|e| {
        format!(
            "the design library at {} cannot be served: {e:#}",
            path.display()
        )
    })?;
    Ok(db)
}

/// Resolves `--db` (or the default `facet_diagrams.sqlite`) to the path every
/// connection opens its own [`open_library_database`] handle from, when it first serves
/// a library request.
///
/// [`super::start`] hands out a path, not an open [`Database`]: `rusqlite::Connection` is not
/// `Sync`, so it cannot be shared between connections. [`super::start`] still opens and drops
/// one at startup, to log a bad `--db` and start without a library.
///
/// With `Library::None` (`--no-library`, "rendering only") no library file is meant: the returned path is a
/// name that is never opened, inside the data folder, so the jobs and the asset cache sit there
/// and not next to a `facet_diagrams.sqlite` of the working directory.
#[must_use]
pub(super) fn resolve_library_db_path(args: &ServeArgs) -> std::path::PathBuf {
    match &args.library {
        crate::cli::Library::None => no_library_anchor(args),
        crate::cli::Library::Db(path) => path.clone(),
        crate::cli::Library::Default => {
            std::path::PathBuf::from(pleochroma_vault::db::sqlite::DEFAULT_DB_FILE)
        }
    }
}

/// The anchor of the jobs and the asset cache when there is no library: a file name in the data
/// folder (the folder of the loaded settings, else the one above `--ca`'s folder, else the
/// working directory). Nothing is ever created or opened at this path.
fn no_library_anchor(args: &ServeArgs) -> std::path::PathBuf {
    let folder = crate::settings::data_dir()
        .or_else(|| {
            args.ca
                .as_deref()
                .map(crate::pki::role::pki_dir_of)
                .and_then(|pki| pki.parent().map(std::path::Path::to_path_buf))
                .filter(|dir| !dir.as_os_str().is_empty())
        })
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    folder.join("no-library.sqlite")
}

/// The queue of connections the OS holds for a listener that is not accepting fast enough.
const LISTEN_BACKLOG: i32 = 1024;

/// Binds the listener of one of the coordinator's four ports (viewer, worker, both enrollment
/// ports).
///
/// An IPv6 address is bound dual stack (`IPV6_V6ONLY` off), so `--bind [::]:PORT` serves IPv6
/// and IPv4 clients on one socket; an IPv4 client then appears with an IPv4-mapped address, which
/// the per-source cap and the loopback checks read as the IPv4 address. An IPv4 address binds as
/// it always did.
///
/// # Errors
///
/// The error of creating, configuring, binding or listening on the socket.
pub fn bind_listener(addr: SocketAddr) -> std::io::Result<std::net::TcpListener> {
    if addr.is_ipv4() {
        return std::net::TcpListener::bind(addr);
    }
    let socket = socket2::Socket::new(
        socket2::Domain::IPV6,
        socket2::Type::STREAM,
        Some(socket2::Protocol::TCP),
    )?;
    socket.set_only_v6(false)?;
    // As the standard library does on Unix: a restart can bind the port while old connections
    // linger in TIME_WAIT. (On Windows the option would allow a second listener on the port.)
    #[cfg(unix)]
    socket.set_reuse_address(true)?;
    socket.bind(&addr.into())?;
    socket.listen(LISTEN_BACKLOG)?;
    Ok(socket.into())
}

/// How long an accepted connection may sit idle before the OS probes it with a TCP
/// keepalive packet. Catches a peer that vanished without a clean FIN/RST; not meant to
/// second-guess a busy connection.
const TCP_KEEPALIVE_IDLE: Duration = Duration::from_secs(30);

/// How often a keepalive probe repeats once idle. The probe count is the OS default (9 on
/// Linux, 10 on Windows), so a vanished peer is detected after `TCP_KEEPALIVE_IDLE` plus that
/// many intervals: about two minutes, not seconds.
const TCP_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(10);

/// Best-effort tuning for one just-accepted `stream`.
///
/// Disables Nagle's algorithm (`TCP_NODELAY`, since this protocol writes many small
/// latency-sensitive messages) and enables TCP keepalive so a peer that vanishes without a clean
/// FIN/RST is eventually detected instead of leaking the connection's thread forever. Never aborts
/// the accept loop on failure; logged at `debug` since failure is expected to be harmless on
/// deployed platforms.
pub fn tune_accepted_socket(stream: &TcpStream, peer: Option<SocketAddr>) {
    if let Err(e) = stream.set_nodelay(true) {
        tracing::debug!("connection {peer:?}: failed to set TCP_NODELAY: {e}");
    }

    let sock_ref = socket2::SockRef::from(stream);
    let keepalive = socket2::TcpKeepalive::new()
        .with_time(TCP_KEEPALIVE_IDLE)
        .with_interval(TCP_KEEPALIVE_INTERVAL);
    if let Err(e) = sock_ref.set_tcp_keepalive(&keepalive) {
        tracing::debug!("connection {peer:?}: failed to set TCP keepalive: {e}");
    }
}

/// The time budget for each phase of a just-accepted connection's pre-protocol handshake.
///
/// The phases are the TLS handshake (see [`super::tls::accept_tls`]) and then the first `HELLO`
/// frame (under `--insecure-no-tls`, the `HELLO` alone). A connection that exceeds it is dropped.
/// This bounds a slowloris client that connects and never speaks, and one that trickles bytes
/// forever so that no single read goes idle.
///
/// Two mechanisms enforce it:
/// - [`apply_handshake_timeout`] sets a per-read idle timeout on the raw `TcpStream` at
///   accept time. It catches a peer that goes silent, not one that keeps sending slowly.
/// - Over TLS, [`accept_tls`](super::tls::accept_tls) puts the socket in a
///   [`super::pre_hello_socket::PreHelloSocket`] whose ONE deadline of `HANDSHAKE_TIMEOUT`
///   covers the TLS handshake and the `HELLO` together and is re-armed on the socket before
///   every read, so it also cuts off a peer that trickles bytes inside one TLS record. Without
///   TLS, [`super::handshake::read_and_check_hello`] wraps its reads in [`DeadlineIo`].
///
/// Cleared once `HELLO` arrives, so it never bounds the connection loop that follows, which
/// has its own timeouts (see `stream_emit::TimeoutCache`).
///
/// `pub(crate)` so `crate::enroll` applies the same bound to its TLS-then-one-message
/// exchange. That listener has no mutual-TLS authentication step, so it needs a deadline at
/// least as much.
///
/// The value is [`super::ConnectionTimeouts::handshake`] of the listener; this constant is its
/// default.
///
/// Re-exported here only for [`apply_handshake_timeout`], which a `worker` build has.
#[cfg(feature = "worker")]
pub use super::timeouts::HANDSHAKE_TIMEOUT;

/// Applies the default [`HANDSHAKE_TIMEOUT`] to `stream`'s read and write timeouts (the listeners
/// that keep the constant: the worker port and `join`).
///
/// Best-effort, like [`tune_accepted_socket`]: a failure is logged at `debug` and never aborts the
/// accept loop. Worst case, this one connection stays unbounded.
#[cfg(feature = "worker")]
pub fn apply_handshake_timeout(stream: &TcpStream, peer: Option<SocketAddr>) {
    apply_handshake_timeout_within(stream, peer, HANDSHAKE_TIMEOUT);
}

/// [`apply_handshake_timeout`] with the budget as a parameter: the viewer listener passes its
/// connection timeouts' `handshake`.
pub fn apply_handshake_timeout_within(
    stream: &TcpStream,
    peer: Option<SocketAddr>,
    budget: Duration,
) {
    if let Err(e) = stream.set_read_timeout(Some(budget)) {
        tracing::debug!("connection {peer:?}: failed to set handshake read timeout: {e}");
    }
    if let Err(e) = stream.set_write_timeout(Some(budget)) {
        tracing::debug!("connection {peer:?}: failed to set handshake write timeout: {e}");
    }
}

/// The preference list `choice` gives a connection from `peer`: the pinned encoding alone, or
/// [`payload_preference_for`] under `auto`.
///
/// It decides what `WELCOME` announces; each frame's own header names what it actually carries.
#[cfg(feature = "worker")]
#[must_use]
pub fn payload_preference_for_choice(
    choice: pleochroma_net::messages::adaptive::PayloadChoice,
    peer: Option<SocketAddr>,
) -> Vec<pleochroma_net::messages::PayloadEncoding> {
    match choice {
        pleochroma_net::messages::adaptive::PayloadChoice::Fixed(encoding) => vec![encoding],
        pleochroma_net::messages::adaptive::PayloadChoice::Auto => {
            payload_preference_for(peer).to_vec()
        }
    }
}

/// The payload-encoding preference this server uses for a connection from `peer`.
///
/// It is raw only for a loopback peer (memory bandwidth beats every codec), else zstd level 1,
/// then LZ4, then raw (coordinator guide section 11). The connection handler negotiates this list
/// against the peer's `HELLO.accept_encodings`.
#[cfg(feature = "worker")]
#[must_use]
pub fn payload_preference_for(
    peer: Option<SocketAddr>,
) -> &'static [pleochroma_net::messages::PayloadEncoding] {
    if peer.is_some_and(|p| p.ip().to_canonical().is_loopback()) {
        &pleochroma_net::messages::LOOPBACK_SERVER_PREFERENCE
    } else {
        &pleochroma_net::messages::DEFAULT_SERVER_PREFERENCE
    }
}

#[cfg(test)]
mod tests {
    use super::DeadlineIo;
    use crate::blocks::clock::Clock;
    use std::{
        cell::Cell,
        io::Read,
        time::{Duration, Instant},
    };

    /// A clock that stands still until a test moves it (this module builds without the
    /// `worker` feature, which `test_support::clock` needs).
    struct ManualClock(Cell<Instant>);

    impl ManualClock {
        fn new() -> Self {
            Self(Cell::new(Instant::now()))
        }

        fn advance(&self, by: Duration) {
            self.0.set(self.0.get() + by);
        }
    }

    impl Clock for ManualClock {
        fn now(&self) -> Instant {
            self.0.get()
        }
    }

    /// An IPv6 listener is dual stack: `IPV6_V6ONLY` is off and both an IPv4 and an
    /// IPv6 client reach it, the IPv4 one as an IPv4-mapped address. The test needs a computer
    /// with IPv6 loopback and fails, naming that, on one without it: a skip would leave the
    /// dual-stack claim untested without anyone noticing.
    #[test]
    fn an_ipv6_listener_is_dual_stack_and_an_ipv4_listener_stays_ipv4() {
        let any_v6: std::net::SocketAddr = "[::]:0".parse().expect("an address");
        let listener = super::bind_listener(any_v6)
            .expect("this test needs a computer that can bind an IPv6 listener");
        let socket = socket2::SockRef::from(&listener);
        assert!(
            !socket.only_v6().expect("IPV6_V6ONLY is readable"),
            "not dual stack"
        );
        let port = listener.local_addr().expect("addr").port();
        let v4 = std::net::TcpStream::connect(("127.0.0.1", port)).expect("an IPv4 client");
        let (_, seen) = listener.accept().expect("the IPv4 client is accepted");
        assert!(seen.ip().to_canonical().is_ipv4(), "{seen}");
        drop(v4);
        let v6 = std::net::TcpStream::connect(("::1", port))
            .expect("this test needs an IPv6 loopback address");
        let (_, seen) = listener.accept().expect("the IPv6 client is accepted");
        assert!(seen.ip().is_ipv6(), "{seen}");
        drop(v6);
        let plain =
            super::bind_listener("127.0.0.1:0".parse().expect("an address")).expect("an IPv4 bind");
        assert!(plain.local_addr().expect("addr").is_ipv4());
    }

    /// A tuned socket has keepalive on, and (on Linux, where the probe settings can
    /// be read back) the idle time and interval the documentation of the constants states.
    #[test]
    fn a_tuned_socket_has_keepalive_with_the_documented_idle_time_and_interval() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let client =
            std::net::TcpStream::connect(listener.local_addr().expect("addr")).expect("connect");
        let (accepted, _) = listener.accept().expect("accept");
        super::tune_accepted_socket(&accepted, client.local_addr().ok());
        let sock = socket2::SockRef::from(&accepted);
        assert!(sock.keepalive().expect("SO_KEEPALIVE is readable"));
        assert!(accepted.nodelay().expect("TCP_NODELAY is readable"));
        #[cfg(target_os = "linux")]
        {
            assert_eq!(
                sock.tcp_keepalive_time().expect("idle time"),
                super::TCP_KEEPALIVE_IDLE
            );
            assert_eq!(
                sock.tcp_keepalive_interval().expect("interval"),
                super::TCP_KEEPALIVE_INTERVAL
            );
        }
    }

    /// The doc sentences about the library open and the keepalive time state what the
    /// code does (the open error is only logged; detection takes about two minutes).
    #[test]
    fn the_socket_docs_no_longer_promise_a_fast_failure_or_a_detection_in_seconds() {
        // The needles are built from parts so this test does not match its own text.
        let source = include_str!("socket.rs");
        for needle in [
            ["fails", " fast"],
            ["fail", " fast"],
            ["within a few", " seconds"],
        ] {
            let needle = needle.concat();
            assert!(!source.contains(&needle), "a stale sentence: {needle}");
        }
        assert!(
            source.contains(&["about two", " minutes"].concat()),
            "the keepalive doc names the real time"
        );
    }

    /// The doc of the handshake budget states the bound the code keeps: one deadline for the
    /// TLS handshake and the `HELLO` together, not one per phase (the trickled-record test in
    /// `serve::tests::pre_hello` pins the behaviour).
    #[test]
    fn the_handshake_budget_doc_names_one_deadline_for_tls_and_hello() {
        let source = include_str!("socket.rs").replace('\r', "");
        let sentence = concat!(
            "whose ONE deadline of `HANDSHAKE_TIMEOUT`\n///   covers the TLS handshake and ",
            "the `HELLO` together"
        );
        assert!(
            source.contains(sentence),
            "the doc names one shared deadline"
        );
        assert!(!source.contains(concat!("about twice", " this constant")));
    }

    /// A `Read` that hands back exactly one byte per call and moves the hand-driven clock
    /// `gap` forward each time -- a peer that keeps a connection alive by trickling data,
    /// always well inside any single idle read timeout, forever. Nothing waits.
    struct Trickle<'a> {
        clock: &'a ManualClock,
        gap: Duration,
        reads: usize,
    }

    impl Read for Trickle<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.clock.advance(self.gap);
            self.reads += 1;
            buf[0] = 0;
            Ok(1)
        }
    }

    /// A peer sending one byte every 100 ms is still cut off once a 300 ms total budget
    /// elapses: `DeadlineIo` checks the deadline before every read, so the fourth read is
    /// refused, without any single read going idle.
    #[test]
    fn deadline_io_drops_a_trickling_peer_once_the_total_budget_elapses() {
        let clock = ManualClock::new();
        let mut trickle = Trickle {
            clock: &clock,
            gap: Duration::from_millis(100),
            reads: 0,
        };
        let deadline = clock.now() + Duration::from_millis(300);
        let mut guarded = DeadlineIo::with_clock(&mut trickle, deadline, &clock);

        let mut buf = [0u8; 16];
        let err = guarded.read_exact(&mut buf).expect_err(
            "a 16-byte read at one byte/100ms must never complete inside a 300ms budget",
        );

        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut, "{err}");
        assert_eq!(
            trickle.reads, 3,
            "the read that starts at the deadline is refused"
        );
    }

    /// The complement: a deadline that has already passed refuses the very first read,
    /// with no attempt to read anything at all.
    #[test]
    fn deadline_io_refuses_immediately_once_the_deadline_has_already_passed() {
        let clock = ManualClock::new();
        let mut trickle = Trickle {
            clock: &clock,
            gap: Duration::from_millis(100),
            reads: 0,
        };
        let deadline = clock.now();
        let mut guarded = DeadlineIo::with_clock(&mut trickle, deadline, &clock);

        let mut buf = [0u8; 1];
        let err = guarded.read_exact(&mut buf).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut, "{err}");
        assert_eq!(trickle.reads, 0, "the inner reader must never be called");
    }
}
