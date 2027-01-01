// Real throwaway CAs and certificates, real TLS 1.3 handshakes pumped in memory: nothing is
// mocked at the `rustls` layer.

use super::*;
use crate::{serve::server_config_with_resolver, test_support::TempDir};
use pleochroma_net::tls::{COORDINATOR_TLS_NAME, fingerprint};
use rustls::pki_types::ServerName;
use std::sync::Arc;

// A test folder is a `TempDir` (removed when it drops, also while a test panics); a test reads
// it as a path with `let dir = dir.path().to_path_buf();` right after, so the calls below take
// `&dir`.

pub(super) fn lan(addr: [u8; 4], virtual_adapter: bool) -> LanAddress {
    LanAddress {
        addr: Ipv4Addr::from(addr),
        interface: if virtual_adapter {
            "vEthernet (WSL)".into()
        } else {
            "Ethernet".into()
        },
        default_route: !virtual_adapter,
        virtual_adapter,
    }
}

// The tests below work on the default layout (`server.pem` and `server.key` next to the CA);
// these two keep their calls short. The custom-file tests use `ServerFiles` directly.
pub(super) fn issue_server_certificate(
    dir: &Path,
    extra: &[String],
    lan: &[LanAddress],
) -> Result<(), PkiError> {
    super::issue_server_certificate(&ServerFiles::in_dir(dir), extra, lan)
}

fn migrate_server_certificate(
    dir: &Path,
    extra: &[String],
    lan: &[LanAddress],
) -> Result<bool, PkiError> {
    super::migrate_server_certificate(&ServerFiles::in_dir(dir), extra, lan)
}

pub(super) fn server_der(pki_dir: &Path) -> Vec<u8> {
    tls::load_certs(&pki_dir.join(pki::SERVER_CERT_FILE)).unwrap()[0]
        .as_ref()
        .to_vec()
}

/// A CA in a fresh directory plus a client bundle in another.
pub(super) fn pki_with_client(label: &str) -> (TempDir, TempDir) {
    let pki_dir = TempDir::new(&format!("{label}-pki"));
    let bundle = TempDir::new(&format!("{label}-bundle"));
    pki::init(pki_dir.path()).unwrap();
    pki::issue_client(pki_dir.path(), "test-client", bundle.path()).unwrap();
    (pki_dir, bundle)
}

fn server_config(pki_dir: &Path, resolver: &Arc<SwappableCert>) -> Arc<rustls::ServerConfig> {
    let ca = tls::load_ca(&pki_dir.join(pki::CA_CERT_FILE)).unwrap();
    server_config_with_resolver(ca, Arc::clone(resolver)).unwrap()
}

fn plain_client(pki_dir: &Path, bundle: &Path) -> Arc<rustls::ClientConfig> {
    let ca = tls::load_ca(&pki_dir.join(pki::CA_CERT_FILE)).unwrap();
    let chain = tls::load_certs(&bundle.join(pki::CLIENT_CERT_FILE)).unwrap();
    let key = tls::load_private_key(&bundle.join(pki::CLIENT_KEY_FILE)).unwrap();
    tls::client_config(ca, chain, key).unwrap()
}

fn fixed_name_client(pki_dir: &Path, bundle: &Path) -> Arc<rustls::ClientConfig> {
    let ca = tls::load_ca(&pki_dir.join(pki::CA_CERT_FILE)).unwrap();
    let chain = tls::load_certs(&bundle.join(pki::CLIENT_CERT_FILE)).unwrap();
    let key = tls::load_private_key(&bundle.join(pki::CLIENT_KEY_FILE)).unwrap();
    tls::client_config_fixed_name(ca, chain, key).unwrap()
}

