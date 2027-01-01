use super::*;
use crate::test_support::TempDir;

#[test]
fn init_writes_a_ca_and_refuses_to_overwrite_it() {
    let dir = TempDir::new("init");
    init(dir.path()).unwrap();
    assert!(dir.join(CA_CERT_FILE).exists());
    assert!(dir.join(CA_KEY_FILE).exists());

    let err = init(dir.path()).unwrap_err().to_string();
    assert!(err.contains("already contains a CA"), "{err}");
}

#[test]
fn issue_server_requires_at_least_one_san() {
    let dir = TempDir::new("issue-server-no-san");
    init(dir.path()).unwrap();

    let err = issue_server(dir.path(), &[], &[]).unwrap_err().to_string();
    assert!(err.contains("--host or --ip"), "{err}");
}

// Would fail if a requested host or address were left out of the subject alternative names, or
// the fixed coordinator name were not added.
#[test]
fn issue_server_writes_a_cert_with_the_requested_sans() {
    let dir = TempDir::new("issue-server");
    init(dir.path()).unwrap();
    issue_server(
        dir.path(),
        &["worker.lan".to_string()],
        &["10.0.0.5".parse().unwrap()],
    )
    .unwrap();

    assert!(dir.join(SERVER_KEY_FILE).exists());
    let chain = tls::load_certs(&dir.join(SERVER_CERT_FILE)).unwrap();
    let (names, ips) = role::subject_alt_names(chain[0].as_ref()).unwrap();
    assert!(names.iter().any(|n| n == "worker.lan"), "{names:?}");
    assert!(
        names.iter().any(|n| n == tls::COORDINATOR_TLS_NAME),
        "{names:?}"
    );
    assert_eq!(ips, vec!["10.0.0.5".parse::<IpAddr>().unwrap()]);
}

#[test]
fn issue_client_writes_a_bundle_and_updates_the_allowlist() {
    let dir = TempDir::new("issue-client-dir");
    let out = TempDir::new("issue-client-out");
    init(dir.path()).unwrap();
    issue_client(dir.path(), "laptop", out.path()).unwrap();

    assert!(out.join(CA_CERT_FILE).exists());
    assert!(out.join(CLIENT_CERT_FILE).exists());
    assert!(out.join(CLIENT_KEY_FILE).exists());

    let allowlist_text = std::fs::read_to_string(dir.join(VIEWER_ALLOWLIST_FILE)).unwrap();
    assert!(allowlist_text.contains("# laptop"), "{allowlist_text}");

    let client_der = tls::load_certs(&out.join(CLIENT_CERT_FILE)).unwrap();
    let fp = tls::fingerprint(&client_der[0]);
    let allowlist = tls::Allowlist::load(&dir.join(VIEWER_ALLOWLIST_FILE)).unwrap();
    assert!(allowlist.contains(&fp));
}

