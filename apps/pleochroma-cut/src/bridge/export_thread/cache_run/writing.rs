//! How a kept cache gets to the disk while the render runs.

use pleochroma::renderer::path_cache::{
    CacheKey, KeyFolder, PathCacheFrame, TileCache, enforce_limit,
};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

/// The reason of a cache of which not even the first tile could be had.
const NOTHING_FITS: &str = "no part of it fits into the free memory";

/// A cache folder being written for a render that keeps its cache.
pub(in crate::bridge::export_thread) struct Persist {
    pub(super) root: PathBuf,
    pub(super) key: CacheKey,
    pub(super) folder: KeyFolder,
    pub(super) limit: u64,
    /// The tiles that are on disk already; the writer starts behind them.
    pub(in crate::bridge::export_thread) first: u32,
}

impl Persist {
    /// The folder a writer that never starts would leave claimed: a new one only, since a
    /// stored part stays on disk.
    #[must_use]
    pub(in crate::bridge::export_thread) fn new_claim(&self) -> Option<KeyFolder> {
        (self.first == 0).then(|| self.folder.clone())
    }
}

#[cfg(test)]
impl Persist {
    /// A folder to fill under `root`, for the tests of [`write_tiles`].
    pub(in crate::bridge::export_thread) fn for_test(
        root: PathBuf,
        key: CacheKey,
        folder: KeyFolder,
    ) -> Self {
        Self {
            root,
            key,
            folder,
            limit: u64::MAX / 2,
            first: 0,
        }
    }
}

/// What became of the cache a render wanted to keep.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::bridge::export_thread) enum Kept {
    /// Every tile is on disk.
    Whole,
    /// The part that fits into the free memory is on disk.
    Part,
    /// The part on disk stays as it was.
    Unchanged,
    /// The render was cancelled; the writing ended with it.
    Cancelled,
    /// Nothing was kept, for this reason.
    No(String),
}

impl Kept {
    /// What the cutter reads about a cache that was not kept whole, if anything.
    #[must_use]
    pub(in crate::bridge::export_thread) fn sentence(&self) -> Option<String> {
        match self {
            Self::Whole | Self::Unchanged | Self::Cancelled => None,
            Self::Part => Some(
                "Path cache: the part that fits into the free memory was kept for re-renders."
                    .to_owned(),
            ),
            Self::No(reason) => Some(format!("Path cache: not kept for re-renders ({reason}).")),
        }
    }
}

/// Builds the tiles of `frame` that are not on disk yet, in tile order, writes each to the folder
/// as it completes, then marks the folder finished and enforces the disk limit.
///
/// Runs on a background thread beside the render. A raised `cancel` deletes a new folder (left
/// unfinished it would look like another writer's work for a while, and no render could keep its
/// cache) and leaves a stored part as it was. When the frame's memory limit ends the tiles, the
/// part that fits is kept. A failed write does with the folder as a cancel does. Errors are logged
/// and never fail the render.
pub(in crate::bridge::export_thread) fn write_cache(
    frame: &PathCacheFrame<'_, '_>,
    persist: Persist,
    cancel: &AtomicBool,
) -> Kept {
    let count = u32::try_from(frame.tile_count()).unwrap_or(u32::MAX);
    write_tiles(count, |index| frame.tile(index), persist, cancel)
}

/// [`write_cache`] over any source of tiles: `tile_of(index)` is the tile of that index, or `None`
/// for one that cannot be had, which ends the writing.
pub(in crate::bridge::export_thread) fn write_tiles<'t>(
    count: u32,
    tile_of: impl Fn(u32) -> Option<&'t TileCache>,
    mut persist: Persist,
    cancel: &AtomicBool,
) -> Kept {
    let mut written = 0_u64;
    for index in persist.first..count {
        if cancel.load(Ordering::Relaxed) {
            if persist.first == 0 {
                persist.folder.delete();
            }
            return Kept::Cancelled;
        }
        let Some(tile) = tile_of(index) else {
            if persist.first > 0 && index == persist.first {
                return Kept::Unchanged;
            }
            if index == 0 {
                tracing::warn!(index, "path cache: no tile can be had, dropping the folder");
                persist.folder.delete();
                return Kept::No(NOTHING_FITS.to_owned());
            }
            tracing::info!(index, "path cache: keeping the tiles that fit");
            return end_at(persist, index, count, written);
        };
        match persist.folder.write_tile(tile) {
            Ok(bytes) => written += bytes,
            Err(error) => return failed(persist, &error.to_string()),
        }
        // Keeps a long build from looking abandoned to another process (at most once a minute).
        if let Err(error) = persist.folder.heartbeat() {
            tracing::warn!(%error, "path cache: could not stamp the folder as alive");
        }
    }
    end_at(persist, count, count, written)
}

/// The end of a writing that a file error stopped: a new folder is dropped, a stored part stays.
fn failed(persist: Persist, error: &str) -> Kept {
    tracing::warn!(%error, "path cache: could not write the cache folder");
    if persist.first > 0 {
        return Kept::Unchanged;
    }
    persist.folder.delete();
    Kept::No(error.to_owned())
}

/// Marks the tiles `0..index` of `count` as the finished cache (`written` bytes for a new folder)
/// and enforces the disk limit.
fn end_at(mut persist: Persist, index: u32, count: u32, written: u64) -> Kept {
    let finished = if persist.first > 0 {
        persist.folder.grow_to(index)
    } else if index == count {
        persist.folder.finish(written)
    } else {
        persist.folder.finish_first(index, written)
    };
    if let Err(error) = finished {
        return failed(persist, &error.to_string());
    }
    if let Err(error) = enforce_limit(&persist.root, persist.limit, Some(&persist.key)) {
        tracing::warn!(%error, "path cache: could not enforce the disk limit");
    }
    if index == count {
        Kept::Whole
    } else {
        Kept::Part
    }
}
