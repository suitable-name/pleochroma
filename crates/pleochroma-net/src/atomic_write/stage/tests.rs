use std::{
    fs,
    io,
    path::Path,
};

use super::{FileVersion, Published, StagedFile, existing_ancestor, folder_synced};
use crate::test_dir::TempDir;

// Fails when the search stops at a missing level, or takes an empty path for nothing.
#[test]
fn the_nearest_existing_folder_is_found() -> io::Result<()> {
    let dir = TempDir::new("existing-ancestor");
    assert_eq!(existing_ancestor(dir.path())?, dir.path());
    assert_eq!(existing_ancestor(&dir.path().join("a/b/c"))?, dir.path());
    assert_eq!(existing_ancestor(Path::new(""))?, Path::new("."));
    let file = dir.path().join("file");
    fs::write(&file, b"x")?;
    let below = existing_ancestor(&file.join("x"));
    #[cfg(unix)]
    assert!(below.is_err(), "{below:?}");
    #[cfg(not(unix))]
    assert_eq!(below?, file);
    Ok(())
}

#[test]
fn a_withdrawn_file_is_only_ever_our_own() -> io::Result<()> {
    for case in 0..5 {
        let dir = TempDir::new("withdraw");
        let target = dir.path().join("published");
        let published = put(&target, b"one")?;
        match case {
            0 => {
                assert!(published.withdraw()?);
                assert!(!target.exists());
            }
            1 => {
                fs::remove_file(&target)?;
                assert!(published.withdraw()?);
            }
            2 => {
                let other = dir.path().join("other");
                fs::write(&other, b"other file")?;
                fs::rename(&other, &target)?;
                assert!(!published.withdraw()?);
                assert_eq!(fs::read(&target)?, b"other file");
            }
            3 => {
                fs::remove_file(&target)?;
                fs::create_dir(&target)?;
                assert!(published.withdraw().is_err());
                assert!(target.is_dir());
            }
            _ => {
                let unknown = Published {
                    version: None,
                    ..published
                };
                assert!(!unknown.withdraw()?);
                assert_eq!(fs::read(&target)?, b"one");
            }
        }
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let dir = TempDir::new("withdraw-after-chmod");
        let target = dir.path().join("published");
        let published = put(&target, b"one")?;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600))?;
        let current = FileVersion::read(&target)?.expect("present file");
        assert!(
            current.same_file(published.version().expect("published version")),
            "changing permissions does not change file ownership"
        );
        assert!(published.withdraw()?);
        assert!(!target.exists());
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_replaced_file_keeps_its_access_rights_and_a_new_one_gets_the_ordinary_ones() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new("stage-mode");
    let links = super::super::refuse_hard_links_in(dir.path());
    let target = dir.path().join("target");
    fs::write(&target, b"old")?;
    fs::set_permissions(&target, fs::Permissions::from_mode(0o640))?;
    let mut stage = StagedFile::beside(&target)?;
    stage.write_all(b"replacement")?;
    assert_eq!(fs::metadata(stage.path())?.permissions().mode() & 0o077, 0);
    stage.replace(&target)?;
    assert_eq!(fs::metadata(&target)?.permissions().mode() & 0o777, 0o640);
    assert_eq!(links.refused(), 0);

    let new = dir.path().join("new");
    put(&new, b"new file")?;
    let ordinary = fs::File::create(dir.path().join("ordinary"))?;
    assert_eq!(
        fs::metadata(&new)?.permissions().mode() & 0o777,
        ordinary.metadata()?.permissions().mode() & 0o777
    );
    assert_eq!(links.refused(), 1);

    fs::set_permissions(&target, fs::Permissions::from_mode(0o644))?;
    let mut stage = StagedFile::private_beside(&target)?;
    stage.write_all(b"restricted")?;
    stage.replace(&target)?;
    assert_eq!(fs::metadata(&target)?.permissions().mode() & 0o777, 0o600);
    assert_eq!(links.refused(), 1);
    Ok(())
}

