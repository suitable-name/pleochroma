// A failure in the middle of writing the CA or the server pair must never leave half of a pair on
// disk.

use super::{
    CA_CERT_FILE, CA_KEY_FILE, CLIENT_CERT_FILE, CLIENT_KEY_FILE, SERVER_CERT_FILE,
    SERVER_KEY_FILE, WORKER_ALLOWLIST_FILE, init, issue_client_with_role, issue_server_to, load_ca,
};
use crate::{certs::load_certified_key, test_support::TempDir};
use pleochroma_net::messages::PeerRole;
use rcgen::KeyPair;
use std::path::Path;

fn hosts() -> Vec<String> {
    vec!["worker.lan".to_string()]
}

/// A folder with a CA and a good server pair.
fn pki_with_server_pair(label: &str) -> TempDir {
    let dir = TempDir::new(label);
    init(dir.path()).expect("make the CA");
    issue_server_to(
        dir.path(),
        &dir.join(SERVER_CERT_FILE),
        &dir.join(SERVER_KEY_FILE),
        &hosts(),
        &[],
    )
    .expect("issue the first pair");
    dir
}

fn file_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("read the folder")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn a_reissue_whose_key_cannot_be_moved_keeps_the_old_certificate() {
    let dir = pki_with_server_pair("keep-old-certificate");
    let cert_path = dir.join(SERVER_CERT_FILE);
    let old_certificate = std::fs::read(&cert_path).expect("read the certificate");
    // A folder where the key file should go: the key rename fails after the certificate one.
    let blocked_key = dir.join("blocked-key");
    std::fs::create_dir(&blocked_key).expect("block the key path");

    let outcome = issue_server_to(dir.path(), &cert_path, &blocked_key, &hosts(), &[]);

    assert!(outcome.is_err(), "the key cannot be written");
    assert_eq!(
        std::fs::read(&cert_path).expect("read the certificate"),
        old_certificate,
        "the certificate must still be the one that belongs to the key"
    );
    assert!(
        load_certified_key(&cert_path, &dir.join(SERVER_KEY_FILE)).is_ok(),
        "the old pair still loads"
    );
}

// Fails when the certificate is replaced before the key has been written.
#[test]
fn a_reissue_whose_key_cannot_be_staged_keeps_the_old_pair() {
    let dir = pki_with_server_pair("keep-pair-on-staging");
    let cert_path = dir.join(SERVER_CERT_FILE);
    let key_path = dir.join(SERVER_KEY_FILE);
    let old_certificate = std::fs::read(&cert_path).expect("read the certificate");
    let old_key = std::fs::read(&key_path).expect("read the key");
    // A folder where the staged key should go: writing the key fails.
    std::fs::create_dir(dir.join("server.key.new")).expect("block the staging path");

    let outcome = issue_server_to(dir.path(), &cert_path, &key_path, &hosts(), &[]);

    assert!(outcome.is_err(), "the key cannot be written");
    assert_eq!(
        std::fs::read(&cert_path).expect("read the certificate"),
        old_certificate
    );
    assert_eq!(std::fs::read(&key_path).expect("read the key"), old_key);
}

/// Byte offset of `needle` in `source`, which must hold it.
fn at(source: &str, needle: &str) -> usize {
    source
        .find(needle)
        .unwrap_or_else(|| panic!("{needle:?} is not in the source"))
}

