//! Reaching the coordinator: dial the saved addresses, mutual TLS, HELLO/WELCOME, and the search
//! of the network for a coordinator that moved.
//!
//! A coordinator that is found on the network at other addresses than the saved ones is only
//! trusted after it has answered there: the handshake checks its certificate against the saved
//! certificate authority, and the saved addresses change only after that handshake worked.

use super::{HANDSHAKE_SLICE, MESSAGE_TIMEOUT, REDISCOVER_EVERY, REDISCOVER_WAIT, Shared, lock};
use crate::{
    blocks::thread_start::spawn_named,
    control::backend::{AccessRole, PeerRole},
    settings::remotes,
};
use pleochroma_net::{
    client::{ClientError, handshake_with_hello},
    discovery,
    framing::FramingError,
    handshake,
    messages::{Hello, NetError, error_codes},
    tls,
};
use rustls::pki_types::ServerName;
use std::{
    net::{IpAddr, SocketAddr, TcpStream},
    path::Path,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

/// Why one attempt to reach the coordinator failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ConnectFail {
    /// No address answered, or nothing was listening.
    Unreachable,
    /// The saved credentials cannot be read.
    Credentials,
    /// The coordinator answered but did not accept this computer (a removed access, a wrong
    /// certificate authority).
    Rejected,
    /// The coordinator said no, in its own words.
    Refused(String),
    /// A different Pleochroma build; the version when it is known.
    Mismatch(Option<String>),
}

impl ConnectFail {
    /// Higher wins when several addresses fail differently.
    pub(super) const fn rank(&self) -> u8 {
        match self {
            Self::Unreachable => 0,
            Self::Credentials => 1,
            Self::Rejected => 2,
            Self::Refused(_) => 3,
            Self::Mismatch(_) => 4,
        }
    }

    /// The failure in plain words for the status line.
    pub(super) fn text(&self, name: &str, known_version: Option<&str>) -> String {
        match self {
            Self::Unreachable => format!("Can't reach {name}"),
            Self::Credentials => {
                format!("The saved access for {name} cannot be read. Remove it and pair again.")
            }
            Self::Rejected => format!(
                "{name} did not accept this computer. Its access may have been removed there. \
                 Remove it here and pair again."
            ),
            Self::Refused(why) => format!("{name} refused the connection: {why}"),
            Self::Mismatch(version) => version.as_deref().or(known_version).map_or_else(
                || {
                    format!(
                        "{name} runs a different Pleochroma build. Use the same version on both."
                    )
                },
                |version| {
                    format!(
                        "{name} runs a different Pleochroma build ({version}). Use the same \
                         version on both."
                    )
                },
            ),
        }
    }
}

/// A connected, handshaken TLS stream.
pub(super) type Tls = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

/// Whether the coordinator may simply have moved to other addresses: nobody answered at the
/// saved ones, or somebody else did and did not know this computer. Every other failure is an
/// answer from the coordinator itself (or a problem on this computer), and another address
/// would not change it.
pub(super) const fn may_have_moved(fail: &ConnectFail) -> bool {
    matches!(fail, ConnectFail::Unreachable | ConnectFail::Rejected)
}

/// Dials every saved address at once and handshakes on the first that answers.
pub(super) fn connect(shared: &Arc<Shared>) -> Result<Tls, ConnectFail> {
    let saved = lock(&shared.entry).addresses.clone();
    connect_addresses(shared, &saved)
}

/// Dials `addresses` at once and handshakes on the first that answers.
pub(super) fn connect_addresses(
    shared: &Arc<Shared>,
    addresses: &[String],
) -> Result<Tls, ConnectFail> {
    let config = client_config(&shared.cert_dir).map_err(|_| ConnectFail::Credentials)?;
    let role = lock(&shared.entry).role;
    let peer_role = match role {
        AccessRole::Admin => PeerRole::Admin,
        AccessRole::Monitor | AccessRole::Local => PeerRole::Monitor,
    };
    let addrs: Vec<SocketAddr> = addresses.iter().filter_map(|a| a.parse().ok()).collect();
    if addrs.is_empty() {
        return Err(ConnectFail::Unreachable);
    }

    let (tx, rx) = mpsc::channel::<(SocketAddr, std::io::Result<TcpStream>)>();
    for addr in addrs {
        let tx = tx.clone();
        let timeout = shared.timing.connect_timeout;
        // An address whose dial thread cannot start counts as one that did not answer.
        let _ = spawn_named("remote-dial", move || {
            // The receiver is gone once another address won.
            let _ = tx.send((addr, TcpStream::connect_timeout(&addr, timeout)));
        });
    }
    drop(tx);

    let mut worst = ConnectFail::Unreachable;
    for (addr, connected) in rx {
        if shared.stopped() {
            return Err(ConnectFail::Unreachable);
        }
        let Ok(tcp) = connected else {
            continue;
        };
        let known = lock(&shared.version).clone();
        let deadline = Instant::now() + shared.timing.handshake_deadline;
        match handshake_over(
            tcp,
            addr,
            &config,
            peer_role,
            known.as_deref(),
            &|| shared.stopped(),
            deadline,
        ) {
            Ok(tls) => return Ok(tls),
            Err(fail) => {
                if fail.rank() > worst.rank() {
                    worst = fail;
                }
            }
        }
    }
    Err(worst)
}