/// Runs one TLS 1.3 handshake between a client dialing `dialed` and a server using
/// `server`, in memory. Returns the fingerprint of the certificate the server presented.
fn handshake(
    client: Arc<rustls::ClientConfig>,
    server: &Arc<rustls::ServerConfig>,
    dialed: ServerName<'static>,
) -> Result<[u8; 32], rustls::Error> {
    let mut client = rustls::ClientConnection::new(client, dialed).unwrap();
    let mut server = rustls::ServerConnection::new(Arc::clone(server)).unwrap();
    for _ in 0..20 {
        let mut to_server = Vec::new();
        while client.wants_write() {
            client.write_tls(&mut to_server).unwrap();
        }
        let mut reader = &to_server[..];
        while !reader.is_empty() {
            server.read_tls(&mut reader).unwrap();
            server.process_new_packets()?;
        }
        let mut to_client = Vec::new();
        while server.wants_write() {
            server.write_tls(&mut to_client).unwrap();
        }
        let mut reader = &to_client[..];
        while !reader.is_empty() {
            client.read_tls(&mut reader).unwrap();
            client.process_new_packets()?;
        }
        if !client.is_handshaking() && !server.is_handshaking() {
            let leaf = client.peer_certificates().unwrap()[0].clone();
            return Ok(fingerprint(&leaf));
        }
    }
    Err(rustls::Error::General("handshake did not finish".into()))
}

fn dial_ip(addr: [u8; 4]) -> ServerName<'static> {
    ServerName::from(IpAddr::V4(Ipv4Addr::from(addr)))
}

#[test]
fn certificate_names_carry_the_fixed_name_the_lan_ips_and_localhost() {
    let lan_list = [
        lan([192, 168, 1, 20], false),
        lan([172, 20, 0, 1], true),
        lan([10, 0, 0, 7], false),
    ];
    let (hosts, ips) = certificate_names(&lan_list, &["vpn.example".into(), "  ".into()]);
    assert_eq!(hosts[0], COORDINATOR_TLS_NAME);
    assert!(hosts.iter().any(|i: &String| i == "localhost"));
    assert!(hosts.iter().any(|i: &String| i == "vpn.example"));
    assert_eq!(hosts.len(), 3, "blank extra names are dropped: {hosts:?}");
    assert_eq!(ips[0], IpAddr::V4(Ipv4Addr::LOCALHOST));
    assert!(ips.contains(&IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20))));
    assert!(ips.contains(&IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7))));
    assert!(
        !ips.contains(&IpAddr::V4(Ipv4Addr::new(172, 20, 0, 1))),
        "a virtual adapter is skipped while a physical one exists: {ips:?}"
    );
}

#[test]
fn virtual_adapters_are_used_when_nothing_else_exists() {
    let (_, ips) = certificate_names(&[lan([172, 20, 0, 1], true)], &[]);
    assert!(ips.contains(&IpAddr::V4(Ipv4Addr::new(172, 20, 0, 1))));
}

#[test]
fn an_extra_name_that_is_an_ip_address_joins_the_ip_list() {
    let (hosts, ips) = certificate_names(&[], &["100.64.1.9".into()]);
    assert!(!hosts.iter().any(|i: &String| i == "100.64.1.9"));
    assert!(ips.contains(&"100.64.1.9".parse::<IpAddr>().unwrap()));
}

#[test]
fn an_issued_certificate_lists_the_fixed_name_the_ips_and_localhost() {
    let dir = TempDir::new("sans");
    let dir = dir.path().to_path_buf();
    pki::init(&dir).unwrap();
    issue_server_certificate(&dir, &[], &[lan([10, 20, 30, 40], false)]).unwrap();

    let der = server_der(&dir);
    assert!(certificate_has_fixed_name(&der));
    let (names, _) = names_in(&dir.join(pki::SERVER_CERT_FILE));
    assert!(names.iter().any(|name| name == "localhost"));
    assert!(certificate_lists_addresses(
        &der,
        &[Ipv4Addr::new(10, 20, 30, 40), Ipv4Addr::LOCALHOST]
    ));
    assert!(!certificate_lists_addresses(
        &der,
        &[Ipv4Addr::new(10, 20, 30, 41)]
    ));
}

