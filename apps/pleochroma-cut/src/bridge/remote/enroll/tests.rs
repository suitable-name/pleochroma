use super::{
    fixture::{TEST_CERT, TEST_KEY, claimed_fixture},
    folders::may_be_ours,
    *,
};
use std::{cell::Cell, fs};

#[test]
fn a_folder_that_cannot_be_made_does_not_spend_the_code() {
    let settings = tempfile::tempdir().unwrap();
    fs::write(settings.path().join(BUNDLES_DIR_NAME), "a file").unwrap();
    let claimed = Cell::new(false);
    let result = claim_into_folder(settings.path(), || {
        claimed.set(true);
        Ok::<_, ClaimError>((claimed_fixture(), ()))
    });
    let Err(EnrollFailure::Folder(text)) = result else {
        panic!("the folder must fail: {result:?}");
    };
    assert!(text.starts_with("Could not create"), "{text}");
    assert!(text.ends_with('.'), "{text}");
    assert!(!claimed.get());

    let settings = tempfile::tempdir().unwrap();
    let (staged, ()) = claim_into_folder(settings.path(), || {
        claimed.set(true);
        Ok::<_, ClaimError>((claimed_fixture(), ()))
    })
    .unwrap();
    assert!(claimed.get());
    let read = |name: &str| fs::read_to_string(staged.path().join(name)).unwrap();
    assert_eq!(read("ca.pem"), TEST_CERT);
    assert_eq!(read("client.pem"), TEST_CERT);
    assert_eq!(read("client.key"), TEST_KEY);
}

#[test]
fn a_failed_write_at_each_file_leaves_the_saved_bundle_untouched() {
    let settings = tempfile::tempdir().unwrap();
    let bundle = claimed_fixture();
    let old_attempt = write_bundle(&bundle, settings.path()).unwrap();
    let old = old_attempt.path().to_path_buf();
    old_attempt.keep();
    for failure_at in 1..=3 {
        let mut steps = 0;
        let result = fill_bundle(
            StagedBundle::prepare(settings.path()).unwrap(),
            &bundle,
            settings.path(),
            |_| {
                steps += 1;
                if steps == failure_at {
                    return Err("interrupted write".into());
                }
                Ok(())
            },
        );
        assert_eq!(result.unwrap_err(), "interrupted write");
        assert_eq!(steps, failure_at);
        let remaining: Vec<_> = fs::read_dir(old.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(remaining.len(), 2);
        assert!(remaining.contains(&old));
        assert_eq!(remaining.iter().filter(|path| path.is_file()).count(), 1);
        assert_eq!(fs::read_to_string(old.join("ca.pem")).unwrap(), TEST_CERT);
        assert_eq!(
            fs::read_to_string(old.join("client.pem")).unwrap(),
            TEST_CERT
        );
        assert_eq!(
            fs::read_to_string(old.join("client.key")).unwrap(),
            TEST_KEY
        );
    }
}

#[test]
fn a_key_that_cannot_be_protected_leaves_no_folder() {
    let settings = tempfile::tempdir().unwrap();
    let error = StagedBundle::prepare_with(settings.path(), |_| Err("whoami exited with 1".into()))
        .unwrap_err();
    assert_eq!(error, "whoami exited with 1");
    let root = settings.path().join(BUNDLES_DIR_NAME);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);

    let staged = StagedBundle::prepare(settings.path()).unwrap();
    let files: Vec<_> = fs::read_dir(staged.path())
        .unwrap()
        .map(|entry| entry.unwrap())
        .collect();
    assert_eq!(files.len(), 2);
    assert!(staged.path().join(".pleochroma-bundle-v2").is_file());
    assert_eq!(
        fs::metadata(staged.path().join("client.key"))
            .unwrap()
            .len(),
        0
    );
    assert!(staged.validate().is_err());
}

