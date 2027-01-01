//! All-or-nothing file writes, shared by the worker, the coordinator window and the key files of
//! [`crate::tls`].
//!
//! - [`write_atomic`] / [`write_atomic_with`]: the content goes to a temporary file in the same
//!   folder, is synced, is renamed over the target, and on Unix the folder is synced. A reader
//!   sees the old file or the new one, never half of one; a failure leaves the old file in place
//!   and removes the temporary file.
//! - [`write_private_key_atomic`]: the same for a private key, through
//!   [`crate::tls::write_private_key_pem`] so the access rights are the restricted ones.
//! - [`replace_file_set`]: replaces a recoverable set of files inside a folder, leaving its
//!   other entries in place. [`check_file_set`] checks the destination without writing.
//!   [`recover_file_set`] finishes an interrupted replacement.
//! - [`replace_dir_atomic`]: a whole folder (a set of files that belong
//!   together, like a certificate and its key) is built in a staging folder next to the target
//!   and swapped in, so the set is either the old one or the new one. A crash between the two
//!   renames of the swap leaves the old folder under `<name>.old`; [`recover_replaced_dir`]
//!   (called by every replace) puts it back.
//!
//! - [`StagedFile`] and [`StagedFolder`]: prepare a file or directory beside its destination and
//!   put the completed entry in place. [`Published`], [`FileVersion`], and [`PublishError`] report
//!   what was published or hand a failed stage back to its caller.
//!
//! [`write_atomic`] keeps its `.tmp` suffix so the worker can remove crash leftovers.
//! Directory replacement uses fixed staging names to recover from a crash and must be
//! serialized for each target.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

mod file_set;
mod folder;
mod place;
mod stage;
mod version;

pub use file_set::{FileSet, check_file_set, recover_file_set, replace_file_set};
pub use folder::StagedFolder;
#[cfg(any(test, feature = "test-support"))]
pub use place::{RefusedLinks, refuse_hard_links_in};
pub use place::{link_or_copy_new, move_new};
pub use stage::{
    PublishError, Published, StagedFile, existing_ancestor, folder_synced, is_stage_name,
};
pub use version::{FileVersion, real_file};

/// Distinguishes the temporary files of concurrent writes in one process.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The folder a file lives in (`.` for a bare file name).
pub(crate) fn parent_of(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// A fresh temporary name next to `path`.
fn temp_sibling(path: &Path) -> io::Result<PathBuf> {
    let name = path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} has no file name", path.display()),
        )
    })?;
    let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut temp = std::ffi::OsString::from(".");
    temp.push(name);
    temp.push(format!(".{}-{unique}.tmp", std::process::id()));
    Ok(path.with_file_name(temp))
}

/// Flushes the entry of a just-renamed file in `dir` to disk.
///
/// # Errors
///
/// The error of opening or syncing the folder. A file system that cannot sync a folder at all
/// (`Unsupported`, `InvalidInput`) is not an error.
#[cfg(unix)]
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(test)]
    sync_probe::record(dir);
    match File::open(dir).and_then(|folder| folder.sync_all()) {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput
            ) =>
        {
            Ok(())
        }
        other => other,
    }
}

/// What the tests see of the folder syncs the real [`sync_dir`] does on this thread, so a test
/// can tell that a writer syncs through it and not through a stand-in.
#[cfg(all(test, unix))]
pub(crate) mod sync_probe {
    use std::{
        cell::RefCell,
        path::{Path, PathBuf},
    };

    thread_local! {
        static SYNCED: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    }

    /// Notes one folder sync.
    pub(super) fn record(dir: &Path) {
        SYNCED.with(|synced| synced.borrow_mut().push(dir.to_path_buf()));
    }

    /// The folders synced on this thread since the last call, oldest first.
    pub fn take() -> Vec<PathBuf> {
        SYNCED.with(|synced| std::mem::take(&mut *synced.borrow_mut()))
    }
}

