//! In-crate tests of the TLS configs, the PEM loaders and the fixed-name verifier: the
//! security core of the transport, exercised with certificates from a private test CA. They
//! stand in this crate, which is published without `apps/pleochroma-worker`.

use super::{
    TlsError, client_config, fingerprint, load_ca, load_certs, load_private_key, server_config,
    test_pki::{TestCa, Validity},
};
use rcgen::ExtendedKeyUsagePurpose::{ClientAuth, ServerAuth};
use rustls::{
    ClientConnection, RootCertStore, ServerConnection,
    pki_types::{CertificateDer, ServerName},
};

/// Runs a handshake between two in-memory connections.
fn drive(
    client: &mut ClientConnection,
    server: &mut ServerConnection,
) -> Result<(), rustls::Error> {
    for _ in 0..10 {
        let mut to_server = Vec::new();
        while client.wants_write() {
            client.write_tls(&mut to_server).unwrap();
        }
        let mut rest: &[u8] = &to_server;
        while !rest.is_empty() {
            server.read_tls(&mut rest).unwrap();
            server.process_new_packets()?;
        }

        let mut to_client = Vec::new();
        while server.wants_write() {
            server.write_tls(&mut to_client).unwrap();
        }
        let mut rest: &[u8] = &to_client;
        while !rest.is_empty() {
            client.read_tls(&mut rest).unwrap();
            client.process_new_packets()?;
        }

        if !client.is_handshaking() && !server.is_handshaking() {
            return Ok(());
        }
    }
    Err(rustls::Error::General(
        "the handshake did not finish".to_string(),
    ))
}

fn roots(ca: &TestCa) -> RootCertStore {
    let mut store = RootCertStore::empty();
    store.add(ca.der.clone()).unwrap();
    store
}

fn name(dialed: &str) -> ServerName<'static> {
    ServerName::try_from(dialed.to_string()).unwrap()
}

/// One handshake: the server's certificate is signed by `server_ca` (valid for
/// `server_names`, `server_validity`), the client's by `client_ca`; the client trusts
/// `server_ca`, the server trusts `client_ca`, and the client dials `dialed`. Returns the
/// outcome, the server connection and the client certificate.
fn handshake(
    server_ca: &TestCa,
    client_ca: &TestCa,
    server_names: &[&str],
    server_validity: Validity,
    dialed: &str,
) -> (
    Result<(), rustls::Error>,
    ServerConnection,
    CertificateDer<'static>,
) {
    let server_leaf = server_ca.leaf(server_names, ServerAuth, server_validity);
    let client_leaf = client_ca.leaf(&[], ClientAuth, Validity::Valid);
    // The server trusts `client_ca`; the client trusts `server_ca`.
    let server_cfg = server_config(
        roots(client_ca),
        vec![server_leaf.der.clone()],
        server_leaf.key.clone_key(),
    )
    .unwrap();
    let client_cfg = client_config(
        roots(server_ca),
        vec![client_leaf.der.clone()],
        client_leaf.key.clone_key(),
    )
    .unwrap();
    let mut client = ClientConnection::new(client_cfg, name(dialed)).unwrap();
    let mut server = ServerConnection::new(server_cfg).unwrap();
    let result = drive(&mut client, &mut server);
    (result, server, client_leaf.der)
}

#[test]
fn a_mutual_handshake_succeeds_and_the_server_sees_the_client_certificate() {
    let ca = TestCa::new("test ca");
    let (result, server, client_der) =
        handshake(&ca, &ca, &["worker.lan"], Validity::Valid, "worker.lan");
    result.unwrap();
    let peer = server.peer_certificates().expect("a client certificate");
    assert_eq!(fingerprint(&peer[0]), fingerprint(&client_der));
    assert_eq!(
        server.protocol_version(),
        Some(rustls::ProtocolVersion::TLSv1_3)
    );
}

/// The crate's own configs negotiate the post-quantum hybrid key exchange on both sides.
/// Fails on a ring provider, which has no such group.
#[test]
fn a_mutual_handshake_negotiates_the_post_quantum_hybrid_key_exchange() {
    let ca = TestCa::new("test ca");
    let server_leaf = ca.leaf(&["worker.lan"], ServerAuth, Validity::Valid);
    let client_leaf = ca.leaf(&[], ClientAuth, Validity::Valid);
    let server_cfg = server_config(
        roots(&ca),
        vec![server_leaf.der.clone()],
        server_leaf.key.clone_key(),
    )
    .unwrap();
    let client_cfg = client_config(
        roots(&ca),
        vec![client_leaf.der.clone()],
        client_leaf.key.clone_key(),
    )
    .unwrap();
    let mut client = ClientConnection::new(client_cfg, name("worker.lan")).unwrap();
    let mut server = ServerConnection::new(server_cfg).unwrap();
    drive(&mut client, &mut server).unwrap();
    let client_group = client
        .negotiated_key_exchange_group()
        .expect("client group");
    let server_group = server
        .negotiated_key_exchange_group()
        .expect("server group");
    assert_eq!(client_group.name(), rustls::NamedGroup::X25519MLKEM768);
    assert_eq!(server_group.name(), rustls::NamedGroup::X25519MLKEM768);
}

