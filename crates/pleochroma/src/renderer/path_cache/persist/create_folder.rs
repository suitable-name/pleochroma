//! Claiming a key folder and keeping it alive while a writer fills it.
//!
//! A claim is the rename of a prepared folder. The claimer builds `<key>.claim.<pid>.<nanos>`
//! beside the key folder (the folder, its `tiles` subfolder and `meta.json` with its own
//! heartbeat) and renames it to `<key>`. A rename cannot replace a folder that holds anything, so
//! the invariant is: **a key folder always holds `meta.json` and `tiles`**. There is no instant at
//! which a claimed key folder is empty, and so nobody can mistake it for damage and move it away
//! before its writer has written a byte.
//!
//! What is guaranteed:
//!
//! - Of any number of callers that find no folder, exactly one wins the rename; the others get
//!   [`CreateError::InUse`] and touch nothing of the winner's.
//! - A folder that is complete and valid for the key is never removed: [`CreateError::Exists`].
//! - An unfinished folder stamped within [`super::UNFINISHED_GRACE_SECS`] is never removed:
//!   [`CreateError::InUse`]. A running writer stamps its folder every [`HEARTBEAT_SECS`], so a
//!   long build is not taken for an abandoned one. A folder without readable metadata (damage;
//!   no writer of this version leaves one) counts as fresh while its own modification time is
//!   within the grace period.
//! - A folder whose `meta.json` (or, without one, modification time) cannot be read is never
//!   replaced, whatever its age: [`CreateError::Io`].
//! - Only a stale unfinished folder or an invalid one (another key, code or format version, a
//!   tile count that is not the frame's) is replaced, through `detach::remove_judged`: it is
//!   renamed away to a unique sibling name, judged again there (a folder that turned out fresh
//!   is renamed back), and only then deleted. Two callers replacing the same stale folder at the
//!   very same moment can still race on the rename; the loser of the claim that follows gets
//!   `InUse`.
//! - Claiming, moving aside and every write into a claimed folder happen under the key's lock
//!   (`generation::lock_key`), and each claim has its own identity.
//! - The prepared folder is removed on every exit that does not rename it. A process that dies
//!   in between leaves a `.claim.` or `.discard.` folder, which [`sweep_discarded_at`] deletes
//!   once it is older than the grace period.
//! - A finished folder may hold chunks above `stored_tiles` (a growth that did not end). No
//!   reader looks at them, and the next growth writes them again.

use std::{fmt, fs, io, path::Path, time::UNIX_EPOCH};

use super::{
    CACHE_FORMAT_VERSION, CODE_VERSION, CacheKey, CacheMeta, KeyFolder, META_FILE_NAME, MetaRead,
    RebuildReason, TILES_DIR_NAME,
    detach::{DISCARD_MARKER, EvictStep, Removal, remove_judged, sibling_path},
    generation::{self, generation_of, lock_key},
    read_meta_checked, tile_count_is_consistent, unix_now, within_grace, write_atomic,
};

/// The most seconds a running writer lets pass between two stamps of its folder; far below
/// [`super::UNFINISHED_GRACE_SECS`].
pub const HEARTBEAT_SECS: u64 = 60;

/// How often a claim is retried after a stale folder was cleared away and another caller won
/// the claim in between.
const CLAIM_ATTEMPTS: u32 = 3;

/// The name part of a folder a caller prepares before it claims the key folder by renaming it.
const CLAIM_MARKER: &str = ".claim.";

/// Why a key folder could not be created.
#[derive(Debug)]
pub enum CreateError {
    /// Another process holds the folder: an unfinished one stamped less than
    /// [`super::UNFINISHED_GRACE_SECS`] ago, or one just claimed. Nothing was touched; the caller
    /// renders without persisting.
    InUse,
    /// A finished cache valid for the key is already there. Nothing was touched; the caller loads
    /// it (or renders without persisting).
    Exists,
    /// A file operation failed.
    Io(io::Error),
}

impl CreateError {
    /// `true` for [`CreateError::InUse`].
    #[must_use]
    pub const fn is_in_use(&self) -> bool {
        matches!(self, Self::InUse)
    }

    /// `true` for [`CreateError::Exists`].
    #[must_use]
    pub const fn is_exists(&self) -> bool {
        matches!(self, Self::Exists)
    }
}

impl fmt::Display for CreateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InUse => f.write_str("another process is writing this cache"),
            Self::Exists => f.write_str("a finished cache of this key is already there"),
            Self::Io(error) => write!(f, "file error: {error}"),
        }
    }
}