/// Mutual TLS and HELLO/WELCOME over a connected socket.
fn handshake_over(
    tcp: TcpStream,
    addr: SocketAddr,
    config: &Arc<rustls::ClientConfig>,
    role: PeerRole,
    known_version: Option<&str>,
    stopped: &dyn Fn() -> bool,
    deadline: Instant,
) -> Result<Tls, ConnectFail> {
    let _ = tcp.set_nodelay(true);
    tcp.set_read_timeout(Some(HANDSHAKE_SLICE))
        .and_then(|()| tcp.set_write_timeout(Some(MESSAGE_TIMEOUT)))
        .map_err(|_| ConnectFail::Unreachable)?;
    let server_name = ServerName::IpAddress(addr.ip().into());
    let conn = rustls::ClientConnection::new(Arc::clone(config), server_name)
        .map_err(|_| ConnectFail::Rejected)?;
    let mut tls = rustls::StreamOwned::new(conn, tcp);
    drive_handshake(&mut tls, stopped, deadline)?;
    if stopped() {
        return Err(ConnectFail::Unreachable);
    }
    tls.sock
        .set_read_timeout(Some(MESSAGE_TIMEOUT))
        .map_err(|_| ConnectFail::Unreachable)?;

    let hello = Hello {
        role,
        ..handshake::local_hello()
    };
    handshake_with_hello(&mut tls, &hello).map_err(|e| match e {
        ClientError::Refused(refusal) if refusal.code == error_codes::BUILD_MISMATCH => {
            ConnectFail::Mismatch(known_version.map(str::to_owned))
        }
        ClientError::Refused(refusal) => ConnectFail::Refused(refusal.message),
        ClientError::Incompatible(handshake::Incompatible::ProtocolVersionMismatch {
            remote,
            ..
        }) => ConnectFail::Mismatch(Some(format!("protocol {remote}"))),
        ClientError::Incompatible(_) => ConnectFail::Mismatch(known_version.map(str::to_owned)),
        ClientError::Net(NetError::Framing(FramingError::Io(failure))) => io_failure(&failure),
        // The stream ended inside the WELCOME: a connection that dropped, not a refusal.
        ClientError::Net(NetError::Framing(FramingError::TruncatedFrame)) => {
            ConnectFail::Unreachable
        }
        _ => ConnectFail::Rejected,
    })?;
    // An administrator needs the same protocol, not the same render build: the coordinator's
    // `WELCOME` to a Monitor or Admin carries no build identity (`UNKNOWN_BUILD_HASH`, see
    // `crate::admin::session::serve_connection`). `handshake_with_hello` compares the protocol
    // version for every peer and the build hash only for a peer that renders, so a different
    // protocol is refused above and a coordinator without a build identity is not.
    Ok(tls)
}

/// What a transport failure during the handshake means: a certificate or alert problem (the
/// TLS layer reports it as invalid data) is a refusal of this computer; a timeout, a reset or an
/// end of the stream (the coordinator restarting, the network dropping) is a coordinator that
/// could not be reached.
pub(super) fn io_failure(failure: &std::io::Error) -> ConnectFail {
    if failure.kind() == std::io::ErrorKind::InvalidData {
        ConnectFail::Rejected
    } else {
        ConnectFail::Unreachable
    }
}