/// Flushes the entry of a just-renamed file in `dir` to disk: systems other than Unix have no
/// such step, so this does nothing.
///
/// # Errors
///
/// None on these systems; the `Result` matches the Unix form.
#[cfg(not(unix))]
pub const fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// Creates the temporary file, lets `write_content` write it, syncs it, runs `before_rename` and
/// renames the file over `target`.
fn stage_and_rename(
    temp: &Path,
    target: &Path,
    write_content: impl FnOnce(&mut File) -> io::Result<()>,
    sync_file: impl FnOnce(&File) -> io::Result<()>,
    before_rename: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(temp)?;
    write_content(&mut file)?;
    file.flush()?;
    sync_file(&file)?;
    drop(file);
    before_rename()?;
    fs::rename(temp, target)
}

/// Writes `bytes` to `path` all or nothing.
///
/// # Errors
///
/// Any error of creating the folder, writing, syncing or renaming. The old file is untouched
/// then and the temporary file is gone.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_with(path, |file| file.write_all(bytes))
}

/// Like [`write_atomic`], with the content written by `fill` into the temporary file (a
/// streaming writer, a serializer that takes a `Write`).
///
/// # Errors
///
/// Any error of `fill` or of the steps of [`write_atomic`].
pub fn write_atomic_with(
    path: &Path,
    fill: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    write_atomic_checked(path, fill, || Ok(()))
}

/// [`write_atomic_with`] with a step injected between the sync of the temporary file and the
/// rename, so a crash at that point can be produced in a test.
fn write_atomic_checked(
    path: &Path,
    fill: impl FnOnce(&mut File) -> io::Result<()>,
    before_rename: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    write_atomic_syncing(path, fill, before_rename, sync_dir)
}

/// [`write_atomic_checked`] with the folder sync injected, so a test sees that it runs once,
/// after the rename, and that its error is the error of the write.
fn write_atomic_syncing(
    path: &Path,
    fill: impl FnOnce(&mut File) -> io::Result<()>,
    before_rename: impl FnOnce() -> io::Result<()>,
    sync_folder: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    write_atomic_steps(path, fill, File::sync_all, before_rename, sync_folder)
}

/// [`write_atomic_syncing`] with the sync of the temporary file injected too, so a test sees
/// that it runs before the rename.
fn write_atomic_steps(
    path: &Path,
    fill: impl FnOnce(&mut File) -> io::Result<()>,
    sync_file: impl FnOnce(&File) -> io::Result<()>,
    before_rename: impl FnOnce() -> io::Result<()>,
    sync_folder: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let dir = parent_of(path);
    fs::create_dir_all(dir)?;
    let temp = temp_sibling(path)?;
    if let Err(error) = stage_and_rename(&temp, path, fill, sync_file, before_rename) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    sync_folder(dir)
}

/// Writes the private key `pem` to `path` all or nothing.
///
/// It uses the access rights of [`crate::tls::write_private_key_pem`] (mode 0600 on Unix, a restricted ACL on Windows): a
/// temporary file, synced, renamed over `path`, and the folder synced.
///
/// # Errors
///
/// A human-readable message, as `write_private_key_pem` gives it.
pub fn write_private_key_atomic(path: &Path, pem: &str) -> Result<(), String> {
    crate::tls::write_private_key_pem(path, pem)
}

/// The staging folder of `target`: `<name>.new`.
fn staging_of(target: &Path) -> io::Result<PathBuf> {
    sibling_with(target, "new")
}

/// The old folder kept aside during a swap: `<name>.old`.
fn aside_of(target: &Path) -> io::Result<PathBuf> {
    sibling_with(target, "old")
}

fn sibling_with(target: &Path, suffix: &str) -> io::Result<PathBuf> {
    let name = target.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} has no folder name", target.display()),
        )
    })?;
    let mut sibling = name.to_os_string();
    sibling.push(".");
    sibling.push(suffix);
    Ok(target.with_file_name(sibling))
}

fn remove_dir_if_present(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Repairs what a crash in the middle of [`replace_dir_atomic`] left.
///
/// When `target` is gone
/// and `<name>.old` exists, the old folder is put back; a stale `<name>.old` next to a present
/// target and a stale `<name>.new` are removed.
///
/// # Errors
///
/// The error of renaming or removing a folder.
pub fn recover_replaced_dir(target: &Path) -> io::Result<()> {
    let aside = aside_of(target)?;
    if !target.exists() && aside.exists() {
        fs::rename(&aside, target)?;
    }
    remove_dir_if_present(&aside)?;
    remove_dir_if_present(&staging_of(target)?)
}

/// Syncs the regular files and real subdirectories in `dir`, then the folder itself.
fn sync_tree(dir: &Path) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            sync_tree(&entry.path())?;
        } else if file_type.is_file() {
            OpenOptions::new()
                .read(true)
                .write(cfg!(windows))
                .open(entry.path())?
                .sync_all()?;
        }
    }
    sync_dir(dir)
}

