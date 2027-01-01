//! A failed export keeps the old backup, a restore reads only what can
//! be a backup and trusts no cost from the header, and the keys are not copied around.

use super::*;
use crate::test_support::TempDir;

/// A cost small enough for tests (the format stores it in the file).
const TEST_KDF: Kdf = Kdf {
    memory_kib: 8,
    passes: 1,
    lanes: 1,
};

/// A data folder with a fake certificate folder and a settings file.
fn fake_coordinator(dir: &Path) -> (PathBuf, PathBuf) {
    let data = dir.join("data");
    std::fs::create_dir_all(data.join("pki")).expect("pki");
    std::fs::write(data.join("pki").join("ca.pem"), b"CA CERT").expect("ca");
    std::fs::write(data.join("pki").join("ca.key"), b"CA PRIVATE KEY").expect("key");
    let settings = dir.join("coordinator.toml");
    CoordinatorSettings {
        name: "Studio PC".to_owned(),
        ..CoordinatorSettings::default()
    }
    .save(&settings)
    .expect("settings");
    (settings, data)
}

fn names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .expect("read the folder")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    found
}

/// An export that fails leaves the backup that was there, byte for byte; one
/// that works replaces it whole and leaves no temporary file.
#[test]
fn a_failed_export_keeps_the_previous_backup() {
    let guard = TempDir::new("backup-keeps-previous");
    let dir = guard.path().to_path_buf();
    let (settings, data) = fake_coordinator(&dir);
    let out = dir.join("out");
    let file = out.join("pleochroma-coordinator.pleobackup");
    export_with(&settings, &data, &file, "first password", TEST_KDF).expect("first export");
    let first = std::fs::read(&file).expect("read");

    // Refused before anything is written: a short password, no certificates to back up.
    export_with(&settings, &data, &file, "short", TEST_KDF).expect_err("short password");
    export_with(
        &settings,
        &dir.join("no-data"),
        &file,
        "second password",
        TEST_KDF,
    )
    .expect_err("no certificates");
    // A cost the format refuses fails inside the seal, after the archive was built.
    let bad_cost = Kdf {
        memory_kib: 0,
        ..TEST_KDF
    };
    export_with(&settings, &data, &file, "second password", bad_cost).expect_err("bad cost");
    assert_eq!(
        std::fs::read(&file).expect("read"),
        first,
        "the old backup is untouched"
    );

    // A target that cannot be replaced (a folder with something in it): the write fails.
    let blocked = out.join("blocked.pleobackup");
    std::fs::create_dir_all(&blocked).expect("blocked");
    std::fs::write(blocked.join("inner"), b"keep").expect("inner");
    export_with(&settings, &data, &blocked, "second password", TEST_KDF).expect_err("blocked");
    assert_eq!(std::fs::read(blocked.join("inner")).expect("read"), b"keep");
    assert_eq!(
        names(&out),
        ["blocked.pleobackup", "pleochroma-coordinator.pleobackup"],
        "a failed write leaves no temporary file"
    );

    // A second name still points to the original file after a real export. An in-place
    // write would change both names. Keep the witness outside the output folder.
    let previous = dir.join("previous");
    std::fs::hard_link(&file, &previous).expect("link previous backup");
    export_with(&settings, &data, &file, "second password", TEST_KDF).expect("second export");
    let second = std::fs::read(&file).expect("read");
    assert_ne!(second, first);
    assert_eq!(
        std::fs::read(previous).expect("read first file"),
        first,
        "an export must replace the file without truncating it"
    );
    let blob = read_backup_file(&file).expect("a backup");
    assert!(open(&blob, "second password").is_ok());
    assert!(open(&blob, "first password").is_err());
    assert_eq!(
        names(&out),
        ["blocked.pleobackup", "pleochroma-coordinator.pleobackup"]
    );
}

/// A write that fails after the destination was opened and half the bytes went out leaves the
/// backup that was there byte for byte and leaves no temporary file.
#[test]
fn an_export_that_fails_midway_keeps_the_previous_backup_whole() {
    let guard = TempDir::new("backup-midway-failure");
    let dir = guard.path().to_path_buf();
    let (settings, data) = fake_coordinator(&dir);
    let file = dir.join("out").join("pleochroma-coordinator.pleobackup");
    export_with(&settings, &data, &file, "first password", TEST_KDF).expect("first export");
    let first = std::fs::read(&file).expect("read");

    let error = export_through(
        &settings,
        &data,
        &file,
        "second password",
        TEST_KDF,
        |out, bytes| {
            use std::io::Write as _;
            out.write_all(&bytes[..bytes.len() / 2])?;
            Err(std::io::Error::other("the disk is full"))
        },
    )
    .expect_err("the write fails");
    assert!(error.contains("disk is full"), "{error}");
    assert_eq!(
        std::fs::read(&file).expect("read"),
        first,
        "the previous backup is whole"
    );
    assert_eq!(
        names(file.parent().expect("folder")),
        ["pleochroma-coordinator.pleobackup"],
        "no temporary file is left"
    );
}

