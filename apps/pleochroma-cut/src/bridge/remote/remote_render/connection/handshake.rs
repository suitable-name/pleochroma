//! Opening the TCP socket, the mutual-TLS handshake and `HELLO`/`WELCOME` exchange,
//! and the settings UI's standalone "Test connection" operation built on top of it.

use super::super::types::{RemoteError, RemoteStream, host_from_address};
use crate::{
    bridge::remote::{rediscover, route},
    gui::{background::run_parts, thread_start::start_thread},
    settings::WorkerSettings,
};
use pleochroma_net::{
    client::ClientError,
    deadline::{DeadlineIo, real_clock},
    framing::FramingError,
    messages::NetError,
};
use socket2::{SockRef, TcpKeepalive};
use std::{
    collections::{HashMap, HashSet},
    io,
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        mpsc::{self, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

/// Connects to a resolved socket address within [`super::CONNECT_TIMEOUT`] and tunes the
/// socket for a long-lived, latency-sensitive connection.
///
/// A new connection costs about two round trips (TCP connect, then TLS handshake), which is
/// why [`super::persistent::spawn_remote_connection`] keeps one open across a live session.
///
/// - `TCP_NODELAY`: protocol messages are sent one at a time and must not wait in Nagle's
///   buffer for more data.
/// - OS-level TCP keepalive ([`super::KEEPALIVE_TIME`]/[`super::KEEPALIVE_INTERVAL`], set
///   through `socket2`, since `std` has no keepalive tuning) lets the kernel notice a dead
///   peer while nothing here is reading or writing.
///
/// # Errors
///
/// Any I/O error connecting within [`super::CONNECT_TIMEOUT`] or configuring the socket.
fn open_tcp(addr: SocketAddr) -> std::io::Result<TcpStream> {
    let tcp = TcpStream::connect_timeout(&addr, super::CONNECT_TIMEOUT)?;
    tcp.set_nodelay(true)?;
    let keepalive = TcpKeepalive::new()
        .with_time(super::KEEPALIVE_TIME)
        .with_interval(super::KEEPALIVE_INTERVAL);
    SockRef::from(&tcp).set_tcp_keepalive(&keepalive)?;
    Ok(tcp)
}

/// Connects to `worker.address` over mutual TLS and performs the `HELLO`/`WELCOME` handshake.
///
/// Certificates come from `worker.cert_dir`, and the client-side check of
/// [`pleochroma_net::handshake::verify_compatible`] runs. The one-shot and persistent
/// lifecycles, [`test_connection`] and the design-library client all connect through here.
///
/// The name lookup is bounded by [`super::LOOKUP_TIMEOUT`], each TCP connect by
/// [`super::CONNECT_TIMEOUT`], and the TLS handshake and `HELLO`/`WELCOME` together by one
/// [`super::HANDSHAKE_TIMEOUT`].
///
/// The stream keeps [`super::WRITE_TIMEOUT`] for its whole life. After the handshake it has
/// no read timeout; each reader sets its own poll timeout (see `super::link`).
///
/// # Write timeouts show as `WriteZero`
///
/// A write that hits [`super::WRITE_TIMEOUT`] reaches the caller as `ErrorKind::WriteZero`,
/// because rustls maps it so. Every write site treats any error as fatal, so the kind does
/// not matter here.
///
/// # Errors
///
/// See [`RemoteError`]'s variants.
pub fn connect_and_handshake(
    worker: &WorkerSettings,
) -> Result<(RemoteStream, pleochroma_net::messages::Welcome), RemoteError> {
    connect_while(worker, || true)
}

pub(super) fn connect_while(
    worker: &WorkerSettings,
    keep_trying: impl Fn() -> bool,
) -> Result<(RemoteStream, pleochroma_net::messages::Welcome), RemoteError> {
    connect_interruptible(worker, keep_trying, &|_| {})
}

/// [`connect_and_handshake`] for a caller that must be able to stop it: `keep_trying` is
/// asked at least ten times a second while the lookup, the connect or the handshake waits, and
/// `on_socket` gets each TCP socket as soon as it is connected, before its TLS and application
/// handshake, so the caller can also shut it down from another thread. The lookup, the
/// connect and the handshake have the limits of [`connect_and_handshake`].
///
/// # Errors
///
/// See [`RemoteError`]'s variants; a stopped dial is `ErrorKind::Interrupted`.
pub fn connect_interruptible(
    worker: &WorkerSettings,
    keep_trying: impl Fn() -> bool,
    on_socket: &dyn Fn(&TcpStream),
) -> Result<(RemoteStream, pleochroma_net::messages::Welcome), RemoteError> {
    let saved = route::lookup_for(&worker.cert_dir, &worker.address);
    let fixed_name = saved.as_ref().is_some_and(|route| route.fixed_name);
    let config = cached_client_config(worker, fixed_name)?;
    let order = route::dial_order(&worker.address, saved.as_ref());
    let connected = connect_candidates(&order, &config, &keep_trying, on_socket);
    if should_search(&connected, keep_trying(), fixed_name) {
        rediscover::notify_unreachable(&worker.cert_dir);
    }
    connected
}

/// Whether the dial that ended with `result` starts the search for a coordinator that moved:
/// it failed, it is still wanted, the coordinator has a fixed certificate name, and nobody
/// answered as that coordinator.
fn should_search<T>(result: &Result<T, RemoteError>, wanted: bool, fixed_name: bool) -> bool {
    wanted
        && fixed_name
        && result
            .as_ref()
            .is_err_and(|error| !coordinator_answered(error))
}

/// Whether the TLS error inside `error`, if any, came from the paired coordinator: an alert
/// it sent, or a fault of its certificate other than an unknown authority.
fn tls_answered(error: &io::Error) -> bool {
    // `rustls` puts its error inside the `io::Error`; the kind alone does not tell.
    match error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
    {
        None
        | Some(rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer)) => false,
        Some(_) => true,
    }
}

/// Whether the paired coordinator itself answered the dial that ended with `error`: it refused,
/// or its certificate did not pass. `false` for a dial nobody answered, a connection that broke
/// and a machine of another certificate authority at that address.
fn coordinator_answered(error: &RemoteError) -> bool {
    match error {
        RemoteError::Io(e)
        | RemoteError::Client(ClientError::Net(NetError::Framing(FramingError::Io(e)))) => {
            tls_answered(e)
        }
        RemoteError::Client(ClientError::Net(_)) => false,
        // Nothing was dialed for the first two of these, and a search cannot help. The others
        // cannot come from a dial.
        RemoteError::Tls(_)
        | RemoteError::InvalidServerName(_)
        | RemoteError::Client(_)
        | RemoteError::NoRenderCapacity
        | RemoteError::PictureTooLarge { .. }
        | RemoteError::WorkerSilent(_)
        | RemoteError::HdrUnsupported
        | RemoteError::Asset(_)
        | RemoteError::CancelUnacknowledged(_)
        | RemoteError::ZoningUnsupported
        | RemoteError::UnverifiedCoverage(_)
        | RemoteError::RequestRefused(_)
        | RemoteError::BackendChanged => true,
    }
}

/// The modification times of the CA, client certificate and client key files, in that
/// order; `None` for a file whose metadata cannot be read.
type CertStamps = [Option<std::time::SystemTime>; 3];

/// One cached `ClientConfig`, with the file stamps and verification mode it was built from.
struct CachedConfig {
    stamps: CertStamps,
    fixed_name: bool,
    config: Arc<rustls::ClientConfig>,
}

/// Keep trying socket candidates until TLS and the application handshake both succeed.
fn try_candidates<T>(
    addresses: &[String],
    keep_trying: impl Fn() -> bool,
    mut resolve: impl FnMut(&str) -> std::io::Result<Vec<SocketAddr>>,
    mut negotiate_at: impl FnMut(&str, SocketAddr) -> Result<T, RemoteError>,
) -> Result<T, RemoteError> {
    let mut last_error = None;
    let mut refusal = None;
    for address in addresses {
        if !keep_trying() {
            return Err(dial_interrupted());
        }
        let candidates = match resolve(address) {
            Ok(candidates) if !candidates.is_empty() => candidates,
            Ok(_) => {
                last_error = Some(
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        format!("no address found for {address:?}"),
                    )
                    .into(),
                );
                continue;
            }
            Err(error) => {
                last_error = Some(error.into());
                continue;
            }
        };
        let mut seen = HashSet::new();
        for candidate in candidates {
            if !keep_trying() {
                return Err(dial_interrupted());
            }
            if seen.insert(candidate) {
                match negotiate_at(address, candidate) {
                    Ok(connection) => return Ok(connection),
                    Err(error) if coordinator_answered(&error) => refusal = Some(error),
                    Err(error) => last_error = Some(error),
                }
            }
        }
    }
    Err(refusal.or(last_error).unwrap_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "no address is saved").into()
    }))
}