// A sync cannot be observed from a test, so the order of the steps is read
// from the source. Fails when a rename comes before the sync of the file it moves, or the CA
// certificate is written before its key.
#[test]
fn every_pair_file_is_synced_before_its_rename_and_the_ca_key_goes_first() {
    let writer = include_str!("../../../../crates/pleochroma-net/src/atomic_write.rs");
    let staged = &writer[at(writer, "fn stage_and_rename(")..];
    // The rename step takes its sync as a parameter, and the public writer gives it
    // `File::sync_all`. The order at run time is proven through that parameter beside the
    // writer (`the_file_is_synced_before_the_rename_and_the_folder_after_it`).
    assert!(
        writer
            .contains("write_atomic_steps(path, fill, File::sync_all, before_rename, sync_folder)")
    );
    assert!(at(staged, ".create_new(true).open(temp)?") < at(staged, "sync_file(&file)?"));
    assert!(at(staged, "sync_file(&file)?") < at(staged, "fs::rename(temp, target)"));

    let key = include_str!("../../../../crates/pleochroma-net/src/tls/key_file.rs");
    let restricted = &key[at(key, "fn write_restricted(")..];
    assert!(
        at(restricted, "file.write_all(pem.as_bytes())")
            < at(restricted, ".and_then(|()| file.sync_all())")
    );
    let with = &key[at(key, "fn write_private_key_with(")..];
    assert!(at(with, "write_restricted(&tmp") < at(with, "std::fs::rename(&tmp, path)"));

    let files = include_str!("files.rs");
    let pair = &files[at(files, "pub(super) fn write_server_pair(")..];
    let swap = at(pair, "swap_in_pair(&staged_cert");
    assert!(at(pair, "write_atomic(&staged_cert") < swap);
    assert!(at(pair, "write_private_key_atomic(&staged_key") < swap);

    let module = include_str!("mod.rs");
    let init = &module[at(module, "pub fn init(")..];
    assert!(
        at(init, "write_private_key_atomic(&ca_key_path") < at(init, "write_atomic(&ca_cert_path")
    );
}

// Fails when a refusal does not say which file is in the way.
#[test]
fn an_init_refusal_names_the_file_in_the_way() {
    let whole = TempDir::new("init-refusal-whole");
    init(whole.path()).expect("make the CA");
    let refused = init(whole.path()).expect_err("a whole CA").to_string();
    assert!(refused.contains(CA_CERT_FILE), "{refused}");
    assert!(refused.contains(CA_KEY_FILE), "{refused}");

    let blocked = TempDir::new("init-refusal-blocked");
    let certificate = blocked.join(CA_CERT_FILE);
    std::fs::create_dir(&certificate).expect("block the certificate path");
    let refused = init(blocked.path())
        .expect_err("a folder in the way")
        .to_string();
    assert!(
        refused.contains(&certificate.display().to_string()),
        "{refused}"
    );
}

#[test]
fn a_first_issue_whose_key_cannot_be_moved_leaves_no_certificate() {
    let dir = TempDir::new("no-certificate-without-key");
    init(dir.path()).expect("make the CA");
    let cert_path = dir.join("fresh.pem");
    let blocked_key = dir.join("blocked-key");
    std::fs::create_dir(&blocked_key).expect("block the key path");

    let outcome = issue_server_to(dir.path(), &cert_path, &blocked_key, &hosts(), &[]);

    assert!(outcome.is_err());
    assert!(!cert_path.exists(), "no certificate beside a missing key");
}

#[test]
fn a_reissue_leaves_a_loading_pair_and_no_staging_files() {
    let dir = pki_with_server_pair("pair-and-staging");
    let before = file_names(dir.path());

    issue_server_to(
        dir.path(),
        &dir.join(SERVER_CERT_FILE),
        &dir.join(SERVER_KEY_FILE),
        &hosts(),
        &[],
    )
    .expect("reissue");

    assert!(load_certified_key(&dir.join(SERVER_CERT_FILE), &dir.join(SERVER_KEY_FILE)).is_ok());
    assert_eq!(file_names(dir.path()), before, "no staging file stays");
}