/// The largest backup there can be is pinned to the format, and a file larger
/// than that is refused from its size, before a byte is read.
#[test]
fn a_file_larger_than_any_backup_is_refused_unread() {
    const {
        assert!(
            HEADER_LEN + 16 <= 64,
            "the header and tag fit the 64 bytes of the bound"
        );
    };
    assert_eq!(MAX_FILES + 1, 257, "the bound counts 257 files");
    let guard = TempDir::new("backup-too-large");
    let big = guard.join("big.pleobackup");
    let file = std::fs::File::create(&big).expect("create");
    file.set_len(MAX_BACKUP_BYTES + 1).expect("sparse file");
    drop(file);
    assert_eq!(
        read_backup_file(&big).expect_err("too large"),
        "This file is not a Pleochroma backup."
    );
    // A file of no backup's size at all, however small.
    let small = guard.join("small");
    std::fs::write(&small, b"PLEOBAK1").expect("small");
    assert_eq!(
        read_backup_file(&small).expect_err("too small"),
        "This file is not a Pleochroma backup."
    );
}

/// The header is judged before the rest is read, and its cost is bounded: a
/// memory of 1 GiB (or more than four times the strong setting) and a high pass count are refused
/// as damaged, where they once made Argon2 allocate.
#[test]
fn a_header_cannot_ask_for_more_than_four_times_the_strong_cost() {
    let guard = TempDir::new("backup-hostile-header");
    let dir = guard.path().to_path_buf();
    let (settings, data) = fake_coordinator(&dir);
    let file = dir.join("c.pleobackup");
    export_with(&settings, &data, &file, "password one", TEST_KDF).expect("export");
    let good = std::fs::read(&file).expect("read");
    assert!(open(&good, "password one").is_ok());

    for (at, value) in [
        (8, 1_048_576_u32),
        (8, Kdf::MAX_MEMORY_KIB + 1),
        (12, Kdf::MAX_PASSES + 1),
        (12, 16),
        (16, 17),
        (8, 7),
    ] {
        let mut hostile = good.clone();
        hostile[at..at + 4].copy_from_slice(&value.to_le_bytes());
        assert_eq!(
            open(&hostile, "password one").expect_err("refused"),
            "This backup file is damaged.",
            "{value} at {at}"
        );
        // On disk the header is read first: the file is refused without reading on.
        let path = dir.join("hostile.pleobackup");
        std::fs::write(&path, &hostile).expect("write");
        assert_eq!(
            read_backup_file(&path).expect_err("refused"),
            "This backup file is damaged."
        );
    }
    // The limits themselves are allowed.
    let top = Kdf {
        memory_kib: Kdf::MAX_MEMORY_KIB,
        passes: Kdf::MAX_PASSES,
        lanes: 16,
    };
    assert_eq!(top.check(), Ok(top));
    assert_eq!(Kdf::MAX_MEMORY_KIB, 4 * Kdf::STRONG.memory_kib);
}

/// The archive buffer is sized before it is filled, so it never grows by
/// reallocation (which would leave unwiped copies of the keys in freed memory).
#[test]
fn the_archive_buffer_is_sized_before_it_is_filled() {
    let entry = |name: &str, len: usize| Entry {
        name: name.to_owned(),
        data: Zeroizing::new(vec![7; len]),
    };
    let entries = [
        entry("coordinator.toml", 1_500),
        entry("pki/ca.key", 3_000),
        entry("pki/server.key", 4_100),
        entry("pki/allowlist-viewers.txt", 40_000),
    ];
    let archive = encode(&entries).expect("encode");
    assert_eq!(
        archive.capacity(),
        archive.len(),
        "no growth, so no outgrown block"
    );
    assert_eq!(decode(&archive).expect("decode").len(), 4);
}