/// Renames a folder back after a failed swap; a failure is logged.
fn put_back(from: &Path, to: &Path) {
    if let Err(error) = fs::rename(from, to) {
        tracing::warn!(from = %from.display(), to = %to.display(), %error, "Could not put the folder back");
    }
}

/// Swaps the staged folder in: old aside, new in place, `commit`, old removed. A failed second
/// rename, folder sync or `commit` puts the old folder back.
fn swap_in(
    staging: &Path,
    target: &Path,
    aside: &Path,
    commit: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let had_old = target.exists();
    if had_old {
        fs::rename(target, aside)?;
    }
    if let Err(error) = fs::rename(staging, target) {
        if had_old {
            put_back(aside, target);
        }
        return Err(error);
    }
    // The new folder reaches the disk before anything that `commit` writes about it.
    if let Err(error) = sync_dir(parent_of(target)).and_then(|()| commit()) {
        put_back(target, staging);
        if had_old {
            put_back(aside, target);
        }
        return Err(error);
    }
    if had_old {
        // Best effort: a leftover `<name>.old` is removed by the next recovery.
        let _ = fs::remove_dir_all(aside);
    }
    Ok(())
}

/// Replaces the folder `target` by one that `build` fills, all or nothing.
///
/// Only for a folder the program owns: everything else in it is deleted. For files in a folder
/// the user chose, use [`replace_file_set`].
///
/// `build` gets an empty staging folder next to `target` and writes the complete new content
/// into it (nothing is carried over from the old folder). Its files are synced, the old folder
/// is moved aside, the staging folder takes its place and the old one is removed. When `build`
/// or a step fails, `target` is as it was and the staging folder is gone.
///
/// # Errors
///
/// The error of `build` or of a folder operation.
pub fn replace_dir_atomic(
    target: &Path,
    build: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    replace_dir_atomic_then(target, build, || Ok(()))
}

