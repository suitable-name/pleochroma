// What makes the watch reissue, how it retries a failed reissue, and how
// a certificate is read for its addresses. Real CAs and certificates; the clock
// and the address lists are handed in, so nothing waits and nothing depends on the machine.

use super::{
    watch::{RENEW_BEFORE, next_retry_ticks},
    *,
};
use crate::test_support::TempDir;
use std::sync::{Arc, Mutex};
use time::Duration;

fn lan(addr: [u8; 4]) -> LanAddress {
    LanAddress {
        addr: Ipv4Addr::from(addr),
        interface: "Ethernet".into(),
        default_route: true,
        virtual_adapter: false,
    }
}

fn lans(addrs: &[[u8; 4]]) -> Vec<LanAddress> {
    addrs.iter().map(|a| lan(*a)).collect()
}

/// A CA and a server certificate for `addrs`, with the resolver that serves it.
fn served(label: &str, addrs: &[[u8; 4]]) -> (TempDir, Arc<SwappableCert>) {
    let dir = TempDir::new(label);
    pki::init(dir.path()).expect("make the CA");
    issue_server_certificate(&ServerFiles::in_dir(dir.path()), &[], &lans(addrs))
        .expect("issue the certificate");
    let key = load_certified_key(
        &dir.join(pki::SERVER_CERT_FILE),
        &dir.join(pki::SERVER_KEY_FILE),
    )
    .expect("load the pair");
    (dir, Arc::new(SwappableCert::new(key)))
}

type Seen = Arc<Mutex<Vec<CertificateSwap>>>;

fn recording_hook() -> (SwapHook, Seen) {
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let hook: SwapHook = Arc::new(move |swap: &CertificateSwap| {
        sink.lock().expect("hook log").push(swap.clone());
    });
    (hook, seen)
}

fn refresh_over(
    dir: &TempDir,
    resolver: &Arc<SwappableCert>,
    hook: SwapHook,
) -> CertificateRefresh {
    CertificateRefresh::new(
        ServerFiles::in_dir(dir.path()),
        Vec::new(),
        Arc::clone(resolver),
        hook,
    )
}

fn print_of(resolver: &SwappableCert) -> pleochroma_net::tls::Fingerprint {
    tls::fingerprint(&resolver.current().cert[0])
}

fn count(seen: &Seen) -> usize {
    seen.lock().expect("hook log").len()
}

// Would fail if the address check searched the certificate's bytes again: the name "cdef" holds
// the bytes of 99.100.101.102.
#[test]
fn bytes_of_an_address_inside_a_name_do_not_make_the_address_listed() {
    let dir = TempDir::new("bytes-in-name");
    pki::init(dir.path()).expect("make the CA");
    issue_server_certificate(
        &ServerFiles::in_dir(dir.path()),
        &["cdef".to_string()],
        &lans(&[[10, 20, 30, 40]]),
    )
    .expect("issue");
    let chain = tls::load_certs(&dir.join(pki::SERVER_CERT_FILE)).expect("load");
    let der = chain[0].as_ref();

    assert!(certificate_lists_addresses(
        der,
        &[Ipv4Addr::new(10, 20, 30, 40)]
    ));
    assert!(!certificate_lists_addresses(
        der,
        &[Ipv4Addr::new(99, 100, 101, 102)]
    ));
}

// Would fail if the fixed name counted when it is only the subject's Common Name.
#[test]
fn the_fixed_name_counts_only_as_a_subject_alternative_name() {
    let key = rcgen::KeyPair::generate().expect("key");
    let mut only_subject = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
    only_subject
        .distinguished_name
        .push(rcgen::DnType::CommonName, tls::COORDINATOR_TLS_NAME);
    let only_subject = only_subject.self_signed(&key).expect("sign");
    let with_san = rcgen::CertificateParams::new(vec![tls::COORDINATOR_TLS_NAME.to_string()])
        .expect("params")
        .self_signed(&key)
        .expect("sign");

    assert!(!certificate_has_fixed_name(only_subject.der().as_ref()));
    assert!(certificate_has_fixed_name(with_san.der().as_ref()));
}

