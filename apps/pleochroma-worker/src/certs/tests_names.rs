// The server certificate is built from one source, the settings' extra names plus the
// addresses the computer has now. A name removed there leaves the next certificate.

use super::{
    CertificateRefresh, CertificateSwap, ServerFiles, SwappableCert, configured_extra_names,
    issue_server_certificate, load_certified_key, operator_names_in, remember_issued_names,
};
use crate::{admin::restart, pki, settings, test_support::TempDir};
use pleochroma_net::{netinfo::LanAddress, tls};
use std::{
    net::{IpAddr, Ipv4Addr},
    path::Path,
    sync::{Arc, MutexGuard},
};

fn lan(addr: [u8; 4]) -> LanAddress {
    LanAddress {
        addr: Ipv4Addr::from(addr),
        interface: "Ethernet".into(),
        default_route: true,
        virtual_adapter: false,
    }
}

fn texts(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// A folder with a CA and the files of its server certificate.
fn pki_dir(label: &str) -> (TempDir, ServerFiles) {
    let temp = TempDir::new(label);
    pki::init(temp.path()).unwrap();
    let files = ServerFiles::in_dir(temp.path());
    (temp, files)
}

/// The DNS names and addresses the certificate at `path` lists.
fn listed(path: &Path) -> (Vec<String>, Vec<IpAddr>) {
    let chain = tls::load_certs(path).unwrap();
    pki::role::subject_alt_names(chain[0].as_ref()).unwrap()
}

/// Holds the lock of the tests that load the process-wide settings store.
fn store_lock() -> MutexGuard<'static, ()> {
    crate::blocks::lock::lock(&restart::TEST_LOCK)
}

fn refresh_with(
    files: &ServerFiles,
    names: Vec<String>,
) -> (CertificateRefresh, Arc<SwappableCert>) {
    let resolver = Arc::new(SwappableCert::new(
        load_certified_key(&files.cert, &files.key).unwrap(),
    ));
    let refresh = CertificateRefresh::new(
        files.clone(),
        names,
        Arc::clone(&resolver),
        Arc::new(|_: &CertificateSwap| {}),
    );
    (refresh, resolver)
}

// Would fail if a reissue carried the names of the certificate it replaces: a name removed in
// the settings stayed for good, also when it was among the first eight.
#[test]
fn a_name_removed_from_the_settings_leaves_the_next_certificate() {
    let (_temp, files) = pki_dir("names-removed");
    let here = [lan([10, 20, 30, 40])];
    let names: Vec<String> = (0..10).map(|n| format!("host{n}.lan")).collect();
    issue_server_certificate(&files, &names, &here).unwrap();
    let (hosts, _) = listed(&files.cert);
    assert!(hosts.contains(&"host0.lan".to_owned()), "{hosts:?}");

    // The first nine go; the tenth stays.
    issue_server_certificate(&files, &names[9..], &here).unwrap();
    let (hosts, _) = listed(&files.cert);
    assert!(hosts.contains(&"host9.lan".to_owned()), "{hosts:?}");
    for gone in 0..9 {
        let name = format!("host{gone}.lan");
        assert!(!hosts.contains(&name), "{name} is still listed: {hosts:?}");
    }

    // An address name goes the same way.
    issue_server_certificate(&files, &texts(&["100.64.1.9"]), &here).unwrap();
    issue_server_certificate(&files, &[], &here).unwrap();
    let (_, ips) = listed(&files.cert);
    assert!(
        !ips.contains(&"100.64.1.9".parse::<IpAddr>().unwrap()),
        "{ips:?}"
    );
}

// Would fail if the first check after a restart left a served certificate that lists a removed
// name, or lacks an added one, because only the LAN addresses were compared.
#[test]
fn a_restart_reissues_when_the_settings_dropped_or_added_a_name() {
    let (_temp, files) = pki_dir("names-restart");
    let here = [lan([10, 20, 30, 40])];
    issue_server_certificate(&files, &texts(&["old.lan", "100.64.1.9"]), &here).unwrap();

    // The settings now hold one name less and one more.
    let (mut refresh, resolver) = refresh_with(&files, texts(&["new.lan", "100.64.1.9"]));
    assert!(
        refresh.check(&here).unwrap(),
        "a changed set of names reissues at the first check"
    );
    let (hosts, ips) = listed(&files.cert);
    assert!(!hosts.contains(&"old.lan".to_owned()), "{hosts:?}");
    assert!(hosts.contains(&"new.lan".to_owned()), "{hosts:?}");
    assert!(
        ips.contains(&"100.64.1.9".parse::<IpAddr>().unwrap()),
        "{ips:?}"
    );
    let served = resolver.current();
    let (served_hosts, _) =
        pki::role::subject_alt_names(served.cert[0].as_ref()).expect("the served certificate");
    assert!(
        !served_hosts.contains(&"old.lan".to_owned()),
        "the served certificate is the new one"
    );
    assert!(!refresh.check(&here).unwrap(), "and then it is current");
}