#[test]
fn an_unsynced_file_is_published_and_says_so() -> io::Result<()> {
    let dir = TempDir::new("unsynced");
    let target = dir.path().join("frame");
    let links = super::super::refuse_hard_links_in(dir.path());
    #[cfg(unix)]
    let _ = super::super::sync_probe::take();

    let mut stage = StagedFile::beside(&target)?.unsynced();
    stage.write_all(b"first frame")?;
    assert!(!stage.publish_new(&target)?.is_durable());
    assert_eq!(fs::read(&target)?, b"first frame");
    assert_eq!(links.refused(), 1);

    let mut stage = StagedFile::beside(&target)?.unsynced();
    stage.write_all(b"replacement")?;
    assert!(!stage.replace(&target)?.is_durable());
    assert_eq!(fs::read(&target)?, b"replacement");
    assert_eq!(links.refused(), 1);

    let target = dir.path().join("finished");
    assert!(put(&target, b"sync this file")?.is_durable());
    assert_eq!(fs::read(&target)?, b"sync this file");
    assert_eq!(links.refused(), 2);
    #[cfg(unix)]
    assert_eq!(super::super::sync_probe::take(), [dir.path().to_path_buf()]);
    Ok(())
}

#[test]
fn a_stage_is_written_closed_and_cleaned_up_in_every_order() -> io::Result<()> {
    let dir = TempDir::new("stage-lifecycle");
    let target = dir.path().join("target");

    let mut stage = StagedFile::beside(&target)?;
    stage.finish()?;
    stage.finish()?;
    let error = stage.file().expect_err("the stage is closed");
    assert_eq!(error.to_string(), "the staged file is closed already");
    assert_eq!(
        stage.write_all(b"late").expect_err("closed stage").to_string(),
        error.to_string()
    );
    drop(stage);
    assert_eq!(fs::read_dir(dir.path())?.count(), 0);

    let mut stage = StagedFile::beside(&target)?;
    stage.release();
    stage.release();
    assert_eq!(
        stage.file().expect_err("released stage").to_string(),
        "the staged file is closed already"
    );
    fs::write(stage.path(), b"by ffmpeg")?;
    stage.finish()?;
    stage.publish_new(&target)?;
    assert_eq!(fs::read(&target)?, b"by ffmpeg");
    fs::remove_file(&target)?;

    let mut stage = StagedFile::beside(&target)?;
    stage.release();
    fs::remove_file(stage.path())?;
    assert_eq!(
        stage.publish_new(&target).expect_err("missing stage").kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(fs::read_dir(dir.path())?.count(), 0);
    drop(StagedFile::beside(&target)?);
    assert_eq!(fs::read_dir(dir.path())?.count(), 0);
    let mut stage = StagedFile::beside(&target)?;
    stage.release();
    fs::remove_file(stage.path())?;
    drop(stage);
    assert_eq!(fs::read_dir(dir.path())?.count(), 0);

    let mut stage = StagedFile::beside(&target)?;
    stage.write_all(b"kept")?;
    let kept = stage.keep();
    assert_eq!(fs::read(&kept)?, b"kept");
    fs::remove_file(kept)?;

    fs::create_dir(&target)?;
    fs::write(target.join("child"), b"keep me")?;
    let mut stage = StagedFile::beside(&target)?;
    stage.write_all(b"retry me")?;
    let failure = stage.replace(&target).expect_err("a directory is in the way");
    let (error, stage) = failure.into_parts();
    assert_eq!(fs::read(stage.path())?, b"retry me");
    assert_eq!(fs::read(target.join("child"))?, b"keep me");

    let failure = stage.replace(&target).expect_err("the directory is still there");
    let path = failure.stage.path().to_path_buf();
    assert_eq!(io::Error::from(failure).kind(), error.kind());
    assert!(!path.exists());
    assert_eq!(fs::read(target.join("child"))?, b"keep me");

    assert_eq!(
        StagedFile::beside(&dir.path().join("absent").join("target"))
            .expect_err("missing parent")
            .kind(),
        io::ErrorKind::NotFound
    );
    Ok(())
}

#[test]
fn a_folder_that_cannot_be_synced_is_told_and_is_no_failure() -> io::Result<()> {
    let dir = TempDir::new("sync-failure");
    assert!(folder_synced(dir.path()));
    let missing = dir.path().join("missing");
    assert_eq!(folder_synced(&missing), cfg!(not(unix)));
    assert_eq!(FileVersion::read(&missing)?, None);
    assert!(FileVersion::read(dir.path()).is_err());
    assert_eq!(
        Published::observe(missing).expect_err("no file").kind(),
        io::ErrorKind::NotFound
    );
    assert!(Published::observe(dir.path().to_path_buf()).is_err());

    let file = dir.path().join("file");
    fs::write(&file, b"observed bytes")?;
    let observed = Published::observe(file.clone())?;
    assert_eq!(observed.path(), file);
    assert_eq!(observed.version(), FileVersion::read(&file)?.as_ref());
    assert!(!observed.is_durable());
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_successful_publish_stays_successful_if_the_parent_sync_fails() -> io::Result<()> {
    let dir = TempDir::new("lost-parent");
    let parent = dir.path().join("parent");
    let moved = dir.path().join("moved");
    fs::create_dir(&parent)?;
    let target = parent.join("file");
    let mut stage = StagedFile::beside(&target)?;
    stage.write_all(b"complete")?;
    let published = stage.publish_with(&target, |from, to| {
        fs::rename(from, to)?;
        fs::rename(&parent, &moved)
    }, None)?;
    assert!(!published.is_durable());
    assert!(published.version().is_none());
    assert_eq!(fs::read(moved.join("file"))?, b"complete");
    Ok(())
}

#[test]
fn replacing_a_publication_before_observation_does_not_transfer_ownership() -> io::Result<()> {
    let dir = TempDir::new("changed-after-publish");
    let target = dir.path().join("file");
    let other = dir.path().join("other");
    fs::write(&other, b"somebody else's file")?;
    let mut stage = StagedFile::beside(&target)?;
    stage.write_all(b"ours")?;
    let published = stage.publish_with(&target, |from, to| {
        fs::rename(from, to)?;
        fs::rename(&other, to)
    }, None)?;
    assert!(published.version().is_none());
    assert!(!published.withdraw()?);
    assert_eq!(fs::read(&target)?, b"somebody else's file");
    Ok(())
}

#[cfg(unix)]
#[test]
fn replacing_a_released_stage_with_a_symlink_cannot_change_foreign_permissions() -> io::Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let dir = TempDir::new("stage-symlink");
    let target = dir.path().join("target");
    let foreign = dir.path().join("foreign");
    fs::write(&target, b"old")?;
    fs::set_permissions(&target, fs::Permissions::from_mode(0o640))?;
    fs::write(&foreign, b"leave alone")?;
    fs::set_permissions(&foreign, fs::Permissions::from_mode(0o644))?;

    for synced in [true, false] {
        let stage = StagedFile::beside(&target)?;
        let mut stage = if synced { stage } else { stage.unsynced() };
        stage.release();
        fs::remove_file(stage.path())?;
        let staged_path = stage.path().to_path_buf();
        symlink(&foreign, &staged_path)?;
        let error = stage.replace(&target).expect_err("the stage is a symlink");
        assert_eq!(error.to_string(), "the stage is not a regular file");
        drop(error);
        assert_eq!(fs::read_link(&staged_path)?, foreign);
        assert_eq!(fs::read(&target)?, b"old");
        assert_eq!(fs::read(&foreign)?, b"leave alone");
        assert_eq!(fs::metadata(&foreign)?.permissions().mode() & 0o777, 0o644);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_link_to_a_foreign_file_at_the_stage_path_is_left_alone() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new("stage-hard-link");
    let target = dir.path().join("target");
    let foreign = dir.path().join("foreign");
    fs::write(&target, b"old")?;
    fs::set_permissions(&target, fs::Permissions::from_mode(0o640))?;
    fs::write(&foreign, b"foreign")?;
    fs::set_permissions(&foreign, fs::Permissions::from_mode(0o644))?;
    let mut stage = StagedFile::beside(&target)?;
    stage.release();
    let path = stage.path().to_path_buf();
    fs::remove_file(&path)?;
    fs::hard_link(&foreign, &path)?;
    let error = stage.replace(&target).expect_err("the stage has another hard link");
    assert_eq!(error.to_string(), "the staged file has another hard link");
    let (_, stage) = error.into_parts();
    fs::remove_file(&foreign)?;
    let retry = stage.replace(&target).expect_err("the stage is no longer owned");
    assert_eq!(retry.to_string(), "the staged file is no longer owned");
    drop(retry);
    assert_eq!(fs::read(&path)?, b"foreign");
    assert_eq!(fs::read(&target)?, b"old");
    assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o644);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_foreign_entry_replacing_an_open_stage_is_left_alone() -> io::Result<()> {
    let dir = TempDir::new("stage-replaced");
    let target = dir.path().join("target");
    let aside = dir.path().join("aside");
    let stage = StagedFile::beside(&target)?;
    let path = stage.path().to_path_buf();
    fs::rename(&path, &aside)?;
    fs::write(&path, b"foreign")?;
    let error = stage.replace(&target).expect_err("the stage changed");
    assert_eq!(error.to_string(), "the staged file changed before it could be finished");
    drop(error);
    assert_eq!(fs::read(&path)?, b"foreign");
    assert!(!target.exists());
    Ok(())
}

#[test]
fn a_directory_substituted_for_a_released_stage_cannot_be_published_as_a_file() -> io::Result<()> {
    let dir = TempDir::new("stage-directory");
    let target = dir.path().join("target");
    let mut stage = StagedFile::beside(&target)?.unsynced();
    stage.release();
    let path = stage.path().to_path_buf();
    fs::remove_file(&path)?;
    fs::create_dir(&path)?;
    fs::write(path.join("child"), b"keep")?;

    let error = stage.publish_new(&target).expect_err("the stage is a directory");
    assert_eq!(error.to_string(), "the stage is not a regular file");
    drop(error);
    assert!(!target.exists());
    assert_eq!(fs::read(path.join("child"))?, b"keep");
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_private_stage_stays_restricted_if_an_external_writer_recreates_it() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new("private-released");
    let target = dir.path().join("target");
    fs::write(&target, b"old")?;
    fs::set_permissions(&target, fs::Permissions::from_mode(0o644))?;
    let mut stage = StagedFile::private_beside(&target)?;
    stage.release();
    fs::remove_file(stage.path())?;
    fs::write(stage.path(), b"private")?;
    fs::set_permissions(stage.path(), fs::Permissions::from_mode(0o644))?;
    stage.finish()?;
    assert_eq!(fs::metadata(stage.path())?.permissions().mode() & 0o777, 0o600);
    stage.replace(&target)?;
    assert_eq!(fs::read(&target)?, b"private");
    assert_eq!(fs::metadata(&target)?.permissions().mode() & 0o777, 0o600);
    Ok(())
}

#[test]
fn an_occupied_stage_name_takes_the_next_one() -> io::Result<()> {
    use std::{cell::Cell, fs::OpenOptions};

    use super::{first_free, is_stage_name};
    use crate::atomic_write::StagedFolder;

    let dir = TempDir::new("occupied-stage");
    fs::write(dir.path().join("a"), b"keep")?;
    let mut names = ["a", "b"].into_iter();
    let (path, _) = first_free(
        dir.path(),
        &mut || names.next().expect("only two candidates").to_owned(),
        |path| OpenOptions::new().write(true).create_new(true).open(path),
    )?;
    assert_eq!(path, dir.path().join("b"));
    assert_eq!(fs::read(dir.path().join("a"))?, b"keep");

    let calls = Cell::new(0);
    let error = first_free::<()>(dir.path(), &mut || "c".to_owned(), |_| {
        calls.set(calls.get() + 1);
        Err(io::ErrorKind::PermissionDenied.into())
    })
    .expect_err("any error other than AlreadyExists stops the search");
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(calls.get(), 1);

    for (name, valid) in [
        (".pleochroma-stage-12-345-6.part", true),
        (".pleochroma-stage-12-345.part", false),
        (".pleochroma-stage-12-x-6.part", false),
        (".pleochroma-stage-1-2-3-4.part", false),
        (".pleochroma-stage--2-3.part", false),
        (".pleochroma-stage-1-2-3.tmp", false),
        ("a.pleochroma-stage-1-2-3.part", false),
        ("", false),
    ] {
        assert_eq!(is_stage_name(name), valid, "{name}");
    }

    let target = dir.path().join("a".repeat(250));
    let stage = StagedFile::beside(&target)?;
    let folder = StagedFolder::in_folder(dir.path())?;
    for path in [stage.path(), folder.path()] {
        let name = path.file_name().and_then(|name| name.to_str()).expect("stage name");
        assert!(is_stage_name(name));
        assert!(name.len() <= 80);
    }
    Ok(())
}

fn put(path: &Path, bytes: &[u8]) -> io::Result<Published> {
    let mut stage = StagedFile::beside(path)?;
    stage.write_all(bytes)?;
    Ok(stage.publish_new(path)?)
}