fn interrupted() -> io::Error {
    io::Error::new(
        io::ErrorKind::Interrupted,
        "The coordinator selection changed.",
    )
}

fn dial_interrupted() -> RemoteError {
    interrupted().into()
}

/// Runs `work` on a helper thread and waits for it at most `limit`, for as long as
/// `keep_trying` says so. A helper nobody waits for ends by itself and drops its result.
fn on_dial_thread<T: Send + 'static>(
    limit: Duration,
    keep_trying: &dyn Fn() -> bool,
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    let (answer, answered) = mpsc::channel();
    start_thread("remote-dial", move || {
        let _ = answer.send(work());
    })?;
    let started = Instant::now();
    loop {
        if !keep_trying() {
            return Err(interrupted());
        }
        let left = limit.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match answered.recv_timeout(left.min(super::DIAL_CHECK)) {
            Ok(result) => return result,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other("the dial ended without an answer"));
            }
        }
    }
}

/// The error of a lookup of `address` that did not end in time.
fn lookup_timed_out(address: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        format!(
            "the name {} was not found within {} s",
            host_from_address(address),
            super::LOOKUP_TIMEOUT.as_secs()
        ),
    )
}

/// The socket addresses of `address`. A numbered address needs no lookup.
fn resolve(address: &str, keep_trying: &dyn Fn() -> bool) -> io::Result<Vec<SocketAddr>> {
    if let Ok(numbered) = address.parse::<SocketAddr>() {
        return Ok(vec![numbered]);
    }
    let name = address.to_owned();
    on_dial_thread(super::LOOKUP_TIMEOUT, keep_trying, move || {
        name.to_socket_addrs().map(Iterator::collect)
    })
    .map_err(|error| {
        if error.kind() == io::ErrorKind::TimedOut {
            lookup_timed_out(address)
        } else {
            error
        }
    })
}

