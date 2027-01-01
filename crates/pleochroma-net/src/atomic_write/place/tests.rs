use std::{
    fs::{self, File},
    io,
    path::Path,
};

use super::{
    discard, is_empty_file, link_or_copy_new, refuse_hard_links_in, reserve_and_rename, take_back,
};
use crate::{
    atomic_write::{FileVersion, StagedFile},
    test_dir::TempDir,
};

#[test]
fn a_reserved_name_is_given_back_only_while_it_is_empty() -> io::Result<()> {
    let dir = TempDir::new("reserve-name");
    let staged = dir.path().join("stage");
    let target = dir.path().join("target");
    fs::write(&staged, b"ours")?;

    for change in [overwrite_reservation, replace_reservation_with_directory] {
        let mut changed = Ok(());
        let publish = reserve_and_rename(&staged, &target, || changed = change(&target));
        changed?;
        assert_eq!(publish.expect_err("the reservation changed").kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&staged)?, b"ours");
        if target.is_dir() {
            fs::remove_dir(&target)?;
        } else {
            assert_eq!(fs::read(&target)?, b"theirs");
            fs::remove_file(&target)?;
        }
    }

    let missing = dir.path().join("missing");
    assert_eq!(
        reserve_and_rename(&missing, &target, || {})
            .expect_err("the stage is missing")
            .kind(),
        io::ErrorKind::NotFound
    );
    assert!(!target.exists());

    fs::write(&target, b"unchanged")?;
    assert_eq!(
        reserve_and_rename(&staged, &target, || panic!("the name is occupied"))
            .expect_err("the destination already exists")
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&target)?, b"unchanged");
    assert!(reserve_and_rename(&staged, &target.join("child"), || {}).is_err());
    assert_eq!(fs::read(&target)?, b"unchanged");

    let empty = dir.path().join("empty");
    let reservation = File::create(&empty)?.metadata()?;
    assert!(is_empty_file(&empty, &reservation));
    assert!(!is_empty_file(&target, &reservation));
    assert!(!is_empty_file(&missing, &reservation));
    assert!(!is_empty_file(dir.path(), &reservation));
    #[cfg(unix)]
    {
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&empty, &link)?;
        assert!(!is_empty_file(&link, &reservation));
    }
    take_back(&target, &reservation);
    assert_eq!(fs::read(&target)?, b"unchanged");
    take_back(&empty, &reservation);
    assert!(!empty.exists());
    discard(dir.path());
    assert!(dir.path().is_dir());
    Ok(())
}

#[test]
fn an_empty_file_contesting_the_reservation_is_left_alone() -> io::Result<()> {
    let dir = TempDir::new("empty-contender");
    let target = dir.path().join("target");
    let staged = dir.path().join("stage");
    let aside = dir.path().join("aside");
    fs::write(&staged, b"ours")?;
    let mut changed = Ok(());
    let publish = reserve_and_rename(&staged, &target, || {
        changed = (|| {
            fs::rename(&target, &aside)?;
            let yesterday = std::time::SystemTime::now() - std::time::Duration::from_hours(24);
            File::create(&target)?.set_modified(yesterday)?;
            Ok::<_, io::Error>(())
        })();
    });
    changed?;
    assert_eq!(
        publish.expect_err("another empty file owns the name").kind(),
        io::ErrorKind::AlreadyExists
    );
    take_back(&target, &fs::metadata(&aside)?);
    assert_eq!(fs::read(&target)?, b"");
    assert_eq!(fs::read(&staged)?, b"ours");
    Ok(())
}

