//! Tests of the first-run setup writer: real throwaway CAs and certificates in temporary
//! folders that are removed when the test ends.

use super::*;
use crate::test_support::TempDir;
use pleochroma_net::tls::COORDINATOR_TLS_NAME;
use std::{
    cell::Cell,
    net::{IpAddr, Ipv4Addr},
};

fn lan(addr: [u8; 4], virtual_adapter: bool) -> LanAddress {
    LanAddress {
        addr: Ipv4Addr::from(addr),
        interface: if virtual_adapter {
            "vEthernet (WSL)"
        } else {
            "Ethernet"
        }
        .into(),
        default_route: !virtual_adapter,
        virtual_adapter,
    }
}

/// A setup that runs a coordinator, in the folders of `dir`.
struct Place {
    settings_file: PathBuf,
    pki_dir: PathBuf,
}

fn place(dir: &TempDir) -> Place {
    Place {
        settings_file: dir.join("config").join("coordinator.toml"),
        pki_dir: dir.join("data").join("pki"),
    }
}

fn run_here<'a>(
    place: &'a Place,
    settings: &'a CoordinatorSettings,
    from: Option<&'a Path>,
    lan: &'a [LanAddress],
) -> Setup<'a> {
    Setup {
        settings,
        settings_file: &place.settings_file,
        pki_dir: Some(&place.pki_dir),
        take_over_from: from,
        lan,
    }
}

/// An existing headless coordinator's `pki/` folder: CA, server pair and an allowlist.
fn headless_pki(dir: &TempDir) -> PathBuf {
    let pki_dir = dir.join("headless").join("pki");
    pki::init(&pki_dir).expect("make a CA");
    pki::issue_server(&pki_dir, &["localhost".to_owned()], &[]).expect("make a server pair");
    fs::write(pki_dir.join("allowlist-viewers.txt"), "ab".repeat(32)).expect("write a list");
    pki_dir
}

fn names_of(place: &Place) -> (Vec<String>, Vec<IpAddr>) {
    let chain = pleochroma_net::tls::load_certs(&place.pki_dir.join(pki::SERVER_CERT_FILE))
        .expect("the server certificate loads");
    pki::role::subject_alt_names(chain[0].as_ref()).expect("the names of the certificate")
}

#[test]
fn a_first_setup_writes_certificates_that_load_and_the_settings() {
    let dir = TempDir::new("wizard-setup-first");
    let place = place(&dir);
    let settings = CoordinatorSettings::default();
    write(&run_here(
        &place,
        &settings,
        None,
        &[lan([10, 0, 0, 5], false)],
    ))
    .expect("setup");
    assert!(authority_loads(&place.pki_dir));
    assert!(server_pair_loads(&place.pki_dir));
    assert!(place.settings_file.exists());
    assert!(
        !dir.join("data").join("pki.new").exists(),
        "the staging folder must be gone"
    );
}

// The settings go through the same check as every other change, before anything is
// written: an invalid value leaves the computer on its first run.
#[test]
fn settings_that_are_not_valid_are_refused_before_anything_is_written() {
    let dir = TempDir::new("wizard-setup-invalid");
    let place = place(&dir);
    let settings = CoordinatorSettings {
        max_connections: 0,
        ..CoordinatorSettings::default()
    };
    let reason = write(&run_here(&place, &settings, None, &[])).expect_err("refused");
    assert!(reason.contains("Connections"), "{reason}");
    assert!(!place.settings_file.exists());
    assert!(!place.pki_dir.exists());
}

// Scenario 1: `ca.pem` written, `ca.key` not. A retry used to skip `init` because
// `ca.pem` existed and then failed for ever; now a CA that does not load is replaced.
#[test]
fn a_certificate_without_its_key_is_no_authority_and_is_replaced() {
    let dir = TempDir::new("wizard-setup-half-ca");
    let place = place(&dir);
    fs::create_dir_all(&place.pki_dir).expect("folder");
    fs::write(place.pki_dir.join(pki::CA_CERT_FILE), "half a CA").expect("half a CA");
    let settings = CoordinatorSettings::default();
    write(&run_here(&place, &settings, None, &[])).expect("the retry works");
    assert!(authority_loads(&place.pki_dir));
    assert!(server_pair_loads(&place.pki_dir));
}

