//! The disk limit of the path cache and its least-recently-used eviction (guide section 8.9).
//!
//! Only folders named like a [`CacheKey`] (32 lowercase hex digits) are ever looked at or deleted,
//! so a root that holds other files is safe (the one exception: `<key hex>.discard.<pid>.<nanos>`
//! and `<key hex>.claim.<pid>.<nanos>` leftovers of a crashed replacement or claim, which
//! `enforce_limit` sweeps; an eviction itself moves a folder to a `.discard.` name first, see
//! [`enforce_limit_report`]). The eviction order is the `meta.json` last-used time
//! (oldest first), ties broken by the key hex, so it is the same on every run.

use std::{fs, io, path::Path};

use super::{
    key::CacheKey,
    persist::{
        ClearKept, EvictStep, Eviction, KeyFolder, MetaRead, Planned, Removal, clear_folder,
        evict_folder, folder_size, generation_of, read_meta_checked, sweep_discarded_at, unix_now,
    },
};

/// What an eviction pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EvictionReport {
    /// The keys deleted, in deletion order.
    pub evicted: Vec<String>,
    /// The keys left in place because a writer is active in them or they are a newer generation
    /// than the scan saw.
    pub skipped: Vec<String>,
    /// The bytes those skipped folders hold: the total may stay above the limit by this much.
    pub skipped_bytes: u64,
}

/// The default disk limit: 50 GB (decimal, as the `path_cache_disk_limit_gb` setting is read).
pub const DEFAULT_DISK_LIMIT_BYTES: u64 = 50_000_000_000;

/// One cache folder, as the eviction sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CacheEntry {
    /// The key as 32 lowercase hex digits (the folder name).
    pub key: String,
    /// Bytes on disk.
    pub size_bytes: u64,
    /// Last use in Unix seconds; 0 for a folder whose metadata is missing or malformed, the time
    /// of the scan for one whose metadata could not be read.
    pub last_used_unix: u64,
    /// The identity of the claim the folder held at the scan; `None` when it holds none.
    pub generation: Option<String>,
}

/// Lists the cache folders under `root`, sorted by key; a missing root is empty.
///
/// # Errors
///
/// Returns the I/O error when the root exists but cannot be listed.
pub fn scan(root: &Path) -> io::Result<Vec<CacheEntry>> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                tracing::warn!(%error, "path cache: skipped an unreadable entry while scanning");
                continue;
            }
        };
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if CacheKey::from_hex(&name).is_none() || !entry.path().is_dir() {
            continue;
        }
        let folder = entry.path();
        // Read first: a replacement during the scan then does not match at eviction.
        let generation = generation_of(&folder);
        let (size_bytes, last_used_unix) = match read_meta_checked(&folder) {
            MetaRead::Ok(meta) => {
                let size = if meta.complete && meta.size_bytes > 0 {
                    meta.size_bytes
                } else {
                    folder_size(&folder)
                };
                (size, meta.last_used_unix)
            }
            // A folder whose metadata could not be read may be a finished cache: it counts as
            // used now, so a readable cache goes before it.
            MetaRead::Unreadable(_) => (folder_size(&folder), unix_now()),
            MetaRead::Missing | MetaRead::Malformed => (folder_size(&folder), 0),
        };
        out.push(CacheEntry {
            key: name,
            size_bytes,
            last_used_unix,
            generation,
        });
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(out)
}

/// The total bytes of the cache folders under `root`.
///
/// # Errors
///
/// Returns the I/O error when the root cannot be listed.
pub fn total_size(root: &Path) -> io::Result<u64> {
    Ok(scan(root)?.iter().map(|entry| entry.size_bytes).sum())
}

