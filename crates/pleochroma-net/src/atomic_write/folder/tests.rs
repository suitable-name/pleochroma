use std::{
    cell::RefCell,
    fs::{self, File},
    io,
    path::Path,
    time::{Duration, SystemTime},
};

use super::{StagedFolder, is_abandoned, remove_each, sweep};
use crate::{
    atomic_write::{StagedFile, is_stage_name, refuse_hard_links_in},
    test_dir::TempDir,
};

#[test]
fn only_our_own_old_stages_are_swept() -> io::Result<()> {
    const OLD: &str = ".pleochroma-stage-1-1-1.part";
    let dir = TempDir::new("sweep-age");
    let base = SystemTime::now();
    let old = dir.path().join(OLD);
    let old_folder = dir.path().join(".pleochroma-stage-1-1-2.part");
    let recent = dir.path().join(".pleochroma-stage-1-1-3.part");
    let recent_folder = dir.path().join(".pleochroma-stage-1-1-4.part");
    let notes = dir.path().join(".pleochroma-stage-notes.txt");
    let design = dir.path().join("design.psdd");
    let own = StagedFile::beside(&design)?;

    File::create(&old)?.set_modified(base)?;
    fs::create_dir(&old_folder)?;
    File::create(old_folder.join("a.txt"))?.set_modified(base)?;
    File::create(&recent)?.set_modified(base + hours(2))?;
    fs::create_dir(&recent_folder)?;
    File::create(recent_folder.join("a.txt"))?.set_modified(base + hours(2))?;
    fs::write(&notes, b"notes")?;
    fs::write(&design, b"design")?;
    #[cfg(unix)]
    let symlink = {
        let path = dir.path().join(".pleochroma-stage-1-1-5.part");
        std::os::unix::fs::symlink(&design, &path)?;
        path
    };

    assert_eq!(sweep(dir.path(), own.path(), base + hours(25))?, 2);
    assert!(!old.exists());
    assert!(!old_folder.exists());
    for path in [
        recent.as_path(),
        recent_folder.as_path(),
        notes.as_path(),
        design.as_path(),
        own.path(),
    ] {
        assert!(path.exists(), "preserve {}", path.display());
    }
    #[cfg(unix)]
    assert!(fs::symlink_metadata(&symlink)?.is_symlink());

    File::create(&old)?.set_modified(base)?;
    let base = fs::metadata(&old)?.modified()?;
    for (now, abandoned) in [
        (base + hours(24), false),
        (base + hours(24) + Duration::from_secs(1), true),
        (base - hours(1), false),
    ] {
        assert_eq!(is_abandoned(now, base), abandoned);
    }
    assert!(sweep(&dir.path().join("missing"), own.path(), base).is_err());
    Ok(())
}

#[test]
fn both_stage_kinds_can_sweep_using_their_own_timestamp() -> io::Result<()> {
    let dir = TempDir::new("sweep-stage-clock");
    let old = dir.path().join(".pleochroma-stage-1-2-3.part");
    let recent = dir.path().join(".pleochroma-stage-1-2-4.part");
    let target = dir.path().join("target");
    let ago = SystemTime::now() - hours(25);
    for is_folder in [false, true] {
        File::create(&old)?.set_modified(ago)?;
        File::create(&recent)?;
        let removed = if is_folder {
            let stage = StagedFolder::in_folder(dir.path())?;
            stage.remove_abandoned_siblings()?
        } else {
            let stage = StagedFile::beside(&target)?;
            stage.remove_abandoned_siblings()?
        };
        assert_eq!(removed, 1);
        assert!(recent.exists());
        assert!(!old.exists());
    }
    Ok(())
}

