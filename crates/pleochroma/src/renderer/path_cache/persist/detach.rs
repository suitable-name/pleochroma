//! Removing a key folder: move it aside, look at it again, delete only what was judged.
//!
//! This is the one way a key folder is removed (replacement by a claim, discard on load,
//! eviction and the manual clear). A folder is judged where it is, renamed to a unique
//! `.discard.` sibling, judged again there, and only then deleted. A folder that turns out not
//! removable is renamed back; when that fails it stays as a leftover and is never deleted here.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// The name part of a folder moved aside before it is deleted.
pub(super) const DISCARD_MARKER: &str = ".discard.";

/// The points of a removal a test can act at, or stop at as if the process died there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::renderer::path_cache) enum EvictStep {
    /// Before the key's lock is taken (eviction and clear); a hook may change the folder here.
    BeforeDetach,
    /// The folder was judged removable where it is and is not moved yet.
    BeforeRename,
    /// The folder is moved to its unique `.discard.` name and not judged there yet.
    Detached,
    /// The moved folder was judged removable and is not deleted yet.
    Judged,
}

/// What a removal did; `K` says why a folder stayed.
#[derive(Debug)]
pub(in crate::renderer::path_cache) enum Removal<K> {
    /// The folder was deleted.
    Removed,
    /// There was no folder.
    Gone,
    /// The folder is not removable: it is at its path, or in a `.discard.` leftover when its
    /// path was taken meanwhile.
    Kept(K),
    /// A test hook stopped the removal.
    Stopped,
    /// The folder could not be moved aside (or locked) and is untouched.
    NotMoved(io::Error),
    /// The folder was moved aside and could not be deleted.
    NotDeleted(io::Error),
}

/// A sibling name of `dir` nobody else uses: `marker`, the process id and the clock in
/// nanoseconds.
pub(super) fn sibling_path(dir: &Path, marker: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let mut name = dir.as_os_str().to_owned();
    name.push(format!("{marker}{}.{nanos}", std::process::id()));
    PathBuf::from(name)
}

/// Renames `moved` back to `dir`.
///
/// When that fails (the path holds another folder now) `moved` stays where it is: it was judged
/// not removable, so nothing deletes it here. `sweep_discarded_at` takes it once the grace
/// period is over, unless its metadata cannot be read.
pub(in crate::renderer::path_cache) fn put_back(moved: &Path, dir: &Path) {
    if let Err(error) = fs::rename(moved, dir) {
        tracing::warn!(folder = %moved.display(), %error, "path cache: could not put a folder back, leaving it for the sweep");
    }
}

/// Removes the folder `dir` if `judge` accepts it both where it is and after it was moved aside.
///
/// The caller holds the key's lock. A `lock` handed in is released once the moved folder is
/// judged, before the deletion. `step` is called at each [`EvictStep`] after
/// [`EvictStep::BeforeDetach`] with the path the folder has then; `false` stops the removal.
pub(super) fn remove_judged<K>(
    dir: &Path,
    lock: Option<fs::File>,
    judge: &dyn Fn(&Path) -> Result<(), K>,
    step: &mut dyn FnMut(EvictStep, &Path) -> bool,
) -> Removal<K> {
    if fs::symlink_metadata(dir).is_err_and(|error| error.kind() == io::ErrorKind::NotFound) {
        return Removal::Gone;
    }
    if let Err(kept) = judge(dir) {
        return Removal::Kept(kept);
    }
    if !step(EvictStep::BeforeRename, dir) {
        return Removal::Stopped;
    }
    let moved = sibling_path(dir, DISCARD_MARKER);
    match fs::rename(dir, &moved) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Removal::Gone,
        Err(error) => return Removal::NotMoved(error),
    }
    if !step(EvictStep::Detached, &moved) {
        return Removal::Stopped;
    }
    if let Err(kept) = judge(&moved) {
        put_back(&moved, dir);
        return Removal::Kept(kept);
    }
    drop(lock);
    if !step(EvictStep::Judged, &moved) {
        return Removal::Stopped;
    }
    match fs::remove_dir_all(&moved) {
        Ok(()) => Removal::Removed,
        Err(error) => Removal::NotDeleted(error),
    }
}