// Would fail if `dedup` came back: it drops only neighbours.
#[test]
fn an_address_two_adapters_report_appears_once_even_when_they_are_not_adjacent() {
    let list = lans(&[[10, 0, 0, 7], [192, 168, 1, 20], [10, 0, 0, 7]]);

    assert_eq!(
        certificate_lan_addresses(&list),
        vec![Ipv4Addr::new(10, 0, 0, 7), Ipv4Addr::new(192, 168, 1, 20)]
    );
}

// Would fail if every change of the address set reissued the certificate.
#[test]
fn a_shrinking_address_set_reissues_nothing_and_still_tells_the_hook() {
    let (dir, resolver) = served("shrinks", &[[10, 0, 0, 7], [192, 168, 1, 20]]);
    let before = print_of(&resolver);
    let (hook, seen) = recording_hook();
    let mut refresh = refresh_over(&dir, &resolver, hook);

    assert!(
        !refresh
            .check(&lans(&[[10, 0, 0, 7], [192, 168, 1, 20]]))
            .unwrap()
    );
    assert_eq!(count(&seen), 0, "the first check only records the set");
    assert!(!refresh.check(&lans(&[[10, 0, 0, 7]])).unwrap());

    assert_eq!(print_of(&resolver), before, "nothing was reissued");
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].addresses, vec![Ipv4Addr::new(10, 0, 0, 7)]);
    assert!(!seen[0].certificate_replaced);
}

// Would fail if an address that returns to a listed one reissued the certificate.
#[test]
fn an_address_set_that_returns_to_listed_addresses_reissues_nothing() {
    let (dir, resolver) = served("returns", &[[10, 0, 0, 7], [192, 168, 1, 20]]);
    let before = print_of(&resolver);
    let (hook, seen) = recording_hook();
    let mut refresh = refresh_over(&dir, &resolver, hook);

    let both = lans(&[[10, 0, 0, 7], [192, 168, 1, 20]]);
    assert!(!refresh.check(&both).unwrap());
    assert!(!refresh.check(&lans(&[[10, 0, 0, 7]])).unwrap());
    assert!(!refresh.check(&both).unwrap());
    assert!(
        !refresh.check(&both).unwrap(),
        "an unchanged set tells nobody"
    );

    assert_eq!(print_of(&resolver), before);
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert!(seen.iter().all(|swap| !swap.certificate_replaced));
}

// Would fail if the first check told the hook about the address set it merely found.
#[test]
fn the_first_check_does_not_call_the_hook() {
    let (dir, resolver) = served("first-check", &[[10, 0, 0, 7]]);
    let (hook, seen) = recording_hook();
    let mut refresh = refresh_over(&dir, &resolver, hook);

    assert!(!refresh.check(&lans(&[[10, 0, 0, 7]])).unwrap());

    assert_eq!(count(&seen), 0);
}

fn hide_ca_key(dir: &TempDir) {
    std::fs::rename(dir.join(pki::CA_KEY_FILE), dir.join("ca.key.hidden")).expect("hide the key");
}

fn restore_ca_key(dir: &TempDir) {
    std::fs::rename(dir.join("ca.key.hidden"), dir.join(pki::CA_KEY_FILE)).expect("restore");
}

// Would fail if a failed reissue were retried on every tick, or never again.
#[test]
fn a_failed_reissue_is_retried_after_a_quiet_tick_and_then_succeeds() {
    let (dir, resolver) = served("retry", &[[10, 0, 0, 7]]);
    let before = print_of(&resolver);
    let (hook, seen) = recording_hook();
    let mut refresh = refresh_over(&dir, &resolver, hook);
    let wanted = lans(&[[10, 0, 0, 8]]);
    hide_ca_key(&dir);

    let first = refresh.check(&wanted).expect_err("no CA key, no reissue");
    assert!(first.contains("reissue"), "{first}");
    restore_ca_key(&dir);
    assert!(
        !refresh.check(&wanted).unwrap(),
        "the tick after a failure is quiet, though the key is back"
    );
    assert_eq!(print_of(&resolver), before);

    assert!(refresh.check(&wanted).unwrap(), "the next tick retries");
    assert_ne!(print_of(&resolver), before);
    assert_eq!(count(&seen), 1);
}

