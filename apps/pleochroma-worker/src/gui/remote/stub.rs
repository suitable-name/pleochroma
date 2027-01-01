//! A hand-written coordinator speaking the administration messages over real mutual TLS, for the
//! tests of the remote backend.

use super::{Shared, Timing, lock};
use crate::{
    blocks::thread_start::spawn_named,
    control::backend::{
        AccessRole, CoordinatorEvent, CoordinatorStatus, LogLevel, LogLine, PeerRole, TokenId,
    },
    settings::remotes::{self, RemoteEntry, RemoteId},
};
use pleochroma_net::{
    admin::{
        protocol::{AdminError, AdminPush, AdminReply, AdminRequest},
        status::{CoordinatorState as State, IssuedToken as Issued},
    },
    handshake, messages,
    messages::{Hello, PayloadEncoding, Welcome},
    tls,
};
use std::{
    io::Write,
    net::{IpAddr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

/// What the stub coordinator does after the handshake.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    /// Answers every request and pushes a status, an event and a log line after subscribing.
    Normal,
    /// Answers the subscription and then says nothing at all.
    Silent,
    /// Takes the HELLO and closes the connection without a WELCOME.
    DropsAfterHello,
    /// Takes the HELLO and closes the connection two bytes into the WELCOME.
    CutsWelcome,
}

/// A running stub coordinator.
pub(super) struct Stub {
    pub(super) addr: SocketAddr,
    pub(super) accepted: Arc<AtomicUsize>,
    pub(super) seen: Arc<Mutex<Vec<AdminRequest>>>,
    pub(super) roles: Arc<Mutex<Vec<PeerRole>>>,
    /// While true the stub holds back what it pushes after a subscription.
    hold: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl Stub {
    /// Lets the held pushes go out.
    pub(super) fn release(&self) {
        self.hold.store(false, Ordering::SeqCst);
    }
}

impl Drop for Stub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// A local address that accepts a connection and closes it again: something that answers at the
/// TCP level and never speaks TLS. It lives as long as the value.
pub(super) struct ClosingPeer {
    pub(super) addr: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl Drop for ClosingPeer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Starts a [`ClosingPeer`].
pub(super) fn closing_peer() -> ClosingPeer {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = Arc::clone(&stop);
    spawn_named("closing-peer", move || {
        while !stopped.load(Ordering::SeqCst) {
            // The connection is dropped at once.
            if listener.accept().is_err() {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    })
    .expect("the closing peer thread starts");
    ClosingPeer { addr, stop }
}

/// A certificate authority, a server certificate for 127.0.0.1 and a client bundle in
/// `<base>/remotes/stub`. Returns the authority folder.
pub(super) fn make_pki(base: &Path, role: PeerRole) -> PathBuf {
    let pki_dir = base.join("pki");
    crate::pki::init(&pki_dir).unwrap();
    crate::pki::issue_server(&pki_dir, &[], &[IpAddr::from([127, 0, 0, 1])]).unwrap();
    let out = remotes::cert_dir_in(base, &RemoteId("stub".to_owned()));
    crate::pki::issue_client_with_role(&pki_dir, "tester", &out, role).unwrap();
    pki_dir
}

fn stub_status() -> CoordinatorStatus {
    CoordinatorStatus::minimal("Stub PC", "0.12.0", 45, State::Running)
}

/// Starts a stub coordinator on a free local port.
pub(super) fn spawn_stub(pki_dir: &Path, mode: Mode) -> Stub {
    spawn_stub_with(pki_dir, mode, false)
}

/// Starts a stub that holds back its pushes after a subscription until [`Stub::release`], so a
/// test can be ready for them without a sleep.
pub(super) fn spawn_stub_held(pki_dir: &Path, mode: Mode) -> Stub {
    spawn_stub_with(pki_dir, mode, true)
}

fn spawn_stub_with(pki_dir: &Path, mode: Mode, hold: bool) -> Stub {
    let ca = tls::load_ca(&pki_dir.join(crate::pki::CA_CERT_FILE)).unwrap();
    let certs = tls::load_certs(&pki_dir.join(crate::pki::SERVER_CERT_FILE)).unwrap();
    let key = tls::load_private_key(&pki_dir.join(crate::pki::SERVER_KEY_FILE)).unwrap();
    let config = tls::server_config(ca, certs, key).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let stub = Stub {
        addr: listener.local_addr().unwrap(),
        accepted: Arc::new(AtomicUsize::new(0)),
        seen: Arc::new(Mutex::new(Vec::new())),
        roles: Arc::new(Mutex::new(Vec::new())),
        hold: Arc::new(AtomicBool::new(hold)),
        stop: Arc::new(AtomicBool::new(false)),
    };
    let (accepted, seen, roles, stop, hold) = (
        Arc::clone(&stub.accepted),
        Arc::clone(&stub.seen),
        Arc::clone(&stub.roles),
        Arc::clone(&stub.stop),
        Arc::clone(&stub.hold),
    );
    spawn_named("stub-accept", move || {
        while !stop.load(Ordering::SeqCst) {
            if let Ok((tcp, _)) = listener.accept() {
                accepted.fetch_add(1, Ordering::SeqCst);
                let (config, seen, roles, hold) = (
                    Arc::clone(&config),
                    Arc::clone(&seen),
                    Arc::clone(&roles),
                    Arc::clone(&hold),
                );
                spawn_named("stub-serve", move || {
                    serve_one(&config, tcp, mode, &seen, &roles, &hold);
                })
                .expect("the stub's connection thread starts");
            } else {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    })
    .expect("the stub's accept thread starts");
    stub
}

/// Handshake, then the conversation of `mode`, until the client goes away.
fn serve_one(
    config: &Arc<rustls::ServerConfig>,
    tcp: TcpStream,
    mode: Mode,
    seen: &Mutex<Vec<AdminRequest>>,
    roles: &Mutex<Vec<PeerRole>>,
    hold: &AtomicBool,
) {
    tcp.set_nonblocking(false).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let conn = rustls::ServerConnection::new(Arc::clone(config)).unwrap();
    let mut tls = rustls::StreamOwned::new(conn, tcp);
    let Ok(hello) = messages::read_control_message::<_, Hello>(&mut tls) else {
        return;
    };
    roles.lock().unwrap().push(hello.role);
    if mode == Mode::DropsAfterHello {
        return;
    }
    if mode == Mode::CutsWelcome {
        // The first half of the length prefix.
        let _ = tls.write_all(&[0, 0]).and_then(|()| tls.flush());
        return;
    }
    // Exactly what the real coordinator sends an administrator: no build identity
    // (`crate::admin::session::serve_connection`).
    let welcome = Welcome::new(
        handshake::UNKNOWN_BUILD_HASH,
        handshake::UNKNOWN_BUILD_HASH,
        None,
        true,
        false,
        None,
        PayloadEncoding::Raw,
    );
    if messages::write_message(&mut tls, &welcome).is_err() || tls.flush().is_err() {
        return;
    }
    while let Ok(request) = messages::read_control_message::<_, AdminRequest>(&mut tls) {
        seen.lock().unwrap().push(request.clone());
        if !answer(&mut tls, request, mode, hold) {
            return;
        }
    }
}

type ServerTls = rustls::StreamOwned<rustls::ServerConnection, TcpStream>;

fn push(tls: &mut ServerTls, message: &AdminPush) -> bool {
    messages::write_message(tls, message).is_ok() && tls.flush().is_ok()
}

/// Answers one request; false when the connection is gone.
fn answer(tls: &mut ServerTls, request: AdminRequest, mode: Mode, hold: &AtomicBool) -> bool {
    match request {
        AdminRequest::Subscribe { req_id, .. } => {
            let done = push(tls, &AdminPush::ok(req_id, AdminReply::Done));
            if mode == Mode::Normal {
                // Held until the test has its event receiver.
                while hold.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                done && push(tls, &AdminPush::Status(Box::new(stub_status())))
                    && push(
                        tls,
                        &AdminPush::Event(CoordinatorEvent::Warning {
                            text: "Disk is almost full".to_owned(),
                        }),
                    )
                    && push(
                        tls,
                        &AdminPush::Log(LogLine {
                            run: 5,
                            seq: 1,
                            time: 7,
                            level: LogLevel::Warn,
                            target: "stub".to_owned(),
                            message: "hello from the stub".to_owned(),
                        }),
                    )
            } else {
                done
            }
        }
        AdminRequest::Rename { req_id, .. } => {
            // A response for some other request first: it must not be mistaken for ours.
            push(
                tls,
                &AdminPush::err(req_id + 1000, AdminError::invalid("not yours")),
            ) && push(tls, &AdminPush::ok(req_id, AdminReply::Done))
        }
        AdminRequest::Revoke { req_id, .. } => push(
            tls,
            &AdminPush::err(req_id, AdminError::denied("You have monitor access.")),
        ),
        AdminRequest::IssueToken { req_id, .. } => push(
            tls,
            &AdminPush::ok(
                req_id,
                AdminReply::Token(Issued {
                    id: TokenId(9),
                    token: "SECRET-TOKEN".to_owned(),
                    link: "pleochroma://pair?SECRET".to_owned(),
                    name: "Tablet".to_owned(),
                    // An absurd lifetime: the backend must clamp it.
                    expires_in_secs: u64::MAX,
                }),
            ),
        ),
        other => push(tls, &AdminPush::ok(other.req_id(), AdminReply::Done)),
    }
}

/// Timing with short waits; `heartbeat_timeout` is the silence that counts as a lost link.
pub(super) fn fast_timing(heartbeat_timeout: Duration) -> Timing {
    Timing {
        poll: Duration::from_millis(20),
        heartbeat_timeout,
        request_timeout: Duration::from_secs(5),
        backoff: vec![Duration::from_millis(100), Duration::from_millis(200)],
        connect_timeout: Duration::from_secs(2),
        handshake_deadline: Duration::from_secs(10),
        rediscover: false,
    }
}

/// The saved entry for a stub at `addr`.
pub(super) fn entry_for(addr: SocketAddr, role: AccessRole) -> RemoteEntry {
    RemoteEntry {
        id: RemoteId("stub".to_owned()),
        name: "Garage server".to_owned(),
        addresses: vec![addr.to_string()],
        role,
        ca_fingerprint: "00".repeat(32),
        last_seen: None,
    }
}

/// The shared state of a backend for the stub's credentials, without a connection thread.
pub(super) fn shared_for(base: &Path, addr: SocketAddr, role: AccessRole) -> Arc<Shared> {
    let id = RemoteId("stub".to_owned());
    Arc::new(Shared::new(
        entry_for(addr, role),
        remotes::cert_dir_in(base, &id),
        None,
        fast_timing(Duration::from_secs(5)),
    ))
}

/// The addresses saved in `shared`'s entry.
pub(super) fn saved_addresses(shared: &Shared) -> Vec<String> {
    lock(&shared.entry).addresses.clone()
}
