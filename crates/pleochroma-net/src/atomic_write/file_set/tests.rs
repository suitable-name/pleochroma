use super::{FileSet, check_file_set, recover_file_set, replace_file_set, replace_file_set_with};
use crate::test_dir::TempDir;
use std::{
    cell::Cell,
    fs, io,
    path::{Path, PathBuf},
};

const SET: FileSet = FileSet {
    name: "set",
    files: &["a.pem", "b.key", "c.pem"],
};
const OLD: [&str; 3] = ["a old", "b old", "c old"];
const NEW: [&str; 3] = ["a new", "b new", "c new"];

fn folder_with(tag: &str, base: &Path) -> PathBuf {
    let folder = base.join(tag).join("certs");
    fs::create_dir_all(&folder).expect("create the certificate folder");
    for (&name, text) in SET.files.iter().zip(OLD) {
        fs::write(folder.join(name), text).expect("write previous set");
    }
    fs::write(folder.join("other.txt"), "mine").expect("write unrelated file");
    folder
}

fn build(staging: &Path) -> io::Result<()> {
    for (&name, text) in SET.files.iter().zip(NEW) {
        fs::write(staging.join(name), text)?;
    }
    Ok(())
}

fn write_two(staging: &Path) -> io::Result<()> {
    fs::write(staging.join("a.pem"), NEW[0])?;
    fs::write(staging.join("b.key"), NEW[1])
}

fn disk_full(staging: &Path) -> io::Result<()> {
    write_two(staging)?;
    Err(io::Error::other("disk full"))
}

fn four(staging: &Path) -> io::Result<()> {
    build(staging)?;
    fs::write(staging.join("d.txt"), "extra")
}

fn state(folder: &Path) -> Vec<(String, String)> {
    let mut entries: Vec<_> = fs::read_dir(folder)
        .expect("read folder")
        .map(|entry| {
            let entry = entry.expect("directory entry");
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = entry.file_type().expect("entry type");
            let value = if kind.is_symlink() {
                fs::read_link(entry.path())
                    .expect("read link")
                    .display()
                    .to_string()
            } else if kind.is_dir() {
                format!("{:?}", state(&entry.path()))
            } else {
                fs::read_to_string(entry.path()).expect("read file")
            };
            (name, value)
        })
        .collect();
    entries.sort();
    entries
}

fn check_existing_unchanged(folder: &Path) {
    let before = state(folder);
    check_file_set(folder, SET).expect("the existing layout can be replaced");
    assert_eq!(state(folder), before, "the probe leaves {folder:?} intact");
}

fn refuse_before_build(folder: &Path, set: FileSet) -> io::Error {
    let probe = check_file_set(folder, set).expect_err("the probe must refuse the layout");
    let write = replace_file_set(folder, set, |_| {
        panic!("a refused layout must never call the builder");
    })
    .expect_err("the writer must refuse the same layout");
    assert_eq!(probe.kind(), write.kind());
    assert_eq!(probe.to_string(), write.to_string());
    probe
}

