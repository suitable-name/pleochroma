//! Reading the tiles of a finished folder, within the bytes the reader may still take.

use std::{
    fs,
    io::{self, Read},
    panic::{AssertUnwindSafe, catch_unwind},
};

use super::{KeyFolder, PersistError, RebuildReason, tile_count_is_consistent};
use crate::{
    renderer::path_cache::{
        compress::{CHUNK_HEADER_LEN, ChunkError, decoded_len},
        layout::TileCache,
    },
    share_out::share_out,
};

/// What a load may take: the bytes already held, the limit, and the tiles already there.
///
/// Tiles are taken in ascending index order by the rule of `frame::PathCacheFrame::tile`: one
/// more while the bytes held do not exceed the limit, so at most one tile crosses it. A resident
/// tile is neither read nor charged again (its bytes are in `held`).
pub(in crate::renderer::path_cache) struct Admission<'a> {
    /// Bytes the reader holds before the load.
    pub(in crate::renderer::path_cache) held: u64,
    /// The most bytes the reader may hold, if limited.
    pub(in crate::renderer::path_cache) limit: Option<u64>,
    /// `true` for a tile the reader already has.
    pub(in crate::renderer::path_cache) resident: &'a dyn Fn(u32) -> bool,
}

/// The tiles to decode, each with the decoded length its header claims (if it was read), and
/// the first header that could not be used.
type Plan = (Vec<(u32, Option<usize>)>, Option<(u32, PersistError)>);

impl KeyFolder {
    /// Reads and verifies the tiles `admission` allows, in parallel, in tile order.
    ///
    /// Under a limit the header of every non-resident chunk is read first, so nothing is
    /// decoded past the limit; the headers of the tiles that are left out are still checked.
    /// `decoded` is called with every tile right after it was decoded.
    ///
    /// The reading stops at the first failure: a reader skips every tile above a tile that
    /// failed, so the lowest failing tile is always read and is the one reported. A chunk that
    /// is missing or fails verification deletes the whole folder; a file error of another kind
    /// (a sharing violation, a handle limit) leaves the folder alone. Either returns
    /// [`RebuildReason::Corrupt`].
    ///
    /// # Errors
    ///
    /// Returns why the cache has to be rebuilt.
    pub(in crate::renderer::path_cache) fn load_admitted(
        &self,
        admission: &Admission<'_>,
        decoded: &(dyn Fn(&TileCache) + Sync),
    ) -> Result<Vec<TileCache>, RebuildReason> {
        if !tile_count_is_consistent(&self.meta) {
            return Err(self.discard_own(RebuildReason::BadMeta));
        }
        let (wanted, header_failure) = self.plan_load(admission);
        let count = u32::try_from(wanted.len()).unwrap_or(u32::MAX);
        let threads = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        let results = read_tiles_in_parallel(count, threads, &|slot| {
            let (index, claimed) = wanted[slot as usize];
            let tile = self.read_tile(index)?;
            decoded(&tile);
            if claimed.is_some_and(|claimed| claimed != tile.byte_len()) {
                return Err(PersistError::Chunk(ChunkError::BadLength));
            }
            Ok(tile)
        });
        let mut tiles = Vec::with_capacity(results.len());
        let mut failure: Option<(u32, PersistError)> = None;
        for (slot, result) in results {
            match result {
                Ok(tile) => tiles.push(tile),
                Err(error) => {
                    let index = wanted.get(slot as usize).map_or(slot, |&(index, _)| index);
                    if failure.as_ref().is_none_or(|&(lowest, _)| index < lowest) {
                        failure = Some((index, error));
                    }
                }
            }
        }
        // Every tile decoded lies below the header that failed.
        let Some((tile, error)) = failure.or(header_failure) else {
            return Ok(tiles);
        };
        let transient = matches!(&error, PersistError::Io(io_error) if io_error.kind() != io::ErrorKind::NotFound);
        let reason = RebuildReason::Corrupt {
            tile,
            detail: error.to_string(),
        };
        if transient {
            tracing::warn!(folder = %self.dir.display(), %reason, "path cache: a tile could not be read, the cache is kept");
            return Err(reason);
        }
        Err(self.discard_own(reason))
    }

    /// Which tiles `admission` allows; see [`Admission`].
    fn plan_load(&self, admission: &Admission<'_>) -> Plan {
        let missing = (0..self.meta.stored_tiles).filter(|&index| !(admission.resident)(index));
        let Some(limit) = admission.limit else {
            return (missing.map(|index| (index, None)).collect(), None);
        };
        let mut wanted = Vec::new();
        let mut held = admission.held;
        for index in missing {
            let length = match self.decoded_tile_len(index) {
                Ok(length) => length,
                Err(error) => return (wanted, Some((index, error))),
            };
            // `held` only grows while tiles are taken, so the first refusal is final.
            if held <= limit {
                wanted.push((index, Some(length)));
                held = held.saturating_add(length as u64);
            }
        }
        (wanted, None)
    }

    /// The bytes tile `index` takes once decoded, from its chunk header alone.
    fn decoded_tile_len(&self, index: u32) -> Result<usize, PersistError> {
        let mut header = Vec::with_capacity(CHUNK_HEADER_LEN);
        fs::File::open(self.tile_path(index))?
            .take(CHUNK_HEADER_LEN as u64)
            .read_to_end(&mut header)?;
        Ok(decoded_len(&header)?)
    }
}

/// Reads the tiles `0..count` with `read` on up to `threads` threads, the calling one among
/// them, each thread on its own run of consecutive indices, and returns what was read.
///
/// The reading stops at the first failure: a thread skips every tile above the lowest index that
/// failed so far, so the lowest failing tile is always read and no tile above it is read once its
/// failure is known. A thread that panicked is reported as an I/O error at the first index of its
/// run. The result is not sorted.
pub(in crate::renderer::path_cache) fn read_tiles_in_parallel<T, F>(
    count: u32,
    threads: usize,
    read: &F,
) -> Vec<(u32, Result<T, PersistError>)>
where
    T: Send,
    F: Fn(u32) -> Result<T, PersistError> + Sync,
{
    use std::sync::atomic::{AtomicU32, Ordering};

    let threads = threads.min((count as usize).max(1)).max(1);
    let per_thread = (count as usize).div_ceil(threads).max(1);
    let span = u32::try_from(per_thread).unwrap_or(u32::MAX);
    // The lowest tile index that failed so far.
    let lowest_failure = AtomicU32::new(u32::MAX);
    let lowest_failure = &lowest_failure;
    let runs: Vec<(u32, u32)> = (0..count)
        .step_by(per_thread)
        .map(|start| (start, start.saturating_add(span).min(count)))
        .collect();
    share_out(runs, |(start, end): (u32, u32)| {
        catch_unwind(AssertUnwindSafe(|| {
            let mut part = Vec::new();
            for index in start..end {
                if index > lowest_failure.load(Ordering::Relaxed) {
                    break;
                }
                let result = read(index);
                if result.is_err() {
                    lowest_failure.fetch_min(index, Ordering::Relaxed);
                }
                part.push((index, result));
            }
            part
        }))
        .unwrap_or_else(|_| {
            vec![(
                start,
                Err(PersistError::Io(io::Error::other(
                    "a tile reader thread panicked",
                ))),
            )]
        })
    })
    .into_iter()
    .flatten()
    .collect()
}