// Scenario 3: the certificates are made but the settings cannot be saved. The computer
// must stay on its first run: no CA, no pki folder, no staging folder.
#[test]
fn a_failed_settings_save_leaves_no_certificates_behind() {
    let dir = TempDir::new("wizard-setup-no-save");
    let blocker = dir.join("blocker");
    fs::write(&blocker, "a file where a folder is needed").expect("blocker");
    let place = Place {
        settings_file: blocker.join("coordinator.toml"),
        pki_dir: dir.join("data").join("pki"),
    };
    let settings = CoordinatorSettings::default();
    let reason = write(&run_here(&place, &settings, None, &[])).expect_err("the save fails");
    assert_ne!(reason, "");
    assert!(!place.pki_dir.join(pki::CA_CERT_FILE).exists());
    assert!(!place.pki_dir.exists(), "no half-built pki folder");
    assert!(
        !dir.join("data").join("pki.new").exists(),
        "no staging folder"
    );
    assert!(!dir.join("data").join("pki.old").exists());
}

// The certificate gets the names the coordinator would issue for itself: the fixed
// name, localhost, the physical adapters; never the computer name (a non-ASCII one made the
// wizard fail), never a virtual adapter.
#[test]
fn the_server_certificate_uses_the_coordinators_own_names() {
    let dir = TempDir::new("wizard-setup-names");
    let place = place(&dir);
    let settings = CoordinatorSettings {
        name: "B\u{dc}RO-PC".to_owned(),
        ..CoordinatorSettings::default()
    };
    let lan = [lan([192, 168, 1, 20], false), lan([172, 20, 0, 1], true)];
    write(&run_here(&place, &settings, None, &lan)).expect("a non-ASCII name must not fail");
    let (hosts, ips) = names_of(&place);
    assert!(hosts.iter().any(|h| h == COORDINATOR_TLS_NAME));
    assert!(hosts.iter().any(|h| h == "localhost"));
    assert!(hosts.iter().all(|h| h.is_ascii()), "{hosts:?}");
    assert!(!hosts.iter().any(|h| h.contains("RO-PC")), "{hosts:?}");
    assert!(ips.contains(&IpAddr::from([192, 168, 1, 20])));
    assert!(!ips.contains(&IpAddr::from([172, 20, 0, 1])), "{ips:?}");
}

#[test]
fn the_extra_names_of_the_settings_go_into_the_certificate() {
    let dir = TempDir::new("wizard-setup-extra");
    let place = place(&dir);
    let settings = CoordinatorSettings {
        extra_cert_names: vec!["studio.example".to_owned(), "100.64.0.9".to_owned()],
        ..CoordinatorSettings::default()
    };
    write(&run_here(&place, &settings, None, &[])).expect("setup");
    let (hosts, ips) = names_of(&place);
    assert!(hosts.iter().any(|h| h == "studio.example"), "{hosts:?}");
    assert!(ips.contains(&IpAddr::from([100, 64, 0, 9])), "{ips:?}");
}

// The files of an existing coordinator arrive complete, keys included.
#[test]
fn a_taken_over_folder_arrives_complete() {
    let dir = TempDir::new("wizard-setup-takeover");
    let from = headless_pki(&dir);
    let place = place(&dir);
    let settings = CoordinatorSettings::default();
    write(&run_here(&place, &settings, Some(&from), &[])).expect("take over");
    for name in [
        pki::CA_CERT_FILE,
        pki::CA_KEY_FILE,
        pki::SERVER_CERT_FILE,
        pki::SERVER_KEY_FILE,
        "allowlist-viewers.txt",
    ] {
        assert_eq!(
            fs::read(place.pki_dir.join(name)).expect("taken over file"),
            fs::read(from.join(name)).expect("source file"),
            "{name} differs"
        );
    }
}

