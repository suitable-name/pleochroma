//! Reading and judging the `meta.json` of a key folder.
//!
//! Reading and parsing are two outcomes. Only a file that was read and is wrong proves the folder
//! unusable; a file that could not be read proves nothing, so the folder stays.

use std::{fs, io, path::Path};

use super::{
    CACHE_FORMAT_VERSION, CODE_VERSION, CacheKey, CacheMeta, META_FILE_NAME, RebuildReason,
    tile_count_is_consistent, within_grace,
};

/// What reading `<dir>/meta.json` found.
#[derive(Debug)]
pub enum MetaRead {
    /// The file was read and parsed.
    Ok(CacheMeta),
    /// There is no such file.
    Missing,
    /// The file could not be read (a file locked by another process, a sharing violation, an
    /// I/O error): nothing is known about the folder.
    Unreadable(io::ErrorKind),
    /// The file was read and is not valid metadata.
    Malformed,
}

/// Reads and parses `<dir>/meta.json`, telling a file that could not be read from one that was
/// read and is wrong.
#[must_use]
pub fn read_meta_checked(dir: &Path) -> MetaRead {
    match fs::read_to_string(dir.join(META_FILE_NAME)) {
        Ok(text) => CacheMeta::from_json(&text).map_or(MetaRead::Malformed, MetaRead::Ok),
        Err(error) if error.kind() == io::ErrorKind::NotFound => MetaRead::Missing,
        // The bytes were read and are not text: the file is wrong, not unreachable.
        Err(error) if error.kind() == io::ErrorKind::InvalidData => MetaRead::Malformed,
        Err(error) => MetaRead::Unreadable(error.kind()),
    }
}

/// What `KeyFolder::open` decides about a folder whose metadata was read.
#[derive(Debug)]
pub(super) enum Verdict {
    /// The folder stays: another process may be writing it.
    Keep(RebuildReason),
    /// The folder is unusable and goes.
    Discard(RebuildReason),
}

/// Judges the metadata `meta` of a folder of `key` at `now`: `Ok` for a finished cache that is
/// valid for the key, else what to do with the folder.
pub(super) fn judge_meta(meta: &CacheMeta, key: &CacheKey, now: u64) -> Result<(), Verdict> {
    // The key embeds the code version already; the folder is self-describing too.
    if meta.key != key.to_string() || meta.code_version != CODE_VERSION {
        return Err(Verdict::Discard(RebuildReason::BadMeta));
    }
    if meta.format_version != CACHE_FORMAT_VERSION {
        let found = meta.format_version;
        return Err(Verdict::Discard(RebuildReason::VersionChanged { found }));
    }
    if !meta.complete {
        // A folder touched a moment ago may be one another process is writing right now.
        return Err(if within_grace(now, meta.last_used_unix) {
            Verdict::Keep(RebuildReason::Incomplete)
        } else {
            Verdict::Discard(RebuildReason::Incomplete)
        });
    }
    if !tile_count_is_consistent(meta) {
        return Err(Verdict::Discard(RebuildReason::BadMeta));
    }
    Ok(())
}

/// `true` when the metadata of `dir` was read and [`judge_meta`] says the folder goes.
pub(super) fn is_judged_unusable(dir: &Path, key: &CacheKey, now: u64) -> bool {
    matches!(
        read_meta_checked(dir),
        MetaRead::Ok(meta) if matches!(judge_meta(&meta, key, now), Err(Verdict::Discard(_)))
    )
}

/// `true` when the metadata of `dir` was read and is malformed.
pub(super) fn is_malformed(dir: &Path) -> bool {
    matches!(read_meta_checked(dir), MetaRead::Malformed)
}