// Fails when the reissue that succeeds after a failure says nothing, or says it at
// every check.
#[test]
fn a_reissue_that_succeeds_after_a_failure_is_logged_once() {
    let (dir, resolver) = served("retry-logged", &[[10, 0, 0, 7]]);
    let (hook, _seen) = recording_hook();
    let mut refresh = refresh_over(&dir, &resolver, hook);
    let wanted = lans(&[[10, 0, 0, 8]]);
    hide_ca_key(&dir);
    refresh.check(&wanted).expect_err("no CA key, no reissue");
    restore_ca_key(&dir);

    let ((), log) = super::tests_watch::log_of(|| {
        assert!(!refresh.check(&wanted).unwrap(), "the quiet tick");
        assert!(refresh.check(&wanted).unwrap(), "the retry");
        assert!(!refresh.check(&wanted).unwrap());
    });

    assert_eq!(
        log.matches("could be reissued after all").count(),
        1,
        "{log}"
    );
}

// Would fail if the wait between retries stayed one tick.
#[test]
fn the_wait_between_retries_grows_while_the_reissue_keeps_failing() {
    let (dir, resolver) = served("backoff", &[[10, 0, 0, 7]]);
    let (hook, _seen) = recording_hook();
    let mut refresh = refresh_over(&dir, &resolver, hook);
    let wanted = lans(&[[10, 0, 0, 8]]);
    hide_ca_key(&dir);

    assert!(refresh.check(&wanted).is_err(), "tick 1 reports");
    assert!(!refresh.check(&wanted).unwrap(), "tick 2 waits");
    assert!(
        !refresh.check(&wanted).unwrap(),
        "tick 3 retries, fails quietly"
    );
    restore_ca_key(&dir);
    assert!(
        !refresh.check(&wanted).unwrap(),
        "tick 4 waits (two ticks now)"
    );
    assert!(!refresh.check(&wanted).unwrap(), "tick 5 waits");
    assert!(
        refresh.check(&wanted).unwrap(),
        "tick 6 retries and succeeds"
    );
}

#[test]
fn the_retry_wait_doubles_and_is_capped() {
    assert_eq!(next_retry_ticks(1), 2);
    assert_eq!(next_retry_ticks(2), 4);
    assert_eq!(next_retry_ticks(16), 32);
    assert_eq!(next_retry_ticks(32), 32);
    assert_eq!(next_retry_ticks(u32::MAX), 32);
}

/// A CA that ends in `days` days, written the way `init` writes one, and the server certificate
/// the watch serves under it (which ends with the CA).
fn served_under_short_ca(label: &str, days: i64) -> (TempDir, Arc<SwappableCert>) {
    let dir = TempDir::new(label);
    let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
    params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    params.key_usages = vec![
        rcgen::KeyUsagePurpose::KeyCertSign,
        rcgen::KeyUsagePurpose::CrlSign,
        rcgen::KeyUsagePurpose::DigitalSignature,
    ];
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "pleochroma-worker private CA");
    params.not_before = time::OffsetDateTime::now_utc() - Duration::days(1);
    params.not_after = time::OffsetDateTime::now_utc() + Duration::days(days);
    let key = rcgen::KeyPair::generate().expect("CA key");
    let cert = params.self_signed(&key).expect("sign the CA");
    std::fs::write(dir.join(pki::CA_CERT_FILE), cert.pem()).expect("write ca.pem");
    std::fs::write(dir.join(pki::CA_KEY_FILE), key.serialize_pem()).expect("write ca.key");
    issue_server_certificate(
        &ServerFiles::in_dir(dir.path()),
        &[],
        &lans(&[[10, 0, 0, 7]]),
    )
    .expect("issue the certificate");
    let served = load_certified_key(
        &dir.join(pki::SERVER_CERT_FILE),
        &dir.join(pki::SERVER_KEY_FILE),
    )
    .expect("load the pair");
    (dir, Arc::new(SwappableCert::new(served)))
}