#[test]
fn reissuing_keeps_the_ca_and_changes_the_server_key() {
    let dir = TempDir::new("reissue");
    let dir = dir.path().to_path_buf();
    pki::init(&dir).unwrap();
    issue_server_certificate(&dir, &[], &[lan([10, 20, 30, 40], false)]).unwrap();
    let ca_before = std::fs::read(dir.join(pki::CA_CERT_FILE)).unwrap();
    let ca_key_before = std::fs::read(dir.join(pki::CA_KEY_FILE)).unwrap();
    let first = server_der(&dir);

    issue_server_certificate(&dir, &[], &[lan([10, 20, 30, 41], false)]).unwrap();

    assert_eq!(
        std::fs::read(dir.join(pki::CA_CERT_FILE)).unwrap(),
        ca_before
    );
    assert_eq!(
        std::fs::read(dir.join(pki::CA_KEY_FILE)).unwrap(),
        ca_key_before
    );
    let second = server_der(&dir);
    assert_ne!(first, second);
    assert!(certificate_lists_addresses(
        &second,
        &[Ipv4Addr::new(10, 20, 30, 41)]
    ));
}

/// Writes a server certificate the way 0.11.1 did: signed by the CA in `dir`, no fixed name,
/// listing exactly `names` (host names and addresses, like `--host` and `--ip`).
fn write_old_certificate(dir: &Path, cert_path: &Path, key_path: &Path, names: &[&str]) {
    let issuer = pki::load_ca(dir).unwrap();
    let names: Vec<String> = names.iter().map(|n| (*n).to_string()).collect();
    let mut params = rcgen::CertificateParams::new(names).unwrap();
    params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
    let key_pair = rcgen::KeyPair::generate().unwrap();
    let cert = params.signed_by(&key_pair, &issuer).unwrap();
    std::fs::write(cert_path, cert.pem()).unwrap();
    std::fs::write(key_path, key_pair.serialize_pem()).unwrap();
}

/// [`write_old_certificate`] in the default layout, listing `worker.lan`.
fn issue_old_server_certificate(dir: &Path) {
    write_old_certificate(
        dir,
        &dir.join(pki::SERVER_CERT_FILE),
        &dir.join(pki::SERVER_KEY_FILE),
        &["worker.lan"],
    );
}

/// What the certificate in `path` lists: DNS names and addresses.
pub(super) fn names_in(path: &Path) -> (Vec<String>, Vec<IpAddr>) {
    let chain = tls::load_certs(path).unwrap();
    pki::role::subject_alt_names(chain[0].as_ref()).unwrap()
}

/// A server config over the certificate in `cert`/`key`, trusting the CA of `dir`.
fn server_over(dir: &Path, cert: &Path, key: &Path) -> Arc<rustls::ServerConfig> {
    let resolver = Arc::new(SwappableCert::new(load_certified_key(cert, key).unwrap()));
    server_config(dir, &resolver)
}

fn dial_name(name: &str) -> ServerName<'static> {
    ServerName::try_from(name.to_string()).unwrap()
}

#[test]
fn migration_detects_an_old_certificate_and_reissues_it_once() {
    let dir = TempDir::new("migrate");
    let dir = dir.path().to_path_buf();
    pki::init(&dir).unwrap();
    assert!(
        !migrate_server_certificate(&dir, &[], &[]).unwrap(),
        "no server.pem is not a migration"
    );

    issue_old_server_certificate(&dir);
    assert!(!certificate_has_fixed_name(&server_der(&dir)));
    let ca_before = std::fs::read(dir.join(pki::CA_CERT_FILE)).unwrap();

    assert!(migrate_server_certificate(&dir, &[], &[lan([10, 20, 30, 40], false)]).unwrap());
    assert!(certificate_has_fixed_name(&server_der(&dir)));
    assert_eq!(
        std::fs::read(dir.join(pki::CA_CERT_FILE)).unwrap(),
        ca_before
    );

    assert!(
        !migrate_server_certificate(&dir, &[], &[lan([10, 20, 30, 40], false)]).unwrap(),
        "a certificate with the fixed name is left alone"
    );
}

// ---- Upgrading a 0.11.1 setup: the operator's names, files and clients must keep working ----

