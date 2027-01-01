// A claim whose reply cannot be written is rolled back: no allowlist line, no event, and
// the code stays valid.

use super::{BrokenReply, DuplexHalf, claim_via_handler, loopback_peer};
use crate::{
    enroll::{
        connection::{handle_enroll_connection, handle_enroll_connection_with},
        registry::EnrollRegistry,
    },
    pki,
    test_support::TempDir,
};
use pleochroma_net::{
    enroll::{EnrollRequest, EnrollResponse},
    tls::Fingerprint,
    token,
};
use std::path::Path;

fn claim_request(token_text: &str) -> Vec<u8> {
    let decoded = token::decode(token_text).unwrap();
    let mut input = Vec::new();
    pleochroma_net::messages::write_message(
        &mut input,
        &EnrollRequest::Claim {
            secret: *decoded.secret,
        },
    )
    .unwrap();
    input
}

/// How many fingerprints the allowlist at `path` holds (0 when the file is gone).
fn listed(path: &Path) -> usize {
    if path.exists() {
        pleochroma_net::tls::Allowlist::load(path).unwrap().len()
    } else {
        0
    }
}

#[test]
fn a_claim_whose_reply_cannot_be_written_is_not_listed_and_sends_no_event() {
    let temp = TempDir::new("rollback-no-listing");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let allowlist = dir.join(pki::VIEWER_ALLOWLIST_FILE);
    let registry = EnrollRegistry::new();
    let events = registry.subscribe();
    let issued = registry
        .issue_for_role(&dir, "phone", pleochroma_net::messages::PeerRole::Viewer)
        .unwrap();

    let result = handle_enroll_connection(
        BrokenReply::new(claim_request(&issued.token)),
        &registry,
        &dir,
        Some(&allowlist),
        Some(loopback_peer()),
    );

    assert!(result.is_err(), "the failed write is reported");
    assert_eq!(listed(&allowlist), 0, "no ghost device on the allowlist");
    assert!(
        events.try_recv().is_err(),
        "no paired event for a device that never got its certificate"
    );
}

/// A peer that looks at the allowlist when the first byte of the reply reaches it.
struct LooksAtTheList<'a> {
    input: std::io::Cursor<Vec<u8>>,
    allowlist: &'a Path,
    listed_at_first_byte: Option<usize>,
}

impl std::io::Read for LooksAtTheList<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.input.read(buf)
    }
}

