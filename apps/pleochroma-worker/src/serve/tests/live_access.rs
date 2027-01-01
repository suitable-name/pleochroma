// The four access switches of a running coordinator take effect at once (see
// `crate::serve::live_access`). Real loopback sockets on port 0, no sleeps to create an order:
// every wait polls the fact it needs.

use crate::{
    blocks::thread_start::spawn_named,
    certs::{Announcement, AnnouncerFactory, CertificateSwap, announcing_slot_hook},
    control::{api::PairingEndpoint, events::EventReceiver},
    join::{JoinTarget, join_once},
    serve::live_access::AnnouncePart,
    test_support::{
        FAST_LIVENESS, ServerFixture, WAIT,
        server::{tls_client, wait_for},
    },
};
use pleochroma_net::{
    admin::status::{CoordinatorEvent, SettingsPatch},
    handshake,
    messages::{PeerRole, Welcome},
};
use std::{
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

/// How long one connect probe may take before it counts as refused or failed.
const PROBE: Duration = Duration::from_secs(2);

fn coordinator(label: &str) -> ServerFixture {
    ServerFixture::coordinator_with(label, FAST_LIVENESS, |_| {})
}

fn patch_pairing(on: bool) -> SettingsPatch {
    SettingsPatch {
        allow_pairing: Some(on),
        ..SettingsPatch::default()
    }
}

fn patch_render_computers(on: bool) -> SettingsPatch {
    SettingsPatch {
        accept_render_computers: Some(on),
        ..SettingsPatch::default()
    }
}

/// Whether `addr` can be bound now (its listener is gone).
fn port_is_free(addr: SocketAddr) -> bool {
    wait_for(WAIT, || TcpListener::bind(addr).is_ok())
}

/// Whether nothing accepts connections on `addr` any more.
fn refuses_connections(addr: SocketAddr) -> bool {
    wait_for(WAIT, || TcpStream::connect_timeout(&addr, PROBE).is_err())
}

/// The `(action, target)` of every `AdminAction` the receiver has seen so far.
fn audited(events: &EventReceiver) -> Vec<(String, String)> {
    events
        .try_iter()
        .filter_map(|event| match event {
            CoordinatorEvent::AdminAction { action, target, .. } => Some((action, target)),
            _ => None,
        })
        .collect()
}

fn was_audited(seen: &[(String, String)], action: &str, target: &str) -> bool {
    seen.iter().any(|(a, t)| a == action && t == target)
}

/// A viewer handshake over mutual TLS: whether the coordinator answered with a `WELCOME`.
fn viewer_is_welcome(
    client: &mut rustls::StreamOwned<rustls::ClientConnection, TcpStream>,
) -> bool {
    pleochroma_net::messages::write_message(client, &handshake::local_hello()).is_ok()
        && pleochroma_net::messages::read_message::<_, Welcome>(client).is_ok()
}

/// A render computer that joins `addr` on a thread; the thread ends when the connection does.
fn join_in_thread(
    fixture: &ServerFixture,
    addr: SocketAddr,
    bundle: &std::path::Path,
) -> std::thread::JoinHandle<()> {
    let target = JoinTarget::from_bundle(&addr.to_string(), bundle).expect("the bundle is read");
    let setup = fixture.cpu_worker();
    spawn_named("test-join", move || {
        let _ = join_once(&target, &setup);
    })
    .expect("the join thread starts")
}

fn joined_workers(fixture: &ServerFixture) -> usize {
    fixture
        .registry
        .as_ref()
        .expect("a coordinator has a registry")
        .workers()
        .len()
}

/// Allow pairing off closes both enrollment ports, cancels the live codes and refuses new ones;
/// on opens the same ports again. Both directions are audited.
#[test]
fn allow_pairing_closes_and_opens_the_enrollment_listeners_at_once() {
    let fixture = coordinator("access-pairing");
    let events = fixture.events();
    let viewer_enroll = fixture
        .current_viewer_enroll_addr()
        .expect("pairing starts on");
    let worker_enroll = fixture
        .current_worker_enroll_addr()
        .expect("the worker pairing port starts on");
    fixture
        .control
        .issue(
            PeerRole::Viewer,
            "phone",
            Some(PairingEndpoint {
                serve: fixture.viewer_addr,
                enroll: viewer_enroll,
            }),
        )
        .expect("a code is issued while pairing is on");
    assert_eq!(fixture.control.pending_tokens().len(), 1);

    assert_eq!(fixture.apply_live_checked(&patch_pairing(false)), Ok(true));
    assert!(port_is_free(viewer_enroll), "the pairing port is closed");
    assert!(
        port_is_free(worker_enroll),
        "the render computer pairing port is closed"
    );
    assert_eq!(fixture.current_viewer_enroll_addr(), None);
    assert_eq!(fixture.current_worker_enroll_addr(), None);
    assert!(
        fixture.control.pending_tokens().is_empty(),
        "the live code is cancelled"
    );
    assert!(
        fixture
            .control
            .issue(
                PeerRole::Viewer,
                "tablet",
                Some(PairingEndpoint {
                    serve: fixture.viewer_addr,
                    enroll: viewer_enroll,
                }),
            )
            .is_err(),
        "no code is issued while pairing is off"
    );
    let off = audited(&events);
    assert!(
        was_audited(&off, "switched off", "Allow pairing"),
        "{off:?}"
    );

    assert_eq!(fixture.apply_live_checked(&patch_pairing(true)), Ok(true));
    assert_eq!(fixture.current_viewer_enroll_addr(), Some(viewer_enroll));
    assert_eq!(fixture.current_worker_enroll_addr(), Some(worker_enroll));
    assert!(
        fixture
            .control
            .issue(
                PeerRole::Viewer,
                "tablet",
                Some(PairingEndpoint {
                    serve: fixture.viewer_addr,
                    enroll: viewer_enroll,
                }),
            )
            .is_ok(),
        "a code is issued again"
    );
    let on = audited(&events);
    assert!(was_audited(&on, "switched on", "Allow pairing"), "{on:?}");
}

/// A change of each of the four access switches is written to the audit log.
/// Fails when one switch changes without its entry.
#[test]
fn every_access_switch_change_is_audited() {
    allow_pairing_closes_and_opens_the_enrollment_listeners_at_once();
    accept_render_computers_closes_the_port_and_ends_joined_connections_at_once();
    announce_starts_and_stops_the_announcement_and_the_swap_hook_follows_the_slot();
    accept_any_certificate_swaps_the_verifier_and_ends_refused_connections_at_once();
}

/// Accept render computers off closes the worker port and disconnects the computer that joined;
/// on opens the port again and a computer can join.
#[test]
fn accept_render_computers_closes_the_port_and_ends_joined_connections_at_once() {
    let fixture = coordinator("access-render-computers");
    let events = fixture.events();
    let port = fixture.current_worker_addr().expect("the port starts open");
    let bundle = fixture.bundle("render-1", PeerRole::Worker);
    let joined = join_in_thread(&fixture, port, &bundle);
    assert!(wait_for(WAIT, || joined_workers(&fixture) == 1));

    assert_eq!(
        fixture.apply_live_checked(&patch_render_computers(false)),
        Ok(true)
    );
    assert!(refuses_connections(port), "the worker port is closed");
    assert!(
        wait_for(WAIT, || joined.is_finished()),
        "the joined computer is disconnected"
    );
    assert_eq!(joined_workers(&fixture), 0);
    assert_eq!(fixture.current_worker_addr(), None);
    assert_eq!(
        fixture.current_worker_enroll_addr(),
        None,
        "the render computer pairing port closes with the worker port"
    );
    let off = audited(&events);
    assert!(
        was_audited(&off, "switched off", "Accept render computers"),
        "{off:?}"
    );

    assert_eq!(
        fixture.apply_live_checked(&patch_render_computers(true)),
        Ok(true)
    );
    assert_eq!(fixture.current_worker_addr(), Some(port));
    let again = join_in_thread(&fixture, port, &bundle);
    assert!(
        wait_for(WAIT, || joined_workers(&fixture) == 1),
        "a computer joins the reopened port"
    );
    let on = audited(&events);
    assert!(
        was_audited(&on, "switched on", "Accept render computers"),
        "{on:?}"
    );
    drop(again);
}

/// Announce cannot start for a coordinator that listens on this computer only: the refusal is
/// in plain words, nothing runs, nothing is audited; switching off what does not run changes
/// nothing.
#[test]
fn announce_is_refused_in_plain_words_on_a_loopback_coordinator() {
    let fixture = coordinator("access-announce");
    let events = fixture.events();
    let on = SettingsPatch {
        discovery: Some(true),
        ..SettingsPatch::default()
    };
    let refusal = fixture
        .apply_live_checked(&on)
        .expect_err("nobody on the network could connect");
    assert!(refusal.contains("this computer only"), "{refusal}");
    assert!(
        !fixture.running_info().running.discovery_requested,
        "a refused switch is not asked for"
    );

    let off = SettingsPatch {
        discovery: Some(false),
        ..SettingsPatch::default()
    };
    assert_eq!(fixture.apply_live_checked(&off), Ok(false));
    assert_eq!(audited(&events), Vec::new());
}

/// Accept any certificate off ends the connection of a certificate that is not on the list and
/// refuses it from then on; on accepts it again. Both directions are audited.
#[test]
fn accept_any_certificate_swaps_the_verifier_and_ends_refused_connections_at_once() {
    let fixture =
        ServerFixture::coordinator_with("access-any-certificate", FAST_LIVENESS, |args| {
            args.transport = crate::test_support::server::ephemeral_tls(true);
        });
    let events = fixture.events();
    let stranger = fixture.bundle("stranger", PeerRole::Viewer);
    // Not on the list: only the switch lets it in.
    std::fs::write(crate::pki::viewer_allowlist_in(fixture.pki()), "")
        .expect("the list is emptied");

    let mut first = tls_client(fixture.viewer_addr, &stranger);
    assert!(viewer_is_welcome(&mut first), "the switch is on");

    assert_eq!(fixture.set_accept_any_certificate(false), Ok(true));
    assert!(
        pleochroma_net::messages::read_message::<_, Welcome>(&mut first).is_err(),
        "the connection the new rule refuses is ended"
    );
    let mut second = tls_client(fixture.viewer_addr, &stranger);
    assert!(
        !viewer_is_welcome(&mut second),
        "a new handshake is judged by the list"
    );
    let off = audited(&events);
    assert!(
        was_audited(&off, "switched off", "Accept any certificate"),
        "{off:?}"
    );

    assert_eq!(fixture.set_accept_any_certificate(true), Ok(true));
    let mut third = tls_client(fixture.viewer_addr, &stranger);
    assert!(viewer_is_welcome(&mut third), "the switch is on again");
    let on = audited(&events);
    assert!(
        was_audited(&on, "switched on", "Accept any certificate"),
        "{on:?}"
    );
}

/// An announcement that sends nothing: it records the addresses it was told and that it dropped.
struct FakeAnnouncement {
    updates: Arc<Mutex<Vec<Vec<Ipv4Addr>>>>,
    dropped: Arc<AtomicUsize>,
}

impl Announcement for FakeAnnouncement {
    fn update_addresses(&self, addresses: &[Ipv4Addr]) -> Result<(), String> {
        self.updates.lock().unwrap().push(addresses.to_vec());
        Ok(())
    }
}

impl Drop for FakeAnnouncement {
    fn drop(&mut self) {
        self.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

/// Announce on starts the announcement and fills the slot; off stops it and empties the slot;
/// the certificate-swap hook announces the new addresses only while the slot holds one.
#[test]
fn announce_starts_and_stops_the_announcement_and_the_swap_hook_follows_the_slot() {
    let fixture = coordinator("access-announce-fake");
    let events = fixture.events();
    let slot: crate::certs::AnnouncerSlot = Arc::new(Mutex::new(None));
    let starts = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicUsize::new(0));
    let updates = Arc::new(Mutex::new(Vec::new()));
    let factory: AnnouncerFactory = {
        let (starts, dropped, updates) = (
            Arc::clone(&starts),
            Arc::clone(&dropped),
            Arc::clone(&updates),
        );
        Arc::new(move |_: Option<&Path>, _: u16| {
            starts.fetch_add(1, Ordering::SeqCst);
            Some(Box::new(FakeAnnouncement {
                updates: Arc::clone(&updates),
                dropped: Arc::clone(&dropped),
            }) as Box<dyn Announcement>)
        })
    };
    fixture.access.install_announce(AnnouncePart {
        slot: Arc::clone(&slot),
        ca: None,
        port: 7878,
        loopback: false,
        factory,
    });
    let hook = announcing_slot_hook(Arc::new(|_: &CertificateSwap| {}), Arc::clone(&slot));
    let swap = CertificateSwap {
        addresses: vec![Ipv4Addr::new(192, 168, 1, 20)],
        certificate_replaced: true,
    };
    let on = SettingsPatch {
        discovery: Some(true),
        ..SettingsPatch::default()
    };
    let off = SettingsPatch {
        discovery: Some(false),
        ..SettingsPatch::default()
    };

    hook(&swap);
    assert!(updates.lock().unwrap().is_empty(), "nothing runs yet");

    assert_eq!(fixture.apply_live_checked(&on), Ok(true));
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    assert!(
        slot.lock().unwrap().is_some(),
        "the slot holds the announcement"
    );
    assert!(fixture.running_info().discovery);
    hook(&swap);
    assert_eq!(
        updates.lock().unwrap().len(),
        1,
        "a swap announces while on"
    );

    assert_eq!(fixture.apply_live_checked(&off), Ok(true));
    assert!(slot.lock().unwrap().is_none(), "the slot is empty");
    assert_eq!(
        dropped.load(Ordering::SeqCst),
        1,
        "the announcement stopped"
    );
    assert!(!fixture.running_info().discovery);
    hook(&swap);
    assert_eq!(
        updates.lock().unwrap().len(),
        1,
        "a swap announces nothing while off"
    );

    let seen = audited(&events);
    assert!(
        was_audited(&seen, "switched on", "Announce on the network"),
        "{seen:?}"
    );
    assert!(
        was_audited(&seen, "switched off", "Announce on the network"),
        "{seen:?}"
    );
}

/// Installing the announcement part announces nothing; only `start_announcement`, which
/// `start_parts` calls after the viewer accept loop runs, does, once. A loopback coordinator
/// stays silent.
#[test]
fn the_announcement_starts_only_when_start_announcement_is_called() {
    let fixture = coordinator("access-announce-late");
    let starts = Arc::new(AtomicUsize::new(0));
    let factory: AnnouncerFactory = {
        let starts = Arc::clone(&starts);
        Arc::new(move |_: Option<&Path>, _: u16| {
            starts.fetch_add(1, Ordering::SeqCst);
            Some(Box::new(FakeAnnouncement {
                updates: Arc::new(Mutex::new(Vec::new())),
                dropped: Arc::new(AtomicUsize::new(0)),
            }) as Box<dyn Announcement>)
        })
    };
    let slot: crate::certs::AnnouncerSlot = Arc::new(Mutex::new(None));
    fixture.access.install_announce(AnnouncePart {
        slot: Arc::clone(&slot),
        ca: None,
        port: 7878,
        loopback: false,
        factory: Arc::clone(&factory),
    });
    assert_eq!(
        starts.load(Ordering::SeqCst),
        0,
        "installing announces nothing"
    );
    assert!(slot.lock().unwrap().is_none());

    fixture.access.start_announcement();
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    assert!(
        slot.lock().unwrap().is_some(),
        "the slot holds the announcement"
    );

    let quiet: crate::certs::AnnouncerSlot = Arc::new(Mutex::new(None));
    fixture.access.install_announce(AnnouncePart {
        slot: Arc::clone(&quiet),
        ca: None,
        port: 7878,
        loopback: true,
        factory,
    });
    fixture.access.start_announcement();
    assert_eq!(
        starts.load(Ordering::SeqCst),
        1,
        "a loopback coordinator announces nothing"
    );
    assert!(quiet.lock().unwrap().is_none());
}

/// A render computer whose certificate is not on the worker list is ended (registry and table)
/// when Accept any certificate goes off; one that is on the list stays.
#[test]
fn accept_any_certificate_off_ends_unlisted_render_computers_and_keeps_listed_ones() {
    let fixture = ServerFixture::coordinator_with("access-any-workers", FAST_LIVENESS, |args| {
        args.transport = crate::test_support::server::ephemeral_tls(true);
    });
    let port = fixture
        .current_worker_addr()
        .expect("the worker port is open");
    let stranger = fixture.bundle("stranger-w", PeerRole::Worker);
    let friend = fixture.bundle("friend-w", PeerRole::Worker);
    let list = crate::pki::worker_allowlist_in(fixture.pki());
    let kept: String = std::fs::read_to_string(&list)
        .expect("the worker list is read")
        .lines()
        .filter(|line| !line.contains("stranger-w"))
        .fold(String::new(), |mut text, line| {
            text.push_str(line);
            text.push('\n');
            text
        });
    std::fs::write(&list, kept).expect("the stranger leaves the list");

    let stranger_joined = join_in_thread(&fixture, port, &stranger);
    let friend_joined = join_in_thread(&fixture, port, &friend);
    assert!(wait_for(WAIT, || joined_workers(&fixture) == 2));
    let workers_in_table = || {
        fixture
            .control
            .table()
            .list()
            .iter()
            .filter(|c| c.role == PeerRole::Worker)
            .count()
    };
    assert!(wait_for(WAIT, || workers_in_table() == 2));

    assert_eq!(fixture.set_accept_any_certificate(false), Ok(true));
    assert!(
        wait_for(WAIT, || stranger_joined.is_finished()),
        "the unlisted computer is disconnected"
    );
    assert!(wait_for(WAIT, || joined_workers(&fixture) == 1));
    assert!(wait_for(WAIT, || workers_in_table() == 1));
    assert!(!friend_joined.is_finished(), "the listed computer stays");
}

/// A coordinator started with --no-enroll keeps the pairing ports closed until Allow pairing goes
/// on; then they open on the configured bind.
#[test]
fn no_enroll_keeps_the_pairing_ports_closed_until_allow_pairing_goes_on() {
    let fixture = ServerFixture::coordinator_with("access-no-enroll", FAST_LIVENESS, |args| {
        if let crate::cli::Transport::Tls(tls) = &mut args.transport {
            tls.pairing.start = crate::cli::Start::Off;
        }
    });
    assert_eq!(fixture.current_viewer_enroll_addr(), None);
    assert_eq!(fixture.current_worker_enroll_addr(), None);
    assert!(
        fixture
            .control
            .issue(PeerRole::Viewer, "phone", None)
            .is_err(),
        "no code is issued while pairing is off"
    );

    assert_eq!(fixture.apply_live_checked(&patch_pairing(true)), Ok(true));
    let opened = fixture
        .current_viewer_enroll_addr()
        .expect("the pairing port opens");
    assert!(
        opened.ip().is_loopback(),
        "on the configured bind: {opened}"
    );
    assert!(TcpStream::connect_timeout(&opened, PROBE).is_ok());
    assert!(fixture.current_worker_enroll_addr().is_some());
    assert!(
        fixture
            .control
            .issue(
                PeerRole::Viewer,
                "phone",
                Some(PairingEndpoint {
                    serve: fixture.viewer_addr,
                    enroll: opened,
                }),
            )
            .is_ok()
    );
}

/// A coordinator started with --no-workers keeps the worker port closed until Accept render
/// computers goes on; then it opens on the configured bind and a computer can join.
#[test]
fn no_workers_keeps_the_worker_port_closed_until_accept_render_computers_goes_on() {
    let fixture = ServerFixture::coordinator_with("access-no-workers", FAST_LIVENESS, |args| {
        if let crate::cli::Transport::Tls(tls) = &mut args.transport {
            tls.workers.start = crate::cli::Start::Off;
        }
    });
    assert_eq!(fixture.current_worker_addr(), None);
    assert_eq!(fixture.current_worker_enroll_addr(), None);

    assert_eq!(
        fixture.apply_live_checked(&patch_render_computers(true)),
        Ok(true)
    );
    let opened = fixture
        .current_worker_addr()
        .expect("the worker port opens");
    assert!(
        opened.ip().is_loopback(),
        "on the configured bind: {opened}"
    );
    let bundle = fixture.bundle("render-late", PeerRole::Worker);
    let _joined = join_in_thread(&fixture, opened, &bundle);
    assert!(wait_for(WAIT, || joined_workers(&fixture) == 1));
}

/// A handshake that the switch let in, listed after the switch went off, is refused by the check
/// after listing; no sweep runs here, so the refusal can only come from that check.
#[test]
fn a_handshake_listed_after_the_certificate_switch_went_off_is_refused() {
    let fixture = ServerFixture::coordinator_with("access-any-race", FAST_LIVENESS, |args| {
        args.transport = crate::test_support::server::ephemeral_tls(true);
    });
    let stranger = fixture.bundle("racer", PeerRole::Viewer);
    std::fs::write(crate::pki::viewer_allowlist_in(fixture.pki()), "")
        .expect("the list is emptied");
    let trust = fixture
        .access
        .trust_switch()
        .expect("a TLS coordinator has the switch");
    let flip = trust.clone();
    trust.on_next_trusted(move || flip.set(false));

    let mut client = tls_client(fixture.viewer_addr, &stranger);
    assert!(
        !viewer_is_welcome(&mut client),
        "the check after listing refuses it"
    );
    assert!(!trust.is_on(), "the switch went off during the handshake");
    assert_eq!(fixture.control.table().list(), Vec::new());
}

/// Shutdown waits for the two enrollment listeners: their ports are free when it returns.
#[test]
fn shutdown_frees_the_enrollment_ports() {
    let fixture = coordinator("access-shutdown");
    let viewer_enroll = fixture.current_viewer_enroll_addr().expect("pairing is on");
    let worker_enroll = fixture
        .current_worker_enroll_addr()
        .expect("render computer pairing is on");
    let _ = fixture.shutdown(Duration::from_secs(20));
    assert!(TcpListener::bind(viewer_enroll).is_ok());
    assert!(TcpListener::bind(worker_enroll).is_ok());
}
