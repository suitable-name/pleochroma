//! Pairing preflight and credential recovery through the settings entry points.

use std::{fs, io};

use super::*;

const AUTHORITY: [u8; 32] = [7; 32];
const VIEWER: &str = "127.0.0.1:7878";

fn attempt(
    base: &Path,
    via_link: bool,
    claim: impl FnOnce(&str, &[SocketAddr]) -> Result<ClaimAnyOutcome, String>,
) -> Result<RemoteId, String> {
    let code = pleochroma_net::token::encode(&[3; 32], &AUTHORITY);
    if via_link {
        let link = PairingLink::new(
            PeerRole::Monitor,
            "Garage",
            vec![VIEWER.parse().unwrap()],
            7879,
            code,
        )
        .build()
        .unwrap();
        add_from_link_with(&link, Some(base), claim)
    } else {
        add_from_code_with(&code, VIEWER, Some(base), claim)
    }
}

fn no_claim(_: &str, _: &[SocketAddr]) -> Result<ClaimAnyOutcome, String> {
    panic!("a blocked destination must refuse before asking the coordinator")
}

fn response(bundle: ClaimedBundle, addrs: &[SocketAddr]) -> ClaimAnyOutcome {
    assert_eq!(addrs, &["127.0.0.1:7879".parse::<SocketAddr>().unwrap()]);
    ClaimAnyOutcome {
        bundle,
        addr: addrs[0],
    }
}

fn assert_not_used(reason: &str) {
    assert!(reason.ends_with("The code was not used."), "{reason}");
    assert!(!reason.contains("GW1"), "{reason}");
}

fn saved_monitor(base: &Path) -> RemoteId {
    let fingerprint = tls::fingerprint_to_hex(&AUTHORITY);
    let monitor = bundle_for(base, PeerRole::Monitor);
    add_in(base, "Preserved Access", vec![], &fingerprint, &monitor).unwrap()
}

fn certificate_bytes(folder: &Path) -> Vec<u8> {
    fs::read(folder.join(crate::pki::CLIENT_CERT_FILE)).expect("read the certificate")
}

#[test]
fn blocked_and_damaged_lists_refuse_both_pairing_inputs_before_redemption() {
    for via_link in [true, false] {
        let work = TempDir::new("remote-list-preflight");
        let base = work.path();
        let list = base.join(REMOTES_FILE);
        fs::create_dir(&list).unwrap();
        fs::write(list.join("keep.txt"), "mine").unwrap();

        let error = attempt(base, via_link, no_claim).unwrap_err();
        assert_not_used(&error);
        assert!(error.contains("list path is occupied"), "{error}");
        assert_eq!(fs::read_to_string(list.join("keep.txt")).unwrap(), "mine");
        assert!(!base.join(REMOTES_DIR).exists());

        let damaged = TempDir::new("remote-damaged-list-preflight");
        write_list(damaged.path(), "broken [list");
        let error = attempt(damaged.path(), via_link, no_claim).unwrap_err();
        assert_not_used(&error);
        assert!(error.contains("list is damaged"), "{error}");
        assert_eq!(read_list(damaged.path()), "broken [list");
        assert_eq!(fs::read_dir(damaged.path()).unwrap().count(), 1);
    }
}

#[test]
fn occupied_credentials_and_staging_preserve_the_old_access_without_redemption() {
    for via_link in [true, false] {
        let work = TempDir::new("remote-credentials-preflight");
        let base = work.path();
        let id = saved_monitor(base);
        let target = cert_dir_in(base, &id);
        let old_certificate = certificate_bytes(&target);
        let list = read_list(base);
        let stage = base.join(REMOTES_DIR).join(format!(".staging-{id}"));
        let extra = target.join("notes.txt");

        // This is a real saved coordinator. The fingerprint selects its existing id
        // through either pairing input, irrespective of the name in the input.
        fs::write(&extra, "unrelated").unwrap();
        let error = attempt(base, via_link, no_claim).unwrap_err();
        assert_not_used(&error);
        assert!(error.contains("credentials destination"), "{error}");
        assert_eq!(fs::read_to_string(&extra).unwrap(), "unrelated");

        fs::remove_file(extra).unwrap();
        fs::create_dir(&stage).unwrap();
        fs::write(stage.join("mine.txt"), "keep the stage entry").unwrap();
        let error = attempt(base, via_link, no_claim).unwrap_err();
        assert_not_used(&error);
        assert!(error.contains("staging path is occupied"), "{error}");
        assert_eq!(
            fs::read_to_string(stage.join("mine.txt")).unwrap(),
            "keep the stage entry"
        );
        assert_eq!(certificate_bytes(&target), old_certificate);
        assert_eq!(read_list(base), list);
    }
}

