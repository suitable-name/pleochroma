// EnrollRegistry: pure in-memory, no network.

use crate::{
    enroll::{MAX_PENDING, registry::EnrollRegistry},
    pki,
    test_support::{TempDir, clock::ManualClock},
};
use pleochroma_net::token;
use std::{sync::Arc, time::Duration};
use subtle::ConstantTimeEq;

#[test]
fn a_valid_token_claims_exactly_once() {
    let temp = TempDir::new("claim-once");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();

    let (encoded, _ttl) = registry
        .issue_with_ttl(&dir, "laptop", Duration::from_secs(60))
        .unwrap();
    let decoded = token::decode(&encoded).unwrap();

    let first = registry.claim(&decoded.secret);
    assert!(first.is_some(), "a fresh token must claim successfully");
    assert_eq!(first.unwrap().name, "laptop");

    let second = registry.claim(&decoded.secret);
    assert!(second.is_none(), "the same secret must not claim twice");
}

#[test]
fn an_expired_token_fails_and_the_pending_record_is_gone() {
    let temp = TempDir::new("expired");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let clock = Arc::new(ManualClock::new());
    let registry = EnrollRegistry::new().with_clock(clock.clone());

    let (encoded, _ttl) = registry
        .issue_with_ttl(&dir, "laptop", Duration::from_secs(60))
        .unwrap();
    let decoded = token::decode(&encoded).unwrap();

    clock.advance(Duration::from_secs(61));

    assert!(registry.claim(&decoded.secret).is_none());
    assert_eq!(
        registry.pending.lock().unwrap().len(),
        0,
        "the expired record must have been swept, not merely failed to match"
    );
}

#[test]
fn a_restored_code_keeps_its_original_expiry_and_is_refused_after_it() {
    let temp = TempDir::new("restore-expiry");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let clock = Arc::new(ManualClock::new());
    let registry = EnrollRegistry::new().with_clock(clock.clone());
    let (encoded, _ttl) = registry
        .issue_with_ttl(&dir, "laptop", Duration::from_secs(60))
        .unwrap();
    let decoded = token::decode(&encoded).unwrap();

    // Claimed at 50 s and put back: it is claimable again, but only until the original 60 s.
    clock.advance(Duration::from_secs(50));
    let claimed = registry.claim(&decoded.secret).expect("claim");
    assert!(
        registry.restore(claimed),
        "within its lifetime it comes back"
    );
    clock.advance(Duration::from_secs(5));
    let again = registry
        .claim(&decoded.secret)
        .expect("claimable again at 55 s");
    assert!(registry.restore(again));
    clock.advance(Duration::from_secs(6));

    assert!(
        registry.claim(&decoded.secret).is_none(),
        "the restored code expired at its original 60 s, not 60 s after the restore"
    );
}

#[test]
fn a_code_that_expired_while_it_was_claimed_is_not_restored() {
    let temp = TempDir::new("restore-expired");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let clock = Arc::new(ManualClock::new());
    let registry = EnrollRegistry::new().with_clock(clock.clone());
    let (encoded, _ttl) = registry
        .issue_with_ttl(&dir, "laptop", Duration::from_secs(60))
        .unwrap();
    let claimed = registry
        .claim(&token::decode(&encoded).unwrap().secret)
        .expect("claim");

    clock.advance(Duration::from_secs(61));

    assert!(
        !registry.restore(claimed),
        "an expired code is not put back"
    );
}

#[test]
fn a_wrong_token_fails_and_does_not_consume_the_pending_record() {
    let temp = TempDir::new("wrong-token");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();

    let (encoded, _ttl) = registry
        .issue_with_ttl(&dir, "laptop", Duration::from_secs(60))
        .unwrap();
    let real = token::decode(&encoded).unwrap();

    let mut wrong_secret = *real.secret;
    wrong_secret[0] ^= 0xFF;
    assert!(registry.claim(&wrong_secret).is_none());
    assert_eq!(
        registry.pending.lock().unwrap().len(),
        1,
        "a wrong secret must not consume the real pending record"
    );

    // The real secret still claims successfully afterward.
    assert!(registry.claim(&real.secret).is_some());
}