#[test]
fn migration_keeps_the_names_of_an_old_certificate() {
    let (dir, bundle) = pki_with_client("migrate-names");
    let (dir, bundle) = (dir.path().to_path_buf(), bundle.path().to_path_buf());
    // A 0.11.1 coordinator started with `--host render.lan --ip 100.64.1.9` (a VPN address).
    write_old_certificate(
        &dir,
        &dir.join(pki::SERVER_CERT_FILE),
        &dir.join(pki::SERVER_KEY_FILE),
        &["render.lan", "100.64.1.9"],
    );

    // The names the coordinator passes are the settings' names: the old certificate's operator
    // names, taken over once (see `names::configured_extra_names`). The reissue itself carries
    // nothing over.
    let operator = operator_names_in(&dir.join(pki::SERVER_CERT_FILE));
    assert_eq!(operator, ["render.lan", "100.64.1.9"]);
    assert!(migrate_server_certificate(&dir, &operator, &[lan([10, 20, 30, 40], false)]).unwrap());

    let (hosts, ips) = names_in(&dir.join(pki::SERVER_CERT_FILE));
    assert!(
        hosts.iter().any(|i: &String| i == COORDINATOR_TLS_NAME),
        "{hosts:?}"
    );
    assert!(
        hosts.iter().any(|i: &String| i == "render.lan"),
        "{hosts:?}"
    );
    assert!(
        ips.contains(&"100.64.1.9".parse::<IpAddr>().unwrap()),
        "{ips:?}"
    );
    assert!(
        ips.contains(&"10.20.30.40".parse::<IpAddr>().unwrap()),
        "{ips:?}"
    );

    // Both kinds of client still verify it: `join render.lan:7880` (the dialed host name, as
    // `join` now builds its config) and the VPN address, and a pairing client by the fixed name.
    let server = server_over(
        &dir,
        &dir.join(pki::SERVER_CERT_FILE),
        &dir.join(pki::SERVER_KEY_FILE),
    );
    handshake(
        fixed_name_client(&dir, &bundle),
        &server,
        dial_name("render.lan"),
    )
    .expect("join by host name");
    handshake(
        plain_client(&dir, &bundle),
        &server,
        dial_name("render.lan"),
    )
    .expect("an address-and-name client of 0.11.1");
    handshake(
        plain_client(&dir, &bundle),
        &server,
        dial_ip([100, 64, 1, 9]),
    )
    .expect("a client over the VPN address");
    handshake(
        fixed_name_client(&dir, &bundle),
        &server,
        dial_ip([192, 0, 2, 77]),
    )
    .expect("a pairing client whatever it dialed");
}

#[test]
fn a_join_client_still_verifies_a_coordinator_that_was_not_migrated_yet() {
    // The worker is upgraded before its coordinator: the old certificate has no fixed name,
    // so the fixed-name client falls back to the dialed name, as `join` did before.
    let (dir, bundle) = pki_with_client("join-old");
    let (dir, bundle) = (dir.path().to_path_buf(), bundle.path().to_path_buf());
    issue_old_server_certificate(&dir);
    let server = server_over(
        &dir,
        &dir.join(pki::SERVER_CERT_FILE),
        &dir.join(pki::SERVER_KEY_FILE),
    );
    handshake(
        fixed_name_client(&dir, &bundle),
        &server,
        dial_name("worker.lan"),
    )
    .expect("the dialed name is in the old certificate");
    handshake(
        fixed_name_client(&dir, &bundle),
        &server,
        dial_name("other.lan"),
    )
    .expect_err("a name the certificate lacks still fails");
}

