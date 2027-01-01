//! The event thread of the control state: claims, expiry of pairing codes and the start of
//! the thread. The pump is driven by hand (`pump_once` with a given clock), so no test waits
//! for the real clock, except the one that proves the thread wakes without polling.

use super::{
    events::EventHub,
    pairing::{PairingEndpoint, TokenRecord},
    state::{ControlParts, ControlState, run_pump},
    table::ConnectionTable,
};
use crate::{
    blocks::thread_start::{RefusingThreads, spawn_named},
    enroll::{ClaimEvent, EnrollRegistry, TokenId as EnrollTokenId},
    pki,
    test_support::TempDir,
};
use pleochroma_net::{
    admin::status::{CoordinatorEvent, PendingToken, TokenId},
    messages::PeerRole,
    tls::fingerprint_to_hex,
};
use std::{
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

fn parts(
    pki_dir: Option<std::path::PathBuf>,
    viewer: Option<Arc<EnrollRegistry>>,
    worker: Option<Arc<EnrollRegistry>>,
) -> ControlParts {
    ControlParts {
        pki_dir,
        viewer_registry: viewer,
        worker_registry: worker,
        allowlists: Vec::new(),
        remote_admin: false,
    }
}

fn record(id: u64, role: PeerRole, enroll_id: u64, expires: Instant) -> TokenRecord {
    TokenRecord {
        id: TokenId(id),
        role,
        enroll_id: EnrollTokenId(enroll_id),
        expires,
        name: format!("Device {id}"),
        expires_unix: 1_700_000_060,
    }
}

fn claim(enroll_id: u64, role: PeerRole, fingerprint: u8, peer: SocketAddr) -> ClaimEvent {
    ClaimEvent {
        id: EnrollTokenId(enroll_id),
        role,
        name: format!("{role:?}"),
        fingerprint: [fingerprint; 32],
        peer,
    }
}

#[test]
fn a_claimed_monitor_code_leaves_the_book_and_is_reported() {
    let (control, _queue) = ControlState::without_thread(parts(None, None, None));
    let events = control.events();
    let peer: SocketAddr = "192.168.178.42:5000".parse().unwrap();
    let later = Instant::now() + Duration::from_secs(1);
    control.inner.lock_tokens().push(record(
        5,
        PeerRole::Monitor,
        21,
        later + Duration::from_secs(60),
    ));

    control.inner.pump_once(
        vec![(PeerRole::Viewer, claim(21, PeerRole::Monitor, 8, peer))],
        later,
    );

    assert_eq!(
        events.try_recv().unwrap(),
        CoordinatorEvent::TokenClaimed {
            id: Some(TokenId(5)),
            role: PeerRole::Monitor,
            fingerprint: fingerprint_to_hex(&[8; 32]),
            peer
        }
    );
    assert!(control.inner.lock_tokens().is_empty());
}

/// The claim event names the code that was used (the pairing dialogs match it); a
/// claim of a code this API never issued carries no id, and leaves other codes alone.
#[test]
fn the_pump_publishes_the_id_of_the_claimed_code() {
    let (control, _queue) = ControlState::without_thread(parts(None, None, None));
    let events = control.events();
    let peer: SocketAddr = "192.168.178.43:5001".parse().unwrap();
    let later = Instant::now() + Duration::from_secs(1);
    control.inner.lock_tokens().push(record(
        9,
        PeerRole::Worker,
        31,
        later + Duration::from_secs(60),
    ));

    control.inner.pump_once(
        vec![
            (PeerRole::Worker, claim(31, PeerRole::Worker, 4, peer)),
            (PeerRole::Worker, claim(77, PeerRole::Worker, 5, peer)),
        ],
        later,
    );

    assert_eq!(
        events.try_recv().unwrap(),
        CoordinatorEvent::TokenClaimed {
            id: Some(TokenId(9)),
            role: PeerRole::Worker,
            fingerprint: fingerprint_to_hex(&[4; 32]),
            peer
        }
    );
    assert_eq!(
        events.try_recv().unwrap(),
        CoordinatorEvent::TokenClaimed {
            id: None,
            role: PeerRole::Worker,
            fingerprint: fingerprint_to_hex(&[5; 32]),
            peer
        }
    );
    assert!(control.inner.lock_tokens().is_empty());
}

/// A code record names its role (not a "side"); an admin code belongs to the
/// viewer registry, so a claim from the worker registry with the same enrollment id does not
/// take it, and the claim from the viewer registry does.
#[test]
fn a_code_record_is_matched_by_the_registry_its_role_belongs_to() {
    let (control, _queue) = ControlState::without_thread(parts(None, None, None));
    let events = control.events();
    let peer: SocketAddr = "192.168.178.44:5002".parse().unwrap();
    let later = Instant::now() + Duration::from_secs(1);
    control.inner.lock_tokens().push(record(
        12,
        PeerRole::Admin,
        40,
        later + Duration::from_secs(60),
    ));

    control.inner.pump_once(
        vec![(PeerRole::Worker, claim(40, PeerRole::Worker, 6, peer))],
        later,
    );
    assert!(matches!(
        events.try_recv().unwrap(),
        CoordinatorEvent::TokenClaimed { id: None, .. }
    ));
    assert_eq!(
        control.inner.lock_tokens().len(),
        1,
        "the admin code is still waiting"
    );

    control.inner.pump_once(
        vec![(PeerRole::Viewer, claim(40, PeerRole::Admin, 7, peer))],
        later,
    );
    assert!(matches!(
        events.try_recv().unwrap(),
        CoordinatorEvent::TokenClaimed {
            id: Some(TokenId(12)),
            role: PeerRole::Admin,
            ..
        }
    ));
    assert!(control.inner.lock_tokens().is_empty());
}

/// The state has no thread of its own here, so the claim, then the expiry, are the
/// only events and always in this order.
#[test]
fn claims_are_forwarded_and_expired_codes_reported() {
    let (control, _queue) = ControlState::without_thread(parts(None, None, None));
    let events = control.events();
    let peer: SocketAddr = "192.168.178.42:5000".parse().unwrap();
    let now = Instant::now();
    {
        let mut tokens = control.inner.lock_tokens();
        tokens.push(record(
            1,
            PeerRole::Viewer,
            11,
            now + Duration::from_secs(60),
        ));
        tokens.push(record(2, PeerRole::Viewer, 12, now));
    }

    control.inner.pump_once(
        vec![(PeerRole::Viewer, claim(11, PeerRole::Viewer, 7, peer))],
        now + Duration::from_millis(1),
    );

    assert_eq!(
        events.try_recv().unwrap(),
        CoordinatorEvent::TokenClaimed {
            id: Some(TokenId(1)),
            role: PeerRole::Viewer,
            fingerprint: fingerprint_to_hex(&[7; 32]),
            peer
        }
    );
    assert_eq!(
        events.try_recv().unwrap(),
        CoordinatorEvent::TokenExpired { id: TokenId(2) }
    );
    assert!(events.try_recv().is_err());
    assert!(
        control.inner.lock_tokens().is_empty(),
        "a claimed and an expired code both leave the book"
    );
}

/// A code that ran out is removed from its enrollment registry too, so the key and
/// certificate minted for it do not stay in memory until the next pairing.
#[test]
fn an_expired_code_leaves_the_enrollment_registry() {
    let dir = TempDir::new("expiry-registry");
    pki::init(dir.path()).unwrap();
    let registry = Arc::new(EnrollRegistry::new());
    let (control, _queue) = ControlState::without_thread(parts(
        Some(dir.path().to_path_buf()),
        Some(Arc::clone(&registry)),
        None,
    ));
    let endpoint = PairingEndpoint {
        serve: "127.0.0.1:7878".parse().unwrap(),
        enroll: "127.0.0.1:7879".parse().unwrap(),
    };
    let issued = control
        .issue(PeerRole::Viewer, "Attic", Some(endpoint))
        .unwrap();
    let (enroll_id, expires) = {
        let tokens = control.inner.lock_tokens();
        (tokens[0].enroll_id, tokens[0].expires)
    };
    assert_eq!(control.pending_tokens().len(), 1);
    let events = control.events();

    control
        .inner
        .pump_once(Vec::new(), expires + Duration::from_millis(1));

    assert_eq!(
        events.try_recv().unwrap(),
        CoordinatorEvent::TokenExpired { id: issued.id }
    );
    assert!(
        !registry.remove(enroll_id),
        "the registry no longer holds the expired code"
    );
}

/// The next expiry is known, so the thread sleeps exactly that long; without a code
/// there is nothing to wait for.
#[test]
fn the_wait_is_the_time_to_the_next_expiry() {
    let (control, _queue) = ControlState::without_thread(parts(None, None, None));
    let now = Instant::now();
    assert_eq!(control.inner.until_next_expiry(now), None);
    {
        let mut tokens = control.inner.lock_tokens();
        tokens.push(record(
            1,
            PeerRole::Viewer,
            11,
            now + Duration::from_secs(90),
        ));
        tokens.push(record(
            2,
            PeerRole::Viewer,
            12,
            now + Duration::from_secs(30),
        ));
    }
    assert_eq!(
        control.inner.until_next_expiry(now),
        Some(Duration::from_secs(30))
    );
    assert_eq!(
        control
            .inner
            .until_next_expiry(now + Duration::from_secs(45)),
        Some(Duration::ZERO),
        "a code that is past is due at once"
    );
}

/// The thread blocks on its queue. A code that is already due is reported after one
/// wake-up, with no polling in between, and the thread ends when the state is dropped.
#[test]
fn the_event_thread_wakes_for_a_due_code_and_ends_with_the_state() {
    let (control, queue) = ControlState::without_thread(parts(None, None, None));
    let events = control.events();
    let weak = Arc::downgrade(&control.inner);
    let thread = spawn_named("pump-test", move || run_pump(&weak, &queue)).expect("a thread");

    control
        .inner
        .lock_tokens()
        .push(record(4, PeerRole::Viewer, 14, Instant::now()));
    control.inner.wake_pump();

    // A generous bound only so a broken wake-up fails the test instead of hanging it.
    let event = events
        .recv_timeout(Duration::from_secs(60))
        .expect("the due code is reported");
    assert_eq!(event, CoordinatorEvent::TokenExpired { id: TokenId(4) });

    drop(control);
    thread.join().expect("the thread ends with the state");
}

/// A thread that cannot be started is an error of the constructor, so `serve` does not
/// run on with no claims forwarded and no code expiring.
#[test]
fn a_refused_event_thread_fails_the_start() {
    let hub = EventHub::new();
    let table = ConnectionTable::new(hub.clone());
    let started = ControlState::with_table_using(
        parts(None, None, None),
        hub,
        table,
        &RefusingThreads::always(),
    );
    let Err(message) = started else {
        panic!("the state started without its thread");
    };
    assert!(message.contains("event thread did not start"), "{message}");
}

/// With a thread that starts, the state is returned.
#[test]
fn a_started_event_thread_returns_the_state() {
    let hub = EventHub::new();
    let table = ConnectionTable::new(hub.clone());
    let control =
        ControlState::with_table(parts(None, None, None), hub, table).expect("the thread starts");
    assert_eq!(control.pending_tokens(), [] as [PendingToken; 0]);
}