/// The keys to delete so the total fits `limit_bytes`, in the order to delete them.
///
/// Oldest last-used time first, ties by key hex. The `protect` key (the cache just written) is
/// never chosen, so the result may still exceed the limit when that one cache alone does.
#[must_use]
pub fn plan_eviction(
    entries: &[CacheEntry],
    limit_bytes: u64,
    protect: Option<&str>,
) -> Vec<String> {
    let mut total: u64 = entries.iter().map(|entry| entry.size_bytes).sum();
    let mut order: Vec<&CacheEntry> = entries.iter().collect();
    order.sort_by(|a, b| {
        a.last_used_unix
            .cmp(&b.last_used_unix)
            .then_with(|| a.key.cmp(&b.key))
    });
    let mut evict = Vec::new();
    for entry in order {
        if total <= limit_bytes {
            break;
        }
        if protect == Some(entry.key.as_str()) {
            continue;
        }
        total = total.saturating_sub(entry.size_bytes);
        evict.push(entry.key.clone());
    }
    evict
}

/// Deletes least-recently-used caches under `root` until the total fits `limit_bytes`.
///
/// Returns the evicted keys in deletion order; see [`enforce_limit_report`] for what was left in
/// place.
///
/// # Errors
///
/// Returns the I/O error when the root cannot be listed.
pub fn enforce_limit(
    root: &Path,
    limit_bytes: u64,
    protect: Option<&CacheKey>,
) -> io::Result<Vec<String>> {
    Ok(enforce_limit_report(root, limit_bytes, protect)?.evicted)
}

/// [`enforce_limit`] with the report of what it did.
///
/// A folder is not deleted in place. It is renamed to a unique `.discard.` name first (the
/// per-key claim: the rename is atomic and exclusive), and ownership, freshness, completion and
/// generation are judged on the moved folder, not on the scan: the folder of an active writer
/// (unfinished and stamped within the grace period), a folder used since the scan, and one whose
/// metadata cannot be read are put back untouched and reported as skipped, with their bytes. The
/// pass then plans again over what is left, so a skipped folder does not stop it from freeing
/// the space with other caches. It also deletes the `<key>.discard.*` and `<key>.claim.*`
/// leftovers of a crashed replacement, claim or eviction older than the unfinished-folder grace
/// period (`persist::sweep_discarded_at`).
///
/// # Errors
///
/// Returns the I/O error when the root cannot be listed.
pub fn enforce_limit_report(
    root: &Path,
    limit_bytes: u64,
    protect: Option<&CacheKey>,
) -> io::Result<EvictionReport> {
    enforce_limit_at(root, limit_bytes, protect, unix_now(), &mut |_, _| true)
}

/// [`enforce_limit_report`] at the Unix time `now`, calling `step` with the key and each point of
/// an eviction (a `false` stops that eviction there, as if the process died).
pub(super) fn enforce_limit_at(
    root: &Path,
    limit_bytes: u64,
    protect: Option<&CacheKey>,
    now: u64,
    step: &mut dyn FnMut(&CacheKey, EvictStep) -> bool,
) -> io::Result<EvictionReport> {
    // Folders a crashed `KeyFolder::create` or eviction left moved aside
    // (`<key>.discard.<pid>.<nanos>`).
    let swept = sweep_discarded_at(root, now);
    if swept > 0 {
        tracing::info!(swept, "path cache: deleted leftovers of replaced folders");
    }
    let mut entries = scan(root)?;
    let protect = protect.map(ToString::to_string);
    let mut report = EvictionReport::default();
    let mut limit = limit_bytes;
    loop {
        let mut skipped_now = Vec::new();
        for key in plan_eviction(&entries, limit, protect.as_deref()) {
            let Some(parsed) = CacheKey::from_hex(&key) else {
                continue;
            };
            let Some(entry) = entries.iter().find(|entry| entry.key == key) else {
                continue;
            };
            let dir = KeyFolder::folder_path(root, &parsed);
            let planned = Planned {
                last_used_unix: entry.last_used_unix,
                generation: entry.generation.as_deref(),
            };
            let outcome = evict_folder(&dir, &parsed, planned, now, &mut |at| step(&parsed, at));
            match outcome {
                Eviction::Deleted => {
                    tracing::info!(key = %key, "path cache: evicted to stay under the disk limit");
                    report.evicted.push(key);
                }
                Eviction::Skipped => {
                    tracing::info!(key = %key, "path cache: not evicted, a writer or a newer generation holds it");
                    skipped_now.push((key, entry.size_bytes));
                }
                Eviction::Gone | Eviction::Failed => {}
            }
        }
        if skipped_now.is_empty() {
            break;
        }
        // Plan again over what is left: the skipped folders stay and their bytes count.
        for (key, size) in skipped_now {
            report.skipped_bytes += size;
            limit = limit.saturating_sub(size);
            entries.retain(|entry| entry.key != key);
            report.skipped.push(key);
        }
        entries.retain(|entry| !report.evicted.contains(&entry.key));
    }
    Ok(report)
}