#[test]
fn a_refused_certificate_cleanup_worker_preserves_the_bundle_and_the_next_one_runs() {
    use crate::harness_support::{refuse_next_thread, view_workers::ViewWorkers};

    std::thread::spawn(|| {
        let settings = tempfile::tempdir().unwrap();
        let held = write_bundle(&claimed_fixture(), settings.path()).unwrap();
        let next = write_bundle(&claimed_fixture(), settings.path()).unwrap();
        let held_path = held.path().to_owned();
        let next_path = next.path().to_owned();
        let workers = ViewWorkers::begin();
        window_thread::mark();
        let fault = refuse_next_thread("remote-cert-cleanup");
        drop(held);
        assert!(fault.reached());
        assert!(held_path.join("client.key").is_file());
        assert_eq!(workers.started(), [] as [&str; 0]);
        drop(next);
        assert_eq!(workers.started(), ["remote-cert-cleanup"]);
        assert!(workers.drained_within(std::time::Duration::from_secs(3)));
        workers.end();
        assert!(!next_path.exists());
        assert!(held_path.join("client.key").is_file());
        assert_eq!(window_thread::take_blocking(), [] as [&str; 0]);
    })
    .join()
    .unwrap();
}

#[test]
fn an_error_text_becomes_a_sentence() {
    assert_eq!(
        sentence("could not sync X: denied"),
        "Could not sync X: denied."
    );
    assert_eq!(sentence("Done."), "Done.");
    assert_eq!(sentence("écrit"), "Écrit.");
    assert_eq!(sentence(""), "");

    assert_eq!(
        enroll_failure_text(&EnrollFailure::Folder("No room.".into())),
        "The token was not used, because its certificates could not be stored here. No room."
    );
    assert_eq!(
        enroll_failure_text(&EnrollFailure::Spent("No room.".into())),
        "The token is used up, but its certificates could not be stored. No room. Ask for a \
         new token."
    );
    assert_eq!(
        enroll_failure_text(&EnrollFailure::Claim(ClaimError::Refused)),
        claim_error_message(&ClaimError::Refused)
    );

    let settings = tempfile::tempdir().unwrap();
    let error = claim_and_write_bundle("nope", "127.0.0.1:1", settings.path()).unwrap_err();
    assert_eq!(
        error,
        claim_error_message(&ClaimError::InvalidToken(
            pleochroma_net::token::decode("nope").unwrap_err(),
        ))
    );
    let root = settings.path().join(BUNDLES_DIR_NAME);
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn a_folder_of_the_users_own_is_accepted_without_asking_the_disk() {
    for other in [
        r"\\nas\certs\studio",
        r"C:\certs",
        "/home/a/certs",
        "v1",
        "",
    ] {
        assert!(!may_be_ours(Path::new(other)), "{other}");
    }
    for ours in ["/s/worker-certs/v1-ab12cd", "/s/worker-certs/V1-AB~1"] {
        assert!(may_be_ours(Path::new(ours)), "{ours}");
    }
    let settings = tempfile::tempdir().unwrap();
    assert_eq!(
        check_cert_folder(Path::new("/no/such/place"), None, settings.path()),
        Ok(FolderUse::Other)
    );
}

#[test]
fn the_staged_attempt_is_recognised_and_a_dropped_one_is_refused() {
    let settings = tempfile::tempdir().unwrap();
    let staged = write_bundle(&claimed_fixture(), settings.path()).unwrap();
    let path = staged.path().to_path_buf();
    let other_way = settings
        .path()
        .join(BUNDLES_DIR_NAME)
        .join("..")
        .join(BUNDLES_DIR_NAME)
        .join(path.file_name().unwrap());
    let check = |dir: &Path, staged: Option<&Path>| check_cert_folder(dir, staged, settings.path());
    assert_eq!(check(&path, Some(&path)), Ok(FolderUse::Staged));
    assert_eq!(check(&other_way, Some(&path)), Ok(FolderUse::Staged));
    assert_eq!(check(&path, None), Ok(FolderUse::Other));
    let second = write_bundle(&claimed_fixture(), settings.path()).unwrap();
    assert_eq!(check(second.path(), Some(&path)), Ok(FolderUse::Other));
    let incomplete = |result: Result<FolderUse, String>| {
        let error = result.unwrap_err();
        assert!(
            error.starts_with("The certificate folder is incomplete: "),
            "{error}"
        );
    };
    fs::remove_file(path.join("ca.pem")).unwrap();
    incomplete(check(&path, Some(&path)));
    incomplete(check(&path, None));
    drop(staged);
    incomplete(check(&path, None));
}

#[test]
fn a_folder_name_is_found_however_the_path_is_spelled() {
    let settings = tempfile::tempdir().unwrap();
    let root = settings.path().join(BUNDLES_DIR_NAME);
    let mine = settings.path().join("mine");
    for dir in [root.join("v1-ab"), root.join("worker"), mine.join("v1-ab")] {
        fs::create_dir_all(dir).unwrap();
    }
    let name = |path: &Path| managed_name(path, &root);
    let found = |folder: &str| Some(folder.to_owned());
    assert_eq!(name(&root.join("v1-ab")), found("v1-ab"));
    let other_way = root.join("..").join(BUNDLES_DIR_NAME).join("v1-ab");
    assert_eq!(name(&other_way), found("v1-ab"));
    assert_eq!(name(&root.join("v1-gone")), found("v1-gone"));
    assert_eq!(name(&mine.join("v1-ab")), None);
    assert_eq!(name(&mine.join("v1-gone")), None);
    assert_eq!(name(&root.join("worker")), None);
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(root.join("v1-ab"), mine.join("v1-link")).unwrap();
        symlink(root.join("worker"), mine.join("v1-old")).unwrap();
        assert_eq!(name(&mine.join("v1-link")), found("v1-ab"));
        assert_eq!(name(&mine.join("v1-old")), None);
    }
}