fn assert_set(folder: &Path, texts: [&str; 3], has_other: bool) {
    let mut expected: Vec<_> = SET
        .files
        .iter()
        .zip(texts)
        .map(|(&name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    if has_other {
        expected.push(("other.txt".to_owned(), "mine".to_owned()));
    }
    assert_eq!(state(folder), expected);
}

fn fail_rename(
    number: &Cell<usize>,
    fails: impl Fn(usize) -> bool,
) -> impl Fn(&Path, &Path) -> io::Result<()> {
    move |from, to| {
        let call = number.get() + 1;
        number.set(call);
        if fails(call) {
            Err(io::Error::other("busy"))
        } else {
            fs::rename(from, to)
        }
    }
}

#[test]
fn a_set_lands_whole_or_not_at_all() {
    type Build = fn(&Path) -> io::Result<()>;

    let base = TempDir::new("place-set");
    let folder = folder_with("success", base.path());
    replace_file_set(&folder, SET, build).expect("place the set");
    assert_set(&folder, NEW, true);

    let bad_builds: [(&str, Build, &str); 3] = [
        ("failed", disk_full, "disk full"),
        ("too-few", write_two, "the set set is not complete"),
        ("too-many", four, "the set set is not complete"),
    ];
    for (tag, bad_build, message) in bad_builds {
        let folder = folder_with(tag, base.path());
        let before = state(&folder);
        let error =
            replace_file_set_with(&folder, SET, bad_build, &|from, to| fs::rename(from, to))
                .expect_err("refuse the staged set");
        assert_eq!(error.to_string(), message);
        assert_eq!(state(&folder), before);
    }

    for failed in 1..=7 {
        let folder = folder_with(&format!("rename-{failed}"), base.path());
        let before = state(&folder);
        let count = Cell::new(0);
        let error = replace_file_set_with(
            &folder,
            SET,
            build,
            &fail_rename(&count, |call| call == failed),
        )
        .expect_err("the injected rename fails");
        assert_eq!(error.to_string(), "busy", "rename {failed}");
        assert_eq!(state(&folder), before, "rename {failed}");
    }

    let created = base.path().join("created").join("certs");
    check_file_set(&created, SET).expect("missing folders can be created by the writer");
    assert!(
        !created.parent().expect("parent").exists(),
        "the probe creates no folders"
    );
    replace_file_set(&created, SET, build).expect("place the set in a new folder");
    assert_set(&created, NEW, false);
    let absent = base.path().join("absent");
    let error = replace_file_set(&absent, SET, disk_full).expect_err("the build fails");
    assert_eq!(error.to_string(), "disk full");
    assert!(!absent.exists());

    let folder = folder_with("blocked", base.path());
    let blocked = folder.join("b.key");
    fs::remove_file(&blocked).expect("remove previous file for fixture");
    fs::create_dir(&blocked).expect("replace with unrelated directory");
    fs::write(blocked.join("nested"), "keep").expect("unrelated directory content");
    let before = state(&folder);
    let error = refuse_before_build(&folder, SET);
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert!(error.to_string().contains("is a folder"));
    assert_eq!(state(&folder), before);

    #[cfg(unix)]
    {
        let folder = folder_with("linked", base.path());
        let elsewhere = base.path().join("elsewhere.pem");
        fs::write(&elsewhere, "linked").expect("write link target");
        fs::remove_file(folder.join("a.pem")).expect("remove previous file for fixture");
        std::os::unix::fs::symlink(&elsewhere, folder.join("a.pem")).expect("link at set name");
        let dangling = base.path().join("missing.pem");
        fs::remove_file(folder.join("b.key")).expect("remove previous file for fixture");
        std::os::unix::fs::symlink(&dangling, folder.join("b.key"))
            .expect("dangling link at set name");
        check_existing_unchanged(&folder);
        assert!(!dangling.exists());
        replace_file_set(&folder, SET, build).expect("replace the links themselves");
        assert_set(&folder, NEW, true);
        assert!(
            fs::symlink_metadata(folder.join("a.pem"))
                .expect("metadata")
                .is_file()
        );
        assert_eq!(
            fs::read_to_string(&elsewhere).expect("read link target"),
            "linked"
        );
    }

    let folder = folder_with("undecided", base.path());
    let undecided = folder.join(".set.new");
    fs::create_dir(&undecided).expect("create undecided staging folder");
    fs::write(undecided.join("a.pem"), "partial").expect("stage a file");
    replace_file_set(&folder, SET, build).expect("replace the interrupted build");
    assert_set(&folder, NEW, true);
}

// Fails when a certificate folder that is a link is refused, or the link is replaced.
#[cfg(unix)]
#[test]
fn a_linked_folder_takes_the_set() {
    let base = TempDir::new("linked-folder");
    let folder = folder_with("real", base.path());
    let link = base.path().join("link");
    std::os::unix::fs::symlink(&folder, &link).expect("link to the certificate folder");
    check_existing_unchanged(&link);
    assert_eq!(
        fs::read_link(&link).expect("the probe keeps the link"),
        folder
    );
    replace_file_set(&link, SET, build).expect("place the set through the link");
    recover_file_set(&link, SET).expect("look through the link");
    assert_set(&folder, NEW, true);
    assert!(
        fs::symlink_metadata(&link)
            .expect("metadata")
            .file_type()
            .is_symlink()
    );
}

// Fails when the temporary file of a cut-off key write stops every later set.
#[test]
fn a_key_write_that_was_cut_off_does_not_block_the_next_set() {
    let base = TempDir::new("cut-off-key");
    let folder = folder_with("cut-off", base.path());
    let staging = folder.join(".set.new");
    fs::create_dir(&staging).expect("create undecided stage");
    fs::write(staging.join("a.pem"), "partial").expect("stage a file");
    fs::write(staging.join("b.key.tmp"), "half a key").expect("leave the temporary file");
    check_existing_unchanged(&folder);
    replace_file_set(&folder, SET, build).expect("replace the interrupted build");
    assert_set(&folder, NEW, true);
}

#[test]
fn a_crash_between_two_moves_is_finished_by_the_recovery() {
    let base = TempDir::new("recover-set");
    let undecided = folder_with("undecided", base.path());
    let staging = undecided.join(".set.new");
    fs::create_dir(&staging).expect("create undecided stage");
    fs::write(staging.join("a.pem"), "partial").expect("stage a file");
    let before = state(&undecided);

    let decided = folder_with("decided", base.path());
    let ready = decided.join(".set.ready");
    fs::create_dir(&ready).expect("create decided stage");
    build(&ready).expect("write decided files");

    let half = folder_with("half", base.path());
    let ready = half.join(".set.ready");
    let old = half.join(".set.old");
    fs::create_dir(&ready).expect("create decided files directory");
    fs::create_dir(&old).expect("create prior files directory");
    for name in ["a.pem", "b.key"] {
        fs::rename(half.join(name), old.join(name)).expect("move aside prior file");
    }
    fs::write(half.join("a.pem"), NEW[0]).expect("first file already placed");
    fs::write(ready.join("b.key"), NEW[1]).expect("second file waiting for placement");
    fs::write(ready.join("c.pem"), NEW[2]).expect("third file waiting for placement");

    let placed = folder_with("placed", base.path());
    let old = placed.join(".set.old");
    fs::create_dir(placed.join(".set.ready")).expect("create empty decided stage");
    fs::create_dir(&old).expect("create prior files directory");
    for &name in SET.files {
        fs::rename(placed.join(name), old.join(name)).expect("move aside prior file");
    }
    build(&placed).expect("set already placed");

    let old_only = folder_with("old-only", base.path());
    let old = old_only.join(".set.old");
    fs::create_dir(&old).expect("create prior files directory");
    for &name in SET.files {
        fs::rename(old_only.join(name), old.join(name)).expect("move aside prior file");
    }
    build(&old_only).expect("set already placed");

    let clean = folder_with("clean", base.path());
    let missing = base.path().join("missing");
    for folder in [&undecided, &decided, &half, &placed, &old_only, &clean] {
        check_existing_unchanged(folder);
    }
    for _ in 0..2 {
        for folder in [
            &undecided, &decided, &half, &placed, &old_only, &clean, &missing,
        ] {
            recover_file_set(folder, SET).expect("recover certificate files");
        }
        assert_eq!(state(&undecided), before);
        for folder in [&decided, &half, &placed, &old_only] {
            assert_set(folder, NEW, true);
        }
        assert_set(&clean, OLD, true);
        assert!(!missing.exists());
    }
}

#[test]
fn a_failed_way_back_is_completed_by_the_next_recovery() {
    let base = TempDir::new("recover-failed-rollback");
    let folder = folder_with("unavailable", base.path());
    let count = Cell::new(0);
    let error = replace_file_set_with(&folder, SET, build, &fail_rename(&count, |call| call >= 4))
        .expect_err("rollback and the second try fail");
    assert_eq!(error.to_string(), "busy");
    assert_eq!(
        state(&folder.join(".set.ready")),
        [
            ("b.key".to_owned(), NEW[1].to_owned()),
            ("c.pem".to_owned(), NEW[2].to_owned())
        ]
    );
    recover_file_set(&folder, SET).expect("finish the set after the error clears");
    assert_set(&folder, NEW, true);

    let folder = folder_with("available", base.path());
    let count = Cell::new(0);
    replace_file_set_with(
        &folder,
        SET,
        build,
        &fail_rename(&count, |call| matches!(call, 4 | 5)),
    )
    .expect("the second try finishes the set");
    assert_set(&folder, NEW, true);
}

#[test]
fn a_cleanup_conflict_keeps_the_placed_set_and_the_unexpected_entry() {
    let base = TempDir::new("place-with-cleanup-conflict");
    let folder = folder_with("conflict", base.path());
    let aside = folder.join(".set.old");
    replace_file_set_with(&folder, SET, build, &|from, to| {
        fs::rename(from, to)?;
        if to == folder.join("c.pem") {
            fs::write(aside.join("unrelated"), "keep")?;
        }
        Ok(())
    })
    .expect("cleanup trouble is not a placement failure");

    assert_eq!(
        fs::read_to_string(aside.join("unrelated")).expect("unrelated entry still present"),
        "keep"
    );
    for (&name, text) in SET.files.iter().zip(NEW) {
        assert_eq!(
            fs::read_to_string(folder.join(name)).expect("new file in place"),
            text
        );
    }
    fs::remove_file(aside.join("unrelated")).expect("resolve the cleanup conflict");
    recover_file_set(&folder, SET).expect("finish cleanup");
    assert_set(&folder, NEW, true);
}

#[test]
fn reserved_staging_names_do_not_replace_unrelated_entries() {
    let base = TempDir::new("staging-conflicts");
    for suffix in ["new", "ready", "old"] {
        let folder = folder_with(suffix, base.path());
        let reserved = folder.join(format!(".set.{suffix}"));
        fs::create_dir(&reserved).expect("unrelated directory at reserved name");
        fs::write(reserved.join("keep.txt"), "unrelated").expect("unrelated content");
        let before = state(&folder);
        let error = refuse_before_build(&folder, SET);
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        if suffix == "new" {
            recover_file_set(&folder, SET).expect("recovery leaves undecided folders alone");
        } else {
            recover_file_set(&folder, SET).expect_err("recovery refuses unrelated content");
        }
        assert_eq!(state(&folder), before);
    }

    let folder = folder_with("missing-destination", base.path());
    let backup = folder.join(".set.old");
    fs::create_dir(&backup).expect("create backup folder");
    fs::rename(folder.join("a.pem"), backup.join("a.pem")).expect("leave only the prior file");
    let before = state(&folder);
    let error = refuse_before_build(&folder, SET);
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    recover_file_set(&folder, SET).expect_err("refuse to discard the only copy of a file");
    assert_eq!(state(&folder), before);
}

#[cfg(unix)]
#[test]
fn reserved_staging_paths_never_follow_links() {
    use std::os::unix::fs::symlink;

    let base = TempDir::new("staging-links");
    let external = base.path().join("external");
    fs::create_dir(&external).expect("create link target");
    fs::write(external.join("a.pem"), "outside").expect("write unrelated content");
    let folder = folder_with("link", base.path());
    for suffix in ["new", "ready", "old"] {
        let reserved = folder.join(format!(".set.{suffix}"));
        symlink(&external, &reserved).expect("link at reserved path");
        let before = state(&folder);
        let error = refuse_before_build(&folder, SET);
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        if suffix != "new" {
            recover_file_set(&folder, SET).expect_err("refuse to recover through link");
        }
        assert_eq!(state(&folder), before);
        fs::remove_file(&reserved).expect("remove fixture link");
    }

    let ready = folder.join(".set.ready");
    fs::create_dir(&ready).expect("create staging directory");
    symlink(external.join("a.pem"), ready.join("a.pem")).expect("link at staged file");
    let before = state(&folder);
    let error = refuse_before_build(&folder, SET);
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    recover_file_set(&folder, SET).expect_err("refuse to place a linked staged file");
    assert_eq!(state(&folder), before);
    assert_eq!(
        fs::read_to_string(external.join("a.pem")).expect("outside file"),
        "outside"
    );
}

#[test]
fn an_invalid_file_set_cannot_escape_or_collide_with_its_staging_paths() {
    const INVALID: &[(&str, &[&str])] = &[
        ("../set", SET.files),
        ("set", &["../outside.pem"]),
        ("set", &["nested/file"]),
        ("set", &["nested\\file"]),
        ("set", &["C:other"]),
        ("set", &["NUL.pem"]),
        ("set", &[".set.ready"]),
        ("set", &["A.pem", "a.pem"]),
        ("set", &[]),
    ];
    let base = TempDir::new("invalid-set");
    let folder = base.path().join("certs");
    for &(name, files) in INVALID {
        let invalid = FileSet { name, files };
        let error = refuse_before_build(&folder, invalid);
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        let recover =
            recover_file_set(&folder, invalid).expect_err("refuse invalid set in recovery");
        assert_eq!(recover.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(state(base.path()), Vec::<(String, String)>::new());
    }
}

#[cfg(unix)]
#[test]
fn the_probe_refuses_a_broken_directory_link_without_creating_its_destination() {
    use std::os::unix::fs::symlink;

    let base = TempDir::new("probe-broken-folder-link");
    let link = base.path().join("certs");
    let target = base.path().join("missing");
    symlink(&target, &link).expect("link to a missing folder");
    let before = state(base.path());
    for folder in [&link, &link.join("nested").join("certs")] {
        let error = refuse_before_build(folder, SET);
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(state(base.path()), before);
        assert!(!target.exists());
    }
}

#[test]
fn a_non_directory_at_a_reserved_path_or_above_the_folder_is_preserved() {
    let base = TempDir::new("probe-blocked-folders");
    let blocked = base.path().join("owner.txt");
    fs::write(&blocked, "owner's file").expect("write blocker");
    assert_eq!(
        crate::atomic_write::existing_ancestor(&blocked).expect("a general lookup can find a file"),
        blocked,
    );
    for folder in [&blocked, &blocked.join("certs")] {
        refuse_before_build(folder, SET);
        assert_eq!(
            fs::read_to_string(&blocked).expect("unrelated file"),
            "owner's file"
        );
    }
    for suffix in ["new", "ready", "old"] {
        let folder = folder_with(suffix, base.path());
        let reserved = folder.join(format!(".set.{suffix}"));
        fs::write(reserved, "owner's file").expect("write reserved collision");
        let before = state(&folder);
        let error = refuse_before_build(&folder, SET);
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(state(&folder), before);
    }
}

#[test]
fn the_writer_checks_a_conflict_that_appears_after_an_absent_folder_was_probed() {
    let base = TempDir::new("probe-before-conflict");
    let folder = base.path().join("certs");
    check_file_set(&folder, SET).expect("the absent folder is usable");
    assert!(!folder.exists());

    let blocked = folder.join("b.key");
    fs::create_dir_all(&blocked).expect("a directory arrives at the file destination");
    fs::write(blocked.join("keep.txt"), "mine").expect("write unrelated content");
    let before = state(&folder);
    let error = refuse_before_build(&folder, SET);
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(state(&folder), before);
}

#[test]
fn a_stage_with_ambiguous_destinations_or_invalid_temporary_entries_is_preserved() {
    let base = TempDir::new("probe-unfinishable-set");
    let folder = folder_with("conflicting-destination", base.path());
    let ready = folder.join(".set.ready");
    let old = folder.join(".set.old");
    fs::create_dir(&ready).expect("create decided stage");
    fs::create_dir(&old).expect("create prior stage");
    fs::write(ready.join("a.pem"), "pending file").expect("stage a new file");
    fs::write(old.join("a.pem"), "backed-up file").expect("keep the backed-up copy");
    let undecided = folder.join(".set.new");
    fs::create_dir(&undecided).expect("create an undecided stage");
    fs::write(undecided.join("b.key.tmp"), "interrupted key write").expect("leave temporary file");
    let before = state(&folder);
    let error = refuse_before_build(&folder, SET);
    assert!(error.to_string().contains("a.pem"));
    assert_eq!(state(&folder), before);

    for (suffix, name, directory) in [
        ("new", "other.tmp", false),
        ("new", "b.key.tmp", true),
        ("ready", "b.key.tmp", false),
        ("old", "b.key.tmp", false),
    ] {
        let folder = folder_with(&format!("{suffix}-{name}-{directory}"), base.path());
        let stage = folder.join(format!(".set.{suffix}"));
        fs::create_dir(&stage).expect("create staging directory");
        let temp = stage.join(name);
        if directory {
            fs::create_dir(&temp).expect("create directory at a temporary file name");
        } else {
            fs::write(&temp, "unrelated temporary file").expect("write unrelated content");
        }
        let before = state(&folder);
        let error = refuse_before_build(&folder, SET);
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(state(&folder), before);
    }
}
