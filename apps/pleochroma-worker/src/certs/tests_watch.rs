//! Tests of the address watch and the certificate refresh: names kept across a network
//! change, a bounded stop, no pile-up of old addresses, one report per failing address set, and
//! a swap only when the LAN set changes.

use super::{
    tests::{issue_server_certificate, lan, names_in, pki_with_client, server_der},
    *,
};
use crate::{
    blocks::thread_start::{RefusingThreads, SystemThreads},
    test_support::TempDir,
};
use pleochroma_net::tls::fingerprint;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[test]
fn the_watch_keeps_the_names_it_is_given_when_the_network_changes() {
    let dir = TempDir::new("watch-keeps");
    let dir = dir.path().to_path_buf();
    pki::init(&dir).unwrap();
    let names = vec!["vpn.example".to_owned(), "100.64.1.9".to_owned()];
    issue_server_certificate(&dir, &names, &[lan([10, 20, 30, 40], false)]).unwrap();
    let key = load_certified_key(
        &dir.join(pki::SERVER_CERT_FILE),
        &dir.join(pki::SERVER_KEY_FILE),
    )
    .unwrap();
    let mut refresh = CertificateRefresh::new(
        ServerFiles::in_dir(&dir),
        names,
        Arc::new(SwappableCert::new(key)),
        Arc::new(|_: &CertificateSwap| {}),
    );
    assert!(refresh.check(&[lan([192, 168, 7, 7], false)]).unwrap());
    let (hosts, ips) = names_in(&dir.join(pki::SERVER_CERT_FILE));
    assert!(
        hosts.iter().any(|i: &String| i == "vpn.example"),
        "{hosts:?}"
    );
    assert!(
        ips.contains(&"100.64.1.9".parse::<IpAddr>().unwrap()),
        "{ips:?}"
    );
    assert!(
        ips.contains(&"192.168.7.7".parse::<IpAddr>().unwrap()),
        "{ips:?}"
    );
}

#[test]
fn a_watch_start_that_reissues_has_finished_before_it_returns() {
    let dir = TempDir::new("watch-start-reissues");
    let dir = dir.path().to_path_buf();
    pki::init(&dir).unwrap();
    issue_server_certificate(&dir, &[], &[lan([10, 20, 30, 40], false)]).unwrap();
    let files = ServerFiles::in_dir(&dir);
    let key = load_certified_key(&files.cert, &files.key).unwrap();
    let swaps = Arc::new(AtomicUsize::new(0));
    let hook_swaps = Arc::clone(&swaps);
    let refresh = CertificateRefresh::new(
        files.clone(),
        Vec::new(),
        Arc::new(SwappableCert::new(key)),
        Arc::new(move |_: &CertificateSwap| {
            hook_swaps.fetch_add(1, Ordering::SeqCst);
        }),
    );
    let address = Ipv4Addr::new(192, 168, 7, 7);

    let mut watch = AddressWatch::start_with_interval(
        refresh,
        || vec![lan([192, 168, 7, 7], false)],
        std::time::Duration::from_secs(3600),
        &SystemThreads,
    );

    // No waiting: the reissue is complete when the start returns.
    assert_eq!(swaps.load(Ordering::SeqCst), 1, "the hook ran once");
    let der = server_der(&dir);
    assert!(certificate_lists_addresses(&der, &[address]));
    assert!(
        load_certified_key(&files.cert, &files.key).is_ok(),
        "the certificate and the key on disk belong together"
    );

    watch.stop();
}