// Would fail if a certificate that already ends with its authority were reissued on every tick:
// a new one cannot end later, so each renewal is the same certificate again.
#[test]
fn a_certificate_that_ends_with_its_authority_is_not_reissued_every_tick() {
    let (dir, resolver) = served_under_short_ca("renew-ca-end", 30);
    let before = print_of(&resolver);
    let ca_end = pki::ca_not_after(dir.path()).expect("the CA end");
    let leaf_end =
        pki::role::certificate_not_after(resolver.current().cert[0].as_ref()).expect("end");
    assert_eq!(leaf_end, ca_end, "the leaf is clamped to the CA");
    let (hook, seen) = recording_hook();
    let issued_at = time::OffsetDateTime::now_utc();
    let mut refresh = refresh_over(&dir, &resolver, hook).with_now(move || issued_at);
    let wanted = lans(&[[10, 0, 0, 7]]);

    assert!(!refresh.check(&wanted).unwrap());
    assert!(!refresh.check(&wanted).unwrap(), "and not on the next tick");

    assert_eq!(print_of(&resolver), before);
    assert_eq!(count(&seen), 0);
}

// Fails when the status a window reads no longer carries the warnings about an
// authority or a paired device close to its end.
#[cfg(feature = "worker")]
#[test]
fn the_status_of_a_running_coordinator_warns_about_certificates_close_to_their_end() {
    use crate::{
        control::status::status,
        test_support::{FAST_LIVENESS, ServerFixture},
    };
    use pleochroma_net::messages::PeerRole;

    let fixture = ServerFixture::coordinator("status-expiry", FAST_LIVENESS);
    let says = |text: &str| status(&fixture).warnings.iter().any(|w| w.contains(text));
    let authority = "The coordinator's certificate authority ends on ";
    let device = "The certificate of Old laptop ends on ";
    assert!(!says(authority) && !says(device), "nothing ends soon yet");

    let soon = time::OffsetDateTime::now_utc() + Duration::days(10);
    tls::append_to_allowlist_until(
        &pki::role::allowlist_in(fixture.pki(), PeerRole::Viewer),
        &[7; 32],
        "Old laptop",
        Some(soon.unix_timestamp()),
    )
    .expect("list the device");
    assert!(says(device), "{:?}", status(&fixture).warnings);

    let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
    params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    params.not_after = soon;
    let key = rcgen::KeyPair::generate().expect("CA key");
    let short = params.self_signed(&key).expect("sign the CA");
    std::fs::write(fixture.pki().join(pki::CA_CERT_FILE), short.pem()).expect("write ca.pem");
    assert!(says(authority), "{:?}", status(&fixture).warnings);
}

// Would fail if the watch only looked at addresses and let the certificate run out.
#[test]
fn a_certificate_close_to_its_end_is_renewed_without_an_address_change() {
    let (dir, resolver) = served("renew", &[[10, 0, 0, 7]]);
    let before = print_of(&resolver);
    let end = pki::role::certificate_not_after(resolver.current().cert[0].as_ref()).expect("end");
    let wanted = lans(&[[10, 0, 0, 7]]);

    let far = end - RENEW_BEFORE - Duration::days(1);
    let (hook, seen) = recording_hook();
    let mut early = refresh_over(&dir, &resolver, hook).with_now(move || far);
    assert!(
        !early.check(&wanted).unwrap(),
        "well before the end: nothing to do"
    );
    assert_eq!(print_of(&resolver), before);

    let near = end - RENEW_BEFORE + Duration::days(1);
    let (hook, seen_near) = recording_hook();
    let mut late = refresh_over(&dir, &resolver, hook).with_now(move || near);
    assert!(
        late.check(&wanted).unwrap(),
        "inside the renewal window: reissued"
    );
    assert_ne!(print_of(&resolver), before);
    assert_eq!(count(&seen), 0);
    let seen_near = seen_near.lock().unwrap().clone();
    assert_eq!(seen_near.len(), 1);
    assert!(seen_near[0].certificate_replaced);
}