impl std::error::Error for CreateError {}

impl From<io::Error> for CreateError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// What an existing folder of the key is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Existing {
    /// A finished cache valid for the key.
    Finished,
    /// Possibly being written right now.
    Fresh,
    /// Stale or invalid: may be replaced.
    Replaceable,
    /// Its metadata could not be read: nothing is known about it, so it stays.
    Unreadable(io::ErrorKind),
}

/// Seconds since the epoch of the last modification of `dir`; `None` when it cannot be read.
fn modified_unix(dir: &Path) -> Option<u64> {
    let modified = fs::metadata(dir).ok()?.modified().ok()?;
    Some(modified.duration_since(UNIX_EPOCH).ok()?.as_secs())
}

/// Judges the existing folder `dir` of `key` at `now`.
fn judge(dir: &Path, key: &CacheKey, now: u64) -> Existing {
    let meta = match read_meta_checked(dir) {
        MetaRead::Ok(meta) => meta,
        MetaRead::Unreadable(kind) => return Existing::Unreadable(kind),
        MetaRead::Missing | MetaRead::Malformed => return judge_without_meta(dir, now),
    };
    if meta.complete {
        let valid = meta.key == key.to_string()
            && meta.code_version == CODE_VERSION
            && meta.format_version == CACHE_FORMAT_VERSION
            && tile_count_is_consistent(&meta);
        return if valid {
            Existing::Finished
        } else {
            Existing::Replaceable
        };
    }
    if within_grace(now, meta.last_used_unix) {
        Existing::Fresh
    } else {
        Existing::Replaceable
    }
}