fn connect_candidates(
    addresses: &[String],
    config: &Arc<rustls::ClientConfig>,
    keep_trying: impl Fn() -> bool,
    on_socket: &dyn Fn(&TcpStream),
) -> Result<(RemoteStream, pleochroma_net::messages::Welcome), RemoteError> {
    let wanted: &dyn Fn() -> bool = &keep_trying;
    try_candidates(
        addresses,
        wanted,
        |address| resolve(address, wanted),
        |address, socket| {
            let attempt = || -> Result<_, RemoteError> {
                // The extra second lets the connect report its own timeout.
                let limit = super::CONNECT_TIMEOUT + Duration::from_secs(1);
                let tcp = on_dial_thread(limit, wanted, move || open_tcp(socket))?;
                on_socket(&tcp);
                if !wanted() {
                    return Err(dial_interrupted());
                }
                handshake_over(tcp, address, config, wanted)
            };
            attempt().map_err(|error| if wanted() { error } else { dial_interrupted() })
        },
    )
}

/// An announced address that completed the handshake, and how long that took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The address (`host:port`).
    pub address: String,
    /// From the start of its dial to the end of the handshake.
    pub took: Duration,
}

/// Dials all announced `addresses` of a coordinator found on the network at once and performs
/// the full mutual-TLS and `HELLO`/`WELCOME` handshake with the certificates saved for
/// `worker`, verified by the fixed certificate name.
///
/// Only the announced addresses are dialed, never the saved ones, so an answer proves a
/// certificate of the saved authority. The answers come in the order of `addresses`; no answer
/// is an empty list. The slowest address decides how long this takes.
///
/// # Errors
///
/// The saved certificates cannot be read; nothing is dialed then.
pub fn verify_announced(
    worker: &WorkerSettings,
    addresses: &[String],
) -> Result<Vec<Answer>, RemoteError> {
    let config = cached_client_config(worker, true)?;
    Ok(answers_of(addresses, |address| {
        connect_candidates(&[address.to_owned()], &config, || true, &|_| {}).map(drop)
    }))
}

