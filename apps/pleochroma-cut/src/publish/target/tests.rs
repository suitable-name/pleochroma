use super::*;

fn failed_replacement(stage: StagedFile, _: &Path) -> Result<Published, PublishError> {
    Err(PublishError::for_test(io::Error::other("the drive is gone"), stage))
}

fn assert_no_stages(folder: &Path) {
    for entry in fs::read_dir(folder).expect("list outputs") {
        let name = entry.expect("directory entry").file_name();
        assert!(!name.to_string_lossy().starts_with(".pleochroma-stage-"), "{name:?}");
    }
}

#[test]
fn a_target_that_was_seen_is_bound_to_that_version() {
    const CHANGED: &str = "changed after it was selected";
    let directory = tempfile::tempdir().expect("folder");
    let path = directory.path().join("design.psdd");
    let version = |path: &Path| FileVersion::read(path).expect("read").expect("a file");

    FinalTarget::seen(path.clone(), None).write(b"new").expect("no file, none seen");
    let error = FinalTarget::seen(path.clone(), None).write(b"new").expect_err("a file appeared");
    assert!(error.contains(CHANGED), "{error}");

    let seen = version(&path);
    let backup = backup_sibling(&path);
    fs::write(&backup, b"changed later").expect("backup");
    FinalTarget::seen(path.clone(), Some(seen)).write(b"new").expect("unchanged");
    assert_eq!(fs::read(&backup).expect("backup"), b"changed later");

    let older = version(&path);
    fs::write(&path, b"other bytes").expect("change");
    let error = FinalTarget::seen(path.clone(), Some(older.clone()))
        .write(b"new")
        .expect_err("the file changed");
    assert!(error.contains(CHANGED), "{error}");

    let now = version(&path);
    assert!(FinalTarget::seen(path.clone(), Some(now.clone())).saw(&now));
    assert!(!FinalTarget::seen(path.clone(), Some(older)).saw(&now));
    assert!(!FinalTarget::seen(path, None).saw(&now));
}

#[test]
fn a_save_that_cannot_replace_the_design_keeps_the_older_backup() {
    for had_backup in [true, false] {
        let directory = tempfile::tempdir().expect("save directory");
        let target = directory.path().join("design.psdd");
        let backup = backup_sibling(&target);
        fs::write(&target, b"v2").expect("previous design");
        if had_backup {
            fs::write(&backup, b"v1").expect("older backup");
        }
        let stage = stage_bytes(&target, b"v3").expect("stage new design");
        let outcome = replace_keeping_backup(&target, &target, stage, failed_replacement).map(|_| ());
        assert_eq!(
            outcome,
            Err(format!("Could not write {} (the drive is gone). Nothing was saved.", target.display()))
        );
        assert_eq!(fs::read(&target).expect("previous design"), b"v2");
        if had_backup {
            assert_eq!(fs::read(&backup).expect("older backup"), b"v1");
        } else {
            assert!(!backup.exists());
        }
        assert_no_stages(directory.path());
    }
}

#[test]
fn a_failed_save_names_the_path_the_cutter_picked() {
    let directory = tempfile::tempdir().expect("save directory");
    let real = directory.path().join("real.psdd");
    let picked = directory.path().join("picked.psdd");
    fs::write(&real, b"v2").expect("previous design");
    let stage = stage_bytes(&real, b"v3").expect("stage new design");
    let outcome = replace_keeping_backup(&real, &picked, stage, failed_replacement).map(|_| ());
    assert_eq!(
        outcome,
        Err(format!("Could not write {} (the drive is gone). Nothing was saved.", picked.display()))
    );

    assert!(!backup_sibling(&real).exists());

    let folder = directory.path().join("folder.psdd");
    fs::create_dir(&folder).expect("a folder as the design");
    let stage = stage_bytes(&real, b"v3").expect("stage new design");
    let error = replace_keeping_backup(&folder, &picked, stage, StagedFile::replace)
        .map(|_| ())
        .expect_err("a folder has no backup");
    assert!(
        error.starts_with(&format!("Failed to back up {} to ", picked.display())),
        "{error}"
    );
    assert_no_stages(directory.path());
}

#[test]
fn a_successful_replacement_keeps_the_design_that_it_replaced() {
    for had_design in [true, false] {
        let directory = tempfile::tempdir().expect("save directory");
        let target = directory.path().join("design.psdd");
        let backup = backup_sibling(&target);
        if had_design {
            fs::write(&target, b"v2").expect("previous design");
            fs::write(&backup, b"v1").expect("older backup");
        }
        let stage = stage_bytes(&target, b"v3").expect("stage new design");
        replace_keeping_backup(&target, &target, stage, StagedFile::replace).expect("replace design");
        assert_eq!(fs::read(&target).expect("new design"), b"v3");
        if had_design {
            assert_eq!(fs::read(&backup).expect("new backup"), b"v2");
        } else {
            assert!(!backup.exists());
        }
        assert_no_stages(directory.path());
    }
}