// A copied key used to take the access list of the destination folder (Windows) or
// the source mode (Unix); it is now written with the restricted rights of a private key.
#[cfg(unix)]
#[test]
fn a_taken_over_key_gets_private_access_rights() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = TempDir::new("wizard-setup-key-mode");
    let from = headless_pki(&dir);
    fs::set_permissions(
        from.join(pki::CA_KEY_FILE),
        fs::Permissions::from_mode(0o644),
    )
    .expect("make the source key readable by others");
    let place = place(&dir);
    let settings = CoordinatorSettings::default();
    write(&run_here(&place, &settings, Some(&from), &[])).expect("take over");
    for key in [pki::CA_KEY_FILE, pki::SERVER_KEY_FILE] {
        let mode = fs::metadata(place.pki_dir.join(key))
            .expect("key")
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "{key} is readable by others: {mode:o}");
    }
}

// A broken CA in the folder to take over is an error, not "missing": a new CA
// would have unpaired every device without a word. The computer stays on its first run.
#[test]
fn a_broken_authority_in_the_taken_over_folder_is_refused() {
    let dir = TempDir::new("wizard-setup-broken-from");
    let from = dir.join("headless").join("pki");
    fs::create_dir_all(&from).expect("folder");
    fs::write(from.join(pki::CA_CERT_FILE), "not a certificate").expect("certificate");
    fs::write(from.join(pki::CA_KEY_FILE), "not a key").expect("key");
    let place = place(&dir);
    let settings = CoordinatorSettings::default();
    let reason = write(&run_here(&place, &settings, Some(&from), &[])).expect_err("refused");
    assert!(reason.contains("cannot be used"), "{reason}");
    assert!(!place.pki_dir.exists());
    assert!(!place.settings_file.exists());
}

#[test]
fn a_missing_taken_over_folder_is_refused() {
    let dir = TempDir::new("wizard-setup-missing-from");
    let place = place(&dir);
    let settings = CoordinatorSettings::default();
    let missing = dir.join("nowhere");
    let reason = write(&run_here(&place, &settings, Some(&missing), &[])).expect_err("refused");
    assert!(reason.contains("Could not read that folder"), "{reason}");
    assert!(!place.pki_dir.exists());
}

// Running the setup again keeps the CA, the server pair and the allowlists: nothing paired is
// lost.
#[test]
fn a_second_setup_keeps_the_authority_and_the_allowlists() {
    let dir = TempDir::new("wizard-setup-again");
    let place = place(&dir);
    let settings = CoordinatorSettings::default();
    write(&run_here(&place, &settings, None, &[])).expect("first setup");
    fs::write(place.pki_dir.join("allowlist-viewers.txt"), "cd".repeat(32)).expect("a pairing");
    let ca = fs::read(place.pki_dir.join(pki::CA_CERT_FILE)).expect("ca");
    let server = fs::read(place.pki_dir.join(pki::SERVER_CERT_FILE)).expect("server");
    write(&run_here(&place, &settings, None, &[])).expect("second setup");
    assert_eq!(
        fs::read(place.pki_dir.join(pki::CA_CERT_FILE)).expect("ca"),
        ca
    );
    assert_eq!(
        fs::read(place.pki_dir.join(pki::SERVER_CERT_FILE)).expect("server"),
        server
    );
    assert_eq!(
        fs::read_to_string(place.pki_dir.join("allowlist-viewers.txt")).expect("list"),
        "cd".repeat(32)
    );
}

/// An entry that cannot be read fails the take-over. Fails when the loop skips it
/// (`flatten`), which would make a new CA and unpair every device.
#[test]
fn an_entry_that_cannot_be_read_fails_the_take_over() {
    let dir = TempDir::new("wizard-setup-bad-entry");
    let entries: [io::Result<fs::DirEntry>; 1] = [Err(io::Error::other("the entry is gone"))];
    let reason = copy_entries(entries, dir.path(), &|_| true).expect_err("refused");
    assert!(
        reason.to_string().contains("Could not read that folder"),
        "{reason}"
    );
    let none: [io::Result<fs::DirEntry>; 0] = [];
    assert!(copy_entries(none, dir.path(), &|_| true).is_ok());
}

