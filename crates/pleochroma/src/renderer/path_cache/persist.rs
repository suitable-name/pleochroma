//! The on-disk store of path caches (guide section 8.9).
//!
//! A cache lives in `<root>/<key hex>/`:
//!
//! ```text
//! meta.json           readable key inputs, format version, size, created and last-used times
//! tiles/00000.zst     one compressed chunk per tile (.lz4 or .bin for the other modes)
//! generation.<id>     empty; names the claim that made the folder
//! ```
//!
//! Beside the root, `<root>.lock` is the lock under which folders are claimed, stamped, written
//! and moved aside.
//!
//! The root is a parameter; the desktop app passes `render_cache/` beside its settings file.
//! Disk is never read during a render: `PathCacheFrame::preload_from_disk` reads the tiles its
//! byte limit admits into memory first. A chunk
//! that fails verification deletes the key folder and tells the caller to rebuild
//! ([`RebuildReason`]); that is logged, never an error dialog and never a panic.
//!
//! [`KeyFolder::create`] claims a key folder exclusively and never removes a folder another
//! process is writing or a finished valid cache (see [`CreateError`]); `create_folder.rs` states
//! exactly what is guaranteed.
//!
//! Metadata, folder handling and sizes need no extra crate. Writing and reading tiles needs the
//! `path-cache-disk` feature.

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use super::{
    compress::file_extension,
    key::{CACHE_FORMAT_VERSION, CODE_VERSION, CacheKey, CacheKeyInputs},
    layout::tile_count,
};
#[cfg(feature = "path-cache-disk")]
use super::{
    compress::{ChunkError, decode_tile, encode_tile},
    layout::TileCache,
};
use crate::renderer::accel::CacheCompression;

mod json;
use json::{json_escape, json_field};

mod meta_read;
pub use meta_read::{MetaRead, read_meta_checked};
use meta_read::{Verdict, is_judged_unusable, is_malformed, judge_meta};

mod generation;
pub(super) use generation::generation_of;
use generation::lock_key;

mod detach;
#[cfg(test)]
pub(super) use detach::put_back;
pub(super) use detach::{EvictStep, Removal};

mod create_folder;
pub(super) use create_folder::{
    ClearKept, Eviction, Planned, clear_folder, evict_folder, sweep_discarded_at,
};
pub use create_folder::{CreateError, HEARTBEAT_SECS};

#[cfg(feature = "path-cache-disk")]
mod load;
#[cfg(feature = "path-cache-disk")]
pub(super) use load::Admission;
#[cfg(all(test, feature = "path-cache-disk"))]
pub(super) use load::read_tiles_in_parallel;

/// The name of the metadata file in a key folder.
pub const META_FILE_NAME: &str = "meta.json";

/// The name of the tile subfolder in a key folder.
pub const TILES_DIR_NAME: &str = "tiles";

/// How long, in seconds, an unfinished folder counts as being written by another process: `open`
/// leaves a folder younger than this alone instead of deleting it.
pub const UNFINISHED_GRACE_SECS: u64 = 600;

/// The most tiles a cache folder may claim; a frame of more tiles is not a path cache.
pub const MAX_TILE_COUNT: u32 = 1 << 24;

/// Seconds since the Unix epoch (0 when the clock is before it).
#[must_use]
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// `true` when a folder last used at `last_used` is younger than [`UNFINISHED_GRACE_SECS`] at `now`.
///
/// A `last_used` after `now` counts as age zero, so it is inside the grace. When the clock is
/// before the epoch, [`unix_now`] is 0 and every unfinished folder looks fresh: none is deleted
/// until the clock is right again.
pub(super) const fn within_grace(now: u64, last_used: u64) -> bool {
    now.saturating_sub(last_used) < UNFINISHED_GRACE_SECS
}