#[test]
fn issue_client_rejects_an_empty_name() {
    let dir = TempDir::new("issue-client-empty-name");
    init(dir.path()).unwrap();
    let err = issue_client(dir.path(), "  ", &dir.join("bundle"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("--name"), "{err}");
}

// Would fail if either command wrote anything, or lost the hint to run `cert init`.
#[test]
fn issue_server_and_issue_client_fail_clearly_without_an_existing_ca() {
    let dir = TempDir::new("no-ca");
    let out = TempDir::new("no-ca-out");
    let err = issue_server(dir.path(), &["worker.lan".to_string()], &[])
        .unwrap_err()
        .to_string();
    assert!(err.contains("cert init"), "{err}");

    let err = issue_client(dir.path(), "laptop", &out.join("bundle"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("cert init"), "{err}");
    assert!(!out.join("bundle").join(CLIENT_CERT_FILE).exists());
}

#[test]
fn default_allowlist_paths_sit_beside_the_ca_file() {
    let ca = Path::new("C:/pki-that-does-not-exist/ca.pem");
    assert_eq!(
        default_viewer_allowlist_path(ca),
        PathBuf::from("C:/pki-that-does-not-exist").join(VIEWER_ALLOWLIST_FILE)
    );
    assert_eq!(
        default_worker_allowlist_path(ca),
        PathBuf::from("C:/pki-that-does-not-exist").join(WORKER_ALLOWLIST_FILE)
    );
}

/// `--role worker` prefixes the Common Name, lands in the WORKER allowlist only, and a
/// viewer name that would look like a worker's is refused.
#[test]
fn issue_client_with_the_worker_role_uses_the_prefix_and_the_worker_allowlist() {
    let dir = TempDir::new("issue-worker-dir");
    let out = TempDir::new("issue-worker-out");
    init(dir.path()).unwrap();
    issue_client_with_role(dir.path(), "gpu-box", out.path(), PeerRole::Worker).unwrap();

    let der = tls::load_certs(&out.join(CLIENT_CERT_FILE)).unwrap();
    assert_eq!(
        role::subject_common_name(&der[0]).unwrap().as_deref(),
        Some("worker:gpu-box")
    );
    assert_eq!(role_of_certificate(&der[0]).unwrap(), PeerRole::Worker);
    let workers = tls::Allowlist::load(&dir.join(WORKER_ALLOWLIST_FILE)).unwrap();
    assert!(workers.contains(&tls::fingerprint(&der[0])));
    assert!(!dir.join(VIEWER_ALLOWLIST_FILE).exists());

    let err = issue_client(dir.path(), "worker:sneaky", out.path())
        .unwrap_err()
        .to_string();
    assert!(err.contains("--role worker"), "{err}");
}

// Pins the header of `pki`: four roles come out of `issue_client_in_memory`, each with the
// prefix of its role, and each role has its own allowlist file beside the CA.
#[test]
fn every_role_gets_its_own_common_name_prefix_and_allowlist_file() {
    let dir = TempDir::new("four-roles");
    init(dir.path()).unwrap();
    let cases = [
        (PeerRole::Viewer, "laptop", VIEWER_ALLOWLIST_FILE),
        (PeerRole::Worker, "worker:laptop", WORKER_ALLOWLIST_FILE),
        (PeerRole::Monitor, "monitor:laptop", MONITOR_ALLOWLIST_FILE),
        (PeerRole::Admin, "admin:laptop", ADMIN_ALLOWLIST_FILE),
    ];
    for (role, common_name, file) in cases {
        let bundle = issue_client_in_memory(dir.path(), "laptop", role).unwrap();
        assert_eq!(bundle.common_name, common_name);
        assert_eq!(allowlist_in(dir.path(), role), dir.join(file));
        let pem = TempDir::new("four-roles-pem");
        std::fs::write(pem.join("client.pem"), &bundle.client_cert_pem).unwrap();
        let chain = tls::load_certs(&pem.join("client.pem")).unwrap();
        assert_eq!(role_of_certificate(&chain[0]).unwrap(), role);
    }
}

// Pins `issue_client_in_memory`'s promise (no disk, no allowlist) and the three-file bundle of
// `issue_client_with_role` (no temporary file is left behind by the atomic writes).
#[test]
fn an_in_memory_bundle_writes_nothing_and_a_file_bundle_is_exactly_three_files() {
    let dir = TempDir::new("bundle-files");
    let out = TempDir::new("bundle-files-out");
    init(dir.path()).unwrap();
    let names = |path: &Path| {
        let mut found: Vec<String> = std::fs::read_dir(path)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        found.sort();
        found
    };
    let before = names(dir.path());

    issue_client_in_memory(dir.path(), "tablet", PeerRole::Viewer).unwrap();
    assert_eq!(
        names(dir.path()),
        before,
        "nothing is written, no allowlist line either"
    );

    issue_client_with_role(dir.path(), "laptop", out.path(), PeerRole::Viewer).unwrap();
    let mut expected: Vec<String> = [CA_CERT_FILE, CLIENT_CERT_FILE, CLIENT_KEY_FILE]
        .map(String::from)
        .to_vec();
    expected.sort();
    assert_eq!(names(out.path()), expected);
}

// Pins the text of `ReservedRolePrefix`: it names the way each prefix is obtained.
#[test]
fn a_viewer_name_with_a_role_prefix_is_refused_with_the_way_to_get_that_role() {
    let dir = TempDir::new("reserved-prefix");
    init(dir.path()).unwrap();

    for name in ["worker:x", "monitor:x", "admin:x"] {
        let err = issue_client_in_memory(dir.path(), name, PeerRole::Viewer)
            .err()
            .expect("a viewer cannot take a role prefix")
            .to_string();
        assert!(err.contains("--role worker"), "{err}");
        assert!(
            err.contains("cert issue-token --role monitor|admin"),
            "{err}"
        );
    }
}

// Fails when an issue path puts the name into the certificate as it was typed.
#[test]
fn every_issue_path_cleans_and_cuts_the_certificate_name() {
    let dir = TempDir::new("clean-name");
    let out = TempDir::new("clean-name-out");
    init(dir.path()).unwrap();
    let long = "a".repeat(200);
    let name_of = |pem: &Path| {
        let der = tls::load_certs(pem).unwrap();
        role::subject_common_name(&der[0]).unwrap().unwrap()
    };

    issue_client_with_role(dir.path(), "lap\ttop\u{7} ", out.path(), PeerRole::Viewer).unwrap();
    assert_eq!(name_of(&out.join(CLIENT_CERT_FILE)), "laptop");
    issue_client_with_role(dir.path(), &long, out.path(), PeerRole::Viewer).unwrap();
    assert_eq!(
        name_of(&out.join(CLIENT_CERT_FILE)),
        "a".repeat(pleochroma_net::pairing::MAX_NAME_BYTES)
    );
    let bundle = issue_client_in_memory(dir.path(), "tab\tlet", PeerRole::Viewer).unwrap();
    assert_eq!(bundle.common_name, "tablet");
}

// Fails when the module header leaves a role, its allowlist file or the operator
// secret out, or the refusal of a reserved prefix offers only one of the ways to a role.
#[test]
fn the_module_header_and_the_reserved_prefix_error_name_all_four_roles() {
    let module = include_str!("mod.rs");
    let header = &module[..module
        .find("\nuse ")
        .expect("the header ends at the imports")];
    for file in [
        VIEWER_ALLOWLIST_FILE,
        WORKER_ALLOWLIST_FILE,
        MONITOR_ALLOWLIST_FILE,
        ADMIN_ALLOWLIST_FILE,
        "issue.secret",
    ] {
        assert!(header.contains(file), "{file}");
    }
    let refused = PkiError::ReservedRolePrefix {
        name: "admin:x".to_owned(),
    }
    .to_string();
    assert!(refused.contains("--role worker"), "{refused}");
    assert!(refused.contains("--role monitor|admin"), "{refused}");
}

// The key text of the CA code is held in a wiping wrapper (`Zeroizing`): pinned by the rule
// `KEY_WIPE` in `tests/rules/key_wipe.rs`, which also checks that rcgen is built with its
// zeroize feature.

/// A CA that ends in `days` days, written the way `init` writes one.
fn write_short_lived_ca(dir: &Path, days: i64) {
    let mut params = files::ca_params().unwrap();
    params.not_after = OffsetDateTime::now_utc() + Duration::days(days);
    let key = KeyPair::generate().unwrap();
    let cert = params.self_signed(&key).unwrap();
    std::fs::write(dir.join(CA_CERT_FILE), cert.pem()).unwrap();
    std::fs::write(dir.join(CA_KEY_FILE), key.serialize_pem()).unwrap();
}

fn end_of(pem_path: &Path) -> OffsetDateTime {
    let chain = tls::load_certs(pem_path).unwrap();
    role::certificate_not_after(chain[0].as_ref()).unwrap()
}

// Would fail if a leaf got its full lifetime whatever the CA's end (a certificate that outlives
// its authority).
#[test]
fn a_server_leaf_never_outlives_a_ca_that_ends_sooner() {
    let dir = TempDir::new("leaf-ends-server");
    write_short_lived_ca(dir.path(), 30);

    issue_server(dir.path(), &["worker.lan".to_string()], &[]).unwrap();

    assert!(end_of(&dir.join(SERVER_CERT_FILE)) <= end_of(&dir.join(CA_CERT_FILE)));
}

#[test]
fn a_client_leaf_never_outlives_a_ca_that_ends_sooner() {
    let dir = TempDir::new("leaf-ends-client");
    let out = TempDir::new("leaf-ends-client-out");
    write_short_lived_ca(dir.path(), 30);
    let ca_end = end_of(&dir.join(CA_CERT_FILE));

    issue_client(dir.path(), "laptop", out.path()).unwrap();
    assert!(end_of(&out.join(CLIENT_CERT_FILE)) <= ca_end);

    let bundle = issue_client_in_memory(dir.path(), "tablet", PeerRole::Viewer).unwrap();
    let tmp = TempDir::new("leaf-ends-client-mem");
    std::fs::write(tmp.join("client.pem"), bundle.client_cert_pem).unwrap();
    assert!(end_of(&tmp.join("client.pem")) <= ca_end);
}

// Would fail if an issued client certificate were listed without its end (the status then cannot
// warn before the device stops working), or if the in-memory bundle's end were not the end of its
// certificate.
#[test]
fn an_issued_client_certificate_is_listed_with_its_end() {
    let dir = TempDir::new("leaf-end-listed");
    let out = TempDir::new("leaf-end-listed-out");
    init(dir.path()).unwrap();

    issue_client(dir.path(), "laptop", out.path()).unwrap();

    let list = tls::Allowlist::load(&allowlist_in(dir.path(), PeerRole::Viewer)).unwrap();
    assert_eq!(
        list.entries()[0].not_after,
        Some(end_of(&out.join(CLIENT_CERT_FILE)).unix_timestamp())
    );

    let bundle = issue_client_in_memory(dir.path(), "tablet", PeerRole::Viewer).unwrap();
    let tmp = TempDir::new("leaf-end-memory");
    std::fs::write(tmp.join("client.pem"), &bundle.client_cert_pem).unwrap();
    assert_eq!(
        bundle.not_after.unix_timestamp(),
        end_of(&tmp.join("client.pem")).unix_timestamp()
    );
}

// Would stop compiling if the in-memory client key went back to a plain `String`, which is not
// wiped when it drops.
#[test]
fn the_in_memory_client_key_is_held_in_a_wiping_wrapper() {
    fn wiped_on_drop(_: &Zeroizing<String>) {}
    let dir = TempDir::new("wiped-key");
    init(dir.path()).unwrap();

    let bundle = issue_client_in_memory(dir.path(), "tablet", PeerRole::Viewer).unwrap();

    wiped_on_drop(&bundle.client_key_pem);
    assert!(bundle.client_key_pem.contains("PRIVATE KEY"));
}

// Would fail if the leaf got a lifetime of its own that is shorter than the CA's for no reason:
// with a long CA the leaf keeps the full lifetime.
#[test]
fn a_leaf_under_a_long_lived_ca_keeps_the_full_lifetime() {
    let dir = TempDir::new("leaf-full");
    init(dir.path()).unwrap();

    let end = files::leaf_not_after(dir.path());

    let full = OffsetDateTime::now_utc() + Duration::days(LEAF_LIFETIME_DAYS);
    assert!((full - end).abs() < Duration::minutes(1), "{end}");
}
