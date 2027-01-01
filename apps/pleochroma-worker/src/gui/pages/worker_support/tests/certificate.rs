use super::{
    Claim, ClaimedBundle, Claimer, Claims, Latest, LinkCheck, PeerRole, TempDir, Ticket,
    WriteQueue, check_link, claim_and_commit, link_text, settings,
};
use std::{
    fs,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

// Fails when the code is redeemed before the folder is asked whether it takes a certificate.
#[test]
fn no_code_is_redeemed_when_the_certificate_folder_cannot_be_written() {
    let dir = TempDir::new("claim-folder-blocked");
    let _store = settings::init_for_test(dir.join("coordinator.toml"));
    fs::write(dir.join("blocker"), "a file").expect("blocker");
    let occupied = dir.join("occupied");
    let key = crate::pki::CLIENT_KEY_FILE;
    fs::create_dir_all(occupied.join(key)).expect("a directory occupies the key path");
    let LinkCheck::Worker(link) = check_link(&link_text(PeerRole::Worker)) else {
        panic!("a worker link must be accepted");
    };
    let writes = WriteQueue::new("claim-folder-test");
    let preparation = Latest::default();
    for (folder, obstruction) in [
        (dir.join("blocker").join("cert"), Some("blocker")),
        (occupied.clone(), Some(key)),
        (dir.join("cert"), None),
    ] {
        settings::update(|s| s.worker_cert_dir = Some(folder)).expect("the folder is saved");
        let asked = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&asked);
        let redeem: Claimer = Arc::new(move |_, _| {
            seen.store(true, Ordering::SeqCst);
            Err("asked".to_owned())
        });
        let pending = Claims::new().begin().expect("open");
        let (report, outcomes) = mpsc::channel();
        let ticket = Ticket::new(preparation.take(), preparation.clone(), Arc::default());
        claim_and_commit(&link, &redeem, pending, &ticket, &writes, move |outcome| {
            let _ = report.send((outcome.spent, outcome.result.unwrap_err()));
        });
        let (spent, problem) = outcomes.try_recv().expect("an outcome");
        assert!(!spent, "{problem}");
        assert_eq!(
            asked.load(Ordering::SeqCst),
            obstruction.is_none(),
            "{problem}"
        );
        if let Some(name) = obstruction {
            assert!(problem.contains(name), "{problem}");
            assert!(
                problem.starts_with("The certificate cannot be saved in "),
                "{problem}"
            );
            assert!(
                problem.ends_with("Choose another folder. The code is not used."),
                "{problem}"
            );
        }
    }
    assert!(occupied.join(key).is_dir());
    assert!(!occupied.join(crate::pki::CA_CERT_FILE).exists());
    assert!(!occupied.join(crate::pki::CLIENT_CERT_FILE).exists());
}

#[test]
fn a_worker_claim_cannot_overwrite_a_viewer_certificate_saved_after_preflight() {
    use crate::{enroll_client::check_bundle_folder, pki};

    let dir = TempDir::new("claim-late-viewer");
    let folder = dir.join("certs");
    check_bundle_folder(&folder).expect("the output is usable before redemption");
    assert!(!folder.exists());

    let claim = Claim {
        addresses: vec!["192.168.178.40:7880".to_owned()],
        name: "Garage".to_owned(),
        folder: folder.clone(),
        bundle: ClaimedBundle {
            ca_pem: "claimed CA".to_owned(),
            client_cert_pem: "claimed worker".to_owned(),
            client_key_pem: zeroize::Zeroizing::new("claimed key".to_owned()),
        },
    };
    let issuer = dir.join("issuer");
    pki::init(&issuer).expect("create the coordinator's issuer");
    pki::issue_client_with_role(&issuer, "Viewer", &folder, PeerRole::Viewer)
        .expect("another writer arrives after preflight");

    let files = [
        pki::CA_CERT_FILE,
        pki::CLIENT_CERT_FILE,
        pki::CLIENT_KEY_FILE,
    ];
    let before = files.map(|name| fs::read(folder.join(name)).expect("read the viewer bundle"));
    let error = claim
        .write_certificate()
        .expect_err("the viewer bundle must be left in place");
    assert!(error.contains("another purpose"), "{error}");
    let after =
        files.map(|name| fs::read(folder.join(name)).expect("read the preserved viewer bundle"));
    assert_eq!(before, after);
}

#[test]
fn a_saved_certificate_leaves_the_other_files_of_its_folder_alone() {
    let dir = TempDir::new("claim-keeps-files");
    let folder = dir.join("documents");
    fs::create_dir_all(folder.join("more")).expect("create existing folder");
    fs::write(folder.join("notes.txt"), "mine").expect("write the user's notes");
    fs::write(folder.join("more/inner.txt"), "inner").expect("write the user's nested file");

    for suffix in ["", " 2"] {
        Claim {
            addresses: vec!["192.168.178.40:7880".to_owned()],
            name: "Garage".to_owned(),
            folder: folder.clone(),
            bundle: ClaimedBundle {
                ca_pem: format!("ca{suffix}"),
                client_cert_pem: format!("cert{suffix}"),
                client_key_pem: zeroize::Zeroizing::new(format!("key{suffix}")),
            },
        }
        .write_certificate()
        .expect("save the certificate");
    }

    let names = |path: &Path| {
        let mut found: Vec<_> = fs::read_dir(path)
            .expect("read directory")
            .map(|entry| {
                entry
                    .expect("directory entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        found.sort();
        found
    };
    assert_eq!(
        names(&folder),
        ["ca.pem", "client.key", "client.pem", "more", "notes.txt"]
    );
    for (name, value) in [
        ("ca.pem", "ca 2"),
        ("client.pem", "cert 2"),
        ("client.key", "key 2"),
        ("notes.txt", "mine"),
        ("more/inner.txt", "inner"),
    ] {
        assert_eq!(
            fs::read_to_string(folder.join(name)).expect("read preserved file"),
            value
        );
    }
    assert_eq!(names(dir.path()), ["documents"]);
}