/// Judges a folder without usable metadata: a claimed folder always holds `meta.json`, so this
/// is damage, but one touched just now may still be a folder in the middle of being moved.
fn judge_without_meta(dir: &Path, now: u64) -> Existing {
    match fs::metadata(dir).and_then(|metadata| metadata.modified()) {
        Ok(modified) => match modified.duration_since(UNIX_EPOCH) {
            Ok(since) if within_grace(now, since.as_secs()) => Existing::Fresh,
            _ => Existing::Replaceable,
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => Existing::Replaceable,
        Err(error) => Existing::Unreadable(error.kind()),
    }
}

/// The I/O error that stands for a folder whose state could not be read.
fn unreadable_error(kind: io::ErrorKind) -> io::Error {
    io::Error::new(
        kind,
        "the cache metadata could not be read, the folder is kept",
    )
}

/// The error that stands for a folder that must not be replaced.
fn refusal(existing: Existing) -> CreateError {
    match existing {
        Existing::Finished => CreateError::Exists,
        Existing::Fresh | Existing::Replaceable => CreateError::InUse,
        Existing::Unreadable(kind) => CreateError::Io(unreadable_error(kind)),
    }
}

/// Removes the replaceable folder `dir` of a claim that holds the key's lock. A folder that
/// vanished is fine. A folder that is not replaceable, also after the move, is refused.
fn clear_away(
    dir: &Path,
    key: &CacheKey,
    now: u64,
    step: &mut dyn FnMut(EvictStep, &Path) -> bool,
) -> Result<(), CreateError> {
    let replaceable = |path: &Path| match judge(path, key, now) {
        Existing::Replaceable => Ok(()),
        other => Err(other),
    };
    match remove_judged(dir, None, &replaceable, step) {
        Removal::Removed | Removal::Gone => Ok(()),
        Removal::Kept(existing) => Err(refusal(existing)),
        Removal::Stopped => Err(CreateError::InUse),
        Removal::NotMoved(error) => Err(CreateError::Io(error)),
        // The key's path is free, so the claim goes on; the leftover is swept later.
        Removal::NotDeleted(error) => {
            tracing::warn!(folder = %dir.display(), %error, "path cache: could not delete a replaced folder");
            Ok(())
        }
    }
}

/// What `KeyFolder::open` does with a folder that has no `meta.json`: `None` when its own
/// modification time is within the grace period (a folder being moved or written; it stays),
/// else the folder is moved aside, looked at again there, and deleted when it still has no
/// metadata. Returns `reason` either way.
pub(in crate::renderer::path_cache) fn clear_without_meta(
    dir: &Path,
    now: u64,
    reason: RebuildReason,
) -> RebuildReason {
    if modified_unix(dir).is_some_and(|modified| within_grace(now, modified)) {
        return RebuildReason::Incomplete;
    }
    discard_if(dir, reason, |moved| {
        matches!(read_meta_checked(moved), MetaRead::Missing)
            && modified_unix(moved).is_some_and(|modified| !within_grace(now, modified))
    })
}

/// Deletes the key folder `dir` for `reason` through `detach::remove_judged`, with `wrong`
/// saying whether a folder is still the defective one. A folder another process replaced
/// between the caller's look and the move stays. Returns `reason`.
pub(in crate::renderer::path_cache) fn discard_if(
    dir: &Path,
    reason: RebuildReason,
    wrong: impl Fn(&Path) -> bool,
) -> RebuildReason {
    let lock = match lock_key(dir) {
        Ok(lock) => lock,
        Err(error) => {
            tracing::warn!(folder = %dir.display(), %error, "path cache: could not lock a folder, keeping it");
            return reason;
        }
    };
    let still_wrong = |path: &Path| if wrong(path) { Ok(()) } else { Err(()) };
    let outcome = remove_judged(dir, Some(lock), &still_wrong, &mut |at, _| {
        if at == EvictStep::Judged {
            tracing::warn!(folder = %dir.display(), %reason, "path cache: discarding the cache, it will be rebuilt");
        }
        true
    });
    match outcome {
        Removal::NotMoved(error) => {
            tracing::warn!(folder = %dir.display(), %error, "path cache: could not move a folder aside, keeping it");
        }
        Removal::NotDeleted(error) => {
            tracing::warn!(folder = %dir.display(), %error, "path cache: could not delete a discarded folder");
        }
        Removal::Removed | Removal::Gone | Removal::Kept(()) | Removal::Stopped => {}
    }
    reason
}

/// `true` when `name` is `<key hex><marker><pid>.<nanos>` and the clock in it is `now` minus the
/// grace period or older.
fn is_stale_leftover(name: &str, marker: &str, now: u64) -> bool {
    let Some((key, rest)) = name.split_once(marker) else {
        return false;
    };
    let Some((pid, nanos)) = rest.split_once('.') else {
        return false;
    };
    let Ok(nanos) = nanos.parse::<u128>() else {
        return false;
    };
    CacheKey::from_hex(key).is_some()
        && pid.parse::<u32>().is_ok()
        && !within_grace(
            now,
            u64::try_from(nanos / 1_000_000_000).unwrap_or(u64::MAX),
        )
}

/// Deletes the `<key>.discard.<pid>.<nanos>` and `<key>.claim.<pid>.<nanos>` folders under
/// `root` that were created more than [`super::UNFINISHED_GRACE_SECS`] before `now` (Unix
/// seconds) and returns how many it deleted.
///
/// A cleaner that crashed between the rename and the delete, or a claimer that crashed before
/// its rename, leaves such a folder; the age is the clock in the name. Only names of that exact
/// form are looked at, so other files stay. A leftover whose metadata cannot be read stays too:
/// nothing is known about it.
#[must_use]
pub(in crate::renderer::path_cache) fn sweep_discarded_at(root: &Path, now: u64) -> usize {
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if ![DISCARD_MARKER, CLAIM_MARKER]
            .iter()
            .any(|marker| is_stale_leftover(&name, marker, now))
        {
            continue;
        }
        if let MetaRead::Unreadable(kind) = read_meta_checked(&entry.path()) {
            tracing::warn!(folder = %entry.path().display(), ?kind, "path cache: a leftover folder could not be read, keeping it");
            continue;
        }
        match fs::remove_dir_all(entry.path()) {
            Ok(()) => removed += 1,
            Err(error) => {
                tracing::warn!(folder = %entry.path().display(), %error, "path cache: could not delete a leftover folder");
            }
        }
    }
    removed
}

/// What eviction did with one planned key folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::renderer::path_cache) enum Eviction {
    /// The folder was deleted.
    Deleted,
    /// The folder was gone before eviction got to it.
    Gone,
    /// The folder is a live generation (a writer is active, or it was used or replaced since the
    /// scan): it was put back untouched.
    Skipped,
    /// A file operation failed, or the process stopped in the middle (a test hook).
    Failed,
}

/// What the scan saw of a folder it planned to evict.
#[derive(Clone, Copy, Debug)]
pub(in crate::renderer::path_cache) struct Planned<'a> {
    /// The last-used time it listed.
    pub last_used_unix: u64,
    /// The claim identity it listed.
    pub generation: Option<&'a str>,
}

