//! The folder the coverage scan reads, prepared once and published atomically.
//!
//! The scan takes one root, but the theme, the palette and the kit widgets live in
//! `crates/pleochroma-ui-kit/ui` and only stubs that re-export them are left under this crate's
//! `ui/`. The scan root is therefore a copy of this crate's `.slint` files with the kit's files
//! at the same relative paths, which keeps the file keys of the allow list
//! (`components/kit/table.slint|*`) as they were. The copy is named after a hash of its content,
//! so a file removed from both sources is simply not part of the next content.
//!
//! The run reads its copy only at its end, so two operating system locks guard it, both of
//! which end by themselves when a process dies:
//!
//! - the preparation lock in the parent folder is held while a start publishes and cleans up,
//!   so only one process at a time touches staging folders, and each one it finds is dead;
//! - the use lock inside each published folder is shared by every process that reads it and
//!   held until that process ends. A clean-up removes a folder only when it gets this lock
//!   alone.
//!
//! A folder of the final name is always whole: it is built beside and renamed into place, and it
//! is renamed away before it is deleted. Every read, write, lock and rename error is returned.

use pleochroma_solid::mesh_cache::fnv1a_64;
use std::{
    collections::{BTreeMap, btree_map::Entry},
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
};

/// A file of the copy: its path relative to the scan root, and its bytes.
pub type Files = BTreeMap<PathBuf, Vec<u8>>;

/// Writes one file of the copy (swapped in by a test to make the copy fail).
pub type Writer<'a> = &'a dyn Fn(&Path, &[u8]) -> io::Result<()>;

/// The lock file of the parent folder, held while a start publishes and cleans up.
const PREPARE_LOCK: &str = "coverage-ui.lock";
/// The lock file of a published folder, written last and held by every run that reads it.
const USE_LOCK: &str = ".in-use.lock";
/// How the name of every folder of this module begins.
const PREFIX: &str = "coverage-ui-";

/// The published copy, kept from being removed for as long as this value lives.
#[derive(Debug)]
pub struct ScanRoot {
    path: PathBuf,
    _in_use: File,
}

impl ScanRoot {
    /// The folder that holds the copy.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Adds the `.slint` files under `dir` (keyed relative to `base`) to `files`; a file `files`
/// already holds keeps its first content.
fn collect_slint(base: &Path, dir: &Path, files: &mut Files) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry
            .map_err(|e| format!("cannot list {}: {e}", dir.display()))?
            .path();
        if path.is_dir() {
            collect_slint(base, &path, files)?;
        } else if path.extension().is_some_and(|ext| ext == "slint") {
            let relative = path.strip_prefix(base).unwrap_or(&path).to_path_buf();
            if let Entry::Vacant(slot) = files.entry(relative) {
                let bytes =
                    fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
                slot.insert(bytes);
            }
        }
    }
    Ok(())
}

/// The app's and the kit's `.slint` files; the kit's file wins where both hold one path.
fn files_of(ui: &Path, kit: &Path) -> Result<Files, String> {
    let mut files = Files::new();
    collect_slint(kit, kit, &mut files)?;
    collect_slint(ui, ui, &mut files)?;
    Ok(files)
}

/// The FNV-1a hash of the paths and bytes of `files`, in path order.
fn content_hash(files: &Files) -> u64 {
    fnv1a_64(files.iter().flat_map(|(path, bytes)| {
        let name = path.to_string_lossy().into_owned().into_bytes();
        name.into_iter()
            .chain((bytes.len() as u64).to_le_bytes())
            .chain(bytes.iter().copied())
    }))
}

/// Publishes `files` as `<parent>/coverage-ui-<hash>` and holds that folder.
///
/// A whole folder of the same name already holds the same content and is reused. Folders that
/// no run uses are removed.
///
/// # Errors
///
/// Any open, lock, write, create, rename or removal failure, with its path; an unfinished copy
/// is removed.
pub fn publish(files: &Files, parent: &Path, write: Writer<'_>) -> Result<ScanRoot, String> {
    let lock_path = parent.join(PREPARE_LOCK);
    let prepare = File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|e| format!("cannot open {}: {e}", lock_path.display()))?;
    prepare
        .lock()
        .map_err(|e| format!("cannot lock {}: {e}", lock_path.display()))?;

    let name = format!("{PREFIX}{:016x}", content_hash(files));
    let target = parent.join(&name);
    remove_unused(parent, &target)?;
    if !target.is_dir() {
        build_whole(files, &parent.join(format!("{name}.tmp")), &target, write)?;
    }

    let use_path = target.join(USE_LOCK);
    let in_use = File::open(&use_path)
        .map_err(|e| format!("cannot open {}: {e}", use_path.display()))?;
    in_use
        .lock_shared()
        .map_err(|e| format!("cannot lock {}: {e}", use_path.display()))?;
    drop(prepare);
    Ok(ScanRoot {
        path: target,
        _in_use: in_use,
    })
}