#[test]
fn a_staged_folder_appears_whole_and_never_replaces_one() -> io::Result<()> {
    let dir = TempDir::new("staged-folder");
    let links = refuse_hard_links_in(dir.path());
    let target = dir.path().join("target");
    let stage = StagedFolder::in_folder(dir.path())?;
    let sub = stage.path().join("sub");
    fs::create_dir(&sub)?;
    fs::write(sub.join("a.txt"), b"a")?;
    stage.publish_new(&target)?;
    assert_eq!(fs::read(target.join("sub/a.txt"))?, b"a");

    for name in ["empty", "occupied"] {
        let target = dir.path().join(name);
        let free = dir.path().join(format!("{name}-retry"));
        fs::create_dir(&target)?;
        if name == "occupied" {
            fs::write(target.join("theirs.txt"), b"theirs")?;
        }
        let stage = StagedFolder::in_folder(dir.path())?;
        fs::write(stage.path().join("ours.txt"), b"ours")?;
        let (error, stage) = stage
            .publish_new(&target)
            .expect_err("the directory already exists")
            .into_parts();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(stage.path().join("ours.txt"))?, b"ours");
        stage.publish_new(&free)?;
        assert_eq!(fs::read(free.join("ours.txt"))?, b"ours");
        if name == "occupied" {
            assert_eq!(fs::read(target.join("theirs.txt"))?, b"theirs");
        } else {
            assert_eq!(fs::read_dir(&target)?.count(), 0);
        }
    }

    let stage = StagedFolder::in_folder(dir.path())?;
    fs::write(stage.path().join("dropped"), b"dropped")?;
    drop(stage);
    for entry in fs::read_dir(dir.path())? {
        assert!(!is_stage_name(&entry?.file_name().to_string_lossy()));
    }
    assert_eq!(links.refused(), 0);
    Ok(())
}

#[test]
fn a_folder_reaches_its_name_where_the_system_refuses_to_rename_over_one() -> io::Result<()> {
    let dir = TempDir::new("folder-rename-fallback");
    let target = dir.path().join("target");

    let stage = StagedFolder::in_folder(dir.path())?;
    fs::write(stage.path().join("file"), b"ours")?;
    let mut calls = 0;
    stage.publish_new_with(&target, |from, to| {
        calls += 1;
        if calls == 1 {
            Err(io::ErrorKind::PermissionDenied.into())
        } else {
            fs::rename(from, to)
        }
    })?;
    assert_eq!(calls, 2);
    assert_eq!(fs::read(target.join("file"))?, b"ours");
    fs::remove_dir_all(&target)?;

    let stage = StagedFolder::in_folder(dir.path())?;
    fs::write(stage.path().join("file"), b"retry")?;
    let mut calls = 0;
    let (error, stage) = stage
        .publish_new_with(&target, |_, _| {
            calls += 1;
            Err(io::ErrorKind::PermissionDenied.into())
        })
        .expect_err("both rename attempts fail")
        .into_parts();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(calls, 2);
    assert!(!target.exists());
    assert_eq!(fs::read(stage.path().join("file"))?, b"retry");

    let mut calls = 0;
    let (error, stage) = stage
        .publish_new_with(&target, |_, to| {
            calls += 1;
            fs::write(to.join("theirs.txt"), b"theirs")?;
            Err(io::ErrorKind::DirectoryNotEmpty.into())
        })
        .expect_err("an occupied reservation cannot be removed")
        .into_parts();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(calls, 1);
    assert_eq!(fs::read(target.join("theirs.txt"))?, b"theirs");
    assert_eq!(fs::read(stage.path().join("file"))?, b"retry");

    let attempted = RefCell::new(Vec::new());
    let paths = ["a", "b", "c"].map(|name| dir.path().join(name));
    let removed = remove_each(&paths, |path: &Path| {
        attempted.borrow_mut().push(path.to_path_buf());
        if path.ends_with("b") {
            Err(io::ErrorKind::PermissionDenied.into())
        } else {
            Ok(())
        }
    });
    assert_eq!(removed, 2);
    assert_eq!(attempted.into_inner(), paths);
    Ok(())
}

const fn hours(count: u64) -> Duration {
    Duration::from_secs(count * 60 * 60)
}