// Would fail if a certificate that already lists the settings' names were reissued at every
// check, or if the address of a network the computer has left counted as a difference.
#[test]
fn a_certificate_that_lists_what_the_settings_hold_is_left_alone() {
    let (_temp, files) = pki_dir("names-stable");
    let names = texts(&["studio.lan"]);
    issue_server_certificate(
        &files,
        &names,
        &[lan([10, 20, 30, 40]), lan([192, 168, 1, 20])],
    )
    .unwrap();
    let (mut refresh, _resolver) = refresh_with(&files, names);
    // One adapter has left: its address stays in the certificate and is harmless.
    assert!(!refresh.check(&[lan([10, 20, 30, 40])]).unwrap());
}

// Would fail if the fixed names, loopback or the addresses of local networks were taken for the
// operator's names (they are listed again for as long as the computer has them).
#[test]
fn operator_names_leave_out_the_fixed_names_and_the_addresses_of_local_networks() {
    let (_temp, files) = pki_dir("names-operator");
    issue_server_certificate(
        &files,
        &texts(&["vpn.example", "100.64.1.9", "192.168.1.5"]),
        &[lan([10, 20, 30, 40])],
    )
    .unwrap();
    let mut found = operator_names_in(&files.cert);
    found.sort();
    assert_eq!(found, ["100.64.1.9", "vpn.example"]);
    assert!(
        operator_names_in(&files.cert.with_extension("missing")).is_empty(),
        "a missing certificate has no names"
    );
}

// Would fail if a coordinator without a settings file lost the names its certificate holds
// (nothing else stores them there).
#[test]
fn without_a_settings_file_the_names_are_those_of_the_certificate() {
    let _lock = store_lock();
    let _store = settings::empty_for_test();
    let (_temp, files) = pki_dir("names-no-settings");
    issue_server_certificate(&files, &texts(&["vpn.example"]), &[lan([10, 20, 30, 40])]).unwrap();
    assert!(settings::settings_file().is_none());
    assert_eq!(configured_extra_names(&files), ["vpn.example"]);
}

// Would fail if the old certificate's names were not taken into the settings, were taken again
// after the operator removed one, or the import was not saved.
#[test]
fn the_names_of_the_old_certificate_are_taken_into_the_settings_once() {
    let _lock = store_lock();
    let (temp, files) = pki_dir("names-import");
    issue_server_certificate(
        &files,
        &texts(&["vpn.example", "100.64.1.9"]),
        &[lan([10, 20, 30, 40])],
    )
    .unwrap();
    let file = temp.join("coordinator.toml");
    let _store = settings::init_for_test(file.clone());

    let mut first = configured_extra_names(&files);
    first.sort();
    assert_eq!(first, ["100.64.1.9", "vpn.example"]);
    let saved = settings::CoordinatorSettings::load(&file).settings;
    assert!(saved.sharing.cert_names_imported, "the import is saved");
    assert_eq!(saved.extra_cert_names.len(), 2);

    // The operator removes one name; the old certificate still lists it, and it stays removed.
    settings::update(|s| s.extra_cert_names = vec!["vpn.example".to_owned()]).unwrap();
    assert_eq!(configured_extra_names(&files), ["vpn.example"]);
}

// Would fail if `cert issue-server --config` kept its names nowhere, so that the next reissue
// dropped them, or if names that do not fit were dropped without a word.
#[test]
fn the_names_of_cert_issue_server_are_kept_in_the_settings_file() {
    let _lock = store_lock();
    let temp = TempDir::new("names-issue-server");
    let file = temp.join("coordinator.toml");
    let _store = settings::empty_for_test();

    remember_issued_names(
        &file,
        &texts(&["render.lan"]),
        &["100.64.1.9".parse().unwrap()],
    )
    .unwrap();
    let saved = settings::CoordinatorSettings::load(&file).settings;
    assert_eq!(saved.extra_cert_names, ["render.lan", "100.64.1.9"]);
    // The command line hands both kinds of name to this function.
    assert!(
        include_str!("../main.rs")
            .contains("remember_issued_names(config, &server_args.hosts, &server_args.ips);")
    );

    let many: Vec<String> = (0..20).map(|n| format!("extra{n}.lan")).collect();
    let error = remember_issued_names(&file, &many, &[]).unwrap_err();
    assert!(error.contains("could not be saved"), "{error}");
    let saved = settings::CoordinatorSettings::load(&file).settings;
    assert_eq!(
        saved.extra_cert_names.len(),
        16,
        "the others are saved up to the limit"
    );
}