/// A file that is no key is replaced through a temporary file and a rename. Fails when
/// it is written in place: the second name of the old file would then show the new content.
#[test]
fn a_copied_file_replaces_its_target_by_a_rename() {
    let dir = TempDir::new("wizard-setup-atomic");
    let (from, to, witness) = (
        dir.join("new.txt"),
        dir.join("list.txt"),
        dir.join("old-name"),
    );
    fs::write(&from, "new").expect("source");
    fs::write(&to, "old").expect("target");
    fs::hard_link(&to, &witness).expect("a second name for the old file");
    copy_file(&from, &to).expect("copy");
    assert_eq!(fs::read_to_string(&to).expect("target"), "new");
    assert_eq!(fs::read_to_string(&witness).expect("old file"), "old");
}

/// A copy that fails half-way leaves nothing behind, and the retry after the cause is
/// gone succeeds. Fails when the staging folder survives the failure or is reused.
#[test]
fn a_copy_that_fails_half_way_can_be_tried_again() {
    let dir = TempDir::new("wizard-setup-half-copy");
    let from = headless_pki(&dir);
    // A key that is not text cannot be read, so the copy stops with an error.
    let broken = from.join("extra.key");
    fs::write(&broken, [0xff_u8, 0xfe]).expect("a broken key");
    let place = place(&dir);
    let settings = CoordinatorSettings::default();
    let reason = write(&run_here(&place, &settings, Some(&from), &[])).expect_err("refused");
    assert!(reason.contains("extra.key"), "{reason}");
    assert!(!place.pki_dir.exists(), "no half-built pki folder");
    assert!(
        !dir.join("data").join("pki.new").exists(),
        "no staging folder"
    );
    assert!(!place.settings_file.exists(), "still on the first run");

    fs::remove_file(&broken).expect("the cause is gone");
    write(&run_here(&place, &settings, Some(&from), &[])).expect("the retry works");
    assert!(authority_loads(&place.pki_dir));
    assert!(server_pair_loads(&place.pki_dir));
}

/// The sorted names in `dir`.
fn entry_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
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

/// The settings are saved last, and a refused save brings the old folder back. Fails when they
/// are saved while `pki/` is not in place, or when the new folder stays after a refusal.
#[test]
fn the_settings_are_saved_when_the_certificates_are_in_place() {
    let dir = TempDir::new("wizard-setup-order");
    let place = place(&dir);
    let settings = CoordinatorSettings::default();
    let seen = Cell::new((false, false, true));
    write_with(&run_here(&place, &settings, None, &[]), |setup| {
        seen.set((
            authority_loads(&place.pki_dir),
            server_pair_loads(&place.pki_dir),
            place.settings_file.exists(),
        ));
        setup
            .settings
            .save(setup.settings_file)
            .map_err(io::Error::other)
    })
    .expect("setup");
    assert_eq!(seen.get(), (true, true, false));

    let ca = fs::read(place.pki_dir.join(pki::CA_CERT_FILE)).expect("ca");
    let before = entry_names(&place.pki_dir);
    let from = headless_pki(&dir);
    let listed = Cell::new(false);
    let refused = write_with(&run_here(&place, &settings, Some(&from), &[]), |_| {
        listed.set(place.pki_dir.join("allowlist-viewers.txt").exists());
        Err(io::Error::other("no space for the settings"))
    });
    assert_eq!(refused, Err("no space for the settings".to_owned()));
    assert!(listed.get(), "the new folder was in place");
    assert_eq!(
        fs::read(place.pki_dir.join(pki::CA_CERT_FILE)).expect("ca"),
        ca
    );
    assert_eq!(entry_names(&place.pki_dir), before);
    assert!(!dir.join("data").join("pki.new").exists());
    assert!(!dir.join("data").join("pki.old").exists());

    let settings_only = Setup {
        pki_dir: None,
        ..run_here(&place, &settings, None, &[])
    };
    assert_eq!(
        write_with(&settings_only, |_| Err(io::Error::other("full"))),
        Err("full".to_owned())
    );
}