#[test]
fn a_backup_that_cannot_be_restored_is_kept_beside_the_destination() {
    let directory = tempfile::tempdir().expect("save directory");
    let target = directory.path().join("design.psdd");
    let backup = backup_sibling(&target);
    fs::write(&target, b"v2").expect("previous design");
    fs::write(&backup, b"v1").expect("older backup");
    let stage = stage_bytes(&target, b"v3").expect("stage new design");
    let put = |stage, path: &Path| {
        assert_eq!(fs::read(&backup).expect("new backup"), b"v2");
        fs::remove_file(&backup).expect("remove the new backup");
        fs::create_dir(&backup).expect("another program creates a directory");
        fs::write(backup.join("keep.txt"), b"foreign").expect("another program fills it");
        failed_replacement(stage, path)
    };
    let outcome = replace_keeping_backup(&target, &target, stage, put).map(|_| ());
    assert_eq!(
        outcome,
        Err(format!("Could not write {} (the drive is gone). Nothing was saved.", target.display()))
    );
    assert_eq!(fs::read(&target).expect("previous design"), b"v2");
    assert_eq!(fs::read(backup.join("keep.txt")).expect("foreign file"), b"foreign");
    let retained: Vec<_> = fs::read_dir(directory.path())
        .expect("list outputs")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(".pleochroma-backup-"))
        })
        .collect();
    assert_eq!(retained.len(), 1);
    assert_eq!(fs::read(&retained[0]).expect("retained old backup"), b"v1");
    assert_no_stages(directory.path());
}

#[test]
fn rollback_preserves_a_regular_file_that_replaced_the_backup() {
    let directory = tempfile::tempdir().expect("save directory");
    let target = directory.path().join("design.psdd");
    let backup = backup_sibling(&target);
    fs::write(&target, b"v2").expect("previous design");
    fs::write(&backup, b"v1").expect("older backup");
    let stage = stage_bytes(&target, b"v3").expect("stage new design");
    let put = |stage, path: &Path| {
        let foreign = directory.path().join("foreign");
        fs::write(&foreign, b"unchanged foreign backup").expect("foreign file");
        fs::rename(foreign, &backup).expect("replace the new backup");
        failed_replacement(stage, path)
    };
    assert!(replace_keeping_backup(&target, &target, stage, put).is_err());
    assert_eq!(fs::read(&target).expect("previous design"), b"v2");
    assert_eq!(fs::read(&backup).expect("foreign backup"), b"unchanged foreign backup");
    let recovered: Vec<_> = fs::read_dir(directory.path())
        .expect("list outputs")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| path != &target && path != &backup)
        .collect();
    assert_eq!(recovered.len(), 1);
    assert_eq!(fs::read(&recovered[0]).expect("preserved backup"), b"v1");
    assert_no_stages(directory.path());
}

#[test]
fn rollback_restores_an_older_backup_if_the_new_backup_disappeared() {
    let directory = tempfile::tempdir().expect("save directory");
    let backup = directory.path().join("design.psdd.bak");
    fs::write(&backup, b"v1").expect("older backup");
    let aside = put_backup_aside(&backup).expect("move aside").expect("older backup");
    assert!(!backup.exists());
    let links = pleochroma_net::atomic_write::refuse_hard_links_in(directory.path());
    rollback_backup(&backup, Some(aside), None);
    assert_eq!(fs::read(&backup).expect("restored backup"), b"v1");
    assert_eq!(links.refused(), 1);
    assert_no_stages(directory.path());
}

#[test]
fn an_occupied_recovery_name_does_not_leave_the_older_backup_in_a_sweepable_stage() {
    let directory = tempfile::tempdir().expect("save directory");
    let backup = directory.path().join("design.psdd.bak");
    fs::write(&backup, b"v1").expect("older backup");
    let aside = put_backup_aside(&backup).expect("move aside").expect("older backup");
    let reserved = backup_recovery_name(aside.path());
    fs::write(&reserved, b"foreign recovery").expect("occupied recovery name");
    fs::write(&backup, b"foreign backup").expect("occupied backup");
    let retained = reserved.with_extension("2.part");
    let links = pleochroma_net::atomic_write::refuse_hard_links_in(directory.path());
    rollback_backup(&backup, Some(aside), None);

    assert_eq!(fs::read(&backup).expect("foreign backup"), b"foreign backup");
    assert_eq!(fs::read(&reserved).expect("occupied recovery name"), b"foreign recovery");
    assert_eq!(fs::read(&retained).expect("preserved older backup"), b"v1");
    assert_eq!(links.refused(), 2);
    assert_no_stages(directory.path());
}