/// The readable description of a cached key, stored as `meta.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CacheMeta {
    /// The cache format version the tiles were written with.
    pub format_version: u32,
    /// The code identity (`key::CODE_VERSION`: crate version and source hash) that wrote the tiles.
    pub code_version: String,
    /// The key as 32 lowercase hex digits (also the folder name).
    pub key: String,
    source_state: Option<String>,
    /// The material name.
    pub material: String,
    /// Facet planes of the stone.
    pub plane_count: u32,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Internal bounce limit.
    pub max_bounces: u32,
    /// Tile edge in pixels.
    pub tile: u32,
    /// Positions every stone pixel starts with.
    pub k0: u32,
    /// Position cap of an edge pixel.
    pub k_max: u32,
    /// How the tiles are compressed.
    pub compression: CacheCompression,
    /// Tiles of the frame (chunks `00000` to `tile_count - 1`).
    pub tile_count: u32,
    /// The chunks that are there: the tiles `0..stored_tiles`. Below `tile_count` for a cache
    /// that stopped at a memory limit; 0 until the cache is finished.
    pub stored_tiles: u32,
    /// Bytes of all chunks on disk; 0 until the cache is finished.
    pub size_bytes: u64,
    /// When the cache was created, in Unix seconds.
    pub created_unix: u64,
    /// When the cache was last read or written, in Unix seconds.
    pub last_used_unix: u64,
    /// `true` once the writer has finished, with all tiles or with the part that fits.
    pub complete: bool,
}

impl CacheMeta {
    /// The description of a cache about to be built for `inputs`, created at `now` (Unix seconds).
    #[must_use]
    pub fn describe(
        inputs: &CacheKeyInputs<'_>,
        key: &CacheKey,
        compression: CacheCompression,
        now: u64,
    ) -> Self {
        let settings = (*inputs.settings).sanitized();
        Self {
            format_version: CACHE_FORMAT_VERSION,
            code_version: CODE_VERSION.to_string(),
            key: key.to_string(),
            source_state: None,
            material: inputs.material.name.clone(),
            plane_count: u32::try_from(inputs.planes.len()).unwrap_or(u32::MAX),
            width: inputs.width,
            height: inputs.height,
            max_bounces: inputs.max_bounces,
            tile: settings.tile,
            k0: settings.k0,
            k_max: settings.k_max,
            compression,
            tile_count: tile_count(inputs.width, inputs.height, settings.tile),
            stored_tiles: 0,
            size_bytes: 0,
            created_unix: now,
            last_used_unix: now,
            complete: false,
        }
    }

    #[cfg(feature = "path-cache-disk")]
    pub(super) fn with_source(mut self, bytes: &[u8]) -> Self {
        self.source_state = Some(source_hex(bytes));
        self
    }

    #[cfg(feature = "path-cache-disk")]
    pub(super) fn matches_source(&self, bytes: &[u8]) -> bool {
        self.source_state.as_deref() == Some(source_hex(bytes).as_str())
    }

    /// The `meta.json` text.
    #[must_use]
    pub fn to_json(&self) -> String {
        let compression = match self.compression {
            CacheCompression::None => "none",
            CacheCompression::Zstd => "zstd",
            CacheCompression::Lz4 => "lz4",
        };
        format!(
            "{{\n  \"format_version\": {},\n  \"code_version\": \"{}\",\n  \"key\": \"{}\",\n  \"source_state\": \"{}\",\n  \
             \"material\": \"{}\",\n  \"plane_count\": {},\n  \"width\": {},\n  \"height\": {},\n  \"max_bounces\": {},\n  \
             \"tile\": {},\n  \"k0\": {},\n  \"k_max\": {},\n  \"compression\": \"{}\",\n  \
             \"tile_count\": {},\n  \"stored_tiles\": {},\n  \"size_bytes\": {},\n  \"created_unix\": {},\n  \
             \"last_used_unix\": {},\n  \"complete\": {}\n}}\n",
            self.format_version,
            json_escape(&self.code_version),
            json_escape(&self.key),
            self.source_state.as_deref().unwrap_or_default(),
            json_escape(&self.material),
            self.plane_count,
            self.width,
            self.height,
            self.max_bounces,
            self.tile,
            self.k0,
            self.k_max,
            compression,
            self.tile_count,
            self.stored_tiles,
            self.size_bytes,
            self.created_unix,
            self.last_used_unix,
            self.complete,
        )
    }