/// `true` when the folder `moved` may be deleted: it is the generation the scan planned, no
/// writer is active in it and it was not used since the scan.
fn evictable(moved: &Path, key: &CacheKey, planned: Planned<'_>, now: u64) -> bool {
    if generation_of(moved).as_deref() != planned.generation
        || matches!(
            judge(moved, key, now),
            Existing::Fresh | Existing::Unreadable(_)
        )
    {
        return false;
    }
    match read_meta_checked(moved) {
        // Used (stamped) after the scan: a reader or a newer writer, not the planned generation.
        MetaRead::Ok(meta) => meta.last_used_unix <= planned.last_used_unix,
        MetaRead::Unreadable(_) => false,
        MetaRead::Missing | MetaRead::Malformed => true,
    }
}

/// Why a clearing left a folder in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::renderer::path_cache) enum ClearKept {
    /// Another process may be writing it.
    InUse,
    /// It is not the generation the clearing listed.
    Replaced,
    /// Its state could not be read.
    Unreadable(io::ErrorKind),
}

/// Removes the key folder `dir` for the manual clear, if it still is the generation `listed` and
/// nobody may be writing it. `step` is called at each [`EvictStep`] with the folder's path.
pub(in crate::renderer::path_cache) fn clear_folder(
    dir: &Path,
    key: &CacheKey,
    listed: Option<&str>,
    now: u64,
    step: &mut dyn FnMut(EvictStep, &Path) -> bool,
) -> Removal<ClearKept> {
    if !step(EvictStep::BeforeDetach, dir) {
        return Removal::Stopped;
    }
    let lock = match lock_key(dir) {
        Ok(lock) => lock,
        Err(error) => return Removal::NotMoved(error),
    };
    let safe = |path: &Path| {
        if generation_of(path).as_deref() != listed {
            return Err(ClearKept::Replaced);
        }
        match judge(path, key, now) {
            Existing::Finished | Existing::Replaceable => Ok(()),
            Existing::Fresh => Err(ClearKept::InUse),
            Existing::Unreadable(kind) => Err(ClearKept::Unreadable(kind)),
        }
    };
    remove_judged(dir, Some(lock), &safe, step)
}

/// Evicts the key folder `dir` that a scan listed as `planned`.
///
/// Under the key's lock the folder is renamed to a unique `<key>.discard.<pid>.<nanos>` sibling
/// and judged there, not on the scan: another generation, an unfinished folder stamped within the
/// grace period (an active writer), a folder used since the scan and one whose metadata cannot be
/// read are put back untouched; only then is the moved folder deleted, and only that path. A
/// process that dies in between leaves a `.discard.` folder that [`sweep_discarded_at`] deletes
/// once it is older than the grace period. `step` is called at each [`EvictStep`] and a `false`
/// stops the eviction there.
pub(in crate::renderer::path_cache) fn evict_folder(
    dir: &Path,
    key: &CacheKey,
    planned: Planned<'_>,
    now: u64,
    step: &mut dyn FnMut(EvictStep) -> bool,
) -> Eviction {
    if !step(EvictStep::BeforeDetach) {
        return Eviction::Failed;
    }
    let lock = match lock_key(dir) {
        Ok(lock) => lock,
        Err(error) => {
            tracing::warn!(folder = %dir.display(), %error, "path cache: could not lock a folder for eviction, keeping it");
            return Eviction::Failed;
        }
    };
    if !dir.is_dir() {
        return Eviction::Gone;
    }
    let still_planned = |path: &Path| {
        if evictable(path, key, planned, now) {
            Ok(())
        } else {
            Err(())
        }
    };
    match remove_judged(dir, Some(lock), &still_planned, &mut |at, _| step(at)) {
        Removal::Removed => Eviction::Deleted,
        Removal::Gone => Eviction::Gone,
        Removal::Kept(()) => Eviction::Skipped,
        Removal::Stopped => Eviction::Failed,
        Removal::NotMoved(error) => {
            tracing::warn!(folder = %dir.display(), %error, "path cache: could not move a folder aside for eviction, keeping it");
            Eviction::Failed
        }
        Removal::NotDeleted(error) => {
            tracing::warn!(folder = %dir.display(), %error, "path cache: could not delete an evicted folder");
            Eviction::Failed
        }
    }
}

/// Builds the prepared folder `claim`: the folder, its `tiles` subfolder, `meta.json` and the
/// identity of the claim, which is returned.
fn prepare_claim(claim: &Path, meta: &CacheMeta) -> io::Result<String> {
    fs::create_dir(claim)?;
    fs::create_dir(claim.join(TILES_DIR_NAME))?;
    write_atomic(&claim.join(META_FILE_NAME), meta.to_json().as_bytes())?;
    generation::write_new(claim)
}