#[test]
fn a_directory_cannot_be_backed_up_as_a_design() {
    let directory = tempfile::tempdir().expect("save directory");
    let target = directory.path().join("design.psdd");
    fs::create_dir(&target).expect("folder in the way");
    let stage = stage_bytes(&target, b"v3").expect("stage new design");
    let error = replace_keeping_backup(&target, &target, stage, StagedFile::replace)
        .expect_err("cannot back up a folder");
    assert!(error.starts_with("Failed to back up"), "{error}");
    assert!(error.contains("the destination is not a regular file"), "{error}");
    assert!(target.is_dir());
    assert_no_stages(directory.path());
}

#[cfg(unix)]
#[test]
fn a_link_that_was_turned_away_is_not_written_through() {
    use std::os::unix::fs::symlink;
    const CHANGED: &str = "changed after it was selected";
    let directory = tempfile::tempdir().expect("save directory");
    let path = |name: &str| directory.path().join(name);
    let (link, one, two) = (path("link.asc"), path("one.asc"), path("two.asc"));
    fs::write(&one, b"one").expect("first file");
    fs::write(&two, b"the second").expect("second file");
    symlink(&one, &link).expect("link");
    let target = FinalTarget::observe(link.clone(), false).expect("approve");
    fs::remove_file(&link).expect("remove the link");
    symlink(&two, &link).expect("turn the link");
    let error = target.write(b"new").expect_err("another file behind the link");
    assert!(error.contains(CHANGED), "{error}");
    assert_eq!(fs::read(&one).expect("first file"), b"one");
    assert_eq!(fs::read(&two).expect("second file"), b"the second");

    let (dangling, three) = (path("dangling.asc"), path("three.asc"));
    symlink(&three, &dangling).expect("dangling link");
    let target = FinalTarget::observe(dangling.clone(), false).expect("approve");
    fs::write(&three, b"foreign").expect("a file appears");
    let error = target.write(b"new").expect_err("the file appeared");
    assert!(error.contains(CHANGED), "{error}");
    assert_eq!(fs::read(&three).expect("foreign file"), b"foreign");

    fs::remove_file(&three).expect("remove the foreign file");
    let target = FinalTarget::observe(dangling.clone(), false).expect("approve");
    assert_eq!(target.write(b"new"), Ok(()));
    assert_eq!(fs::read(&three).expect("new file"), b"new");
    assert!(fs::symlink_metadata(&dangling).expect("link").is_symlink());

    let (first, second) = (path("first.asc"), path("second.asc"));
    symlink(&second, &first).expect("dangling link");
    let target = FinalTarget::observe(first.clone(), false).expect("approve");
    let stage = stage_bytes(&path("staged.asc"), b"new").expect("stage");
    symlink(&first, &second).expect("close the circle");
    let expected = format!(
        "Could not write {} (the links lead in a circle). Nothing was saved.",
        first.display()
    );
    assert_eq!(target.write(b"new"), Err(expected.clone()));
    assert_eq!(target.publish(stage, false).map(|_| ()), Err(expected));
}

#[cfg(unix)]
#[test]
fn a_backup_that_is_a_link_is_replaced_and_its_file_left_alone() {
    use std::os::unix::fs::symlink;
    for turned in [false, true] {
        let directory = tempfile::tempdir().expect("save directory");
        let target = directory.path().join("ring.psdd");
        let backup = backup_sibling(&target);
        let other = directory.path().join("other.txt");
        let third = directory.path().join("third.txt");
        fs::write(&target, b"old").expect("design");
        fs::write(&other, b"keep").expect("other file");
        fs::write(&third, b"third").expect("third file");
        symlink(&other, &backup).expect("link the backup name");
        let approved = FinalTarget::observe(target.clone(), true).expect("approve");
        assert_eq!(approved.confirmed_backup(), Some(backup.clone()));
        if turned {
            fs::remove_file(&backup).expect("remove the link");
            symlink(&third, &backup).expect("turn the link");
        }
        let stage = stage_bytes(&target, b"new").expect("stage");
        let outcome = approved.publish(stage, true).map(|_| ());
        assert_eq!(fs::read(&other).expect("other file"), b"keep");
        if turned {
            let error = outcome.expect_err("the link was turned");
            assert!(error.contains("changed after it was selected"), "{error}");
            assert_eq!(fs::read(&target).expect("design"), b"old");
            assert_eq!(fs::read_link(&backup).expect("link"), third);
        } else {
            assert_eq!(outcome, Ok(()));
            assert_eq!(fs::read(&target).expect("design"), b"new");
            assert!(fs::symlink_metadata(&backup).expect("backup").is_file());
            assert_eq!(fs::read(&backup).expect("backup"), b"old");
        }
        assert_no_stages(directory.path());
    }
}