    /// Parses a `meta.json` text; `None` when a field is missing or malformed.
    #[must_use]
    pub fn from_json(text: &str) -> Option<Self> {
        let number = |name: &str| json_field(text, name)?.parse::<u64>().ok();
        let small = |name: &str| u32::try_from(number(name)?).ok();
        let compression = match json_field(text, "compression")?.as_str() {
            "none" => CacheCompression::None,
            "zstd" => CacheCompression::Zstd,
            "lz4" => CacheCompression::Lz4,
            _ => return None,
        };
        let complete = match json_field(text, "complete")?.as_str() {
            "true" => true,
            "false" => false,
            _ => return None,
        };
        Some(Self {
            format_version: small("format_version")?,
            // A meta of an older build has no code version: it does not parse and is discarded.
            code_version: json_field(text, "code_version")?,
            key: json_field(text, "key")?,
            source_state: json_field(text, "source_state").filter(|hex| !hex.is_empty()),
            material: json_field(text, "material")?,
            plane_count: small("plane_count")?,
            width: small("width")?,
            height: small("height")?,
            max_bounces: small("max_bounces")?,
            tile: small("tile")?,
            k0: small("k0")?,
            k_max: small("k_max")?,
            compression,
            tile_count: small("tile_count")?,
            stored_tiles: small("stored_tiles")?,
            size_bytes: number("size_bytes")?,
            created_unix: number("created_unix")?,
            last_used_unix: number("last_used_unix")?,
            complete,
        })
    }
}

#[cfg(feature = "path-cache-disk")]
fn source_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        text.push(char::from(HEX[usize::from(byte >> 4)]));
        text.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    text
}

/// `true` when `meta.tile_count` is the tile count of the frame the metadata describes and is not
/// absurd, and `meta.stored_tiles` is at least one and no more than that: the counts size
/// allocations and the read loop of a load. Asked of finished folders only.
const fn tile_count_is_consistent(meta: &CacheMeta) -> bool {
    meta.tile_count <= MAX_TILE_COUNT
        && meta.tile_count == tile_count(meta.width, meta.height, meta.tile)
        && meta.stored_tiles >= 1
        && meta.stored_tiles <= meta.tile_count
}

/// Writes a file through a temporary sibling and a rename, so a crash never leaves half a file.
///
/// The temporary carries the process id, so two processes writing one key never share it.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = temporary_path(path, std::process::id());
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, path)
}

/// The temporary sibling `write_atomic` writes `path` through: it carries the process id.
pub(super) fn temporary_path(path: &Path, process_id: u32) -> PathBuf {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{process_id}.tmp"));
    PathBuf::from(temporary)
}

/// Bytes of the files of a key folder and its `tiles` subfolder (not a recursive walk).
#[must_use]
pub fn folder_size(dir: &Path) -> u64 {
    let sum = |folder: &Path| -> u64 {
        fs::read_dir(folder).map_or(0, |entries| {
            entries
                .flatten()
                .filter_map(|entry| entry.metadata().ok())
                .filter(fs::Metadata::is_file)
                .map(|metadata| metadata.len())
                .sum()
        })
    };
    sum(dir) + sum(&dir.join(TILES_DIR_NAME))
}

/// Why a cache has to be rebuilt instead of loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RebuildReason {
    /// There is no cache for the key.
    Missing,
    /// `meta.json` is missing, malformed, or describes another key.
    BadMeta,
    /// `meta.json` could not be read (a locked file, an I/O error): nothing is known about the
    /// folder, which stays as it is.
    Unreadable,
    /// The cache was written by another format version.
    VersionChanged {
        /// The version found.
        found: u32,
    },
    /// The cache was never finished (a render was cancelled or crashed).
    Incomplete,
    /// A chunk is missing or failed verification.
    Corrupt {
        /// The tile whose chunk failed.
        tile: u32,
        /// What was wrong with it.
        detail: String,
    },
}

impl fmt::Display for RebuildReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("no cache for this key"),
            Self::BadMeta => f.write_str("the cache metadata is unusable"),
            Self::Unreadable => {
                f.write_str("the cache metadata could not be read, the folder is kept")
            }
            Self::VersionChanged { found } => {
                write!(f, "the cache has format version {found}")
            }
            Self::Incomplete => f.write_str("the cache was never finished"),
            Self::Corrupt { tile, detail } => write!(f, "tile {tile} is unusable: {detail}"),
        }
    }
}

/// Why a tile could not be written or read.
#[derive(Debug)]
pub enum PersistError {
    /// A file operation failed.
    Io(io::Error),
    /// A chunk failed to encode or failed verification.
    #[cfg(feature = "path-cache-disk")]
    Chunk(ChunkError),
    /// The chunk holds another tile than its file name says.
    #[cfg(feature = "path-cache-disk")]
    TileMismatch {
        /// The tile asked for.
        expected: u32,
        /// The tile index in the chunk.
        found: u32,
    },
}