#[test]
fn a_pairing_replans_on_commit_and_ignores_certificate_names_beside_the_destination() {
    let work = TempDir::new("remote-pairing-replan");
    let base = work.path();
    let remotes = base.join(REMOTES_DIR);
    fs::create_dir(&remotes).unwrap();
    let unrelated = remotes.join(crate::pki::CLIENT_KEY_FILE);
    fs::create_dir(&unrelated).unwrap();
    fs::write(unrelated.join("notes.txt"), "mine").unwrap();
    let bundle = bundle_for(base, PeerRole::Monitor);

    let id = attempt(base, true, |_, addrs| {
        // Another settings write has claimed the initial name by the time the reply lands.
        save_unlocked(
            base,
            &Loaded {
                entries: vec![entry("garage", AccessRole::Admin)],
                ..Loaded::default()
            },
        )
        .unwrap();
        Ok(response(bundle, addrs))
    })
    .unwrap();
    assert_eq!(id, RemoteId("garage-2".to_owned()));
    assert_eq!(list_in(base).len(), 2);
    assert_eq!(find_in(base, &id).unwrap().role, AccessRole::Monitor);
    assert_eq!(
        fs::read_to_string(unrelated.join("notes.txt")).unwrap(),
        "mine"
    );
}

#[test]
fn a_late_destination_conflict_reports_that_the_redeemed_code_was_used() {
    let work = TempDir::new("remote-pairing-late-conflict");
    let base = work.path();
    let bundle = bundle_for(base, PeerRole::Monitor);
    let target = cert_dir_in(base, &RemoteId("computer-at-127-0-0-1".to_owned()));
    let reason = attempt(base, false, |_, addrs| {
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("notes.txt"), "mine").unwrap();
        Ok(response(bundle, addrs))
    })
    .unwrap_err();
    assert!(reason.contains("credentials destination"), "{reason}");
    assert!(reason.contains("The token is used up"), "{reason}");
    assert!(!reason.contains("GW1"), "{reason}");
    assert_eq!(
        fs::read_to_string(target.join("notes.txt")).unwrap(),
        "mine"
    );
    assert!(!base.join(REMOTES_FILE).exists());
}

#[test]
fn retry_restores_a_lone_backup_after_either_rollback_failure() {
    for fail_list in [false, true] {
        let work = TempDir::new("remote-pairing-retry");
        let base = work.path();
        let id = saved_monitor(base);
        let paths = CredentialPaths::new(base, &id);
        let old_certificate = certificate_bytes(&paths.target);
        let old_list = read_list(base);
        let other = TempDir::new("remote-pairing-new-access");
        let admin = bundle_for(other.path(), PeerRole::Admin);
        let fingerprint = tls::fingerprint_to_hex(&AUTHORITY);
        let rename = |from: &Path, to: &Path| {
            if from == paths.backup {
                return Err(io::Error::other("restore temporarily refused"));
            }
            if !fail_list && to == paths.target {
                return Err(io::Error::other("placement temporarily refused"));
            }
            fs::rename(from, to)
        };
        let refuse_save = |_: &Path, _: &Loaded| Err("list temporarily refused".to_owned());
        let error = add_with(
            base,
            "Garage",
            vec![],
            &fingerprint,
            &admin,
            &rename,
            &refuse_save,
        )
        .expect_err("the first restoration fails");
        assert!(error.contains("kept in the backup folder"), "{error}");
        assert_eq!(certificate_bytes(&paths.backup), old_certificate);
        assert!(!paths.target.exists());
        assert_eq!(read_list(base), old_list);

        check_pairing_destination(base, "Garage", &fingerprint)
            .expect("a lone backup is restorable");
        assert!(!paths.target.exists(), "preflight does not move the backup");
        assert_eq!(certificate_bytes(&paths.backup), old_certificate);

        let error = add_with(
            base,
            "Garage",
            vec![],
            &fingerprint,
            &admin,
            &|from, to| fs::rename(from, to),
            &refuse_save,
        )
        .expect_err("a second failed save restores the earlier access");
        assert_eq!(error, "list temporarily refused");
        assert_eq!(certificate_bytes(&paths.target), old_certificate);
        assert!(!paths.backup.exists());
        assert_eq!(read_list(base), old_list);

        let result = add_in(base, "Garage", vec![], &fingerprint, &admin).unwrap();
        assert_eq!(result, id);
        assert_eq!(find_in(base, &id).unwrap().role, AccessRole::Admin);
        assert!(!paths.backup.exists());
    }
}