#[test]
fn a_client_certificate_from_another_ca_is_refused_by_the_server() {
    let ca = TestCa::new("test ca");
    let stranger = TestCa::new("stranger");
    // The server trusts `stranger` for clients, so the client's `ca` certificate is unknown.
    let server_leaf = ca.leaf(&["worker.lan"], ServerAuth, Validity::Valid);
    let client_leaf = ca.leaf(&[], ClientAuth, Validity::Valid);
    let server_cfg = server_config(
        roots(&stranger),
        vec![server_leaf.der.clone()],
        server_leaf.key.clone_key(),
    )
    .unwrap();
    let client_cfg = client_config(
        roots(&ca),
        vec![client_leaf.der.clone()],
        client_leaf.key.clone_key(),
    )
    .unwrap();
    let mut client = ClientConnection::new(client_cfg, name("worker.lan")).unwrap();
    let mut server = ServerConnection::new(server_cfg).unwrap();
    assert!(drive(&mut client, &mut server).is_err());
}

#[test]
fn a_server_certificate_for_another_name_an_expired_one_and_another_ca_are_refused() {
    let ca = TestCa::new("test ca");
    let stranger = TestCa::new("stranger");

    let (wrong_name, _, _) = handshake(&ca, &ca, &["worker.lan"], Validity::Valid, "other.lan");
    assert!(
        matches!(
            wrong_name,
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::NotValidForName
                    | rustls::CertificateError::NotValidForNameContext { .. }
            ))
        ),
        "{wrong_name:?}"
    );

    let (expired, _, _) = handshake(&ca, &ca, &["worker.lan"], Validity::Expired, "worker.lan");
    assert!(
        matches!(
            expired,
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::Expired | rustls::CertificateError::ExpiredContext { .. }
            ))
        ),
        "{expired:?}"
    );

    // The client trusts `stranger`, but the server's certificate comes from `ca`.
    let server_leaf = ca.leaf(&["worker.lan"], ServerAuth, Validity::Valid);
    let client_leaf = ca.leaf(&[], ClientAuth, Validity::Valid);
    let server_cfg = server_config(
        roots(&ca),
        vec![server_leaf.der.clone()],
        server_leaf.key.clone_key(),
    )
    .unwrap();
    let client_cfg = client_config(
        roots(&stranger),
        vec![client_leaf.der.clone()],
        client_leaf.key.clone_key(),
    )
    .unwrap();
    let mut client = ClientConnection::new(client_cfg, name("worker.lan")).unwrap();
    let mut server = ServerConnection::new(server_cfg).unwrap();
    assert!(matches!(
        drive(&mut client, &mut server),
        Err(rustls::Error::InvalidCertificate(
            rustls::CertificateError::UnknownIssuer
        ))
    ));
}

#[test]
fn the_loaders_read_pem_files_and_name_what_is_missing() {
    let guard = crate::test_dir::TempDir::new("loaders");
    let dir = guard.path();
    let ca = TestCa::new("test ca");
    let leaf = ca.leaf(&["worker.lan"], ServerAuth, Validity::Valid);

    let ca_path = dir.join("ca.pem");
    let key_path = dir.join("leaf.key");
    std::fs::write(&ca_path, &ca.pem).unwrap();
    std::fs::write(&key_path, &leaf.key_pem).unwrap();

    let certs = load_certs(&ca_path).unwrap();
    assert_eq!(certs.len(), 1);
    assert_eq!(certs[0], ca.der);
    assert_eq!(load_ca(&ca_path).unwrap().roots.len(), 1);
    load_private_key(&key_path).unwrap();

    // A chain file keeps its order: leaf first.
    let chain_path = dir.join("chain.pem");
    std::fs::write(&chain_path, format!("{}{}", leaf.pem, ca.pem)).unwrap();
    let chain = load_certs(&chain_path).unwrap();
    assert_eq!(chain, vec![leaf.der.clone(), ca.der.clone()]);

    let text_path = dir.join("text.pem");
    std::fs::write(&text_path, "no pem blocks in here\n").unwrap();
    assert!(matches!(
        load_certs(&text_path),
        Err(TlsError::NoCertificates { .. })
    ));
    assert!(matches!(
        load_private_key(&text_path),
        Err(TlsError::NoPrivateKey { .. })
    ));
    assert!(matches!(
        load_private_key(&ca_path),
        Err(TlsError::NoPrivateKey { .. })
    ));
    assert!(matches!(
        load_certs(&dir.join("missing.pem")),
        Err(TlsError::Io { .. })
    ));

    // A PEM block whose bytes are not a certificate cannot become a trust anchor.
    let junk_path = dir.join("junk.pem");
    std::fs::write(
        &junk_path,
        "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n",
    )
    .unwrap();
    assert!(matches!(load_ca(&junk_path), Err(TlsError::Rustls(_))));
}

