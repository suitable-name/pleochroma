// A server certificate and key that do not belong together are healed at the start and by the
// address watch.

use super::*;
use crate::test_support::TempDir;
use std::sync::Arc;

fn lan(addr: [u8; 4]) -> LanAddress {
    LanAddress {
        addr: Ipv4Addr::from(addr),
        interface: "Ethernet".into(),
        default_route: true,
        virtual_adapter: false,
    }
}

fn pki_dir_with_pair(label: &str, address: [u8; 4]) -> TempDir {
    let dir = TempDir::new(label);
    pki::init(dir.path()).expect("make the CA");
    issue_server_certificate(&ServerFiles::in_dir(dir.path()), &[], &[lan(address)])
        .expect("issue the pair");
    dir
}

fn migrate(dir: &TempDir) -> Result<bool, PkiError> {
    migrate_server_certificate(
        &ServerFiles::in_dir(dir.path()),
        &[],
        &[lan([10, 20, 30, 40])],
    )
}

fn pair_loads(dir: &TempDir) -> bool {
    load_certified_key(
        &dir.join(pki::SERVER_CERT_FILE),
        &dir.join(pki::SERVER_KEY_FILE),
    )
    .is_ok()
}

#[test]
fn a_start_reissues_a_certificate_whose_key_does_not_match() {
    let dir = pki_dir_with_pair("start-mismatch", [10, 20, 30, 40]);
    // The certificate of a second issue next to the key of the first: what a reissue that
    // stopped between its two renames leaves.
    let other = pki_dir_with_pair("start-mismatch-other", [10, 20, 30, 40]);
    std::fs::copy(
        other.join(pki::SERVER_CERT_FILE),
        dir.join(pki::SERVER_CERT_FILE),
    )
    .expect("copy the foreign certificate");
    assert!(!pair_loads(&dir), "the setup must be a mismatched pair");

    let reissued = migrate(&dir).expect("migrate");

    assert!(reissued, "a pair that does not load is reissued");
    assert!(pair_loads(&dir));
}

#[test]
fn a_start_reissues_an_empty_certificate_file() {
    let dir = pki_dir_with_pair("start-empty", [10, 20, 30, 40]);
    std::fs::write(dir.join(pki::SERVER_CERT_FILE), "").expect("empty the certificate");

    let reissued = migrate(&dir).expect("migrate");

    assert!(reissued);
    assert!(pair_loads(&dir));
}

#[test]
fn a_start_leaves_a_broken_pair_alone_when_the_ca_key_is_missing() {
    let dir = pki_dir_with_pair("start-no-ca-key", [10, 20, 30, 40]);
    std::fs::write(dir.join(pki::SERVER_KEY_FILE), "garbage").expect("break the key");
    std::fs::remove_file(dir.join(pki::CA_KEY_FILE)).expect("remove the CA key");

    let reissued = migrate(&dir).expect("migrate");

    assert!(!reissued, "nothing can be signed without the CA key");
}

#[test]
fn the_first_check_compares_with_the_certificate_the_resolver_serves() {
    let dir = pki_dir_with_pair("first-check-served", [10, 20, 30, 40]);
    let files = ServerFiles::in_dir(dir.path());
    let served = load_certified_key(&files.cert, &files.key).expect("load the served pair");
    // The disk moves on to the new address while the listeners still serve the old certificate.
    issue_server_certificate(&files, &[], &[lan([192, 168, 7, 7])]).expect("reissue on disk");
    let mut refresh = CertificateRefresh::new(
        files,
        Vec::new(),
        Arc::new(SwappableCert::new(served)),
        Arc::new(|_: &CertificateSwap| {}),
    );

    let swapped = refresh.check(&[lan([192, 168, 7, 7])]).expect("check");

    assert!(
        swapped,
        "the served certificate lacks the address, so the first check swaps"
    );
}

// Fails when the watch looks only at the served certificate and leaves a mismatched
// pair on disk for the next start to trip over.
#[test]
fn a_broken_pair_on_disk_is_reissued_while_the_served_certificate_is_current() {
    let dir = pki_dir_with_pair("watch-broken-pair", [10, 20, 30, 40]);
    let files = ServerFiles::in_dir(dir.path());
    let served = load_certified_key(&files.cert, &files.key).expect("load the served pair");
    let mut refresh = CertificateRefresh::new(
        files,
        Vec::new(),
        Arc::new(SwappableCert::new(served)),
        Arc::new(|_: &CertificateSwap| {}),
    );
    let wanted = [lan([10, 20, 30, 40])];
    assert!(
        !refresh.check(&wanted).expect("a good pair"),
        "a pair that loads is left alone"
    );
    std::fs::write(dir.join(pki::SERVER_KEY_FILE), "garbage").expect("break the key");

    let swapped = refresh.check(&wanted).expect("check");

    assert!(swapped, "a pair that does not load is reissued now");
    assert!(pair_loads(&dir));
}

#[test]
fn a_failed_reissue_is_tried_again_once_the_files_no_longer_load_together() {
    let dir = pki_dir_with_pair("retry-broken-pair", [10, 20, 30, 40]);
    let files = ServerFiles::in_dir(dir.path());
    let served = load_certified_key(&files.cert, &files.key).expect("load the served pair");
    let mut refresh = CertificateRefresh::new(
        files,
        Vec::new(),
        Arc::new(SwappableCert::new(served)),
        Arc::new(|_: &CertificateSwap| {}),
    );
    let wanted = [lan([192, 168, 7, 7])];
    let ca_key = std::fs::read(dir.join(pki::CA_KEY_FILE)).expect("read the CA key");
    std::fs::remove_file(dir.join(pki::CA_KEY_FILE)).expect("remove the CA key");
    refresh
        .check(&wanted)
        .expect_err("no CA key: the reissue fails");
    assert!(
        !refresh.check(&wanted).expect("quiet"),
        "the same addresses are not retried while the pair loads"
    );

    std::fs::write(dir.join(pki::CA_KEY_FILE), ca_key).expect("put the CA key back");
    std::fs::write(dir.join(pki::SERVER_KEY_FILE), "garbage").expect("break the key");
    let swapped = refresh.check(&wanted).expect("check");

    assert!(swapped, "a pair that does not load is reissued at once");
    assert!(pair_loads(&dir));
}
