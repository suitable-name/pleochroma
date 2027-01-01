//! Publish files that a cutter keeps.
//!
//! Build the bytes on a worker. Use `write_picked` for a file chosen in a Save dialog,
//! `FinalTarget::write` for an approved destination, and `write_new` to leave any existing
//! file alone. Use `stage_beside` when streaming the output. Show the returned sentence or
//! use `write_failed_sentence` to describe an I/O error. Use this module for staging,
//! queuing, file identity, and cleanup.
//!
//! Exercise a new-file publication with `refuse_hard_links_in` and check that
//! `links.refused() > 0` so the test covers drives without hard links.
//!
//! These operations touch the disk. Never call them on the window thread.

mod target;
pub mod write_queue;

use pleochroma_net::atomic_write::existing_ancestor;
pub use pleochroma_net::atomic_write::{
    FileVersion, PublishError, Published, StagedFile, StagedFolder, folder_synced, link_or_copy_new,
    move_new, real_file,
};
pub use target::{
    FinalTarget, create_parent_folder, design_destination_problem, destination_problem,
    stage_bytes, version_behind,
};
#[cfg(test)]
pub use target::{SHORT_WRITE_PREFIX, backup_sibling};

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

static SWEPT: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

fn parent_or_cwd(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn ensure_folder(folder: &Path) -> io::Result<()> {
    if !folder.is_dir() {
        fs::create_dir_all(folder)?;
    }
    Ok(())
}

fn sweep_once(folder: &Path, sweep: impl FnOnce() -> io::Result<usize>) {
    let first = SWEPT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(folder.to_path_buf());
    if first && let Err(error) = sweep() {
        tracing::debug!(path = %folder.display(), %error, "Could not sweep abandoned stages");
    }
}

/// Creates a stage next to the file `target` stands for ([`real_file`]) and creates its parent
/// directory if needed, so the stage lies on the drive of the file it will replace.
pub fn stage_beside(target: &Path) -> io::Result<StagedFile> {
    stage_in_folder_of(&real_file(target)?)
}

/// Creates a stage in the folder of `target` itself, without following a link at that name: for
/// a publisher that never replaces a file, and for moving a directory entry aside.
pub fn stage_in_folder_of(target: &Path) -> io::Result<StagedFile> {
    let folder = parent_or_cwd(target);
    ensure_folder(folder)?;
    let stage = StagedFile::beside(target)?;
    sweep_once(folder, || stage.remove_abandoned_siblings());
    Ok(stage)
}

/// Write to the destination already confirmed in the operating system's Save dialog.
pub fn write_picked(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let target = FinalTarget::observe(path.to_path_buf(), false)
        .map_err(|error| write_failed_sentence(path, &error))?;
    target.write(bytes)
}

/// Creates a stage restricted to this account on Unix, beside the destination.
pub fn stage_private_beside(target: &Path) -> io::Result<StagedFile> {
    let folder = parent_or_cwd(target);
    ensure_folder(folder)?;
    let stage = StagedFile::private_beside(target)?;
    sweep_once(folder, || stage.remove_abandoned_siblings());
    Ok(stage)
}

/// Creates a stage directory below the given parent, creating the parent if necessary.
pub fn stage_folder_in(parent: &Path) -> io::Result<StagedFolder> {
    ensure_folder(parent)?;
    let stage = StagedFolder::in_folder(parent)?;
    sweep_once(parent, || stage.remove_abandoned_siblings());
    Ok(stage)
}

/// Probes the first existing ancestor for write access without creating any directories.
pub fn check_folder(folder: &Path) -> io::Result<()> {
    let found = existing_ancestor(folder)?;
    StagedFile::beside(&found.join("check")).map(drop)
}

/// Writes a complete file at an unused destination.
pub fn write_new(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut stage = stage_in_folder_of(target)?;
    stage.write_all(bytes)?;
    stage.publish_new(target).map(drop).map_err(io::Error::from)
}

/// Explain why the complete file could not be written.
pub fn write_failed_sentence(path: &Path, error: &io::Error) -> String {
    let path = path.display();
    match error.kind() {
        io::ErrorKind::AlreadyExists => {
            format!("{path} was created by another program in the meantime. Choose the destination again.")
        }
        io::ErrorKind::StorageFull => {
            format!("The drive is full, so {path} was not written. Nothing was saved.")
        }
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
            format!("Pleochroma may not write to {path} ({error}). Nothing was saved.")
        }
        _ => format!("Could not write {path} ({error}). Nothing was saved."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, time::{Duration, SystemTime}};

    fn abandoned_stage(folder: &Path) -> PathBuf {
        let path = folder.join(".pleochroma-stage-1-1-1.part");
        let file = fs::File::create(&path).expect("old stage");
        file.set_modified(SystemTime::now() - Duration::from_hours(25))
            .expect("age the stage");
        path
    }

    #[test]
    fn the_first_stage_of_a_run_cleans_the_folder_once() {
        let directory = tempfile::tempdir().expect("publication directory");
        let new_folder = directory.path().join("new");
        drop(stage_beside(&new_folder.join("a.csv")).expect("create the parent directory"));
        assert!(new_folder.is_dir());

        let existing = directory.path().join("existing");
        fs::create_dir(&existing).expect("existing folder");
        let old = abandoned_stage(&existing);
        let target = existing.join("a.csv");
        drop(stage_beside(&target).expect("sweep the directory"));
        assert!(!old.exists());
        let next = abandoned_stage(&existing);
        drop(stage_beside(&target).expect("stage again"));
        assert!(next.is_file());

        let blocker = directory.path().join("blocker");
        fs::write(&blocker, b"x").expect("file in the way");
        assert!(stage_beside(&blocker.join("a.csv")).is_err());
        assert_eq!(fs::read(&blocker).expect("file in the way stays"), b"x");

        let unreadable = directory.path().join("unreadable");
        sweep_once(&unreadable, || Err(io::Error::other("unreadable")));
        let ran = Cell::new(false);
        sweep_once(&unreadable, || {
            ran.set(true);
            Ok(0)
        });
        assert!(!ran.get());
    }

    #[test]
    fn the_first_private_stage_sweeps_and_stays_private() {
        let directory = tempfile::tempdir().expect("private publication directory");
        let target = directory.path().join("a.csv");
        let old = abandoned_stage(directory.path());
        let stage = stage_private_beside(&target).expect("sweep the directory");
        assert!(!old.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(stage.path()).expect("metadata").permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        drop(stage);

        let next = abandoned_stage(directory.path());
        drop(stage_private_beside(&target).expect("stage again"));
        assert!(next.is_file());
    }

    #[test]
    fn the_first_folder_stage_sweeps_and_the_next_does_not() {
        let directory = tempfile::tempdir().expect("publication directory");
        let parent = directory.path();
        let old = abandoned_stage(parent);
        let stage = stage_folder_in(parent).expect("sweep the directory");
        assert!(stage.path().is_dir());
        assert!(!old.exists());
        drop(stage);

        let next = abandoned_stage(parent);
        drop(stage_folder_in(parent).expect("stage again"));
        assert!(next.is_file());
    }

    #[test]
    fn checking_a_folder_never_creates_a_directory_or_leaves_a_stage() {
        let directory = tempfile::tempdir().expect("publication directory");
        let parent = directory.path();
        assert!(check_folder(parent).is_ok());
        assert!(check_folder(&parent.join("not/there/yet")).is_ok());
        assert!(!parent.join("not").exists());
        assert_eq!(fs::read_dir(parent).expect("list outputs").count(), 0);

        let blocker = parent.join("b.bin");
        fs::write(&blocker, b"x").expect("file in the way");
        assert!(check_folder(&blocker.join("sub")).is_err());
        assert_eq!(fs::read(&blocker).expect("file in the way stays"), b"x");
        assert_eq!(fs::read_dir(parent).expect("list outputs").count(), 1);
        assert!(check_folder(Path::new("")).is_ok());
    }

    #[test]
    fn writing_a_new_file_preserves_an_occupied_name() {
        let directory = tempfile::tempdir().expect("publication directory");
        let target = directory.path().join("b.bin");
        let links = pleochroma_net::atomic_write::refuse_hard_links_in(directory.path());
        write_new(&target, b"x").expect("write at a free name");
        let error = write_new(&target, b"other").expect_err("name is occupied");
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert!(links.refused() > 0);
        assert_eq!(fs::read(&target).expect("earlier file stays"), b"x");
        assert_eq!(fs::read_dir(directory.path()).expect("list outputs").count(), 1);
    }

    #[test]
    fn a_picked_file_replaces_what_the_dialog_was_asked_about() {
        let directory = tempfile::tempdir().expect("save directory");
        let target = directory.path().join("a.csv");
        let links = pleochroma_net::atomic_write::refuse_hard_links_in(directory.path());
        assert_eq!(write_picked(&target, b"old"), Ok(()));
        assert_eq!(fs::read(&target).expect("new file"), b"old");
        assert!(links.refused() > 0);
        assert_eq!(write_picked(&target, b"new"), Ok(()));
        assert_eq!(fs::read(&target).expect("replaced file"), b"new");
        assert!(!backup_sibling(&target).exists());

        let faulted = directory.path().join(format!("{SHORT_WRITE_PREFIX}a.csv"));
        fs::write(&faulted, b"old").expect("previous export");
        assert_eq!(
            write_picked(&faulted, b"new"),
            Err(format!("Could not write {} (injected short write). Nothing was saved.", faulted.display()))
        );
        assert_eq!(fs::read(&faulted).expect("previous export remains"), b"old");

        let folder = directory.path().join("folder.csv");
        fs::create_dir(&folder).expect("folder in the way");
        let error = write_picked(&folder, b"new").expect_err("cannot write a file over a folder");
        assert!(error.starts_with(&format!("Could not write {}", folder.display())), "{error}");
        assert!(folder.is_dir());
        assert_eq!(fs::read_dir(directory.path()).expect("list outputs").count(), 3);
    }

    #[test]
    fn the_write_failure_sentences_name_the_file_and_the_reason() {
        let path = Path::new("/x/a.csv");
        let taken = io::ErrorKind::AlreadyExists.into();
        assert_eq!(
            write_failed_sentence(path, &taken),
            "/x/a.csv was created by another program in the meantime. Choose the destination again."
        );
        let full = io::ErrorKind::StorageFull.into();
        assert_eq!(
            write_failed_sentence(path, &full),
            "The drive is full, so /x/a.csv was not written. Nothing was saved."
        );
        for kind in [io::ErrorKind::PermissionDenied, io::ErrorKind::ReadOnlyFilesystem] {
            let error = kind.into();
            assert_eq!(
                write_failed_sentence(path, &error),
                format!("Pleochroma may not write to /x/a.csv ({error}). Nothing was saved.")
            );
        }
        let short = io::Error::other("injected short write");
        assert_eq!(
            write_failed_sentence(path, &short),
            "Could not write /x/a.csv (injected short write). Nothing was saved."
        );
    }
}
