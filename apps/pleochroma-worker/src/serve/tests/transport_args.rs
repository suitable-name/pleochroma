//! What `serve::start` builds from its arguments before any socket is opened: the plaintext
//! transport and its loopback-only rule, and the viewer allowlist a new coordinator starts with.

use super::mtls::{default_serve_args, tls_args_over};
use crate::{
    cli::Transport as Requested,
    serve::tls::{Transport, build_transport},
    test_support::TempDir,
};
use std::{net::SocketAddr, path::PathBuf};

/// The bare `serve` arguments with `--insecure-no-tls` on `bind`.
fn insecure_on(bind: &str, allow_remote: bool) -> crate::cli::ServeArgs {
    crate::cli::ServeArgs {
        bind: bind.to_string(),
        allow_remote,
        transport: Requested::InsecureNoTls,
        ..default_serve_args()
    }
}

/// `--insecure-no-tls` is for loopback debugging only -- combined with a non-loopback `--bind`,
/// `build_transport` must refuse it outright, even if `--allow-remote` is also set (that flag
/// governs the loopback/non-loopback bind check, a separate, independent gate -- see `start`'s
/// doc comment).
#[test]
fn insecure_no_tls_with_a_non_loopback_bind_is_refused() {
    let args = insecure_on("0.0.0.0:7878", true);
    let bind_addr: SocketAddr = args.bind.parse().unwrap();
    let err = build_transport(&args, bind_addr).unwrap_err();
    assert!(err.contains("--insecure-no-tls"), "{err}");
}

/// The loopback counterpart to the refusal above -- `--insecure-no-tls` combined with a loopback
/// bind must succeed and produce `Transport::Insecure`.
#[test]
fn insecure_no_tls_with_a_loopback_bind_is_accepted() {
    let args = insecure_on("127.0.0.1:7878", false);
    let bind_addr: SocketAddr = args.bind.parse().unwrap();
    assert!(matches!(
        build_transport(&args, bind_addr).unwrap(),
        Transport::Insecure
    ));
}

/// A CA and a server certificate with no viewer allowlist yet: the new coordinator's certificate
/// folder.
fn fresh_pki(name: &str) -> TempDir {
    let pki = TempDir::new(name);
    crate::pki::init(pki.path()).unwrap();
    crate::pki::issue_server(
        pki.path(),
        &["localhost".to_string()],
        &["127.0.0.1".parse().unwrap()],
    )
    .unwrap();
    assert!(!pki.join(crate::pki::VIEWER_ALLOWLIST_FILE).exists());
    pki
}

/// A new coordinator has no paired viewer, and pairing needs it running: it starts, with an empty
/// viewer allowlist created next to the CA, so nobody is trusted yet.
#[test]
fn a_missing_default_viewer_allowlist_is_created_empty() {
    let pki = fresh_pki("fresh-allowlist-pki");
    let bind_addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let transport = build_transport(&tls_args_over(pki.path()), bind_addr).unwrap();
    assert!(matches!(transport, Transport::Tls { .. }));
    let allowlist = pki.join(crate::pki::VIEWER_ALLOWLIST_FILE);
    assert_eq!(std::fs::read_to_string(&allowlist).unwrap(), "");
    assert!(
        pleochroma_net::tls::Allowlist::load(&allowlist)
            .unwrap()
            .is_empty()
    );
}

/// A missing `--allowlist` given on the command line is likely a typo: the start fails and
/// nothing is created, neither that file nor the default one.
#[test]
fn a_missing_explicit_allowlist_still_fails_the_start() {
    let pki = fresh_pki("typo-allowlist-pki");
    let typo: PathBuf = pki.join("allowlist-viewrs.txt");
    let mut args = tls_args_over(pki.path());
    args.allowlist = Some(typo.clone());
    let bind_addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let err = build_transport(&args, bind_addr).unwrap_err();
    assert!(err.contains("--allowlist"), "{err}");
    assert!(!typo.exists());
    assert!(!pki.join(crate::pki::VIEWER_ALLOWLIST_FILE).exists());
}
