//! Tests of the coverage copy and its two locks, on throw-away folders.

use super::{Files, PREPARE_LOCK, ScanRoot, USE_LOCK, content_hash, files_of, publish};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

fn two_files() -> Files {
    let mut files = Files::new();
    files.insert(PathBuf::from("a.slint"), b"export component A {}".to_vec());
    files.insert(
        PathBuf::from("sub/b.slint"),
        b"export component B {}".to_vec(),
    );
    files
}

fn one_file() -> Files {
    let mut files = two_files();
    files.remove(Path::new("sub/b.slint"));
    files
}

fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::write(path, bytes)
}

fn published(files: &Files, parent: &Path) -> ScanRoot {
    publish(files, parent, &write).expect("the copy is published")
}

/// The names of everything directly in `parent`, sorted.
fn names_in(parent: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(parent)
        .expect("the parent is listed")
        .map(|entry| {
            let entry = entry.expect("an entry is read");
            entry.file_name().to_string_lossy().into_owned()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn a_folder_in_use_is_not_removed() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let first = published(&two_files(), dir.path());
    let mut more = two_files();
    more.insert(PathBuf::from("c.slint"), b"export component C {}".to_vec());
    let second = published(&more, dir.path());

    let first_path = first.path().to_path_buf();
    assert!(first_path.join("a.slint").is_file());
    assert!(first_path.join("sub/b.slint").is_file());
    assert!(first_path.join(USE_LOCK).is_file());

    drop(first);
    let third = published(&one_file(), dir.path());
    assert!(!first_path.exists());
    for file in ["a.slint", "sub/b.slint", "c.slint"] {
        assert!(second.path().join(file).is_file(), "{file}");
    }
    assert!(third.path().join("a.slint").is_file());
    assert_ne!(second.path(), first_path);
    assert_ne!(third.path(), first_path);
    assert_ne!(third.path(), second.path());
}

/// `publish` gives the whole folder `name` and leaves no other folder of its name behind.
fn assert_whole(parent: &Path, name: &str) -> ScanRoot {
    let root = published(&two_files(), parent);
    assert_eq!(root.path(), parent.join(name));
    assert!(root.path().join("a.slint").is_file());
    assert!(root.path().join("sub/b.slint").is_file());
    assert!(!parent.join(format!("{name}.gone")).exists());
    assert!(!parent.join(format!("{name}.tmp")).exists());
    root
}

/// The folder `name` under `parent` with only `a.slint` in it.
fn partial_folder(parent: &Path, name: &str) {
    let folder = parent.join(name);
    fs::create_dir_all(&folder).expect("the folder is made");
    fs::write(folder.join("a.slint"), b"export component A {}").expect("the file is written");
}

#[test]
fn a_half_deleted_folder_is_never_reused() {
    let name = format!("coverage-ui-{:016x}", content_hash(&two_files()));

    let leftovers = tempfile::tempdir().expect("a temporary folder");
    partial_folder(leftovers.path(), &format!("{name}.gone"));
    partial_folder(leftovers.path(), &format!("{name}.tmp"));
    assert_whole(leftovers.path(), &name);

    let unlocked = tempfile::tempdir().expect("a temporary folder");
    partial_folder(unlocked.path(), &name);
    assert_whole(unlocked.path(), &name);

    let renamed = tempfile::tempdir().expect("a temporary folder");
    drop(published(&two_files(), renamed.path()));
    fs::rename(
        renamed.path().join(&name),
        renamed.path().join(format!("{name}.gone")),
    )
    .expect("the folder is renamed");
    assert_whole(renamed.path(), &name);

    let whole = tempfile::tempdir().expect("a temporary folder");
    drop(published(&two_files(), whole.path()));
    let mark = whole.path().join(&name).join("mark");
    fs::write(&mark, b"x").expect("the mark is written");
    drop(assert_whole(whole.path(), &name));
    assert!(mark.is_file(), "a whole folder is reused");
}

#[test]
fn coverage_copy_is_atomic() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let failing = |path: &Path, bytes: &[u8]| {
        if path.ends_with("b.slint") {
            Err(io::Error::other("injected write failure"))
        } else {
            fs::write(path, bytes)
        }
    };
    let failed = publish(&two_files(), dir.path(), &failing);
    assert!(
        failed
            .as_ref()
            .is_err_and(|e| e.contains("b.slint") && e.contains("injected write failure")),
        "{failed:?}"
    );
    assert_eq!(names_in(dir.path()), [PREPARE_LOCK]);

    let first = published(&two_files(), dir.path());
    let second = published(&two_files(), dir.path());
    assert_eq!(first.path(), second.path());
    let reduced = published(&one_file(), dir.path());
    assert_ne!(reduced.path(), first.path());
    assert!(!reduced.path().join("sub/b.slint").exists());
}

#[test]
fn coverage_copy_survives_a_worker_race() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let parent = dir.path();
    let files = two_files();
    let roots: Vec<ScanRoot> = std::thread::scope(|scope| {
        // All six are spawned before the first join, so that they race.
        let workers: [_; 6] =
            std::array::from_fn(|_| scope.spawn(|| published(&files, parent)));
        workers
            .into_iter()
            .map(|worker| worker.join().expect("a worker does not panic"))
            .collect()
    });
    assert!(roots.windows(2).all(|pair| pair[0].path() == pair[1].path()));
    let name = format!("coverage-ui-{:016x}", content_hash(&files));
    assert_eq!(names_in(parent), [name, PREPARE_LOCK.to_owned()]);
}

#[test]
fn only_unused_coverage_folders_are_removed() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let old = dir.path().join("coverage-ui-0000000000000001");
    let staging = dir.path().join("coverage-ui-0000000000000002.tmp-4711-7");
    let foreign = dir.path().join("unrelated");
    let notes = dir.path().join("notes.tmp");
    for folder in [&old, &staging, &foreign, &notes] {
        fs::create_dir_all(folder).expect("the folder is made");
    }
    let report = dir.path().join("report.md");
    fs::write(&report, b"# report").expect("the report is written");

    drop(published(&two_files(), dir.path()));
    assert!(!old.exists());
    assert!(!staging.exists());
    assert!(foreign.is_dir());
    assert!(notes.is_dir());
    assert!(report.is_file());

    let into_a_file = publish(&two_files(), &report, &write);
    assert!(
        into_a_file.as_ref().is_err_and(|e| e.contains("report.md")),
        "{into_a_file:?}"
    );
}

#[test]
fn the_kits_file_wins_where_both_hold_one_path() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let ui = dir.path().join("ui");
    let kit = dir.path().join("kit");
    fs::create_dir_all(&ui).expect("the app's folder is made");
    fs::create_dir_all(kit.join("sub")).expect("the kit's folder is made");
    for (path, text) in [
        (ui.join("theme.slint"), "stub"),
        (ui.join("app.slint"), "app"),
        (ui.join("notes.md"), "notes"),
        (kit.join("theme.slint"), "real"),
        (kit.join("sub/x.slint"), "x"),
    ] {
        fs::write(path, text).expect("the file is written");
    }

    let expected: Files = [("app.slint", "app"), ("sub/x.slint", "x"), ("theme.slint", "real")]
        .into_iter()
        .map(|(path, text)| (PathBuf::from(path), text.as_bytes().to_vec()))
        .collect();
    assert_eq!(files_of(&ui, &kit), Ok(expected));

    let missing = dir.path().join("missing");
    let unread = files_of(&ui, &missing);
    assert!(
        unread.as_ref().is_err_and(|e| e.contains("missing")),
        "{unread:?}"
    );
}