/// A folder operation that fails names the folder; a reason of the build stays as it is. Fails
/// when the bare text of the system is shown.
#[test]
fn a_folder_that_cannot_be_put_in_place_is_named() {
    let dir = TempDir::new("wizard-setup-blocked");
    fs::write(dir.join("blocker"), "a file where a folder is needed").expect("blocker");
    let blocked = Place {
        settings_file: dir.join("config").join("coordinator.toml"),
        pki_dir: dir.join("blocker").join("pki"),
    };
    let settings = CoordinatorSettings::default();
    let reason = write(&run_here(&blocked, &settings, None, &[])).expect_err("refused");
    assert!(reason.starts_with("The certificate folder "), "{reason}");
    assert!(
        reason.contains(&blocked.pki_dir.display().to_string()),
        "{reason}"
    );
    assert!(reason.contains(" could not be put in place: "), "{reason}");
    assert!(!blocked.settings_file.exists());

    let from = dir.join("headless").join("pki");
    fs::create_dir_all(&from).expect("folder");
    fs::write(from.join(pki::CA_CERT_FILE), "not a certificate").expect("certificate");
    fs::write(from.join(pki::CA_KEY_FILE), "not a key").expect("key");
    let good = place(&dir);
    let reason = write(&run_here(&good, &settings, Some(&from), &[])).expect_err("refused");
    assert!(
        reason.starts_with("The certificate authority in that folder cannot be used: "),
        "{reason}"
    );
}

/// Subfolders survive a second setup and come along with a taken-over coordinator. Fails when
/// only files are copied.
#[test]
fn a_second_setup_keeps_the_subfolders_of_the_certificate_folder() {
    let dir = TempDir::new("wizard-setup-subfolders");
    let first = place(&dir);
    let settings = CoordinatorSettings::default();
    write(&run_here(&first, &settings, None, &[])).expect("first setup");
    let old = first.pki_dir.join("devices").join("old");
    fs::create_dir_all(&old).expect("subfolders");
    fs::write(old.join("a.pem"), "a").expect("file");
    write(&run_here(&first, &settings, None, &[])).expect("second setup");
    assert_eq!(fs::read_to_string(old.join("a.pem")).expect("a"), "a");

    let from = headless_pki(&dir);
    fs::create_dir_all(from.join("backup")).expect("backup");
    fs::create_dir_all(from.join("devices").join("old")).expect("devices");
    fs::write(from.join("backup").join("b.pem"), "b").expect("file");
    fs::write(from.join("devices").join("old").join("c.pem"), "c").expect("file");
    let fresh = Place {
        settings_file: dir.join("fresh").join("coordinator.toml"),
        pki_dir: dir.join("fresh").join("pki"),
    };
    for taken in [&first, &fresh] {
        write(&run_here(taken, &settings, Some(&from), &[])).expect("take over");
        let read = |name: &str| fs::read_to_string(taken.pki_dir.join(name)).expect("a file");
        assert_eq!(read("backup/b.pem"), "b");
        assert_eq!(read("devices/old/c.pem"), "c");
    }
    assert_eq!(fs::read_to_string(old.join("a.pem")).expect("a"), "a");

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&first.pki_dir, first.pki_dir.join("loop")).expect("a link");
        let reason = write(&run_here(&first, &settings, None, &[])).expect_err("refused");
        assert_eq!(
            reason,
            "Could not copy loop: it is neither a file nor a folder"
        );
        assert_eq!(fs::read_to_string(old.join("a.pem")).expect("a"), "a");
    }
}

#[test]
fn monitoring_only_writes_the_settings_and_no_certificates() {
    let dir = TempDir::new("wizard-setup-monitor");
    let place = place(&dir);
    let settings = CoordinatorSettings::default();
    let setup = Setup {
        settings: &settings,
        settings_file: &place.settings_file,
        pki_dir: None,
        take_over_from: None,
        lan: &[],
    };
    write(&setup).expect("setup");
    assert!(place.settings_file.exists());
    assert!(!place.pki_dir.exists());
}