/// Runs the TLS handshake in short reads, so the total time is bounded by `deadline` and a
/// dropped backend ends it at once.
fn drive_handshake(
    tls: &mut Tls,
    stopped: &dyn Fn() -> bool,
    deadline: Instant,
) -> Result<(), ConnectFail> {
    while tls.conn.is_handshaking() {
        if stopped() || Instant::now() >= deadline {
            return Err(ConnectFail::Unreachable);
        }
        while tls.conn.wants_write() {
            tls.conn
                .write_tls(&mut tls.sock)
                .map_err(|failure| io_failure(&failure))?;
        }
        if tls.conn.is_handshaking() && tls.conn.wants_read() {
            match tls.conn.read_tls(&mut tls.sock) {
                Ok(0) => return Err(ConnectFail::Unreachable),
                Ok(_) => {
                    tls.conn
                        .process_new_packets()
                        .map_err(|_| ConnectFail::Rejected)?;
                }
                Err(failure)
                    if matches!(
                        failure.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(failure) => return Err(io_failure(&failure)),
            }
        }
    }
    // An alert the handshake ended with still has to go out.
    while tls.conn.wants_write() {
        tls.conn
            .write_tls(&mut tls.sock)
            .map_err(|failure| io_failure(&failure))?;
    }
    Ok(())
}

/// The TLS client config for the saved credentials in `dir`.
fn client_config(dir: &Path) -> Result<Arc<rustls::ClientConfig>, String> {
    let ca = tls::load_ca(&dir.join(crate::pki::CA_CERT_FILE)).map_err(|e| e.to_string())?;
    let certs =
        tls::load_certs(&dir.join(crate::pki::CLIENT_CERT_FILE)).map_err(|e| e.to_string())?;
    let key =
        tls::load_private_key(&dir.join(crate::pki::CLIENT_KEY_FILE)).map_err(|e| e.to_string())?;
    tls::client_config_fixed_name(ca, certs, key).map_err(|e| e.to_string())
}

/// After a failed connect: when the coordinator may have moved and a search is due, looks for
/// it with `discover` and tries what it finds. Returns the session stream when the coordinator
/// answered at the new addresses; only then are the saved addresses changed. A candidate that
/// does not prove itself with the saved certificate authority changes nothing.
pub(super) fn rediscover_and_connect(
    shared: &Arc<Shared>,
    fail: &ConnectFail,
    last_search: &mut Option<Instant>,
    discover: &dyn Fn(&Arc<Shared>) -> Option<Vec<String>>,
) -> Option<Tls> {
    let search_due = last_search.is_none_or(|t| t.elapsed() >= REDISCOVER_EVERY);
    if !may_have_moved(fail) || !search_due {
        return None;
    }
    *last_search = Some(Instant::now());
    let candidates = discover(shared)?;
    let tls = connect_addresses(shared, &candidates).ok()?;
    save_addresses(shared, candidates);
    Some(tls)
}

/// Writes the addresses the coordinator was reached at into the entry.
fn save_addresses(shared: &Arc<Shared>, addresses: Vec<String>) {
    let id = {
        let mut entry = lock(&shared.entry);
        entry.addresses.clone_from(&addresses);
        entry.id.clone()
    };
    if let Some(base) = &shared.base {
        remotes::update_in(base, &id, |e| e.addresses = addresses);
    }
}

/// Looks for the coordinator on the network by its certificate authority. Returns the
/// addresses it answers from when they differ from the saved ones. Nothing is saved here.
pub(super) fn discover_addresses(shared: &Arc<Shared>) -> Option<Vec<String>> {
    if !shared.timing.rediscover {
        return None;
    }
    let (ca, old) = {
        let entry = lock(&shared.entry);
        (
            tls::fingerprint_from_hex(&entry.ca_fingerprint),
            entry.addresses.clone(),
        )
    };
    let ca = ca?;
    let (tx, rx) = mpsc::channel();
    let browser = discovery::browse(&ca, move |found| {
        let _ = tx.send(found);
    })
    .ok()?;
    let end = Instant::now() + REDISCOVER_WAIT;
    let mut found = None;
    while found.is_none() && !shared.stopped() {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match rx.recv_timeout(left.min(Duration::from_millis(100))) {
            Ok(one) => found = Some(one),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(browser);
    let found = found?;
    let addresses: Vec<String> = found
        .addrs
        .iter()
        .map(|ip| SocketAddr::new(IpAddr::V4(*ip), found.port).to_string())
        .collect();
    (!addresses.is_empty() && addresses != old).then_some(addresses)
}