/// Every address `dial` succeeds at, all dialed at the same time.
fn answers_of(
    addresses: &[String],
    dial: impl Fn(&str) -> Result<(), RemoteError> + Sync,
) -> Vec<Answer> {
    let parts = run_parts("verify-announced", addresses.len(), |n| {
        let started = Instant::now();
        let address = &addresses[n];
        dial(address).ok().map(|()| Answer {
            address: address.clone(),
            took: started.elapsed(),
        })
    });
    match parts {
        Ok(answers) => answers.into_iter().flatten().collect(),
        Err(error) => {
            tracing::warn!("The announced addresses could not be tried: {error}");
            Vec::new()
        }
    }
}

/// The modification times of `worker`'s three TLS files, from three `stat` calls. Cheaper
/// than reloading and parsing the files.
fn cert_stamps(worker: &WorkerSettings) -> CertStamps {
    let stamp = |path: std::path::PathBuf| {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .ok()
    };
    [
        stamp(worker.ca_path()),
        stamp(worker.client_cert_path()),
        stamp(worker.client_key_path()),
    ]
}

/// Whether a configuration built from the stamps and verification mode `kept` still serves
/// `now`: the mode is the same, and the files are unchanged or all gone.
fn still_valid(kept: (&CertStamps, bool), now: (&CertStamps, bool)) -> bool {
    kept.1 == now.1 && (now.0 == kept.0 || now.0.iter().all(Option::is_none))
}

/// The mutual-TLS `ClientConfig` for `worker`'s certificate directory, shared by every connection
/// to that worker.
///
/// The PEM files are read again only when the directory is new or one of their modification times
/// changed (enrollment rewrites them). When none of the three files can be found any more, the
/// configuration already loaded for the directory stays in use: a running job keeps a
/// coordinator that was just removed (see [`still_valid`]).
///
/// Sharing one config also keeps rustls' in-memory session cache, so a later connection to
/// the same worker resumes its TLS session instead of running a full handshake.
///
/// # Errors
///
/// A missing or malformed CA, certificate or key file.
fn cached_client_config(
    worker: &WorkerSettings,
    fixed_name: bool,
) -> Result<Arc<rustls::ClientConfig>, RemoteError> {
    static CACHE: OnceLock<Mutex<HashMap<String, CachedConfig>>> = OnceLock::new();
    let stamps = cert_stamps(worker);
    let cache = CACHE.get_or_init(Mutex::default);
    if let Some(hit) = cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&worker.cert_dir)
        && still_valid((&hit.stamps, hit.fixed_name), (&stamps, fixed_name))
    {
        return Ok(Arc::clone(&hit.config));
    }
    let ca = pleochroma_net::tls::load_ca(&worker.ca_path())?;
    let cert_chain = pleochroma_net::tls::load_certs(&worker.client_cert_path())?;
    let key = pleochroma_net::tls::load_private_key(&worker.client_key_path())?;
    let config = if fixed_name {
        pleochroma_net::tls::client_config_fixed_name(ca, cert_chain, key)?
    } else {
        pleochroma_net::tls::client_config(ca, cert_chain, key)?
    };
    cache.lock().unwrap_or_else(PoisonError::into_inner).insert(
        worker.cert_dir.clone(),
        CachedConfig {
            stamps,
            fixed_name,
            config: Arc::clone(&config),
        },
    );
    Ok(config)
}