/// [`replace_dir_atomic`] with a last step.
///
/// `commit` runs when the new folder is in place and the old one still lies aside. When it
/// fails, the old folder comes back.
///
/// # Errors
///
/// The error of `build`, of `commit` or of a folder operation.
pub fn replace_dir_atomic_then(
    target: &Path,
    build: impl FnOnce(&Path) -> io::Result<()>,
    commit: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let parent = parent_of(target);
    fs::create_dir_all(parent)?;
    recover_replaced_dir(target)?;
    let staging = staging_of(target)?;
    let aside = aside_of(target)?;
    fs::create_dir(&staging)?;
    let result = build(&staging)
        .and_then(|()| sync_tree(&staging))
        .and_then(|()| swap_in(&staging, target, &aside, commit));
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

#[cfg(test)]
mod tests {
    use std::{fs, io, io::Write, path::Path};

    use super::{
        recover_replaced_dir, replace_dir_atomic, replace_dir_atomic_then, sync_dir, write_atomic,
        write_atomic_checked, write_atomic_steps, write_atomic_syncing, write_atomic_with,
        write_private_key_atomic,
    };
    use crate::test_dir::TempDir;

    fn names(dir: &Path) -> Vec<String> {
        let mut found: Vec<String> = fs::read_dir(dir)
            .expect("read the folder")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        found.sort();
        found
    }

    #[test]
    fn a_write_creates_and_then_replaces_the_file() {
        let dir = TempDir::new("replace");
        let target = dir.path().join("nested").join("settings.toml");
        write_atomic(&target, b"first").expect("create");
        assert_eq!(fs::read(&target).expect("read"), b"first");
        write_atomic(&target, b"second").expect("replace");
        assert_eq!(fs::read(&target).expect("read"), b"second");
        assert_eq!(
            names(target.parent().expect("parent")),
            vec!["settings.toml"]
        );
    }

    /// After the rename the folder is synced; a folder that cannot be opened is
    /// an error (Unix), a folder that can is not, and the write leaves the final file only.
    #[test]
    fn a_write_syncs_the_folder_and_leaves_the_final_file_alone() {
        let dir = TempDir::new("sync-folder");
        let target = dir.path().join("state.json");
        write_atomic(&target, b"{}").expect("write");
        assert_eq!(names(dir.path()), vec!["state.json"], "no temporary file");
        super::sync_dir(dir.path()).expect("a folder that exists syncs");
        #[cfg(unix)]
        super::sync_dir(&dir.path().join("missing")).expect_err("a folder that is not there");
    }

    /// The folder sync runs once, after the rename (the new content is already at the target),
    /// on the folder of the target, and its error is the error of the write. Fails if the call
    /// is removed from `write_atomic_syncing`.
    #[test]
    fn the_folder_is_synced_once_after_the_rename_and_its_error_is_returned() {
        let dir = TempDir::new("sync-seam");
        let target = dir.path().join("state.json");
        write_atomic(&target, b"old").expect("create");
        let mut calls = 0_u32;
        let error = write_atomic_syncing(
            &target,
            |file| file.write_all(b"new"),
            || Ok(()),
            |folder| {
                calls += 1;
                assert_eq!(folder, dir.path());
                assert_eq!(fs::read(&target).expect("read"), b"new", "after the rename");
                Err(io::Error::other("the folder cannot be synced"))
            },
        )
        .expect_err("the sync error is the write's error");
        assert_eq!(error.to_string(), "the folder cannot be synced");
        assert_eq!(calls, 1);
    }

    /// The public writer syncs the folder through the real `sync_dir`, so the callers that
    /// rely on a durable rename (the worker's job store among them) get it. Fails when
    /// `write_atomic` is given another folder sync or none.
    #[cfg(unix)]
    #[test]
    fn a_plain_write_syncs_the_folder_it_renamed_into() {
        let dir = TempDir::new("sync-real");
        let target = dir.path().join("state.json");
        let _ = super::sync_probe::take();
        write_atomic(&target, b"{}").expect("write");
        assert_eq!(super::sync_probe::take(), vec![dir.path().to_path_buf()]);
    }

    /// the temporary file is synced while the target still holds the old
    /// content, a failed sync keeps the old file, and the folder is synced after the rename.
    /// Fails when a sync is skipped or moved across the rename.
    #[test]
    fn the_file_is_synced_before_the_rename_and_the_folder_after_it() {
        let dir = TempDir::new("sync-order");
        let target = dir.path().join("a.txt");
        write_atomic(&target, b"old").expect("create");
        let mut at_file_sync = Vec::new();
        let error = write_atomic_steps(
            &target,
            |file| file.write_all(b"newer"),
            |file| {
                let staged = file.metadata().expect("the staged file").len();
                at_file_sync.push((fs::read(&target).expect("read"), staged));
                Err(io::Error::other("the file cannot be synced"))
            },
            || Ok(()),
            sync_dir,
        )
        .expect_err("the sync error is the write's error");
        assert_eq!(error.to_string(), "the file cannot be synced");
        assert_eq!(at_file_sync, [(b"old".to_vec(), 5)]);
        assert_eq!(fs::read(&target).expect("read"), b"old");
        assert_eq!(names(dir.path()), vec!["a.txt"]);

        let mut at_folder_sync = Vec::new();
        write_atomic_steps(
            &target,
            |file| file.write_all(b"newer"),
            fs::File::sync_all,
            || Ok(()),
            |_| {
                at_folder_sync.push(fs::read(&target).expect("read"));
                Ok(())
            },
        )
        .expect("the write");
        assert_eq!(at_folder_sync, [b"newer".to_vec()]);
    }

    #[test]
    fn the_target_is_never_seen_half_written() {
        let dir = TempDir::new("never-half");
        let target = dir.path().join("a.txt");
        write_atomic(&target, b"old content").expect("create");
        write_atomic_with(&target, |file| {
            file.write_all(b"new, only the first half")?;
            // The new content is partly on disk now; the target is still the old file.
            assert_eq!(fs::read(&target).expect("read"), b"old content");
            file.write_all(b" and the second half")
        })
        .expect("write");
        assert_eq!(
            fs::read(&target).expect("read"),
            b"new, only the first half and the second half"
        );
    }

    #[test]
    fn a_failed_fill_leaves_the_old_file_and_no_temporary_file() {
        let dir = TempDir::new("failed-fill");
        let target = dir.path().join("a.txt");
        write_atomic(&target, b"old content").expect("create");
        let error = write_atomic_with(&target, |file| {
            file.write_all(b"half of the new")?;
            Err(io::Error::other("disk full"))
        })
        .expect_err("the fill fails");
        assert_eq!(error.to_string(), "disk full");
        assert_eq!(fs::read(&target).expect("read"), b"old content");
        assert_eq!(names(dir.path()), vec!["a.txt"]);
    }

    /// A crash after the new content is synced and before the rename leaves the old file whole
    /// and no temporary file (the fault is injected, nothing really crashes).
    #[test]
    fn a_crash_point_before_the_rename_leaves_the_old_file_whole() {
        let dir = TempDir::new("crash-point");
        let target = dir.path().join("a.txt");
        write_atomic(&target, b"old content").expect("create");
        let error = write_atomic_checked(
            &target,
            |file| file.write_all(b"the complete new content"),
            || Err(io::Error::other("crash before the rename")),
        )
        .expect_err("the injected fault fires");
        assert_eq!(error.to_string(), "crash before the rename");
        assert_eq!(fs::read(&target).expect("read"), b"old content");
        assert_eq!(names(dir.path()), vec!["a.txt"]);
    }

    #[test]
    fn a_failed_rename_leaves_the_old_target_and_no_temporary_file() {
        let dir = TempDir::new("failed-rename");
        // A non-empty folder at the target path cannot be replaced by a file.
        let target = dir.path().join("occupied");
        fs::create_dir(&target).expect("folder");
        fs::write(target.join("inner.txt"), b"keep me").expect("inner");
        write_atomic(&target, b"new").expect_err("the rename fails");
        assert_eq!(
            fs::read(target.join("inner.txt")).expect("read"),
            b"keep me"
        );
        assert_eq!(names(dir.path()), vec!["occupied"]);
    }

    #[test]
    fn a_private_key_is_written_whole_and_replaced() {
        let dir = TempDir::new("key");
        let target = dir.path().join("pki").join("ca.key");
        write_private_key_atomic(&target, "KEY ONE").expect("create");
        write_private_key_atomic(&target, "KEY TWO").expect("replace");
        assert_eq!(fs::read_to_string(&target).expect("read"), "KEY TWO");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&target)
                .expect("metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "no access for group or others");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_synced_tree_ends_at_a_link_and_includes_subfolders() -> io::Result<()> {
        let dir = TempDir::new("synced-tree");
        let a = dir.path().join("a");
        let b = a.join("b");
        fs::create_dir_all(&b)?;
        fs::write(b.join("c.txt"), b"nested")?;
        std::os::unix::fs::symlink(dir.path(), a.join("up"))?;
        let _ = super::sync_probe::take();
        super::sync_tree(dir.path())?;
        assert_eq!(super::sync_probe::take(), [b, a, dir.path().to_path_buf()]);
        assert!(super::sync_tree(&dir.path().join("missing")).is_err());
        Ok(())
    }

    #[test]
    fn a_replaced_folder_holds_exactly_the_new_set() {
        let dir = TempDir::new("replace-dir");
        let target = dir.path().join("pki");
        fs::create_dir(&target).expect("folder");
        fs::write(target.join("old.pem"), b"old").expect("old");
        replace_dir_atomic(&target, |staging| {
            fs::write(staging.join("new.pem"), b"new")
        })
        .expect("replace");
        assert_eq!(names(&target), vec!["new.pem"]);
        assert_eq!(names(dir.path()), vec!["pki"]);
    }

    #[test]
    fn a_failed_build_leaves_the_old_folder_and_no_staging_folder() {
        let dir = TempDir::new("failed-build");
        let target = dir.path().join("pki");
        fs::create_dir(&target).expect("folder");
        fs::write(target.join("cert.pem"), b"old cert").expect("cert");
        fs::write(target.join("key.pem"), b"old key").expect("key");
        let error = replace_dir_atomic(&target, |staging| {
            fs::write(staging.join("cert.pem"), b"new cert")?;
            Err(io::Error::other("the key could not be written"))
        })
        .expect_err("the build fails");
        assert_eq!(error.to_string(), "the key could not be written");
        assert_eq!(
            fs::read(target.join("cert.pem")).expect("read"),
            b"old cert"
        );
        assert_eq!(fs::read(target.join("key.pem")).expect("read"), b"old key");
        assert_eq!(names(dir.path()), vec!["pki"]);
    }

    #[test]
    fn a_failed_swap_puts_the_old_folder_back() {
        let dir = TempDir::new("failed-swap");
        let target = dir.path().join("pki");
        fs::create_dir(&target).expect("folder");
        fs::write(target.join("cert.pem"), b"old cert").expect("cert");
        // The staging folder is missing, so the second rename of the swap fails after the old
        // folder has been moved aside.
        let missing = dir.path().join("pki.new");
        let aside = dir.path().join("pki.old");
        super::swap_in(&missing, &target, &aside, || Ok(())).expect_err("the swap fails");
        assert_eq!(
            fs::read(target.join("cert.pem")).expect("read"),
            b"old cert"
        );
        assert_eq!(names(dir.path()), vec!["pki"]);
    }

    // Fails when a refused last step leaves the new folder, or runs before the new folder is in
    // place and the old one aside.
    #[test]
    fn a_last_step_that_fails_brings_the_old_folder_back() {
        for had_old in [true, false] {
            let dir = TempDir::new("last-step");
            let target = dir.path().join("pki");
            if had_old {
                fs::create_dir(&target).expect("folder");
                fs::write(target.join("cert.pem"), b"old cert").expect("cert");
            }
            let mut seen = None;
            let error = replace_dir_atomic_then(
                &target,
                |staging| fs::write(staging.join("cert.pem"), b"new cert"),
                || {
                    seen = Some((
                        fs::read(target.join("cert.pem"))?,
                        dir.path().join("pki.old").exists(),
                    ));
                    Err(io::Error::other("refused"))
                },
            )
            .expect_err("the last step fails");
            assert_eq!(error.to_string(), "refused");
            assert_eq!(seen, Some((b"new cert".to_vec(), had_old)));
            if had_old {
                assert_eq!(
                    fs::read(target.join("cert.pem")).expect("read"),
                    b"old cert"
                );
                assert_eq!(names(dir.path()), vec!["pki"]);
            } else {
                assert_eq!(names(dir.path()), [] as [String; 0]);
            }
        }

        let dir = TempDir::new("last-step-works");
        let target = dir.path().join("pki");
        replace_dir_atomic_then(
            &target,
            |staging| fs::write(staging.join("cert.pem"), b"new cert"),
            || Ok(()),
        )
        .expect("replace");
        assert_eq!(
            fs::read(target.join("cert.pem")).expect("read"),
            b"new cert"
        );
        assert_eq!(names(dir.path()), vec!["pki"]);
    }

    #[test]
    fn a_crash_between_the_two_renames_is_recovered() {
        let dir = TempDir::new("crash");
        let target = dir.path().join("pki");
        // The state a crash leaves: the old folder aside, the new one half built.
        let aside = dir.path().join("pki.old");
        let staging = dir.path().join("pki.new");
        fs::create_dir(&aside).expect("aside");
        fs::write(aside.join("cert.pem"), b"old cert").expect("cert");
        fs::create_dir(&staging).expect("staging");
        fs::write(staging.join("cert.pem"), b"half").expect("half");
        recover_replaced_dir(&target).expect("recover");
        assert_eq!(
            fs::read(target.join("cert.pem")).expect("read"),
            b"old cert"
        );
        assert_eq!(names(dir.path()), vec!["pki"]);
    }

    #[test]
    fn a_replace_after_a_crash_starts_from_the_recovered_folder() {
        let dir = TempDir::new("crash-then-replace");
        let target = dir.path().join("pki");
        let aside = dir.path().join("pki.old");
        fs::create_dir(&aside).expect("aside");
        fs::write(aside.join("cert.pem"), b"old cert").expect("cert");
        let error = replace_dir_atomic(&target, |_| Err(io::Error::other("fails")))
            .expect_err("the build fails");
        assert_eq!(error.to_string(), "fails");
        assert_eq!(
            fs::read(target.join("cert.pem")).expect("read"),
            b"old cert"
        );
    }
}