impl fmt::Display for PersistError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "file error: {error}"),
            #[cfg(feature = "path-cache-disk")]
            Self::Chunk(error) => write!(f, "{error}"),
            #[cfg(feature = "path-cache-disk")]
            Self::TileMismatch { expected, found } => {
                write!(f, "the chunk of tile {expected} holds tile {found}")
            }
        }
    }
}

impl std::error::Error for PersistError {}

impl From<io::Error> for PersistError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[cfg(feature = "path-cache-disk")]
impl From<ChunkError> for PersistError {
    fn from(error: ChunkError) -> Self {
        Self::Chunk(error)
    }
}

/// One cache folder: the writer and the reader of its tiles.
///
/// It holds only a path and the metadata, so it is `Send` and `Sync`: share it (for example in an
/// `Arc`) with the background thread that writes tiles as they complete. Chunks are named by tile
/// index, so the files on disk do not depend on the order tiles finish in.
#[derive(Clone, Debug)]
pub struct KeyFolder {
    dir: PathBuf,
    meta: CacheMeta,
    /// The claim this handle belongs to; writes and deletions stop once the folder holds another.
    generation: Option<String>,
}

impl KeyFolder {
    /// The folder of a key under `root`.
    #[must_use]
    pub fn folder_path(root: &Path, key: &CacheKey) -> PathBuf {
        root.join(key.to_string())
    }

    /// Opens a finished cache.
    ///
    /// A folder whose metadata was read and is wrong (malformed, another key or code version,
    /// a tile count that is not the frame's), was written by another format version or was never
    /// finished is deleted (and logged), so the caller can simply build and write a new one. The
    /// folder is moved aside and looked at again there before it is deleted, so a folder another
    /// process replaced meanwhile is put back.
    ///
    /// A folder whose metadata could not be read stays ([`RebuildReason::Unreadable`]): nothing is
    /// known about it. A folder without `meta.json`, and an unfinished folder, used less than
    /// [`UNFINISHED_GRACE_SECS`] ago may be another process's work in progress: it is left alone
    /// and reported as [`RebuildReason::Incomplete`].
    ///
    /// # Errors
    ///
    /// Returns why the cache has to be rebuilt.
    pub fn open(root: &Path, key: &CacheKey) -> Result<Self, RebuildReason> {
        Self::open_at(root, key, unix_now())
    }

    /// [`Self::open`] at the Unix time `now`.
    ///
    /// # Errors
    ///
    /// Returns why the cache has to be rebuilt.
    pub(super) fn open_at(root: &Path, key: &CacheKey, now: u64) -> Result<Self, RebuildReason> {
        let dir = Self::folder_path(root, key);
        if !dir.is_dir() {
            return Err(RebuildReason::Missing);
        }
        // Read before the metadata: a replacement in between then fails the ownership check.
        let generation = generation_of(&dir);
        match read_meta_checked(&dir) {
            MetaRead::Ok(meta) => match judge_meta(&meta, key, now) {
                Ok(()) => Ok(Self {
                    dir,
                    meta,
                    generation,
                }),
                Err(Verdict::Keep(reason)) => Err(reason),
                Err(Verdict::Discard(reason)) => {
                    Err(create_folder::discard_if(&dir, reason, |moved| {
                        is_judged_unusable(moved, key, now)
                    }))
                }
            },
            MetaRead::Unreadable(kind) => {
                tracing::warn!(folder = %dir.display(), ?kind, "path cache: the cache metadata could not be read, the folder is kept");
                Err(RebuildReason::Unreadable)
            }
            MetaRead::Missing => Err(create_folder::clear_without_meta(
                &dir,
                now,
                RebuildReason::BadMeta,
            )),
            MetaRead::Malformed => Err(create_folder::discard_if(
                &dir,
                RebuildReason::BadMeta,
                is_malformed,
            )),
        }
    }

    /// The folder.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The metadata as last written.
    #[must_use]
    pub const fn meta(&self) -> &CacheMeta {
        &self.meta
    }

    /// The file of a tile's chunk.
    #[must_use]
    pub fn tile_path(&self, index: u32) -> PathBuf {
        self.dir.join(TILES_DIR_NAME).join(format!(
            "{index:05}.{}",
            file_extension(self.meta.compression)
        ))
    }

