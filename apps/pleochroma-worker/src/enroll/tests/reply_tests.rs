// The replies of the enrollment listener are written under one absolute deadline for the whole
// reply, not under a write bound that restarts with every write.

use super::{DuplexHalf, loopback_peer};
use crate::{
    blocks::{clock::Clock, deadline_stream::TimeoutWrite},
    enroll::{
        connection::{
            AppendFn, ENROLL_REPLY_TIMEOUT, handle_enroll_connection, handle_enroll_connection_on,
        },
        registry::EnrollRegistry,
    },
    pki,
    test_support::{TempDir, clock::ManualClock},
};
use pleochroma_net::{
    enroll::{EnrollRequest, EnrollResponse},
    messages::{PeerRole, write_message},
    token,
};
use std::{
    io::{self, Cursor, Read, Write},
    time::Duration,
};

fn claim_request(token_text: &str) -> Vec<u8> {
    let decoded = token::decode(token_text).unwrap();
    let mut input = Vec::new();
    write_message(
        &mut input,
        &EnrollRequest::Claim {
            secret: *decoded.secret,
        },
    )
    .unwrap();
    input
}

/// A peer that takes one byte per `interval` of manual time and honours the write timeout armed
/// on it like a socket does: a timeout shorter than the interval ends the write.
struct Trickle<'a> {
    clock: &'a ManualClock,
    interval: Duration,
    input: Cursor<Vec<u8>>,
    write_timeout: Option<Duration>,
    taken: usize,
}

impl Read for Trickle<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for Trickle<'_> {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        if self
            .write_timeout
            .is_some_and(|bound| bound < self.interval)
        {
            self.clock.advance(self.write_timeout.unwrap_or_default());
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.clock.advance(self.interval);
        self.taken += 1;
        Ok(1)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl TimeoutWrite for Trickle<'_> {
    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        self.write_timeout = timeout;
        Ok(())
    }
}

/// A peer that takes one byte per second turns a claimed reply of several kilobytes into a
/// write of hours: no single write is slow, but the whole reply is. The write ends `TimedOut` at
/// the one deadline of the reply, after the bytes the deadline allows, the bound is put back, and
/// the claim is rolled back so the device can try again. Fails when the reply is written under a
/// bound that restarts with every write (a plain `write_message` on the stream).
#[test]
fn a_claimed_reply_written_to_a_peer_that_trickles_ends_at_the_deadline_of_the_whole_reply() {
    let temp = TempDir::new("reply-trickle");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let allowlist = dir.join(pki::VIEWER_ALLOWLIST_FILE);
    let registry = EnrollRegistry::new();
    let events = registry.subscribe();
    let issued = registry
        .issue_for_role(&dir, "phone", PeerRole::Viewer)
        .unwrap();
    let clock = ManualClock::new();
    let started = clock.now();
    let mut peer = Trickle {
        clock: &clock,
        interval: Duration::from_secs(1),
        input: Cursor::new(claim_request(&issued.token)),
        write_timeout: None,
        taken: 0,
    };
    let append: &AppendFn = &|path, fingerprint, label, end| {
        pleochroma_net::tls::append_to_allowlist_until(path, fingerprint, label, Some(end))
            .map_err(|e| e.to_string())
    };

    let error = handle_enroll_connection_on(
        &mut peer,
        &registry,
        &dir,
        Some(&allowlist),
        Some(loopback_peer()),
        append,
        &clock,
    )
    .expect_err("the deadline of the reply ends the write");

    assert!(error.contains("deadline exceeded"), "{error}");
    assert_eq!(
        clock.now() - started,
        ENROLL_REPLY_TIMEOUT,
        "ended at the deadline, no later"
    );
    assert_eq!(
        peer.taken,
        usize::try_from(ENROLL_REPLY_TIMEOUT.as_secs()).unwrap(),
        "one byte per second until the deadline"
    );
    assert_eq!(
        peer.write_timeout,
        Some(ENROLL_REPLY_TIMEOUT),
        "the bound is back"
    );
    let listed = if allowlist.exists() {
        pleochroma_net::tls::Allowlist::load(&allowlist)
            .unwrap()
            .len()
    } else {
        0
    };
    assert_eq!(listed, 0, "the undelivered claim is not listed");
    assert!(
        events.try_recv().is_err(),
        "no event for an undelivered claim"
    );
}