#[test]
fn migration_and_reissue_use_the_custom_cert_and_key_files() {
    let (dir, _bundle) = pki_with_client("custom-files");
    let dir = dir.path().to_path_buf();
    let elsewhere = TempDir::new("custom-files-out");
    let elsewhere = elsewhere.path().to_path_buf();
    let files = ServerFiles {
        ca_dir: dir.clone(),
        cert: elsewhere.join("my-server.crt"),
        key: elsewhere.join("my-server.key"),
    };
    write_old_certificate(&dir, &files.cert, &files.key, &["custom.lan"]);
    let key_before = std::fs::read(&files.key).unwrap();

    let operator = operator_names_in(&files.cert);
    assert!(
        super::migrate_server_certificate(&files, &operator, &[lan([10, 20, 30, 40], false)])
            .unwrap()
    );

    let (hosts, _) = names_in(&files.cert);
    assert!(
        hosts.iter().any(|i: &String| i == COORDINATOR_TLS_NAME),
        "{hosts:?}"
    );
    assert!(
        hosts.iter().any(|i: &String| i == "custom.lan"),
        "{hosts:?}"
    );
    assert_ne!(std::fs::read(&files.key).unwrap(), key_before, "a new key");
    assert!(
        !dir.join(pki::SERVER_CERT_FILE).exists() && !dir.join(pki::SERVER_KEY_FILE).exists(),
        "no stray server files next to the CA"
    );
    let mut left: Vec<String> = std::fs::read_dir(&elsewhere)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(
        left,
        ["my-server.crt", "my-server.key"],
        "no staging (`.new`) or temporary file is left next to the pair"
    );

    // The address watch rewrites the same files and keeps the operator's name.
    let resolver = Arc::new(SwappableCert::new(
        load_certified_key(&files.cert, &files.key).unwrap(),
    ));
    let mut refresh = CertificateRefresh::new(
        files.clone(),
        operator,
        Arc::clone(&resolver),
        Arc::new(|_: &CertificateSwap| {}),
    );
    assert!(refresh.check(&[lan([10, 20, 30, 99], false)]).unwrap());
    let (hosts, ips) = names_in(&files.cert);
    assert!(
        hosts.iter().any(|i: &String| i == "custom.lan"),
        "{hosts:?}"
    );
    assert!(
        ips.contains(&"10.20.30.99".parse::<IpAddr>().unwrap()),
        "{ips:?}"
    );
    assert!(!dir.join(pki::SERVER_CERT_FILE).exists());
}

#[test]
fn a_swap_is_seen_by_the_next_handshake() {
    let (dir, bundle) = pki_with_client("swap");
    let (dir, bundle) = (dir.path().to_path_buf(), bundle.path().to_path_buf());
    issue_server_certificate(&dir, &[], &[lan([10, 20, 30, 40], false)]).unwrap();
    let key_a = load_certified_key(
        &dir.join(pki::SERVER_CERT_FILE),
        &dir.join(pki::SERVER_KEY_FILE),
    )
    .unwrap();
    let resolver = Arc::new(SwappableCert::new(key_a));
    let server = server_config(&dir, &resolver);
    let loopback = [127, 0, 0, 1];

    let before = handshake(plain_client(&dir, &bundle), &server, dial_ip(loopback)).unwrap();

    issue_server_certificate(&dir, &[], &[lan([10, 20, 30, 41], false)]).unwrap();
    resolver.swap(
        load_certified_key(
            &dir.join(pki::SERVER_CERT_FILE),
            &dir.join(pki::SERVER_KEY_FILE),
        )
        .unwrap(),
    );
    let after = handshake(plain_client(&dir, &bundle), &server, dial_ip(loopback)).unwrap();

    assert_ne!(
        before, after,
        "the same server config presents the swapped certificate"
    );
}

#[test]
fn a_pairing_client_verifies_the_fixed_name_whatever_address_it_dialed() {
    let (dir, bundle) = pki_with_client("pairing");
    let (dir, bundle) = (dir.path().to_path_buf(), bundle.path().to_path_buf());
    issue_server_certificate(&dir, &[], &[lan([10, 20, 30, 40], false)]).unwrap();
    let key = load_certified_key(
        &dir.join(pki::SERVER_CERT_FILE),
        &dir.join(pki::SERVER_KEY_FILE),
    )
    .unwrap();
    let resolver = Arc::new(SwappableCert::new(key));
    let server = server_config(&dir, &resolver);
    // Not in the certificate's addresses.
    let dialed = [192, 0, 2, 77];

    let err = handshake(plain_client(&dir, &bundle), &server, dial_ip(dialed))
        .expect_err("an address client must still fail for an address the certificate lacks");
    assert!(
        err.to_string()
            .to_lowercase()
            .contains("not valid for name"),
        "{err}"
    );

    handshake(fixed_name_client(&dir, &bundle), &server, dial_ip(dialed))
        .expect("a pairing client verifies the fixed name, not the dialed address");
}