    /// The key's lock, taken while the folder at the path is still this handle's claim.
    fn lock_owned(&self) -> io::Result<fs::File> {
        let lock = lock_key(&self.dir)?;
        if generation_of(&self.dir) != self.generation {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "the cache folder was evicted or replaced",
            ));
        }
        Ok(lock)
    }

    /// Deletes the folder for `reason` if it is still this handle's claim.
    fn discard_own(&self, reason: RebuildReason) -> RebuildReason {
        create_folder::discard_if(&self.dir, reason, |moved| {
            generation_of(moved) == self.generation
        })
    }

    /// Writes `meta.json`. A finished part that another handle raised meanwhile stays raised:
    /// the file's larger tile count and its size are taken over first.
    fn write_meta(&mut self) -> io::Result<()> {
        let _lock = self.lock_owned()?;
        if self.meta.complete
            && let MetaRead::Ok(on_disk) = read_meta_checked(&self.dir)
            && on_disk.complete
            && on_disk.stored_tiles > self.meta.stored_tiles
        {
            self.meta.stored_tiles = on_disk.stored_tiles;
            self.meta.size_bytes = on_disk.size_bytes;
        }
        write_atomic(
            &self.dir.join(META_FILE_NAME),
            self.meta.to_json().as_bytes(),
        )
    }

    /// Marks the cache complete, with the total bytes of its chunks, and stamps the use time.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when `meta.json` cannot be written.
    pub fn finish(&mut self, size_bytes: u64) -> io::Result<()> {
        self.finish_first(self.meta.tile_count, size_bytes)
    }

    /// Marks the cache complete with the tiles `0..tiles`, which hold `size_bytes` bytes, and
    /// stamps the use time.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when `meta.json` cannot be written.
    pub fn finish_first(&mut self, tiles: u32, size_bytes: u64) -> io::Result<()> {
        self.meta.complete = true;
        self.meta.stored_tiles = tiles;
        self.meta.size_bytes = size_bytes;
        self.meta.last_used_unix = unix_now();
        self.write_meta()
    }

    /// Raises the finished part of the cache to the tiles 0..tiles.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when `meta.json` cannot be written.
    pub fn grow_to(&mut self, tiles: u32) -> io::Result<()> {
        let bytes = self.chunk_bytes(tiles);
        self.finish_first(tiles, bytes)
    }

    /// The sum of the lengths of the chunk files of the tiles `0..tiles`.
    fn chunk_bytes(&self, tiles: u32) -> u64 {
        (0..tiles)
            .map(|index| fs::metadata(self.tile_path(index)).map_or(0, |file| file.len()))
            .sum()
    }

    /// Stamps the cache as used now.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when `meta.json` cannot be written.
    pub fn mark_used(&mut self) -> io::Result<()> {
        self.mark_used_at(unix_now())
    }

    /// Stamps the cache as used at `unix` seconds.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when `meta.json` cannot be written.
    pub fn mark_used_at(&mut self, unix: u64) -> io::Result<()> {
        self.meta.last_used_unix = unix;
        self.write_meta()
    }

    /// Deletes the folder (a failure is logged, not returned). A folder that was replaced since
    /// this handle was made stays.
    pub fn delete(self) {
        self.discard_own(RebuildReason::Incomplete);
    }
}

#[cfg(feature = "path-cache-disk")]
impl KeyFolder {
    /// Encodes and writes one tile; returns the bytes written.
    ///
    /// Safe to call from a background thread as tiles complete, in any order.
    ///
    /// # Errors
    ///
    /// Returns the encoder or I/O error.
    pub fn write_tile(&self, tile: &TileCache) -> Result<u64, PersistError> {
        let chunk = encode_tile(tile, self.meta.compression)?;
        let _lock = self.lock_owned()?;
        write_atomic(&self.tile_path(tile.header().tile_index), &chunk)?;
        Ok(chunk.len() as u64)
    }

    /// Reads and verifies one tile.
    ///
    /// # Errors
    ///
    /// Returns the I/O error, the verification failure, or a tile-index mismatch.
    pub fn read_tile(&self, index: u32) -> Result<TileCache, PersistError> {
        let bytes = fs::read(self.tile_path(index))?;
        let tile = decode_tile(&bytes)?;
        let found = tile.header().tile_index;
        if found != index {
            return Err(PersistError::TileMismatch {
                expected: index,
                found,
            });
        }
        Ok(tile)
    }
}
