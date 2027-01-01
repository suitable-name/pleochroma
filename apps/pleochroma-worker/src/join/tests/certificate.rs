use super::{ComputeMode, JoinArgs, PeerRole, TempDir, bundle_problem, bundle_role, prepare};
use crate::pki;
use std::fs;

// Fails when the join redeems its token before it looks at the certificate folder.
#[test]
fn the_commands_test_the_folder_before_the_token() {
    let folder = TempDir::new("join-folder-first");
    let blocker = folder.join("blocker");
    fs::write(&blocker, "a file").expect("blocker");
    let occupied = folder.join("occupied");
    let key = pki::CLIENT_KEY_FILE;
    fs::create_dir_all(occupied.join(key)).expect("a directory occupies the key path");
    let args = |cert_dir| JoinArgs {
        coordinator: "127.0.0.1:7880".to_owned(),
        cert_dir,
        slots: 2,
        threads: 0,
        compute_mode: ComputeMode::OnlyCpu,
        token: Some("not-a-token".to_owned()),
        enroll_addr: Some("127.0.0.1:1".to_owned()),
        payload_encoding: pleochroma_net::messages::adaptive::PayloadChoice::Auto,
    };
    for (out, obstruction) in [(blocker.join("certs"), "blocker"), (occupied.clone(), key)] {
        let refused = prepare(&args(out)).err().expect("refused");
        assert!(refused.starts_with("--cert-dir "), "{refused}");
        assert!(refused.contains(obstruction), "{refused}");
        assert!(refused.ends_with("The token is not used."), "{refused}");
    }
    assert!(occupied.join(key).is_dir());
    assert!(!occupied.join(pki::CA_CERT_FILE).exists());
    assert!(!occupied.join(pki::CLIENT_CERT_FILE).exists());
}

#[test]
fn join_reports_the_spent_token_when_a_conflict_arrives_after_preflight() {
    let dir = TempDir::new("join-bundle-late-conflict");
    let out = dir.join("certs");
    crate::enroll_client::check_bundle_folder(&out).expect("preflight succeeds");
    let blocked = out.join(pki::CLIENT_KEY_FILE);
    fs::create_dir_all(&blocked).expect("a conflicting entry arrives during enrollment");
    fs::write(blocked.join("notes.txt"), "mine").expect("write unrelated content");
    let redeemed = pleochroma_net::enroll::ClaimedBundle {
        ca_pem: "claimed CA".to_owned(),
        client_cert_pem: "claimed certificate".to_owned(),
        client_key_pem: zeroize::Zeroizing::new("claimed key".to_owned()),
    };
    let error = super::super::session::prepare_targets(
        &out,
        &["localhost:7880", "127.0.0.1:7880"],
        Some(&redeemed),
    )
    .err()
    .expect("publication fails before opening any target");
    assert!(error.contains(pki::CLIENT_KEY_FILE), "{error}");
    assert!(error.contains("The token is used up"), "{error}");
    assert_eq!(
        fs::read_to_string(blocked.join("notes.txt")).expect("unrelated file"),
        "mine"
    );
    assert!(!out.join(pki::CLIENT_CERT_FILE).exists());
    assert!(!out.join(pki::CA_CERT_FILE).exists());
}

#[test]
fn join_prepares_every_address_from_one_recovered_credentials_layout() {
    let dir = TempDir::new("recover-join-targets");
    let out = dir.join("certs");
    pki::init(dir.path()).expect("initialize the authority");
    pki::issue_client_with_role(dir.path(), "render-1", &out, PeerRole::Worker)
        .expect("issue a worker certificate");
    let ready = out.join(".pleochroma-bundle.ready");
    fs::create_dir(&ready).expect("create the decided staging folder");
    fs::rename(
        out.join(pki::CLIENT_KEY_FILE),
        ready.join(pki::CLIENT_KEY_FILE),
    )
    .expect("leave the private key waiting for placement");
    let addresses = ["localhost:7880", "127.0.0.1:7880"];
    let targets = super::super::session::prepare_targets(&out, &addresses, None)
        .expect("recover the certificate and construct both TLS targets");
    assert_eq!(
        targets
            .iter()
            .map(|target| target.addr.as_str())
            .collect::<Vec<_>>(),
        addresses,
    );
    assert!(!ready.exists());
}

#[test]
fn a_half_placed_certificate_is_finished_when_its_role_is_read() {
    let dir = TempDir::new("recover-join-certificate");
    let out = dir.join("cert");
    pki::init(dir.path()).expect("initialize the authority");
    pki::issue_client_with_role(dir.path(), "render-1", &out, PeerRole::Worker)
        .expect("issue a worker certificate");
    assert_eq!(bundle_problem(&out), None);

    let ready = out.join(".pleochroma-bundle.ready");
    fs::create_dir(&ready).expect("create the decided staging folder");
    for name in [
        pki::CLIENT_CERT_FILE,
        pki::CLIENT_KEY_FILE,
        pki::CA_CERT_FILE,
    ] {
        fs::rename(out.join(name), ready.join(name)).expect("stage the file");
    }
    assert_eq!(bundle_problem(&out), None);
    assert_eq!(
        bundle_role(&out).expect("read recovered role"),
        PeerRole::Worker
    );
    let mut names: Vec<_> = fs::read_dir(&out)
        .expect("read certificate folder")
        .map(|entry| {
            entry
                .expect("certificate folder entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    assert_eq!(names, ["ca.pem", "client.key", "client.pem"]);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&out, fs::Permissions::from_mode(0o555)).expect("make read-only");
        let role = bundle_role(&out);
        fs::set_permissions(&out, fs::Permissions::from_mode(0o755)).expect("restore access");
        assert_eq!(role.expect("read role without writing"), PeerRole::Worker);
    }
}