#[test]
fn failed_first_save_removes_the_unlisted_credentials() {
    let work = TempDir::new("remote-pairing-first-save");
    let base = work.path();
    let bundle = bundle_for(base, PeerRole::Monitor);
    let target = cert_dir_in(base, &RemoteId("garage".to_owned()));
    let refuse = |_: &Path, _: &Loaded| Err("the list could not be saved".to_owned());
    let error = add_with(
        base,
        "Garage",
        vec![],
        FP,
        &bundle,
        &|from, to| fs::rename(from, to),
        &refuse,
    )
    .unwrap_err();
    assert_eq!(error, "the list could not be saved");
    assert!(!target.exists());
    assert!(!base.join(REMOTES_FILE).exists());
    assert_eq!(fs::read_dir(base.join(REMOTES_DIR)).unwrap().count(), 0);
    assert_eq!(
        add_in(base, "Garage", vec![], FP, &bundle).unwrap().0,
        "garage"
    );
}

#[test]
fn failed_first_save_with_a_blocked_rollback_keeps_the_destination() {
    let work = TempDir::new("remote-pairing-first-save-blocked-rollback");
    let base = work.path();
    let bundle = bundle_for(base, PeerRole::Monitor);
    let target = cert_dir_in(base, &RemoteId("garage".to_owned()));
    let rename = |from: &Path, to: &Path| {
        if from == target {
            return Err(io::Error::other("rollback move refused"));
        }
        fs::rename(from, to)
    };
    let refuse = |_: &Path, _: &Loaded| Err("the list could not be saved".to_owned());
    let error = add_with(base, "Garage", vec![], FP, &bundle, &rename, &refuse).unwrap_err();
    assert!(error.contains("rollback move refused"), "{error}");
    assert!(error.contains("The destination was kept"), "{error}");
    assert_eq!(
        certificate_bytes(&target),
        bundle.client_cert_pem.as_bytes()
    );
    assert!(target.join(crate::pki::CLIENT_KEY_FILE).is_file());
    assert!(!base.join(REMOTES_FILE).exists());
}

#[test]
fn a_failed_initial_save_keeps_foreign_contents_and_replacement_bundles() {
    for replace_bundle in [false, true] {
        let work = TempDir::new("remote-pairing-foreign-target");
        let base = work.path();
        let own = bundle_for(base, PeerRole::Monitor);
        let other = TempDir::new("remote-pairing-foreign-bundle");
        let foreign = bundle_for(other.path(), PeerRole::Admin);
        let id = RemoteId("garage".to_owned());
        let target = cert_dir_in(base, &id);
        let moved = base.join("moved-by-another-writer");
        let refuse = |_: &Path, _: &Loaded| {
            if replace_bundle {
                fs::rename(&target, &moved).unwrap();
                stage_bundle(&target, &foreign).unwrap();
            } else {
                fs::write(target.join("notes.txt"), "mine").unwrap();
            }
            Err("the list could not be saved".to_owned())
        };
        let error = add_with(
            base,
            "Garage",
            vec![],
            FP,
            &own,
            &|from, to| fs::rename(from, to),
            &refuse,
        )
        .unwrap_err();
        assert!(error.contains("The destination was kept"), "{error}");
        if replace_bundle {
            assert_eq!(
                certificate_bytes(&target),
                foreign.client_cert_pem.as_bytes()
            );
            assert!(target.join(crate::pki::CLIENT_KEY_FILE).is_file());
            assert_eq!(certificate_bytes(&moved), own.client_cert_pem.as_bytes());
        } else {
            assert_eq!(
                fs::read_to_string(target.join("notes.txt")).unwrap(),
                "mine"
            );
            assert_eq!(certificate_bytes(&target), own.client_cert_pem.as_bytes());
        }
        assert!(!base.join(REMOTES_FILE).exists());
        assert!(!base.join(REMOTES_DIR).join(".rollback-garage").exists());
    }
}

#[test]
fn an_entry_that_arrives_during_the_rollback_move_is_kept() {
    let work = TempDir::new("remote-pairing-entry-during-rollback");
    let base = work.path();
    let bundle = bundle_for(base, PeerRole::Monitor);
    let target = cert_dir_in(base, &RemoteId("garage".to_owned()));
    let rollback = base.join(REMOTES_DIR).join(".rollback-garage");
    let rename = |from: &Path, to: &Path| {
        fs::rename(from, to)?;
        if from == target && to == rollback {
            fs::write(to.join("notes.txt"), "mine")?;
        }
        Ok(())
    };
    let refuse = |_: &Path, _: &Loaded| Err("the list could not be saved".to_owned());
    let error = add_with(base, "Garage", vec![], FP, &bundle, &rename, &refuse).unwrap_err();
    assert!(error.contains("kept in the rollback folder"), "{error}");
    assert_eq!(
        fs::read_to_string(rollback.join("notes.txt")).unwrap(),
        "mine"
    );
    assert_eq!(
        certificate_bytes(&rollback),
        bundle.client_cert_pem.as_bytes()
    );
    assert!(!target.exists());
    assert!(!base.join(REMOTES_FILE).exists());
}