/// A restore names the folder the previous certificates (and their keys) were
/// set aside in, keeps it, and deletes nothing; with no previous certificates there is none.
#[test]
fn a_restore_names_the_folder_that_holds_the_previous_keys() {
    let guard = TempDir::new("backup-names-aside");
    let dir = guard.path().to_path_buf();
    let (settings, data) = fake_coordinator(&dir);
    let file = dir.join("b.pleobackup");
    export_with(&settings, &data, &file, "password one", TEST_KDF).expect("export");
    std::fs::write(data.join("pki").join("ca.key"), b"NEWER KEY").expect("change");

    let aside = import_with(&file, &settings, &data, None, "password one", &|_| Ok(()))
        .expect("import")
        .expect("the previous certificates were set aside");
    assert_eq!(aside.parent(), Some(data.as_path()));
    assert!(
        aside
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .is_some_and(|n| n.starts_with("pki.before-restore-")),
        "{}",
        aside.display()
    );
    assert_eq!(
        std::fs::read(aside.join("ca.key")).expect("old key"),
        b"NEWER KEY"
    );
    assert_eq!(
        std::fs::read(data.join("pki/ca.key")).expect("restored"),
        b"CA PRIVATE KEY"
    );

    let fresh = dir.join("fresh-data");
    let none = import_with(&file, &settings, &fresh, None, "password one", &|_| Ok(()))
        .expect("import into an empty folder");
    assert_eq!(none, None);
}

/// The one stamp helper the set-aside names use: `YYYYMMDD-HHMMSS`.
#[test]
fn the_stamp_of_the_set_aside_names_is_a_date_and_a_time() {
    let stamp = crate::settings::utc_stamp();
    assert_eq!(stamp.len(), 15, "{stamp}");
    let (date, time) = stamp.split_once('-').expect("a dash");
    assert!(date.len() == 8 && time.len() == 6, "{stamp}");
    assert!(
        stamp
            .chars()
            .filter(|c| *c != '-')
            .all(|c| c.is_ascii_digit()),
        "{stamp}"
    );
}

/// Both users of the one stamp helper (the `.broken-` copy a save makes of an
/// unusable settings file, and the `.before-restore-` names of a restore) print the text the
/// helper prints: a stamp taken before and one taken after bracket theirs.
#[test]
fn the_broken_and_the_restore_names_carry_the_stamp_of_the_one_helper() {
    let guard = TempDir::new("backup-one-stamp");
    let dir = guard.path().to_path_buf();
    let (settings, data) = fake_coordinator(&dir);
    let file = dir.join("s.pleobackup");
    export_with(&settings, &data, &file, "password one", TEST_KDF).expect("export");
    let stamp_of = |prefix: &str| -> String {
        let found: Vec<String> = names(&dir)
            .into_iter()
            .filter_map(|n| n.strip_prefix(prefix).map(str::to_owned))
            .collect();
        assert_eq!(found.len(), 1, "one name starts with {prefix}: {found:?}");
        found[0].clone()
    };

    let before = crate::settings::utc_stamp();
    import_with(&file, &settings, &data, None, "password one", &|_| Ok(())).expect("import");
    let restore = stamp_of("coordinator.toml.before-restore-");
    std::fs::write(&settings, "this is { not toml").expect("damage");
    CoordinatorSettings::default()
        .save(&settings)
        .expect("save over the damaged file");
    let broken = stamp_of("coordinator.toml.broken-");
    let after = crate::settings::utc_stamp();

    for (kind, stamp) in [("restore", &restore), ("broken", &broken)] {
        assert_eq!(stamp.len(), 15, "{kind}: {stamp}");
        assert!(
            before.as_str() <= stamp.as_str() && stamp.as_str() <= after.as_str(),
            "{kind}: {before} <= {stamp} <= {after}"
        );
    }
}

/// The restored files are written through the shared atomic writers: the
/// bytes arrive whole, and no temporary file is left in the certificate folder.
#[test]
fn restored_certificate_files_go_through_the_shared_atomic_writers() {
    let guard = TempDir::new("backup-atomic-files");
    let dir = guard.path().to_path_buf();
    let (settings, data) = fake_coordinator(&dir);
    let file = dir.join("a.pleobackup");
    export_with(&settings, &data, &file, "password one", TEST_KDF).expect("export");
    let target = dir.join("restored");
    import_with(&file, &settings, &target, None, "password one", &|_| Ok(())).expect("import");
    let pki = target.join("pki");
    assert_eq!(std::fs::read(pki.join("ca.pem")).expect("ca"), b"CA CERT");
    assert_eq!(
        std::fs::read(pki.join("ca.key")).expect("key"),
        b"CA PRIVATE KEY"
    );
    assert_eq!(
        names(&pki),
        ["ca.key", "ca.pem"],
        "no temporary file is left behind"
    );
}