fn commit_attempt(
    writer: &SettingsPersister,
    folders: &Arc<BundleFolders>,
    name: &str,
    bundle: StagedBundle,
) -> Result<u64, SettingsWriteError> {
    let endpoint = RemoteEndpoint::new(crate::settings::WorkerSettings {
        name: name.into(),
        address: "fixture:7878".into(),
        cert_dir: bundle.path().to_str().unwrap().into(),
        ..Default::default()
    });
    let (ack, result) = std::sync::mpsc::channel();
    commit_settings(
        writer,
        Arc::clone(folders),
        writer.remote_revision(),
        Some(endpoint),
        Some(bundle),
        move |value| {
            ack.send(value).unwrap();
        },
    );
    result
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap()
}

#[test]
fn a_replaced_coordinator_takes_its_key_with_it() {
    let settings = tempfile::tempdir().unwrap();
    let config = settings.path().join("settings.toml");
    let (writer, _) = SettingsPersister::load(config.clone()).unwrap();
    let folders = Arc::new(BundleFolders::new(settings.path()));
    let old = write_bundle(&claimed_fixture(), settings.path()).unwrap();
    let old_path = old.path().to_path_buf();
    assert_eq!(
        commit_attempt(&writer, &folders, "Office Workstation", old).unwrap(),
        1
    );
    let cleaner = BundleFolders::new(settings.path());
    let late = std::time::SystemTime::now() + std::time::Duration::from_hours(25);
    assert_eq!(cleaner.sweep(None, late), 0);
    assert!(old_path.join("client.key").is_file());
    let next = write_bundle(&claimed_fixture(), settings.path()).unwrap();
    let next_path = next.path().to_path_buf();
    assert_ne!(old_path, next_path);
    assert_eq!(
        commit_attempt(&writer, &folders, "office-workstation", next).unwrap(),
        2
    );

    let saved = crate::settings::store::load_or_default(&config);
    assert_eq!(
        Path::new(&saved.settings.remote.unwrap().connection.cert_dir),
        next_path
    );
    assert!(validate_bundle(&next_path).is_ok());
    assert!(!old_path.exists());
    assert_eq!(cleaner.sweep(None, late), 0);

    let (ack, removed) = std::sync::mpsc::channel();
    commit_settings(
        &writer,
        folders,
        writer.remote_revision(),
        None,
        None,
        move |value| {
            ack.send(value).unwrap();
        },
    );
    removed
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap()
        .unwrap();
    assert!(!next_path.exists());
}

#[test]
fn a_commit_with_an_unknown_end_keeps_the_new_folder() {
    assert!(matches!(after_commit(&Ok(1)), BundleEnd::Keep));
    for error in [
        SettingsWriteError::WriterDisconnected,
        SettingsWriteError::WriterTimedOut,
    ] {
        assert!(matches!(after_commit(&Err(error)), BundleEnd::KeepUnsure));
    }
    for error in [
        SettingsWriteError::Conflict,
        SettingsWriteError::RecoveryRequired,
        SettingsWriteError::Io(std::io::Error::other("x")),
        SettingsWriteError::WriterBusy,
    ] {
        assert!(matches!(after_commit(&Err(error)), BundleEnd::Drop));
    }

    let settings = tempfile::tempdir().unwrap();
    let (writer, _) = SettingsPersister::load(settings.path().join("settings.toml")).unwrap();
    let folders = Arc::new(BundleFolders::new(settings.path()));
    writer.close_without_flushing();
    let staged = write_bundle(&claimed_fixture(), settings.path()).unwrap();
    let path = staged.path().to_path_buf();
    assert!(matches!(
        commit_attempt(&writer, &folders, "studio", staged),
        Err(SettingsWriteError::WriterDisconnected)
    ));
    assert!(path.is_dir());
}