#[test]
fn a_surviving_backup_beside_active_access_stops_pairing_without_discarding_either() {
    let work = TempDir::new("remote-pairing-ambiguous");
    let base = work.path();
    let id = saved_monitor(base);
    let paths = CredentialPaths::new(base, &id);
    let first = certificate_bytes(&paths.target);
    let other = TempDir::new("remote-pairing-ambiguous-backup");
    stage_bundle(&paths.backup, &bundle_for(other.path(), PeerRole::Admin)).unwrap();
    let backup = certificate_bytes(&paths.backup);
    let list = read_list(base);

    let error = attempt(base, true, no_claim).unwrap_err();
    assert_not_used(&error);
    assert!(
        error.contains("both active and backup credentials"),
        "{error}"
    );
    assert_eq!(certificate_bytes(&paths.target), first);
    assert_eq!(certificate_bytes(&paths.backup), backup);
    assert_eq!(read_list(base), list);
}

#[test]
fn an_unreadable_lone_backup_is_kept_before_redeeming() {
    let work = TempDir::new("remote-pairing-unreadable-backup");
    let base = work.path();
    let id = saved_monitor(base);
    let paths = CredentialPaths::new(base, &id);
    fs::rename(&paths.target, &paths.backup).unwrap();
    let old_certificate = certificate_bytes(&paths.backup);
    fs::write(
        paths.backup.join(crate::pki::CLIENT_KEY_FILE),
        "invalid key fixture",
    )
    .unwrap();
    let list = read_list(base);

    let error = attempt(base, false, no_claim).unwrap_err();
    assert_not_used(&error);
    assert!(
        error.contains("backup credentials could not be loaded"),
        "{error}"
    );
    assert_eq!(certificate_bytes(&paths.backup), old_certificate);
    assert!(!paths.target.exists());
    assert_eq!(read_list(base), list);
}

#[test]
fn a_committed_replacement_keeps_foreign_backup_contents() {
    let work = TempDir::new("remote-pairing-retire-refused");
    let base = work.path();
    let id = saved_monitor(base);
    let paths = CredentialPaths::new(base, &id);
    let old_certificate = certificate_bytes(&paths.target);
    let other = TempDir::new("remote-pairing-retire-new");
    let admin = bundle_for(other.path(), PeerRole::Admin);
    let fingerprint = tls::fingerprint_to_hex(&AUTHORITY);
    let save = |base: &Path, loaded: &Loaded| {
        fs::write(paths.backup.join("notes.txt"), "mine").unwrap();
        save_unlocked(base, loaded).map(|()| true)
    };
    let saved = add_with(
        base,
        "Garage",
        vec![],
        &fingerprint,
        &admin,
        &|from, to| fs::rename(from, to),
        &save,
    )
    .expect("the list and new credentials were committed before cleanup");
    assert_eq!(saved, id);
    assert_eq!(find_in(base, &id).unwrap().role, AccessRole::Admin);
    assert_eq!(
        certificate_bytes(&paths.target),
        admin.client_cert_pem.as_bytes()
    );
    assert_eq!(certificate_bytes(&paths.backup), old_certificate);

    let error = attempt(base, true, no_claim).unwrap_err();
    assert_not_used(&error);
    assert!(error.contains("credentials backup"), "{error}");
    assert_eq!(
        fs::read_to_string(paths.backup.join("notes.txt")).unwrap(),
        "mine"
    );
    assert_eq!(
        certificate_bytes(&paths.target),
        admin.client_cert_pem.as_bytes()
    );
    assert_eq!(certificate_bytes(&paths.backup), old_certificate);
}

#[test]
fn a_published_list_that_could_not_be_synced_keeps_both_access_sets() {
    let work = TempDir::new("remote-pairing-list-sync-refused");
    let base = work.path();
    let id = saved_monitor(base);
    let paths = CredentialPaths::new(base, &id);
    let old_certificate = certificate_bytes(&paths.target);
    let other = TempDir::new("remote-pairing-list-sync-new");
    let admin = bundle_for(other.path(), PeerRole::Admin);
    let fingerprint = tls::fingerprint_to_hex(&AUTHORITY);
    let published_without_sync =
        |base: &Path, loaded: &Loaded| save_unlocked(base, loaded).map(|()| false);
    let error = add_with(
        base,
        "Garage",
        vec![],
        &fingerprint,
        &admin,
        &|from, to| fs::rename(from, to),
        &published_without_sync,
    )
    .unwrap_err();
    assert!(error.contains("list could not be synced"), "{error}");
    assert!(error.contains("previous credentials were kept"), "{error}");
    assert_eq!(find_in(base, &id).unwrap().role, AccessRole::Admin);
    assert_eq!(
        certificate_bytes(&paths.target),
        admin.client_cert_pem.as_bytes()
    );
    assert_eq!(certificate_bytes(&paths.backup), old_certificate);
}
