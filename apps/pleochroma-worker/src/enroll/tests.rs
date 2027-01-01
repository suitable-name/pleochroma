// The tests of `crate::enroll`, split by subject: the registry, the connection handler, the
// rollback of a claim whose reply is lost, fairness between peers and the listener's accept
// loop. This file holds what they share.

use super::{EnrollConfig, connection::handle_enroll_connection, registry::EnrollRegistry};
use crate::{blocks::deadline_stream::TimeoutWrite, pki, test_support::TempDir};
use pleochroma_net::{
    enroll::{EnrollRequest, EnrollResponse},
    token,
};
use std::{
    io::{Cursor, Read, Write},
    net::SocketAddr,
    time::Duration,
};
use zeroize::Zeroizing;

mod fairness_tests;
mod handler_tests;
mod listener_tests;
mod pre_hello_tests;
mod registry_tests;
mod reply_tests;
mod rollback_tests;
mod secret_path_tests;
mod swap_tests;

/// Fails when an enrollment test file grows past 800 lines or the tests go back into
/// one file.
#[test]
fn every_enrollment_test_file_stays_within_the_line_limit() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/enroll");
    let mut files: Vec<_> = std::fs::read_dir(source.join("tests"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.push(source.join("tests.rs"));
    assert!(files.len() > 5, "split by subject: {files:?}");
    for file in files {
        let lines = std::fs::read_to_string(&file).unwrap().lines().count();
        assert!(lines <= 800, "{} has {lines} lines", file.display());
    }
}

/// Whether the item starting with `item` in `source` is marked `#[cfg(test)]`.
fn is_test_only(source: &str, item: &str) -> bool {
    source
        .find(item)
        .is_some_and(|at| source[..at].trim_end().ends_with("#[cfg(test)]"))
}

/// Fails when one of the functions without a production caller comes back, or a helper
/// only the tests use is compiled into the program.
#[test]
fn no_public_enrollment_function_is_left_without_a_production_caller() {
    let registry = include_str!("registry.rs");
    let module = include_str!("mod.rs");
    let pki = include_str!("../pki/mod.rs");

    assert!(!registry.contains("fn issue("));
    assert!(!module.contains("fn spawn_enroll_listener"));
    assert!(!pki.contains("fn default_monitor_allowlist_path"));
    assert!(!pki.contains("fn default_admin_allowlist_path"));
    assert!(is_test_only(registry, "pub(super) fn issue_with_ttl("));
    assert!(is_test_only(pki, "pub fn issue_client("));
    assert!(registry.contains("self.issue_role_with_ttl(pki_dir, name, self.role, ttl)"));
}

/// Fails when a certificate or enrollment test file grows a temp folder helper or an
/// in-memory duplex of its own again instead of the shared ones.
#[test]
fn certificate_and_enrollment_tests_share_one_temp_folder_and_one_duplex() {
    let connection = include_str!("connection.rs");
    for source in [
        connection,
        include_str!("../certs/tests.rs"),
        include_str!("../pki/tests.rs"),
        include_str!("../pki/role.rs"),
        include_str!("../enroll_client/mod.rs"),
    ] {
        assert!(!source.contains("struct TempDir"));
        assert!(!source.contains("fn temp_dir("));
        assert!(!source.contains("struct DuplexHalf"));
    }
    assert!(connection.contains("use crate::enroll::tests::DuplexHalf;"));
}

/// The operator secret every registry built by [`authorised_registry`] accepts.
const OPERATOR_SECRET: [u8; 32] = [7u8; 32];

/// A viewer registry that authorises `IssueAuthorized` requests carrying
/// [`OPERATOR_SECRET`].
fn authorised_registry() -> EnrollRegistry {
    EnrollRegistry::new().with_operator_secret(Zeroizing::new(OPERATOR_SECRET))
}

fn loopback_peer() -> SocketAddr {
    "127.0.0.1:54321".parse().unwrap()
}

fn remote_peer() -> SocketAddr {
    "203.0.113.7:54321".parse().unwrap()
}

/// Sends one `IssueAuthorized { name }` carrying [`OPERATOR_SECRET`] from loopback
/// through `registry`'s connection handler.
fn issue_via_handler(
    registry: &EnrollRegistry,
    dir: &std::path::Path,
    name: &str,
) -> EnrollResponse {
    let mut input = Vec::new();
    pleochroma_net::messages::write_message(
        &mut input,
        &EnrollRequest::IssueAuthorized {
            name: name.to_string(),
            operator_secret: OPERATOR_SECRET,
        },
    )
    .unwrap();
    let mut duplex = DuplexHalf::new(input);
    handle_enroll_connection(&mut duplex, registry, dir, None, Some(loopback_peer())).unwrap();
    pleochroma_net::messages::read_message(&mut Cursor::new(duplex.out)).unwrap()
}

/// Runs one `Claim { secret }` through the connection handler and returns the reply.
fn claim_via_handler(
    registry: &EnrollRegistry,
    dir: &std::path::Path,
    allowlist: Option<&std::path::Path>,
    token_text: &str,
    peer: SocketAddr,
) -> EnrollResponse {
    let decoded = token::decode(token_text).unwrap();
    let mut input = Vec::new();
    pleochroma_net::messages::write_message(
        &mut input,
        &EnrollRequest::Claim {
            secret: *decoded.secret,
        },
    )
    .unwrap();
    let mut duplex = DuplexHalf::new(input);
    handle_enroll_connection(&mut duplex, registry, dir, allowlist, Some(peer)).unwrap();
    pleochroma_net::messages::read_message(&mut Cursor::new(duplex.out)).unwrap()
}

/// The DER bytes of the one certificate in `pem`.
fn rustls_pemfile_cert(pem: &str) -> Vec<u8> {
    let temp = TempDir::new("pem");
    let path = temp.join("cert.pem");
    std::fs::write(&path, pem).unwrap();
    pleochroma_net::tls::load_certs(&path).unwrap()[0].to_vec()
}

/// A real CA, server certificate and enrollment config on an ephemeral loopback port.
fn real_config(label: &str) -> (TempDir, EnrollConfig) {
    let temp = TempDir::new(label);
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    pki::issue_server(&dir, &[], &["127.0.0.1".parse().unwrap()]).unwrap();
    let certificate = std::sync::Arc::new(crate::certs::SwappableCert::new(
        crate::certs::load_certified_key(
            &dir.join(pki::SERVER_CERT_FILE),
            &dir.join(pki::SERVER_KEY_FILE),
        )
        .unwrap(),
    ));
    let config = EnrollConfig::build(
        "127.0.0.1:0".parse().unwrap(),
        &dir.join(pki::CA_CERT_FILE),
        certificate,
        Some(dir.join(pki::VIEWER_ALLOWLIST_FILE)),
        pleochroma_net::messages::PeerRole::Viewer,
    )
    .unwrap();
    (temp, config)
}

/// A `Read + Write` double over two independent in-memory buffers: the request is pre-loaded,
/// the reply collects in `out`. Shared by every enroll test, including the in-file ones in
/// `connection.rs`.
pub(in crate::enroll) struct DuplexHalf {
    in_: Cursor<Vec<u8>>,
    pub(in crate::enroll) out: Vec<u8>,
    /// Every write timeout armed on the stream, in order.
    pub(in crate::enroll) write_timeouts: Vec<Option<Duration>>,
}

impl DuplexHalf {
    pub(in crate::enroll) fn new(input: Vec<u8>) -> Self {
        Self {
            in_: Cursor::new(input),
            out: Vec::new(),
            write_timeouts: Vec::new(),
        }
    }
}

impl TimeoutWrite for DuplexHalf {
    fn set_write_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        self.write_timeouts.push(duration);
        Ok(())
    }
}

impl Read for DuplexHalf {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.in_.read(buf)
    }
}

impl Write for DuplexHalf {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.out.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A connection whose request arrives but whose reply cannot be written (the device left).
struct BrokenReply {
    in_: Cursor<Vec<u8>>,
}

impl BrokenReply {
    fn new(input: Vec<u8>) -> Self {
        Self {
            in_: Cursor::new(input),
        }
    }
}

impl TimeoutWrite for BrokenReply {
    fn set_write_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl Read for BrokenReply {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.in_.read(buf)
    }
}

impl Write for BrokenReply {
    fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
        Err(std::io::ErrorKind::BrokenPipe.into())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Err(std::io::ErrorKind::BrokenPipe.into())
    }
}