/// Deletes the cache folders under `root` (the "Clear path cache" button); returns the folders
/// deleted.
///
/// Only folders named like a [`CacheKey`] are deleted, as everywhere in this module: the root
/// itself and any other file or folder in it stay. A missing root is already clear. A folder
/// another process may be writing (unfinished and stamped within
/// [`UNFINISHED_GRACE_SECS`](super::persist::UNFINISHED_GRACE_SECS)) is skipped and not counted,
/// and so is one that replaced the listed folder meanwhile. A folder that cannot be read or
/// deleted is logged and does not stop the others. A folder is removed as eviction removes it
/// (moved aside, looked at again, then deleted); one that could not be deleted stays as a
/// `.discard.` leftover for the sweep of [`enforce_limit`].
///
/// # Errors
///
/// Returns the I/O error when the root cannot be listed, or the first error of a folder that
/// could not be read or deleted when no folder could be deleted at all.
pub fn clear(root: &Path) -> io::Result<usize> {
    clear_at(root, unix_now(), &mut |_, _, _| true)
}

/// [`clear`] at the Unix time `now`, calling `step` with the key, each point of a removal and
/// the folder's path there.
pub(super) fn clear_at(
    root: &Path,
    now: u64,
    step: &mut dyn FnMut(&CacheKey, EvictStep, &Path) -> bool,
) -> io::Result<usize> {
    let mut removed = 0;
    let mut first_error = None;
    for entry in scan(root)? {
        let Some(key) = CacheKey::from_hex(&entry.key) else {
            continue;
        };
        let dir = KeyFolder::folder_path(root, &key);
        let listed = entry.generation.as_deref();
        let outcome = clear_folder(&dir, &key, listed, now, &mut |at, path| {
            step(&key, at, path)
        });
        match outcome {
            Removal::Removed => removed += 1,
            Removal::Gone | Removal::Stopped => {}
            Removal::Kept(ClearKept::InUse) => {
                tracing::info!(key = %entry.key, "path cache: not cleared, another process may be writing it");
            }
            Removal::Kept(ClearKept::Replaced) => {
                tracing::info!(key = %entry.key, "path cache: not cleared, the cache was replaced meanwhile");
            }
            Removal::Kept(ClearKept::Unreadable(kind)) => {
                tracing::warn!(key = %entry.key, ?kind, "path cache: not cleared, the cache could not be read");
                first_error.get_or_insert_with(|| io::Error::from(kind));
            }
            Removal::NotMoved(error) | Removal::NotDeleted(error) => {
                tracing::warn!(key = %entry.key, %error, "path cache: could not clear a cache");
                first_error.get_or_insert(error);
            }
        }
    }
    clear_outcome(removed, first_error)
}

/// The result of a clearing that deleted `removed` folders and met `first_error` first: an error
/// only when nothing could be deleted.
pub(super) fn clear_outcome(removed: usize, first_error: Option<io::Error>) -> io::Result<usize> {
    match first_error {
        Some(error) if removed == 0 => Err(error),
        _ => Ok(removed),
    }
}