impl std::io::Write for LooksAtTheList<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let now = listed(self.allowlist);
        self.listed_at_first_byte.get_or_insert(now);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl crate::blocks::deadline_stream::TimeoutWrite for LooksAtTheList<'_> {
    fn set_write_timeout(&mut self, _: Option<std::time::Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

/// Fails when the certificate leaves before its allowlist line is written (the device
/// could then connect and be refused).
#[test]
fn the_allowlist_line_is_on_disk_when_the_claim_reply_starts() {
    let temp = TempDir::new("rollback-line-first");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let allowlist = dir.join(pki::VIEWER_ALLOWLIST_FILE);
    let registry = EnrollRegistry::new();
    let issued = registry
        .issue_for_role(&dir, "phone", pleochroma_net::messages::PeerRole::Viewer)
        .unwrap();
    let mut peer = LooksAtTheList {
        input: std::io::Cursor::new(claim_request(&issued.token)),
        allowlist: &allowlist,
        listed_at_first_byte: None,
    };

    handle_enroll_connection(
        &mut peer,
        &registry,
        &dir,
        Some(&allowlist),
        Some(loopback_peer()),
    )
    .unwrap();

    assert_eq!(peer.listed_at_first_byte, Some(1));
}

/// The text `run` logs on this thread.
fn logged(run: impl FnOnce()) -> String {
    use std::sync::{Arc, Mutex};
    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let sink = Sink::default();
    let writer = sink.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish();
    tracing::subscriber::with_default(subscriber, run);
    String::from_utf8(sink.0.lock().unwrap().clone()).unwrap()
}

/// Fails when a rolled-back pairing keeps its line or is rolled back without a word.
#[test]
fn a_reply_that_cannot_be_written_takes_the_line_away_and_says_so() {
    let temp = TempDir::new("rollback-logged");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let allowlist = dir.join(pki::VIEWER_ALLOWLIST_FILE);
    let registry = EnrollRegistry::new();
    let issued = registry
        .issue_for_role(&dir, "phone", pleochroma_net::messages::PeerRole::Viewer)
        .unwrap();

    let log = logged(|| {
        handle_enroll_connection(
            BrokenReply::new(claim_request(&issued.token)),
            &registry,
            &dir,
            Some(&allowlist),
            Some(loopback_peer()),
        )
        .expect_err("the reply cannot be written");
    });

    assert!(log.contains("the pairing was rolled back"), "{log}");
    assert_eq!(listed(&allowlist), 0);
}

#[test]
fn a_code_whose_reply_could_not_be_written_can_be_claimed_again() {
    let temp = TempDir::new("rollback-claim-again");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let allowlist = dir.join(pki::VIEWER_ALLOWLIST_FILE);
    let registry = EnrollRegistry::new();
    let events = registry.subscribe();
    let issued = registry
        .issue_for_role(&dir, "phone", pleochroma_net::messages::PeerRole::Viewer)
        .unwrap();
    let _ = handle_enroll_connection(
        BrokenReply::new(claim_request(&issued.token)),
        &registry,
        &dir,
        Some(&allowlist),
        Some(loopback_peer()),
    );

    let reply = claim_via_handler(
        &registry,
        &dir,
        Some(&allowlist),
        &issued.token,
        loopback_peer(),
    );

    assert!(matches!(reply, EnrollResponse::Claimed { .. }), "{reply:?}");
    assert_eq!(listed(&allowlist), 1, "the second claim is listed once");
    let event = events
        .try_recv()
        .expect("one event for the delivered claim");
    assert_eq!(event.id, issued.id);
    assert!(events.try_recv().is_err(), "exactly one event");
}

#[test]
fn a_claim_whose_allowlist_append_fails_is_refused_and_the_code_stays_valid() {
    let temp = TempDir::new("rollback-append-fails");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let allowlist = dir.join(pki::VIEWER_ALLOWLIST_FILE);
    let registry = EnrollRegistry::new();
    let events = registry.subscribe();
    let issued = registry
        .issue_for_role(&dir, "phone", pleochroma_net::messages::PeerRole::Viewer)
        .unwrap();
    let mut duplex = DuplexHalf::new(claim_request(&issued.token));

    let result = handle_enroll_connection_with(
        &mut duplex,
        &registry,
        &dir,
        Some(&allowlist),
        Some(loopback_peer()),
        &|_: &Path, _: &Fingerprint, _: &str, _: i64| Err("disk full".to_string()),
    );

    assert!(result.is_err(), "the failure is reported");
    let reply: EnrollResponse =
        pleochroma_net::messages::read_message(&mut std::io::Cursor::new(duplex.out)).unwrap();
    assert!(matches!(reply, EnrollResponse::ClaimFailed), "{reply:?}");
    assert!(events.try_recv().is_err(), "no event for a refused claim");

    // The code was not spent: the device claims again once the disk works.
    let again = claim_via_handler(
        &registry,
        &dir,
        Some(&allowlist),
        &issued.token,
        loopback_peer(),
    );
    assert!(matches!(again, EnrollResponse::Claimed { .. }), "{again:?}");
    assert_eq!(listed(&allowlist), 1);
}

#[test]
fn a_delivered_claim_sends_its_event_only_after_the_reply_was_written() {
    let temp = TempDir::new("rollback-event-after-write");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();
    let events = registry.subscribe();
    let issued = registry
        .issue_for_role(&dir, "phone", pleochroma_net::messages::PeerRole::Viewer)
        .unwrap();
    let mut duplex = DuplexHalf::new(claim_request(&issued.token));

    handle_enroll_connection(&mut duplex, &registry, &dir, None, Some(loopback_peer())).unwrap();

    assert!(!duplex.out.is_empty(), "the reply was written");
    assert!(events.try_recv().is_ok(), "and the event follows");
}

#[test]
fn a_restored_code_is_refused_once_pairing_is_switched_off() {
    let temp = TempDir::new("rollback-closed");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();
    let issued = registry
        .issue_for_role(&dir, "phone", pleochroma_net::messages::PeerRole::Viewer)
        .unwrap();
    let decoded = token::decode(&issued.token).unwrap();
    let claimed = registry.claim(&decoded.secret).expect("claim");
    registry.close();

    assert!(
        !registry.restore(claimed),
        "a closed registry takes no code back"
    );
    registry.reopen();
    assert!(registry.claim(&decoded.secret).is_none());
}