#[test]
fn issue_refuses_once_the_pending_cap_is_reached() {
    let temp = TempDir::new("cap");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();

    for i in 0..MAX_PENDING {
        registry
            .issue_with_ttl(&dir, &format!("viewer-{i}"), Duration::from_secs(60))
            .unwrap();
    }
    let err = registry
        .issue_with_ttl(&dir, "one-too-many", Duration::from_secs(60))
        .unwrap_err()
        .to_string();
    assert!(err.contains("already pending"), "{err}");
}

/// Issuing must sanitize `name` the same way
/// `pleochroma_net::tls::append_to_allowlist` sanitizes an allowlist label -- an
/// operator-supplied `--name`/enrollment `name` containing `\r`/`\n`/`#` must not be
/// able to inject a stray allowlist line once this enrollment is claimed.
///
/// The old expectation was the bare `sanitize_allowlist_label` text; with the shared name rule
/// the text is also cut to `MAX_NAME_BYTES` (this name is longer), so the test is updated, not
/// the code.
#[test]
fn issue_sanitizes_a_name_containing_line_breaks_and_a_comment_marker() {
    let temp = TempDir::new("issue-sanitizes-name");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();

    let evil_name =
        "laptop\r\ndeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeef  # not trusted";
    let (encoded, _ttl) = registry
        .issue_with_ttl(&dir, evil_name, Duration::from_secs(60))
        .unwrap();
    let decoded = token::decode(&encoded).unwrap();

    let claimed = registry
        .claim(&decoded.secret)
        .expect("a fresh token must claim successfully");
    assert!(!claimed.name.contains('\r'));
    assert!(!claimed.name.contains('\n'));
    assert!(!claimed.name.contains('#'));
    assert!(
        claimed.name.starts_with("laptop__deadbeef"),
        "{}",
        claimed.name
    );
    assert!(claimed.name.len() <= pleochroma_net::pairing::MAX_NAME_BYTES);
}

// Would fail if the name rule stopped cutting at a character boundary (a byte cut would panic or
// leave invalid text) or stopped capping the length.
#[test]
fn issue_cuts_a_long_name_to_the_limit_on_a_character_boundary() {
    let temp = TempDir::new("issue-long-name");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();
    // Two bytes per character, 200 bytes in all.
    let long = "\u{e4}".repeat(100);

    let (encoded, _ttl) = registry
        .issue_with_ttl(&dir, &long, Duration::from_secs(60))
        .unwrap();
    let claimed = registry
        .claim(&token::decode(&encoded).unwrap().secret)
        .expect("a fresh token claims");

    assert_eq!(
        claimed.name,
        "\u{e4}".repeat(pleochroma_net::pairing::MAX_NAME_BYTES / 2)
    );
}

// Would fail if control characters other than CR, LF and `#` reached the certificate name.
#[test]
fn issue_drops_control_characters_and_refuses_a_name_that_is_only_such() {
    let temp = TempDir::new("issue-control-name");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();

    let (encoded, _ttl) = registry
        .issue_with_ttl(&dir, "lap\ttop\u{7} ", Duration::from_secs(60))
        .unwrap();
    let claimed = registry
        .claim(&token::decode(&encoded).unwrap().secret)
        .expect("a fresh token claims");
    assert_eq!(claimed.name, "laptop");

    let err = registry
        .issue_with_ttl(&dir, "\t\u{7}", Duration::from_secs(60))
        .unwrap_err()
        .to_string();
    assert!(err.contains("--name"), "{err}");
}

// Would fail if the cap were only checked after the certificate was minted: the folder below has
// no CA, so a mint would fail with a certificate error instead.
#[test]
fn a_full_table_refuses_before_any_certificate_is_minted() {
    let temp = TempDir::new("cap-before-mint");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();
    for i in 0..MAX_PENDING {
        registry
            .issue_with_ttl(&dir, &format!("viewer-{i}"), Duration::from_secs(60))
            .unwrap();
    }
    let no_ca = TempDir::new("cap-before-mint-no-ca");

    let err = registry
        .issue_with_ttl(no_ca.path(), "one-too-many", Duration::from_secs(60))
        .unwrap_err()
        .to_string();

    assert!(err.contains("already pending"), "{err}");
}