/// Builds the copy in `staging`, writes the use lock last and renames it to `target`.
fn build_whole(
    files: &Files,
    staging: &Path,
    target: &Path,
    write: Writer<'_>,
) -> Result<(), String> {
    let built = build(files, staging, write).and_then(|()| {
        let lock_path = staging.join(USE_LOCK);
        fs::write(&lock_path, b"")
            .map_err(|e| format!("cannot write {}: {e}", lock_path.display()))?;
        fs::rename(staging, target)
            .map_err(|e| format!("cannot publish {}: {e}", target.display()))
    });
    if built.is_err() {
        // The first error is the one to report; the next start removes what stays.
        remove_dir_if_present(staging).ok();
    }
    built
}

fn build(files: &Files, root: &Path, write: Writer<'_>) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|e| format!("cannot create {}: {e}", root.display()))?;
    for (relative, bytes) in files {
        let path = root.join(relative);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)
                .map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
        }
        write(&path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    Ok(())
}

fn remove_dir_if_present(dir: &Path) -> Result<(), String> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("cannot remove {}: {e}", dir.display())),
    }
}

/// Removes the folders of this module under `parent` that nobody uses; called under the
/// preparation lock. `keep` stays when it is whole.
///
/// Unfinished and put-away folders go first, so that the name `<name>.gone` is free afterwards.
/// A foreign folder or file is not touched.
fn remove_unused(parent: &Path, keep: &Path) -> Result<(), String> {
    let entries =
        fs::read_dir(parent).map_err(|e| format!("cannot read {}: {e}", parent.display()))?;
    let mut leftovers = Vec::new();
    let mut published = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot list {}: {e}", parent.display()))?;
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        let path = entry.path();
        if !name.starts_with(PREFIX) || !path.is_dir() {
            continue;
        }
        if name.contains(".tmp") || name.contains(".gone") {
            leftovers.push(path);
        } else {
            published.push(path);
        }
    }
    for folder in &leftovers {
        remove_dir_if_present(folder)?;
    }
    for folder in &published {
        if is_unused(folder, keep)? {
            put_away(folder)?;
        }
    }
    Ok(())
}

/// Whether the published `folder` can go: it has no use lock (an older harness made it, or it
/// is half deleted), or it is not `keep` and no run holds it.
///
/// The lock file is closed again on return, which a later rename of the folder needs.
fn is_unused(folder: &Path, keep: &Path) -> Result<bool, String> {
    let lock_path = folder.join(USE_LOCK);
    let lock = match File::open(&lock_path) {
        Ok(lock) => lock,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(e) => return Err(format!("cannot open {}: {e}", lock_path.display())),
    };
    if folder == keep {
        return Ok(false);
    }
    match lock.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(e)) => Err(format!("cannot lock {}: {e}", lock_path.display())),
    }
}

/// Renames `folder` out of the way and removes it, so no half-deleted folder keeps its name.
fn put_away(folder: &Path) -> Result<(), String> {
    let mut gone = folder.as_os_str().to_owned();
    gone.push(".gone");
    let gone = PathBuf::from(gone);
    fs::rename(folder, &gone).map_err(|e| format!("cannot rename {}: {e}", folder.display()))?;
    remove_dir_if_present(&gone)
}

/// The scan root of `pleochroma-cut`: its `ui` folder over the kit's, published under `parent`.
///
/// # Errors
///
/// A source folder or file that cannot be read, or any failure of [`publish`].
pub fn scan_root(manifest: &Path, parent: &Path) -> Result<ScanRoot, String> {
    let kit = manifest.join("../../crates/pleochroma-ui-kit/ui");
    let files = files_of(&manifest.join("ui"), &kit)?;
    publish(&files, parent, &|path, bytes| fs::write(path, bytes))
}

#[cfg(test)]
mod tests;