#[test]
fn a_folder_in_the_way_is_named_as_a_folder() {
    let directory = tempfile::tempdir().expect("save directory");
    let error = io::Error::other("the destination is not a regular file");
    let folder = directory.path().join("x.psdd");
    fs::create_dir(&folder).expect("folder");
    assert_eq!(
        destination_problem(&folder, &error),
        format!("{} is a folder. Choose another name.", folder.display())
    );
    let file = directory.path().join("file.psdd");
    fs::write(&file, b"x").expect("file");
    let denied = io::Error::from(io::ErrorKind::PermissionDenied);
    assert_eq!(
        destination_problem(&file, &denied),
        format!("Cannot use {} ({denied}).", file.display())
    );
    let missing = directory.path().join("missing.psdd");
    assert_eq!(
        destination_problem(&missing, &error),
        format!(
            "Cannot use {} (the destination is not a regular file).",
            missing.display()
        )
    );
    let ring = directory.path().join("ring.psdd");
    fs::write(&ring, b"x").expect("design");
    let backup = backup_sibling(&ring);
    fs::create_dir(&backup).expect("backup folder");
    assert!(FinalTarget::observe(ring.clone(), true).is_err());
    assert_eq!(
        design_destination_problem(&ring, &error),
        format!(
            "The backup {} is a folder. Move it away, then save again.",
            backup.display()
        )
    );
    fs::remove_file(&ring).expect("remove the design");
    fs::create_dir(&ring).expect("a folder as the design");
    assert_eq!(
        design_destination_problem(&ring, &error),
        format!("{} is a folder. Choose another name.", ring.display())
    );
}

#[cfg(unix)]
#[test]
fn a_private_design_stays_private_in_its_stage_and_backup() {
    use std::os::unix::fs::PermissionsExt as _;

    let directory = tempfile::tempdir().expect("save directory");
    let target = directory.path().join("design.psdd");
    let backup = backup_sibling(&target);
    let mode = |path: &Path| {
        fs::metadata(path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777
    };
    fs::write(&target, b"secret design").expect("previous design");
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).expect("set mode");
    fs::write(&backup, b"older backup").expect("previous backup");
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).expect("set mode");

    let copy = backup_copy(&target, &backup).expect("make backup").expect("stage copy");
    assert_eq!(fs::read(copy.path()).expect("staged backup"), b"secret design");
    assert_eq!(mode(copy.path()), 0o600);
    drop(copy);

    let stage = stage_bytes(&target, b"new design").expect("stage new design");
    let put = |stage, path: &Path| {
        assert_eq!(fs::read(&backup).expect("new backup"), b"secret design");
        assert_eq!(mode(&backup), 0o600);
        failed_replacement(stage, path)
    };
    assert!(replace_keeping_backup(&target, &target, stage, put).is_err());
    assert_eq!(fs::read(&backup).expect("restored backup"), b"older backup");
    assert_eq!(mode(&backup), 0o600);
    assert_no_stages(directory.path());

    let stage = stage_bytes(&target, b"new design").expect("stage new design");
    replace_keeping_backup(&target, &target, stage, StagedFile::replace).expect("replace design");
    assert_eq!(fs::read(&backup).expect("new backup"), b"secret design");
    assert_eq!(mode(&backup), 0o600);
    assert_no_stages(directory.path());
}

#[cfg(unix)]
#[test]
fn a_restored_backup_keeps_its_previous_permissions() {
    use std::os::unix::fs::PermissionsExt as _;

    let directory = tempfile::tempdir().expect("save directory");
    let target = directory.path().join("design.psdd");
    let backup = backup_sibling(&target);
    fs::write(&target, b"v2").expect("previous design");
    fs::write(&backup, b"v1").expect("older backup");
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).expect("set mode");
    let stage = stage_bytes(&target, b"v3").expect("stage new design");
    assert!(replace_keeping_backup(&target, &target, stage, failed_replacement).is_err());
    assert_eq!(fs::read(&backup).expect("older backup"), b"v1");
    assert_eq!(fs::metadata(&backup).expect("metadata").permissions().mode() & 0o777, 0o600);
    assert_no_stages(directory.path());
}