/// The TLS handshake and `HELLO`/`WELCOME` exchange over `tcp`, which reached `address`.
fn handshake_over(
    tcp: TcpStream,
    address: &str,
    config: &Arc<rustls::ClientConfig>,
    keep_trying: &dyn Fn() -> bool,
) -> Result<(RemoteStream, pleochroma_net::messages::Welcome), RemoteError> {
    let host = host_from_address(address);
    let server_name = rustls::pki_types::ServerName::try_from(host.to_string())
        .map_err(|_| RemoteError::InvalidServerName(host.to_string()))?;
    let conn = rustls::ClientConnection::new(Arc::clone(config), server_name)
        .map_err(pleochroma_net::tls::TlsError::Rustls)?;
    // One deadline for the TLS handshake and the HELLO/WELCOME exchange below. The clock
    // starts at zero, so the deadline is the limit itself.
    let transport = DeadlineIo::new(
        tcp,
        real_clock(),
        super::HANDSHAKE_TIMEOUT,
        "the handshake with the coordinator",
    )
    .while_wanted(super::DIAL_CHECK, keep_trying);
    let mut stream = rustls::StreamOwned::new(conn, transport);
    // Completes the TLS handshake now, as the worker does in
    // `apps/pleochroma-worker/src/serve/tls.rs`, so a TLS failure (wrong CA, expired
    // certificate, clock skew, SAN mismatch) is reported as such and not as an opaque I/O
    // error from the HELLO exchange.
    stream
        .conn
        .complete_io(&mut stream.sock)
        .map_err(RemoteError::Io)?;

    let welcome = negotiate(&mut stream)?;
    let (conn, transport) = stream.into_parts();
    let tcp = transport.into_inner();
    // Clears the handshake read timeout; every later read sets its own.
    tcp.set_read_timeout(None).map_err(RemoteError::Io)?;
    // Stays set for the connection's whole life; see the `WriteZero` note above. Set here,
    // because the deadline transport lowered it.
    tcp.set_write_timeout(Some(super::WRITE_TIMEOUT))
        .map_err(RemoteError::Io)?;
    Ok((
        RemoteStream::new(rustls::StreamOwned::new(conn, tcp)),
        welcome,
    ))
}

/// The `HELLO`/`WELCOME` exchange over the stream the TLS step produced, with the refusal
/// mapped the desktop app's way: a peer of another protocol version or build comes back as
/// [`RemoteError::Client`], whose text names both versions. Apart from [`handshake_over`] so a
/// test can run it over an in-memory stream.
fn negotiate<S: std::io::Read + std::io::Write>(
    stream: &mut S,
) -> Result<pleochroma_net::messages::Welcome, RemoteError> {
    Ok(pleochroma_net::client::handshake::handshake(stream)?)
}

/// The settings UI's "Test connection" operation: connect, handshake, report worker
/// identity/backend/build compatibility, then disconnect (simply by dropping the
/// stream when this returns) -- no render. Blocking; callers run this on their own
/// worker thread (see `gui::remote::setup_worker_callbacks`) and report the result back
/// to the UI thread themselves.
///
/// # Errors
///
/// See [`RemoteError`]'s variants.
pub fn test_connection(
    worker: &WorkerSettings,
) -> Result<pleochroma_net::client::ConnectionInfo, RemoteError> {
    let (_stream, welcome) = connect_and_handshake(worker)?;
    Ok(welcome.into())
}