/// Every reply is armed with the time left of its deadline (never more than the reply budget) and
/// the budget is put back at the end: the claimed reply, a refusal and a failed claim alike.
/// Fails when a reply is written without the deadline (no write timeout is armed at all).
#[test]
fn every_enrollment_reply_arms_the_deadline_and_puts_the_bound_back() {
    let temp = TempDir::new("reply-armed");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();
    let issued = registry
        .issue_for_role(&dir, "phone", PeerRole::Viewer)
        .unwrap();

    let mut claimed = DuplexHalf::new(claim_request(&issued.token));
    handle_enroll_connection(&mut claimed, &registry, &dir, None, Some(loopback_peer())).unwrap();
    let reply: EnrollResponse =
        pleochroma_net::messages::read_message(&mut Cursor::new(claimed.out.clone())).unwrap();
    assert!(matches!(reply, EnrollResponse::Claimed { .. }), "{reply:?}");
    assert_armed_within_the_budget(&claimed);

    // The same code again: a failed claim.
    let mut failed = DuplexHalf::new(claim_request(&issued.token));
    handle_enroll_connection(&mut failed, &registry, &dir, None, Some(loopback_peer())).unwrap();
    assert_armed_within_the_budget(&failed);

    // An `Issue` without the operator secret: a refusal.
    let mut input = Vec::new();
    write_message(&mut input, &EnrollRequest::Issue { name: "x".into() }).unwrap();
    let mut refused = DuplexHalf::new(input);
    handle_enroll_connection(&mut refused, &registry, &dir, None, Some(loopback_peer())).unwrap();
    assert_armed_within_the_budget(&refused);
}

/// A claim lists the certificate with the end of the certificate it handed out, so the status can
/// warn before the device stops working. Fails when the claim appends the fingerprint without the
/// end (the entry then has none).
#[test]
fn a_claim_lists_the_certificate_with_its_end() {
    let temp = TempDir::new("reply-end");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let allowlist = dir.join(pki::VIEWER_ALLOWLIST_FILE);
    let registry = EnrollRegistry::new();
    let issued = registry
        .issue_for_role(&dir, "phone", PeerRole::Viewer)
        .unwrap();
    let mut duplex = DuplexHalf::new(claim_request(&issued.token));

    handle_enroll_connection(
        &mut duplex,
        &registry,
        &dir,
        Some(&allowlist),
        Some(loopback_peer()),
    )
    .unwrap();

    let reply: EnrollResponse =
        pleochroma_net::messages::read_message(&mut Cursor::new(duplex.out)).unwrap();
    let EnrollResponse::Claimed {
        client_cert_pem, ..
    } = reply
    else {
        panic!("a claimed bundle, got {reply:?}");
    };
    let end = pki::role::certificate_not_after(&super::rustls_pemfile_cert(&client_cert_pem))
        .unwrap()
        .unix_timestamp();
    let list = pleochroma_net::tls::Allowlist::load(&allowlist).unwrap();
    assert_eq!(list.entries().len(), 1);
    assert_eq!(list.entries()[0].not_after, Some(end));
    assert_eq!(list.entries()[0].name.as_deref(), Some("phone"));
}

fn assert_armed_within_the_budget(stream: &DuplexHalf) {
    assert_eq!(
        stream.write_timeouts.last(),
        Some(&Some(ENROLL_REPLY_TIMEOUT)),
        "the budget is put back at the end: {:?}",
        stream.write_timeouts
    );
    assert!(
        stream
            .write_timeouts
            .iter()
            .all(|bound| bound.is_some_and(|bound| bound <= ENROLL_REPLY_TIMEOUT)),
        "every write is armed with at most the reply budget: {:?}",
        stream.write_timeouts
    );
}