#[test]
fn rejected_settings_commit_drops_only_the_attempt_that_failed() {
    let settings = tempfile::tempdir().unwrap();
    let config = settings.path().join("settings.toml");
    let (writer, _) = SettingsPersister::load(config.clone()).unwrap();
    let folders = Arc::new(BundleFolders::new(settings.path()));
    let old = write_bundle(&claimed_fixture(), settings.path()).unwrap();
    let old_path = old.path().to_path_buf();
    assert_eq!(commit_attempt(&writer, &folders, "机", old).unwrap(), 1);
    let disk_before = "[settings";
    fs::write(&config, disk_before).unwrap();
    let staged = write_bundle(&claimed_fixture(), settings.path()).unwrap();
    let staged_path = staged.path().to_path_buf();
    assert!(matches!(
        commit_attempt(&writer, &folders, "場", staged),
        Err(SettingsWriteError::RecoveryRequired)
    ));
    assert!(!staged_path.exists());
    assert!(validate_bundle(&old_path).is_ok());
    assert_eq!(fs::read_to_string(&config).unwrap(), disk_before);
    assert_eq!(writer.remote_revision(), 1);
}

#[test]
fn an_interrupted_attempt_preserves_entries_it_did_not_create() {
    let settings = tempfile::tempdir().unwrap();
    let staged = StagedBundle::prepare(settings.path()).unwrap();
    let path = staged.path().to_owned();
    let result = fill_bundle(staged, &claimed_fixture(), settings.path(), |_| {
        fs::write(path.join("client.pem"), "another entry").unwrap();
        fs::write(path.join("client.key.tmp"), "another temporary entry").unwrap();
        fs::create_dir(path.join("notes")).unwrap();
        fs::write(path.join("notes/keep.txt"), "keep this").unwrap();
        Ok(())
    });
    let error = result.unwrap_err();
    assert!(
        error.starts_with("The staged certificate folder could not be verified"),
        "{error}"
    );
    assert_eq!(
        fs::read_to_string(path.join("client.pem")).unwrap(),
        "another entry"
    );
    assert_eq!(
        fs::read_to_string(path.join("client.key.tmp")).unwrap(),
        "another temporary entry"
    );
    assert_eq!(
        fs::read_to_string(path.join("notes/keep.txt")).unwrap(),
        "keep this"
    );
    assert_eq!(fs::read_to_string(path.join("ca.pem")).unwrap(), TEST_CERT);
    assert_eq!(fs::metadata(path.join("client.key")).unwrap().len(), 0);
}

#[test]
fn a_refused_settings_commit_preserves_a_bundle_with_unowned_entries() {
    let settings = tempfile::tempdir().unwrap();
    let config = settings.path().join("settings.toml");
    let (writer, _) = SettingsPersister::load(config.clone()).unwrap();
    let folders = Arc::new(BundleFolders::new(settings.path()));
    let old = write_bundle(&claimed_fixture(), settings.path()).unwrap();
    let old_path = old.path().to_owned();
    commit_attempt(&writer, &folders, "studio", old).unwrap();
    let staged = write_bundle(&claimed_fixture(), settings.path()).unwrap();
    let path = staged.path().to_owned();
    fs::write(path.join("notes.txt"), "keep this").unwrap();
    fs::write(&config, "[settings").unwrap();
    assert!(matches!(
        commit_attempt(&writer, &folders, "new", staged),
        Err(SettingsWriteError::RecoveryRequired)
    ));
    assert_eq!(
        fs::read_to_string(path.join("notes.txt")).unwrap(),
        "keep this"
    );
    assert!(validate_bundle(&path).is_ok());
    assert!(validate_bundle(&old_path).is_ok());
    assert_eq!(writer.remote_revision(), 1);
}