// Fails when the cap is checked only before the certificate is minted: another issue
// takes the last slot while this one mints, and both are registered.
#[test]
fn an_issue_that_loses_the_last_slot_while_it_mints_is_refused() {
    let temp = TempDir::new("cap-recheck");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();
    for i in 0..MAX_PENDING - 1 {
        registry
            .issue_with_ttl(&dir, &format!("viewer-{i}"), Duration::from_secs(60))
            .unwrap();
    }
    let taken = std::sync::atomic::AtomicBool::new(false);
    let inside = dir.clone();
    let registry =
        registry.with_after_mint(std::sync::Arc::new(move |registry: &EnrollRegistry| {
            if !taken.swap(true, std::sync::atomic::Ordering::SeqCst) {
                registry
                    .issue_with_ttl(&inside, "the last slot", Duration::from_secs(60))
                    .unwrap();
            }
        }));

    let err = registry
        .issue_with_ttl(&dir, "too late", Duration::from_secs(60))
        .unwrap_err()
        .to_string();

    assert!(err.contains("already pending"), "{err}");
    assert_eq!(registry.pending.lock().unwrap().len(), MAX_PENDING);
}

// A claim of one code among several removes that code only, and the others still claim: every
// entry is looked at, none is dropped on the way. (The comparison itself is timed nowhere here.)
#[test]
fn a_claim_of_one_of_several_pending_codes_removes_only_that_one() {
    let temp = TempDir::new("claim-one-of-three");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();
    let secrets: Vec<_> = (0..3)
        .map(|i| {
            let (encoded, _ttl) = registry
                .issue_with_ttl(&dir, &format!("box-{i}"), Duration::from_secs(60))
                .unwrap();
            token::decode(&encoded).unwrap().secret
        })
        .collect();

    assert!(registry.claim(&secrets[1]).is_some());

    assert!(registry.claim(&secrets[1]).is_none(), "single use");
    assert!(registry.claim(&secrets[0]).is_some());
    assert!(registry.claim(&secrets[2]).is_some());
}

// Would fail if the claim stopped at the first match (or the first mismatch): the work then
// depends on where the codes differ. The counter counts comparisons, not time.
#[test]
fn one_claim_compares_every_pending_code_whatever_matches() {
    let temp = TempDir::new("claim-compares-all");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();
    let secrets: Vec<_> = (0..5)
        .map(|i| {
            let (encoded, _ttl) = registry
                .issue_with_ttl(&dir, &format!("box-{i}"), Duration::from_secs(60))
                .unwrap();
            token::decode(&encoded).unwrap().secret
        })
        .collect();
    assert_eq!(registry.comparisons(), 0);

    // The first code, the last code, and a code nobody holds: five comparisons each time (the
    // table holds five, four, and four entries, as claims remove what matched).
    assert!(registry.claim(&secrets[0]).is_some());
    assert_eq!(registry.comparisons(), 5, "the match is first in the table");
    assert!(registry.claim(&secrets[4]).is_some());
    assert_eq!(
        registry.comparisons(),
        5 + 4,
        "the match is last in the table"
    );
    assert!(registry.claim(&[9u8; 32]).is_none());
    assert_eq!(registry.comparisons(), 5 + 4 + 3, "no match at all");
}

#[test]
fn the_constant_time_primitive_agrees_with_equality_on_match_and_mismatch() {
    // Timing itself isn't observable in a unit test; this pins down that the `ct_eq` mechanism
    // `EnrollRegistry::claim` uses agrees with `==` on match/mismatch.
    let a = [7u8; 32];
    let b = [7u8; 32];
    let c = {
        let mut x = [7u8; 32];
        x[31] ^= 1;
        x
    };
    assert!(bool::from(a.ct_eq(&b)));
    assert!(!bool::from(a.ct_eq(&c)));
}