#[cfg(feature = "pairing")]
mod fixed_name {
    use super::*;
    use crate::tls::{COORDINATOR_TLS_NAME, client_config_fixed_name};

    /// A handshake whose client is built by `build_client`.
    fn run(
        ca: &TestCa,
        server_names: &[&str],
        validity: Validity,
        dialed: &str,
        fixed: bool,
    ) -> Result<(), rustls::Error> {
        let server_leaf = ca.leaf(server_names, ServerAuth, validity);
        let client_leaf = ca.leaf(&[], ClientAuth, Validity::Valid);
        let server_cfg = server_config(
            roots(ca),
            vec![server_leaf.der.clone()],
            server_leaf.key.clone_key(),
        )
        .unwrap();
        let build = if fixed {
            client_config_fixed_name
        } else {
            client_config
        };
        let client_cfg = build(
            roots(ca),
            vec![client_leaf.der.clone()],
            client_leaf.key.clone_key(),
        )
        .unwrap();
        let mut client = ClientConnection::new(client_cfg, name(dialed)).unwrap();
        let mut server = ServerConnection::new(server_cfg).unwrap();
        drive(&mut client, &mut server)
    }

    #[test]
    fn the_fixed_name_is_checked_whatever_address_was_dialed() {
        let ca = TestCa::new("test ca");
        run(
            &ca,
            &[COORDINATOR_TLS_NAME],
            Validity::Valid,
            "192.168.1.9",
            true,
        )
        .unwrap();
        // A plain client checks the dialed address, which the certificate does not carry.
        assert!(
            run(
                &ca,
                &[COORDINATOR_TLS_NAME],
                Validity::Valid,
                "192.168.1.9",
                false
            )
            .is_err()
        );
    }

    #[test]
    fn a_certificate_without_the_fixed_name_is_checked_against_the_dialed_name() {
        let ca = TestCa::new("test ca");
        run(&ca, &["worker.lan"], Validity::Valid, "worker.lan", true).unwrap();
        assert!(run(&ca, &["worker.lan"], Validity::Valid, "other.lan", true).is_err());
    }

    #[test]
    fn a_certificate_of_another_authority_is_refused_even_with_the_fixed_name() {
        let (ca, stranger) = (TestCa::new("test ca"), TestCa::new("stranger"));
        let server_leaf = ca.leaf(&[COORDINATOR_TLS_NAME], ServerAuth, Validity::Valid);
        let client_leaf = ca.leaf(&[], ClientAuth, Validity::Valid);
        let server_cfg = server_config(
            roots(&ca),
            vec![server_leaf.der.clone()],
            server_leaf.key.clone_key(),
        )
        .unwrap();
        let client_cfg = client_config_fixed_name(
            roots(&stranger),
            vec![client_leaf.der.clone()],
            client_leaf.key.clone_key(),
        )
        .unwrap();
        let mut client = ClientConnection::new(client_cfg, name("192.168.1.9")).unwrap();
        let mut server = ServerConnection::new(server_cfg).unwrap();
        let result = drive(&mut client, &mut server);
        assert!(
            matches!(
                result,
                Err(rustls::Error::InvalidCertificate(
                    rustls::CertificateError::UnknownIssuer
                ))
            ),
            "{result:?}"
        );
    }

    #[test]
    fn an_expired_certificate_is_refused_even_with_the_fixed_name() {
        let ca = TestCa::new("test ca");
        let result = run(
            &ca,
            &[COORDINATOR_TLS_NAME],
            Validity::Expired,
            "192.168.1.9",
            true,
        );
        assert!(
            matches!(
                result,
                Err(rustls::Error::InvalidCertificate(
                    rustls::CertificateError::Expired
                        | rustls::CertificateError::ExpiredContext { .. }
                ))
            ),
            "{result:?}"
        );
    }
}