#[cfg(test)]
mod dial_tests;

#[cfg(test)]
mod negotiate_tests {
    use super::*;
    use pleochroma_net::{
        client::ClientError,
        framing::{MAX_CONTROL_FRAME_LEN, read_frame_bounded},
        handshake::Incompatible,
        messages::{PROTOCOL_VERSION, hello_from_bytes, write_message},
    };
    use std::io::{Cursor, Read, Write};

    /// A stream that answers with fixed bytes and keeps what the client wrote.
    struct Scripted {
        input: Cursor<Vec<u8>>,
        output: Vec<u8>,
    }

    impl Read for Scripted {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.input.read(buf)
        }
    }

    impl Write for Scripted {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.output.write(buf)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn tries_each_resolved_socket_after_failed_application_negotiation() {
        let sockets = [
            "127.0.0.1:5001".parse::<SocketAddr>().unwrap(),
            "127.0.0.1:5002".parse().unwrap(),
            "127.0.0.1:5003".parse().unwrap(),
            "127.0.0.1:5004".parse().unwrap(),
            "127.0.0.1:5005".parse().unwrap(),
        ];
        let route = route::Route {
            addresses: ["new-1:1", "new-2:1", "new-3:1"]
                .map(str::to_owned)
                .to_vec(),
            fixed_name: true,
        };
        let order = route::dial_order("old:1", Some(&route));
        let mut attempted = Vec::new();
        let winner = try_candidates(
            &order,
            || true,
            |address| {
                Ok(match address {
                    "new-1:1" => vec![sockets[0], sockets[0], sockets[1]],
                    "new-2:1" => vec![sockets[2]],
                    "new-3:1" => vec![sockets[3]],
                    "old:1" => vec![sockets[4]],
                    _ => panic!("unexpected address"),
                })
            },
            |_, socket| {
                attempted.push(socket);
                if socket == sockets[3] || socket == sockets[4] {
                    return Ok(socket);
                }
                let mut reply = Vec::new();
                write_message(&mut reply, &(PROTOCOL_VERSION - 1)).unwrap();
                negotiate(&mut Scripted {
                    input: Cursor::new(reply),
                    output: Vec::new(),
                })
                .map(|_| socket)
            },
        );
        assert_eq!(winner.unwrap(), sockets[3]);
        assert_eq!(attempted, sockets[..4]);
    }

    #[test]
    fn tries_the_retired_address_once_only_after_current_routes_fail() {
        let route = route::Route {
            addresses: ["new-1:1", "new-2:1", "new-3:1"]
                .map(str::to_owned)
                .to_vec(),
            fixed_name: true,
        };
        let order = route::dial_order("old:1", Some(&route));
        let mut attempted = Vec::new();
        let result = try_candidates(
            &order,
            || true,
            |_| Ok(vec!["127.0.0.1:78".parse().unwrap()]),
            |address, _| {
                attempted.push(address.to_owned());
                if address == "old:1" {
                    Ok(())
                } else {
                    Err(std::io::Error::other("refused").into())
                }
            },
        );
        assert!(result.is_ok());
        assert_eq!(attempted, ["new-1:1", "new-2:1", "new-3:1", "old:1"]);
    }

    #[test]
    fn skips_successive_candidates_after_the_connection_is_retired() {
        let active = std::cell::Cell::new(true);
        let mut attempts = 0;
        let result = try_candidates(
            &["first:1".into(), "next:1".into()],
            || active.get(),
            |_| {
                Ok(vec![
                    "127.0.0.1:78".parse().unwrap(),
                    "127.0.0.1:79".parse().unwrap(),
                ])
            },
            |_, _| {
                attempts += 1;
                active.set(false);
                Err::<(), _>(std::io::Error::other("refused").into())
            },
        );
        assert!(
            matches!(result, Err(RemoteError::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted)
        );
        assert_eq!(attempts, 1);
    }

    #[test]
    fn every_announced_address_is_dialed_and_each_answer_is_named() {
        let addresses = ["a:1", "b:1", "c:1", "d:1"].map(str::to_owned);
        let run = || {
            let dialed = Mutex::new(Vec::new());
            let answers = answers_of(&addresses, |address| {
                dialed
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(address.to_owned());
                if address == "d:1" {
                    Ok(())
                } else {
                    Err(std::io::Error::other("refused").into())
                }
            });
            let mut dialed = dialed.into_inner().unwrap_or_else(PoisonError::into_inner);
            dialed.sort();
            assert_eq!(dialed, addresses);
            assert_eq!(answers.len(), 1);
            assert_eq!(answers[0].address, "d:1");
        };
        run();
        let fault = crate::harness_support::refuse_next_thread("verify-announced");
        run();
        assert!(fault.reached());
    }

    #[test]
    fn a_loaded_configuration_outlives_its_folder() {
        let at = std::time::UNIX_EPOCH;
        let kept = [Some(at); 3];
        let gone = [None; 3];
        let check = |now: (&CertStamps, bool)| still_valid((&kept, true), now);
        assert!(check((&kept, true)));
        assert!(check((&gone, true)));
        assert!(!check((&[Some(at), None, Some(at)], true)));
        let later = [Some(at), Some(at + Duration::from_secs(1)), Some(at)];
        assert!(!check((&later, true)));
        assert!(!check((&kept, false)));
        assert!(!check((&gone, false)));
    }

    #[test]
    fn an_unusable_certificate_folder_is_an_error_and_silence_is_an_empty_list() {
        let worker = WorkerSettings {
            cert_dir: "Z:/no/such/folder".into(),
            ..Default::default()
        };
        let unusable = verify_announced(&worker, &["127.0.0.1:1".to_owned()]);
        assert!(matches!(unusable, Err(RemoteError::Tls(_))), "{unusable:?}");
        assert_eq!(answers_of(&[], |_| Ok(())), [] as [Answer; 0]);
        let refused = |_: &str| Err(std::io::Error::other("refused").into());
        assert_eq!(answers_of(&["a:1".to_owned()], refused), [] as [Answer; 0]);
        let both = ["a:1".to_owned(), "b:1".to_owned()];
        assert_eq!(
            answers_of(&both, |_| panic!("boom")),
            [] as [Answer; 0]
        );
    }

    /// The desktop app's connect refuses a coordinator that answers with the previous protocol:
    /// its own error names both versions, and the `HELLO` it wrote first carried this build's
    /// protocol.
    #[test]
    fn a_coordinator_of_the_previous_protocol_is_refused_by_the_desktop_connect() {
        let mut reply = Vec::new();
        write_message(&mut reply, &(PROTOCOL_VERSION - 1)).expect("frames the version probe");
        let mut stream = Scripted {
            input: Cursor::new(reply),
            output: Vec::new(),
        };
        let error = negotiate(&mut stream).expect_err("the previous protocol is refused");
        assert!(
            matches!(
                error,
                RemoteError::Client(ClientError::Incompatible(
                    Incompatible::ProtocolVersionMismatch { local, remote }
                ))
                if local == PROTOCOL_VERSION && remote == PROTOCOL_VERSION - 1
            ),
            "{error:?}"
        );
        let text = error.to_string();
        let (local, remote) = (PROTOCOL_VERSION, PROTOCOL_VERSION - 1);
        assert!(
            text.contains(&format!("v{local}")) && text.contains(&format!("v{remote}")),
            "{text}"
        );
        let raw = read_frame_bounded(&mut Cursor::new(stream.output), MAX_CONTROL_FRAME_LEN)
            .expect("the HELLO was written first");
        let hello = hello_from_bytes(&raw).expect("a HELLO");
        assert_eq!(hello.protocol_version, PROTOCOL_VERSION);
    }
}