#[test]
fn a_pairing_client_still_rejects_a_certificate_from_another_ca() {
    let (dir, bundle) = pki_with_client("pairing-ca");
    let (dir, bundle) = (dir.path().to_path_buf(), bundle.path().to_path_buf());
    let (other_dir, _other_bundle) = pki_with_client("pairing-other");
    let other_dir = other_dir.path().to_path_buf();
    issue_server_certificate(&other_dir, &[], &[lan([10, 20, 30, 40], false)]).unwrap();
    let key = load_certified_key(
        &other_dir.join(pki::SERVER_CERT_FILE),
        &other_dir.join(pki::SERVER_KEY_FILE),
    )
    .unwrap();
    let resolver = Arc::new(SwappableCert::new(key));
    // The other server trusts the client's CA so only the server certificate is at issue.
    let server = server_config(&dir, &resolver);

    let err = handshake(
        fixed_name_client(&dir, &bundle),
        &server,
        dial_ip([127, 0, 0, 1]),
    )
    .expect_err("the CA pin must hold");
    // Both CAs carry the same subject name, so the verifier may match the pinned CA by name
    // and then fail its signature check, instead of finding no issuer at all.
    let message = err.to_string().to_lowercase();
    assert!(
        message.contains("unknownissuer") || message.contains("badsignature"),
        "{err}"
    );
}

// Would fail if the client certificate's `ClientAuth`-only usage were dropped (a client
// certificate would then pass as a server certificate).
#[test]
fn a_client_certificate_is_refused_as_a_server_certificate() {
    let (dir, bundle) = pki_with_client("eku-client-as-server");
    let (dir, bundle) = (dir.path().to_path_buf(), bundle.path().to_path_buf());
    let key = load_certified_key(
        &bundle.join(pki::CLIENT_CERT_FILE),
        &bundle.join(pki::CLIENT_KEY_FILE),
    )
    .unwrap();
    let resolver = Arc::new(SwappableCert::new(key));
    let server = server_config(&dir, &resolver);

    let err = handshake(
        plain_client(&dir, &bundle),
        &server,
        dial_ip([127, 0, 0, 1]),
    )
    .expect_err("a ClientAuth certificate must not serve");
    // The refusal is about the usage: a server certificate is required, the presented one
    // allows client authentication only. Matched on the error, not its wording, which
    // changes between rustls releases.
    assert!(
        matches!(
            &err,
            rustls::Error::InvalidCertificate(rustls::CertificateError::InvalidPurposeContext {
                required: rustls::ExtendedKeyPurpose::ServerAuth,
                presented,
            }) if presented == &[rustls::ExtendedKeyPurpose::ClientAuth]
        ),
        "{err:?}"
    );
}

// Would fail if the server certificate lost its `ServerAuth`-only usage (it would then pass as a
// client certificate).
#[test]
fn a_server_certificate_is_refused_as_a_client_certificate() {
    let (dir, _bundle) = pki_with_client("eku-server-as-client");
    let dir = dir.path().to_path_buf();
    issue_server_certificate(&dir, &[], &[lan([10, 20, 30, 40], false)]).unwrap();
    let key = load_certified_key(
        &dir.join(pki::SERVER_CERT_FILE),
        &dir.join(pki::SERVER_KEY_FILE),
    )
    .unwrap();
    let resolver = Arc::new(SwappableCert::new(key));
    let server = server_config(&dir, &resolver);
    let ca = tls::load_ca(&dir.join(pki::CA_CERT_FILE)).unwrap();
    let chain = tls::load_certs(&dir.join(pki::SERVER_CERT_FILE)).unwrap();
    let key = tls::load_private_key(&dir.join(pki::SERVER_KEY_FILE)).unwrap();
    let as_client = tls::client_config(ca, chain, key).unwrap();

    handshake(as_client, &server, dial_ip([127, 0, 0, 1]))
        .expect_err("a ServerAuth certificate must not authenticate a client");
}