#[test]
fn a_new_file_is_published_where_hard_links_are_refused() -> io::Result<()> {
    for refuse in [false, true] {
        let dir = TempDir::new("new-file");
        let target = dir.path().join("a.asc");
        let links = refuse.then(|| refuse_hard_links_in(dir.path()));
        let mut stage = StagedFile::beside(&target)?;
        stage.write_all(b"complete")?;
        let published = stage.publish_new(&target)?;
        assert_eq!(fs::read(&target)?, b"complete");
        assert_eq!(names(dir.path())?, ["a.asc"]);
        assert_eq!(published.path(), target);
        assert!(published.is_durable());
        assert_eq!(published.version(), FileVersion::read(&target)?.as_ref());
        if let Some(links) = links {
            assert_eq!(links.refused(), 1);
            let unrelated = TempDir::new("unrelated");
            let other_links = refuse_hard_links_in(unrelated.path());
            let sub = dir.path().join("sub");
            fs::create_dir(&sub)?;
            put(&sub.join("b.asc"), b"descendant")?;
            put(&fs::canonicalize(dir.path())?.join("c.asc"), b"canonical")?;
            assert_eq!(links.refused(), 3);
            assert_eq!(other_links.refused(), 0);
            drop(links);
            put(&dir.path().join("d.asc"), b"released")?;
            let next_guard = refuse_hard_links_in(dir.path());
            assert_eq!(next_guard.refused(), 0);
            put(&dir.path().join("e.asc"), b"new guard")?;
            assert_eq!(next_guard.refused(), 1);
        }
    }
    Ok(())
}

#[test]
fn a_late_file_is_never_replaced_on_either_route() -> io::Result<()> {
    for refuse in [false, true] {
        let dir = TempDir::new("late-file");
        let target = dir.path().join("a.asc");
        let links = refuse.then(|| refuse_hard_links_in(dir.path()));
        let mut stage = StagedFile::beside(&target)?;
        stage.write_all(b"ours")?;
        fs::write(&target, b"theirs")?;
        let refused = stage.publish_new(&target).expect_err("the name is occupied");
        let (error, stage) = refused.into_parts();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&target)?, b"theirs");
        assert_eq!(fs::read(stage.path())?, b"ours");
        let free = dir.path().join("b.asc");
        stage.publish_new(&free)?;
        assert_eq!(names(dir.path())?, ["a.asc", "b.asc"]);
        assert_eq!(fs::read(&free)?, b"ours");
        if let Some(links) = links {
            assert_eq!(links.refused(), 2);
        }
    }
    Ok(())
}

#[test]
fn a_repeated_frame_keeps_its_source_on_every_drive() -> io::Result<()> {
    for refuse in [false, true] {
        let dir = TempDir::new("repeated-frame");
        let source = dir.path().join("source");
        let target = dir.path().join("target");
        let links = refuse.then(|| refuse_hard_links_in(dir.path()));
        fs::write(&source, b"frame")?;
        link_or_copy_new(&source, &target)?;
        assert_eq!(fs::read(&source)?, b"frame");
        assert_eq!(fs::read(&target)?, b"frame");
        assert_eq!(names(dir.path())?, ["source", "target"]);
        assert_eq!(
            link_or_copy_new(&source, &target).expect_err("the target exists").kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&target)?, b"frame");
        assert_eq!(
            link_or_copy_new(&dir.path().join("missing"), &dir.path().join("new"))
                .expect_err("the source is missing")
                .kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(names(dir.path())?, ["source", "target"]);
        if let Some(links) = links {
            assert!(links.refused() > 0);
        }
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn an_unlinked_reservation_is_not_confused_with_the_next_empty_file() -> io::Result<()> {
    let dir = TempDir::new("replaced-empty-reservation");
    let staged = dir.path().join("stage");
    let target = dir.path().join("target");
    fs::write(&staged, b"ours")?;
    let mut changed = Ok(());
    let publish = reserve_and_rename(&staged, &target, || {
        changed = fs::remove_file(&target).and_then(|()| File::create(&target).map(drop));
    });
    changed?;
    assert_eq!(
        publish.expect_err("the new empty file owns the name").kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&target)?, b"");
    assert_eq!(fs::read(&staged)?, b"ours");
    Ok(())
}

fn put(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut stage = StagedFile::beside(path)?;
    stage.write_all(bytes)?;
    stage.publish_new(path)?;
    Ok(())
}

fn names(dir: &Path) -> io::Result<Vec<String>> {
    let mut names = fs::read_dir(dir)?
        .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

fn overwrite_reservation(target: &Path) -> io::Result<()> {
    fs::write(target, b"theirs")
}

fn replace_reservation_with_directory(target: &Path) -> io::Result<()> {
    fs::remove_file(target)?;
    fs::create_dir(target)
}