// ---- Allow pairing off ----------------------------------------------------------

/// A closed registry (Allow pairing off) cancels what is pending, refuses to issue and refuses
/// every claim; reopened, it issues and claims again.
#[test]
fn a_closed_registry_issues_nothing_and_claims_nothing_until_it_reopens() {
    let temp = TempDir::new("closed-registry");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();
    let (encoded, _ttl) = registry
        .issue_with_ttl(&dir, "laptop", Duration::from_secs(60))
        .unwrap();
    let pending = token::decode(&encoded).unwrap();

    assert_eq!(registry.close(), 1, "the pending code is cancelled");
    assert!(registry.is_closed());
    assert!(
        registry.claim(&pending.secret).is_none(),
        "a cancelled code does not claim"
    );
    assert!(
        registry
            .issue_with_ttl(&dir, "phone", Duration::from_secs(60))
            .is_err(),
        "a closed registry issues nothing"
    );

    registry.reopen();
    assert!(!registry.is_closed());
    let (again, _ttl) = registry
        .issue_with_ttl(&dir, "phone", Duration::from_secs(60))
        .unwrap();
    let fresh = token::decode(&again).unwrap();
    assert!(registry.claim(&fresh.secret).is_some());
}

// ---- Per-token role, remove ------------------------------------------------------

#[test]
fn every_token_carries_the_role_it_was_issued_with() {
    use pleochroma_net::messages::PeerRole;
    let temp = TempDir::new("per-token-role");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new(); // a viewer registry
    // Another role's token is issued only where its claim can be listed.
    registry.register_allowlist(PeerRole::Worker, dir.join("allowlist-workers.txt"));

    let viewer = registry
        .issue_for_role(&dir, "phone", PeerRole::Viewer)
        .unwrap();
    let worker = registry
        .issue_for_role(&dir, "box", PeerRole::Worker)
        .unwrap();
    assert_ne!(viewer.id, worker.id);
    assert_eq!(worker.role, PeerRole::Worker);

    let worker_claim = registry
        .claim(&token::decode(&worker.token).unwrap().secret)
        .unwrap();
    assert_eq!(worker_claim.role, PeerRole::Worker);
    assert_eq!(worker_claim.id, worker.id);
    assert!(worker_claim.name.starts_with(pki::WORKER_CN_PREFIX));
    let viewer_claim = registry
        .claim(&token::decode(&viewer.token).unwrap().secret)
        .unwrap();
    assert_eq!(viewer_claim.role, PeerRole::Viewer);
    assert_eq!(viewer_claim.name, "phone");

    // Monitor and admin certificates enroll only once remote administration registered
    // their allowlists (see `monitor_and_admin_codes_need_their_registered_allowlists`).
    for role in [PeerRole::Monitor, PeerRole::Admin] {
        let err = registry.issue_for_role(&dir, "remote", role).unwrap_err();
        assert!(err.to_string().contains("switched on"), "{err}");
    }
    assert_eq!(registry.pending.lock().unwrap().len(), 0);
}

#[test]
fn remove_cancels_a_pending_token_once() {
    use pleochroma_net::messages::PeerRole;
    let temp = TempDir::new("remove");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();

    let keep = registry
        .issue_for_role(&dir, "keep", PeerRole::Viewer)
        .unwrap();
    let cancel = registry
        .issue_for_role(&dir, "cancel", PeerRole::Viewer)
        .unwrap();

    assert!(registry.remove(cancel.id));
    assert!(!registry.remove(cancel.id), "already removed");
    assert!(
        registry
            .claim(&token::decode(&cancel.token).unwrap().secret)
            .is_none(),
        "a cancelled token must not claim"
    );
    assert!(
        registry
            .claim(&token::decode(&keep.token).unwrap().secret)
            .is_some(),
        "the other token is untouched"
    );
    assert!(!registry.remove(keep.id), "claimed tokens are gone too");
}