// Fails when a reissue leaves a pair that does not load, staging files or nothing of the old
// folder's other content.
#[test]
fn an_issued_client_certificate_replaces_the_old_one_as_a_set() {
    let dir = TempDir::new("client-set");
    init(dir.path()).expect("make the CA");
    let out = dir.join("bundle");
    std::fs::create_dir(&out).expect("bundle folder");
    std::fs::write(out.join("notes.txt"), "mine").expect("a file of the user");
    let mut certificates = Vec::new();
    for name in ["first", "second"] {
        issue_client_with_role(dir.path(), name, &out, PeerRole::Worker).expect("issue");
        assert!(
            load_certified_key(&out.join(CLIENT_CERT_FILE), &out.join(CLIENT_KEY_FILE)).is_ok(),
            "{name}"
        );
        assert_eq!(
            file_names(&out),
            [CA_CERT_FILE, CLIENT_KEY_FILE, CLIENT_CERT_FILE, "notes.txt"],
            "{name}"
        );
        certificates.push(std::fs::read(out.join(CLIENT_CERT_FILE)).expect("certificate"));
    }
    assert_ne!(certificates[0], certificates[1]);

    let blocked = out.join("notes.txt").join("below");
    let error = issue_client_with_role(dir.path(), "third", &blocked, PeerRole::Worker)
        .expect_err("a file is in the way")
        .to_string();
    assert!(error.contains(&blocked.display().to_string()), "{error}");
}

// Fails when the certificate is replaced although the key cannot be.
#[test]
fn a_client_key_that_cannot_be_written_keeps_the_old_certificate() {
    let dir = TempDir::new("client-key-blocked");
    init(dir.path()).expect("make the CA");
    let out = dir.join("bundle");
    issue_client_with_role(dir.path(), "first", &out, PeerRole::Worker).expect("issue");
    std::fs::remove_file(out.join(CLIENT_KEY_FILE)).expect("remove the key");
    std::fs::create_dir(out.join(CLIENT_KEY_FILE)).expect("block the key path");
    let kept = |name: &str| std::fs::read(out.join(name)).expect("read");
    let before = (kept(CA_CERT_FILE), kept(CLIENT_CERT_FILE));
    let allowlist = || std::fs::read_to_string(dir.join(WORKER_ALLOWLIST_FILE)).expect("list");
    let listed = allowlist();

    let outcome = issue_client_with_role(dir.path(), "second", &out, PeerRole::Worker);

    assert!(outcome.is_err(), "the key cannot be written");
    assert_eq!((kept(CA_CERT_FILE), kept(CLIENT_CERT_FILE)), before);
    assert_eq!(allowlist(), listed);
    assert!(
        file_names(&out).iter().all(|name| !name.starts_with('.')),
        "no staging folder stays"
    );
}

#[test]
fn init_finishes_a_ca_whose_key_was_never_written() {
    let dir = TempDir::new("init-orphan-certificate");
    std::fs::write(dir.join(CA_CERT_FILE), "not a real certificate").expect("orphan certificate");

    init(dir.path()).expect("a lone ca.pem is an unfinished init");

    assert!(dir.join(CA_KEY_FILE).exists());
    assert!(load_ca(dir.path()).is_ok(), "the new pair works as a CA");
}

#[test]
fn init_gives_a_lone_ca_key_its_certificate_and_keeps_the_key() {
    let dir = TempDir::new("init-orphan-key");
    let key_pem = KeyPair::generate().expect("a key").serialize_pem();
    std::fs::write(dir.join(CA_KEY_FILE), &key_pem).expect("orphan key");

    init(dir.path()).expect("a lone ca.key is an unfinished init");

    assert_eq!(
        std::fs::read_to_string(dir.join(CA_KEY_FILE)).expect("read the key"),
        key_pem,
        "the existing key is not replaced"
    );
    assert!(load_ca(dir.path()).is_ok());
}

#[test]
fn init_removes_the_key_it_wrote_when_the_certificate_cannot_be_written() {
    let dir = TempDir::new("init-certificate-fails");
    // A folder where ca.pem should go: the certificate write fails after the key was written.
    std::fs::create_dir(dir.join(CA_CERT_FILE)).expect("block the certificate path");

    let outcome = init(dir.path());

    assert!(outcome.is_err());
    assert!(
        !dir.join(CA_KEY_FILE).exists(),
        "no ca.key stays without its certificate"
    );
}

#[test]
fn init_leaves_no_temporary_file_next_to_the_ca() {
    let dir = TempDir::new("init-no-temporary");

    init(dir.path()).expect("init");

    assert_eq!(file_names(dir.path()), vec![CA_KEY_FILE, CA_CERT_FILE]);
}