/// Deletes a prepared folder that was not renamed (a folder that is not there is fine).
fn remove_prepared(claim: &Path) {
    if let Err(error) = fs::remove_dir_all(claim)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(folder = %claim.display(), %error, "path cache: could not delete an unused claim folder");
    }
}

/// Renames the prepared folder `claim` to `dir`. When the rename fails with `dir` present, the
/// existing folder is judged: a finished one is `Exists`, a fresh one `InUse`, a replaceable one
/// is cleared away and the rename tried again, up to [`CLAIM_ATTEMPTS`] times.
fn claim_by_rename(
    claim: &Path,
    dir: &Path,
    key: &CacheKey,
    now: u64,
    step: &mut dyn FnMut(EvictStep, &Path) -> bool,
) -> Result<(), CreateError> {
    let mut attempts = 0;
    loop {
        let Err(error) = fs::rename(claim, dir) else {
            return Ok(());
        };
        if fs::symlink_metadata(dir).is_err() {
            return Err(CreateError::Io(error));
        }
        attempts += 1;
        let existing = judge(dir, key, now);
        if existing != Existing::Replaceable || attempts >= CLAIM_ATTEMPTS {
            return Err(refusal(existing));
        }
        clear_away(dir, key, now, step)?;
    }
}

impl KeyFolder {
    /// Creates an unfinished cache folder for `meta`, claiming the key folder: the folder is
    /// prepared with its `tiles` folder and `meta.json` and renamed to the key.
    ///
    /// See the module documentation for what is guaranteed.
    ///
    /// # Errors
    ///
    /// [`CreateError::InUse`] when another process holds the folder, [`CreateError::Exists`] when
    /// a finished valid cache is there (both leave everything untouched), [`CreateError::Io`]
    /// when the folder or `meta.json` cannot be written.
    pub fn create(root: &Path, key: &CacheKey, meta: CacheMeta) -> Result<Self, CreateError> {
        Self::create_at(root, key, meta, unix_now())
    }

    /// [`Self::create`] with the clock `now` (Unix seconds) given.
    ///
    /// # Errors
    ///
    /// As [`Self::create`].
    pub fn create_at(
        root: &Path,
        key: &CacheKey,
        meta: CacheMeta,
        now: u64,
    ) -> Result<Self, CreateError> {
        Self::create_at_observed(root, key, meta, now, &mut |_, _| true, &mut |_| {})
    }

    /// [`Self::create_at`] with the hooks of the tests: `step` is called at each point of the
    /// removal of a replaced folder, and `on_claimed` with the key folder right after the rename
    /// made it visible, before the folder is returned.
    ///
    /// # Errors
    ///
    /// As [`Self::create`].
    pub(in crate::renderer::path_cache) fn create_at_observed(
        root: &Path,
        key: &CacheKey,
        mut meta: CacheMeta,
        now: u64,
        step: &mut dyn FnMut(EvictStep, &Path) -> bool,
        on_claimed: &mut dyn FnMut(&Path),
    ) -> Result<Self, CreateError> {
        fs::create_dir_all(root)?;
        let dir = Self::folder_path(root, key);
        meta.complete = false;
        meta.stored_tiles = 0;
        meta.size_bytes = 0;
        let claim = sibling_path(&dir, CLAIM_MARKER);
        let generation = match prepare_claim(&claim, &meta) {
            Ok(generation) => Some(generation),
            Err(error) => {
                remove_prepared(&claim);
                return Err(CreateError::Io(error));
            }
        };
        let claimed = lock_key(&dir)
            .map_err(CreateError::Io)
            .and_then(|_lock| claim_by_rename(&claim, &dir, key, now, step));
        if claimed.is_err() {
            remove_prepared(&claim);
        }
        claimed?;
        on_claimed(&dir);
        Ok(Self {
            dir,
            meta,
            generation,
        })
    }

    /// Stamps the folder as alive at `now` when the last stamp is [`HEARTBEAT_SECS`] old or more;
    /// returns whether it wrote. A writer calls it after every tile, so the cost is one small
    /// write a minute.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when `meta.json` cannot be written.
    pub fn heartbeat_at(&mut self, now: u64) -> io::Result<bool> {
        if now.saturating_sub(self.meta.last_used_unix) < HEARTBEAT_SECS {
            return Ok(false);
        }
        self.mark_used_at(now)?;
        Ok(true)
    }

    /// [`Self::heartbeat_at`] at the current time.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when `meta.json` cannot be written.
    pub fn heartbeat(&mut self) -> io::Result<bool> {
        self.heartbeat_at(unix_now())
    }
}