/// A watch thread the system refuses is logged, and the watch counts as ended at once, so a
/// shutdown does not wait for a thread that never ran.
#[test]
fn a_refused_watch_thread_is_logged_and_the_watch_is_ended() {
    let dir = TempDir::new("watch-refused");
    let dir = dir.path().to_path_buf();
    pki::init(&dir).unwrap();
    issue_server_certificate(&dir, &[], &[lan([10, 20, 30, 40], false)]).unwrap();
    let files = ServerFiles::in_dir(&dir);
    let key = load_certified_key(&files.cert, &files.key).unwrap();
    let refresh = CertificateRefresh::new(
        files,
        Vec::new(),
        Arc::new(SwappableCert::new(key)),
        Arc::new(|_: &CertificateSwap| {}),
    );

    let (mut watch, log) = log_of(|| {
        AddressWatch::start_with_interval(
            refresh,
            || vec![lan([10, 20, 30, 40], false)],
            std::time::Duration::from_secs(3600),
            &RefusingThreads::always(),
        )
    });

    assert!(log.contains("the certificate watch did not start"), "{log}");
    assert!(log.contains("refused to start thread"), "{log}");
    assert!(watch.wait_ended(std::time::Instant::now()));
}

/// Captured log text of the calling thread.
#[derive(Clone, Default)]
struct LogSink(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for LogSink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What `run` logs on this thread, as text.
pub(super) fn log_of<R>(run: impl FnOnce() -> R) -> (R, String) {
    let sink = LogSink::default();
    let writer = sink.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish();
    let result = tracing::subscriber::with_default(subscriber, run);
    let text = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
    (result, text)
}

/// Ending the watch is bounded. A check that hangs (here: the address source blocks
/// until released) is reported as not ended at the given limit and detached, so a shutdown does
/// not wait for it; a watch with nothing running ends within the limit.
#[test]
fn waiting_for_the_watch_is_bounded_by_the_limit_even_while_a_check_hangs() {
    let dir = TempDir::new("watch-bounded-wait");
    let dir = dir.path().to_path_buf();
    pki::init(&dir).unwrap();
    issue_server_certificate(&dir, &[], &[lan([10, 20, 30, 40], false)]).unwrap();
    let files = ServerFiles::in_dir(&dir);
    let key = load_certified_key(&files.cert, &files.key).unwrap();
    let refresh = || {
        CertificateRefresh::new(
            files.clone(),
            Vec::new(),
            Arc::new(SwappableCert::new(key.clone())),
            Arc::new(|_: &CertificateSwap| {}),
        )
    };

    // A watch whose second look at the addresses never returns until released.
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let calls = Arc::new(AtomicUsize::new(0));
    let looks = Arc::clone(&calls);
    let release_rx = std::sync::Mutex::new(release_rx);
    let mut hanging = AddressWatch::start_with_interval(
        refresh(),
        move || {
            if looks.fetch_add(1, Ordering::SeqCst) > 0 {
                let _ = entered_tx.send(());
                let _ = release_rx.lock().unwrap().recv();
            }
            vec![lan([10, 20, 30, 40], false)]
        },
        std::time::Duration::from_millis(1),
        &SystemThreads,
    );
    entered_rx
        .recv()
        .expect("the watch thread is inside a check");
    hanging.signal_stop();
    assert!(
        !hanging.wait_ended(std::time::Instant::now()),
        "a hanging check is not an ended watch"
    );
    release_tx.send(()).expect("the check is released");
    drop(hanging);

    // A watch with nothing running ends within a generous limit.
    let mut idle = AddressWatch::start_with_interval(
        refresh(),
        || vec![lan([10, 20, 30, 40], false)],
        std::time::Duration::from_secs(3600),
        &SystemThreads,
    );
    idle.signal_stop();
    assert!(idle.wait_ended(std::time::Instant::now() + std::time::Duration::from_secs(30)));
}

#[test]
fn a_reissue_lists_only_the_addresses_the_computer_has_now_so_old_ones_cannot_pile_up() {
    let dir = TempDir::new("no-pile-up");
    let dir = dir.path().to_path_buf();
    pki::init(&dir).unwrap();
    let operator: IpAddr = "100.64.1.9".parse().unwrap();
    let names = vec!["100.64.1.9".to_owned()];
    issue_server_certificate(&dir, &names, &[lan([10, 0, 0, 1], false)]).unwrap();
    for n in 2..=40u8 {
        issue_server_certificate(&dir, &names, &[lan([10, 0, 0, n], false)]).unwrap();
    }
    let (_, mut ips) = names_in(&dir.join(pki::SERVER_CERT_FILE));
    ips.sort();
    let mut expected = vec![
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        operator,
        "10.0.0.40".parse::<IpAddr>().unwrap(),
    ];
    expected.sort();
    assert_eq!(
        ips, expected,
        "loopback, the operator's address and the one address of now"
    );
}

#[test]
fn a_failed_reissue_is_reported_once_per_address_set() {
    // No CA in the folder: every reissue fails.
    let dir = TempDir::new("reissue-fails");
    let dir = dir.path().to_path_buf();
    let (other, _bundle) = pki_with_client("reissue-fails-key");
    let other = other.path().to_path_buf();
    let key = {
        issue_server_certificate(&other, &[], &[lan([10, 20, 30, 40], false)]).unwrap();
        load_certified_key(
            &other.join(pki::SERVER_CERT_FILE),
            &other.join(pki::SERVER_KEY_FILE),
        )
        .unwrap()
    };
    let mut refresh = CertificateRefresh::new(
        ServerFiles::in_dir(&dir),
        Vec::new(),
        Arc::new(SwappableCert::new(key)),
        Arc::new(|_: &CertificateSwap| {}),
    );
    let first = [lan([192, 168, 5, 5], false)];
    assert!(
        refresh.check(&first).is_err(),
        "the first failure is reported"
    );
    assert!(
        !refresh.check(&first).unwrap(),
        "the same addresses are not retried or reported again"
    );
    assert!(!refresh.check(&first).unwrap());
    assert!(
        refresh.check(&[lan([192, 168, 6, 6], false)]).is_err(),
        "new addresses are tried (and reported) again"
    );
}

#[test]
fn the_address_check_swaps_only_when_the_lan_set_changes() {
    let dir = TempDir::new("watch");
    let dir = dir.path().to_path_buf();
    pki::init(&dir).unwrap();
    let first_lan = [lan([10, 20, 30, 40], false)];
    issue_server_certificate(&dir, &[], &first_lan).unwrap();
    let key = load_certified_key(
        &dir.join(pki::SERVER_CERT_FILE),
        &dir.join(pki::SERVER_KEY_FILE),
    )
    .unwrap();
    let resolver = Arc::new(SwappableCert::new(key));
    let before = fingerprint(&resolver.current().cert[0]);

    let swaps = Arc::new(AtomicUsize::new(0));
    let hook_swaps = Arc::clone(&swaps);
    let mut refresh = CertificateRefresh::new(
        ServerFiles::in_dir(&dir),
        Vec::new(),
        Arc::clone(&resolver),
        Arc::new(move |swap: &CertificateSwap| {
            assert_eq!(swap.addresses, vec![Ipv4Addr::new(10, 20, 30, 41)]);
            hook_swaps.fetch_add(1, Ordering::SeqCst);
        }),
    );

    // The certificate on disk already lists this address: nothing to do.
    assert!(!refresh.check(&first_lan).unwrap());
    assert!(!refresh.check(&first_lan).unwrap());
    // No usable address keeps the certificate.
    assert!(!refresh.check(&[]).unwrap());
    assert_eq!(swaps.load(Ordering::SeqCst), 0);
    assert_eq!(fingerprint(&resolver.current().cert[0]), before);

    // A new address: reissue with the same CA and swap.
    let ca_before = std::fs::read(dir.join(pki::CA_CERT_FILE)).unwrap();
    assert!(refresh.check(&[lan([10, 20, 30, 41], false)]).unwrap());
    assert_eq!(swaps.load(Ordering::SeqCst), 1);
    assert_ne!(fingerprint(&resolver.current().cert[0]), before);
    assert_eq!(
        std::fs::read(dir.join(pki::CA_CERT_FILE)).unwrap(),
        ca_before
    );
    assert!(!refresh.check(&[lan([10, 20, 30, 41], false)]).unwrap());
}