#[test]
fn separate_attempts_never_replace_a_legacy_or_previously_saved_folder() {
    let settings = tempfile::tempdir().unwrap();
    let legacy = settings.path().join(BUNDLES_DIR_NAME).join("worker");
    fs::create_dir_all(&legacy).unwrap();
    fs::write(legacy.join("client.pem"), "legacy").unwrap();

    let first = StagedBundle::create(settings.path()).unwrap();
    let second = StagedBundle::create(settings.path()).unwrap();
    let first_path = first.path().to_path_buf();
    let second_path = second.path().to_path_buf();
    assert_ne!(first_path, second_path);
    assert_eq!(first_path.parent(), legacy.parent());
    assert!(
        first_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("v2-")
    );
    assert!(
        !first_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains("worker")
    );
    drop(second);
    assert!(!second_path.exists());
    first.keep();
    assert!(first_path.is_dir());
    assert_eq!(
        fs::read_to_string(legacy.join("client.pem")).unwrap(),
        "legacy"
    );
}

#[test]
fn an_existing_certificate_inside_an_attempt_is_never_overwritten() {
    let settings = tempfile::tempdir().unwrap();
    let folder = StagedBundle::create(settings.path()).unwrap();
    let path = folder.path().join("ca.pem");
    write_cert(&path, "original").unwrap();
    assert!(write_cert(&path, "replacement").is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "original");
    assert!(folder.validate().is_err());
}

#[test]
fn claim_error_message_gives_distinguishable_wording_for_each_failure_mode() {
    let addr = "worker.example:7879".to_string();
    let messages = [
        claim_error_message(&ClaimError::InvalidToken(
            pleochroma_net::token::decode("nope").unwrap_err(),
        )),
        claim_error_message(&ClaimError::InvalidAddr("bad address".to_string())),
        claim_error_message(&ClaimError::Connect {
            addr: addr.clone(),
            source: std::io::Error::other("connection refused"),
        }),
        claim_error_message(&ClaimError::Handshake {
            addr: addr.clone(),
            source: std::io::Error::other("boom"),
        }),
        claim_error_message(&ClaimError::CaFingerprintMismatch { addr }),
        claim_error_message(&ClaimError::Protocol("short read".to_string())),
        claim_error_message(&ClaimError::Refused),
        claim_error_message(&ClaimError::UnexpectedResponse),
        claim_error_message(&ClaimError::Rejected {
            reason: "reason-of-the-listener".into(),
        }),
    ];
    assert_eq!(
        messages[8],
        "The coordinator refused this request. Create a new token there and try again."
    );
    assert!(
        messages
            .iter()
            .all(|message| !message.contains("reason-of-the-listener"))
    );
    // Every one of the nine is worded differently -- no two failure modes collapse
    // to the same user-facing text.
    for i in 0..messages.len() {
        for j in (i + 1)..messages.len() {
            assert_ne!(
                messages[i], messages[j],
                "messages {i} and {j} are identical"
            );
        }
    }
}

/// The message says nothing about the token, whatever is wrong with it.
#[test]
fn a_bad_token_gets_the_same_sentence_whatever_is_wrong_with_it() {
    for text in ["nope", "", "GW1-QUUUX", "GW1-AB"] {
        let error = pleochroma_net::token::decode(text).unwrap_err();
        assert_eq!(
            claim_error_message(&ClaimError::InvalidToken(error)),
            "That doesn't look like a valid enrollment token. Check that it was copied \
             completely.",
            "{text:?}"
        );
    }
}

#[test]
fn claim_error_message_flags_the_ca_mismatch_as_security_relevant_and_distinct_from_network_errors()
{
    let mismatch = claim_error_message(&ClaimError::CaFingerprintMismatch {
        addr: "worker.example:7879".to_string(),
    });
    let unreachable = claim_error_message(&ClaimError::Connect {
        addr: "worker.example:7879".to_string(),
        source: std::io::Error::other("connection refused"),
    });
    assert!(
        mismatch.to_lowercase().contains("security"),
        "the CA-fingerprint mismatch must not read like an ordinary network error: {mismatch}"
    );
    assert!(
        !unreachable.to_lowercase().contains("security"),
        "{unreachable}"
    );
}

#[test]
fn claim_error_message_for_refused_names_expiry_and_reuse_without_claiming_to_distinguish_them() {
    // The server deliberately can't tell the caller which of these happened (see
    // `ClaimError::Refused`'s own doc comment) -- the message must mention the real
    // possibilities without implying it knows which one occurred.
    let msg = claim_error_message(&ClaimError::Refused).to_lowercase();
    assert!(msg.contains("expired"), "{msg}");
    assert!(msg.contains("used"), "{msg}");
}
