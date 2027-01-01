//! Persist one compiled pipeline per shard.
//!
//! Independent renderer snapshots never
//! replace each other's material variants. Identical shards may race: either complete
//! blob contains the same pipeline, so last-writer-wins is harmless and needs no lock.
//! wgpu still validates shader modules, pipelines and driver cache compatibility.
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering as AtomicOrdering},
    },
};

static CACHE_DIR: OnceLock<PathBuf> = OnceLock::new();
/// Shards the persistent cache did not have, or whose stored blob the driver replaced with other
/// data: pipelines this process compiled from source.
static FRESH_COMPILES: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// The part of [`FRESH_COMPILES`] counted on this thread.
    static THREAD_FRESH_COMPILES: Cell<u64> = const { Cell::new(0) };
}

/// How many pipelines this process compiled from source instead of loading them from the
/// persistent cache, since it started.
///
/// Only counts while a cache folder is set
/// ([`configured`]) and the device keeps driver data; without one every compile is fresh and
/// nothing is counted. A job that wants to know whether a stretch of work compiled anything
/// compares this number before and after.
///
/// A shard with no usable stored blob is counted before its compile starts; a stored blob the
/// driver replaced with different data, of any size, is counted only when the shard is saved,
/// after its compile; a blob the driver returns unchanged is not counted.
#[must_use]
pub fn fresh_compiles() -> u64 {
    FRESH_COMPILES.load(AtomicOrdering::Relaxed)
}

/// The part of [`fresh_compiles`] counted on the calling thread.
///
/// These are pipelines this thread compiled from source. A step that runs on one thread compares the number before and after, which stays
/// exact while other threads compile at the same time (the process-wide count would include
/// theirs).
#[must_use]
pub fn fresh_compiles_on_this_thread() -> u64 {
    THREAD_FRESH_COMPILES.with(Cell::get)
}

/// Counts one fresh compile, process-wide and on this thread.
#[cfg(not(target_arch = "wasm32"))]
fn count_fresh_compile() {
    FRESH_COMPILES.fetch_add(1, AtomicOrdering::Relaxed);
    THREAD_FRESH_COMPILES.with(|count| count.set(count.get() + 1));
}

/// Whether the driver's `data` replaces the blob `loaded` that `load_blob` handed it: the two
/// differ in content, whatever their sizes. The driver replaces a blob it rejected or that lacked
/// the pipeline, so a replaced blob is a pipeline compiled just now.
///
/// `None` is never a replacement here: a shard without a loadable blob is counted by
/// [`note_missing_blob`] when it loads.
#[cfg(not(target_arch = "wasm32"))]
fn replaced_blob(loaded: Option<&[u8]>, data: &[u8]) -> bool {
    loaded.is_some_and(|blob| blob != data)
}

/// Counts one fresh compile when `data` replaces the blob `loaded` ([`replaced_blob`]).
#[cfg(not(target_arch = "wasm32"))]
fn count_if_replaced(loaded: Option<&[u8]>, data: &[u8]) {
    if replaced_blob(loaded, data) {
        count_fresh_compile();
    }
}

/// Enables best-effort native pipeline persistence. Call before acquiring devices.
/// Returns false if a directory was already configured (the first one wins).
pub fn set_pipeline_cache_dir(dir: PathBuf) -> bool {
    CACHE_DIR.set(dir).is_ok()
}

/// Whether [`set_pipeline_cache_dir`] has set a folder.
#[must_use]
pub fn configured() -> bool {
    CACHE_DIR.get().is_some()
}

/// The folder [`set_pipeline_cache_dir`] set, if any.
pub(crate) fn folder() -> Option<&'static Path> {
    CACHE_DIR.get().map(PathBuf::as_path)
}

/// The version text every shard key starts with: it names the linked wgpu (major.minor.patch),
/// because the blob format belongs to that wgpu, so a cache written by another wgpu is never
/// offered. A wgpu upgrade changes this text and the folder on purpose.
const CACHE_KEY_VERSION: &str = "pleochroma-wgpu31.0.1-pipeline-v2-auto-layout-zero-workgroup";

/// The folder of the cache files under the cache directory; it names the wgpu major version.
#[cfg(not(target_arch = "wasm32"))]
const CACHE_FOLDER: &str = "wgpu31-v2";

/// Stable shader and override identity, independent of labels or override ordering.
///
/// The version includes the pinned wgpu cache format and our
/// compilation policy (automatic layouts, zeroed workgroup memory).
pub(crate) fn shard_key(shader: &str, entry: &str, constants: &[(&str, f64)]) -> String {
    let mut hashes = [0xcbf2_9ce4_8422_2325u64, 0x8422_2325_cbf2_9ce4u64];
    let mut feed = |bytes: &[u8]| {
        for byte in (bytes.len() as u64).to_le_bytes().iter().chain(bytes) {
            for hash in &mut hashes {
                *hash = (*hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    };
    feed(CACHE_KEY_VERSION.as_bytes());
    feed(shader.as_bytes());
    feed(entry.as_bytes());
    let mut sorted = constants.to_vec();
    sorted.sort_unstable_by(|left, right| left.0.cmp(right.0));
    for (name, value) in sorted {
        feed(name.as_bytes());
        feed(&value.to_bits().to_le_bytes());
    }
    format!("{:016x}{:016x}", hashes[0], hashes[1])
}

#[cfg(not(target_arch = "wasm32"))]
fn cache_file(dir: &Path, info: &wgpu::AdapterInfo, shard: &str) -> Option<PathBuf> {
    let adapter = wgpu::util::pipeline_cache_key(info)?;
    Some(
        dir.join(CACHE_FOLDER)
            .join(adapter)
            .join(format!("{shard}.bin")),
    )
}

/// Reads the whole file at `path`; an empty file or one longer than `max` bytes is an error.
#[cfg(not(target_arch = "wasm32"))]
fn read_blob(path: &std::path::Path, max: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() as u64 > max {
        return Err(std::io::Error::other("empty or oversized pipeline cache"));
    }
    Ok(bytes)
}

#[cfg(not(target_arch = "wasm32"))]
fn load_blob(path: &Path, shard: &str) -> Option<Vec<u8>> {
    // Bound allocations even if an interrupted external writer changes the file
    // between metadata and read. Cache misses always fall back to compilation.
    const MAX_BLOB_BYTES: u64 = 64 * 1024 * 1024;
    match read_blob(path, MAX_BLOB_BYTES) {
        Ok(bytes) => {
            tracing::info!(
                target: crate::diag::TRACER_TARGET,
                shard,
                bytes = bytes.len(),
                "cache blob loaded"
            );
            Some(bytes)
        }
        Err(error) => {
            tracing::info!(target: crate::diag::TRACER_TARGET, shard, "cache blob missing");
            tracing::debug!(%error, shard, "pipeline cache miss");
            None
        }
    }
}

/// Counts one pipeline about to compile from source because no stored blob exists for its shard.
/// Called before the compile, so a job watching [`fresh_compiles`] sees the rise while the
/// compile runs, not after it.
#[cfg(not(target_arch = "wasm32"))]
fn note_missing_blob() {
    count_fresh_compile();
}

/// Books the outcome of loading a shard's blob: a shard without one (`None`) is one fresh
/// compile, counted now; a loaded blob counts nothing until the driver replaces it
/// ([`count_if_replaced`]).
#[cfg(not(target_arch = "wasm32"))]
fn note_load_outcome(loaded: Option<&[u8]>) {
    if loaded.is_none() {
        note_missing_blob();
    }
}

/// How old a `*.tmp` file of a killed writer must be before [`sweep_stale_temporaries`] removes it.
#[cfg(not(target_arch = "wasm32"))]
const STALE_TEMPORARY_AGE: std::time::Duration = std::time::Duration::from_hours(24);

/// Removes the temporary files in `dir` that a writer killed between create and rename left
/// behind. A file younger than [`STALE_TEMPORARY_AGE`] may belong to a live writer and stays.
#[cfg(not(target_arch = "wasm32"))]
fn sweep_stale_temporaries(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "tmp") {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > STALE_TEMPORARY_AGE);
        if stale {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Unique create-new temporary files and an atomic replacement retain the previous
/// complete shard on failure. There is no cross-process lock or unbounded retry. Stale temporary
/// files of killed writers in the same folder are removed first.
#[cfg(not(target_arch = "wasm32"))]
fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::{
        io::Write,
        sync::atomic::{AtomicU64, Ordering},
    };
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    // Once per folder and process: a sweep reads the whole directory.
    static SWEPT: OnceLock<std::sync::Mutex<std::collections::HashSet<PathBuf>>> = OnceLock::new();
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("cache needs parent"))?;
    std::fs::create_dir_all(parent)?;
    let first_write_here = SWEPT
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(parent.to_path_buf());
    if first_write_here {
        sweep_stale_temporaries(parent);
    }
    let mut temporary = None;
    // PID, timestamp and sequence keep parallel writers off the same temporary file.
    // Collisions are retried a bounded number of times.
    for _ in 0..8 {
        let sequence = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let candidate =
            path.with_extension(format!("{}.{nanos}.{sequence}.tmp", std::process::id()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                temporary = Some((candidate, file));
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    let (temporary_path, mut file) =
        temporary.ok_or_else(|| std::io::Error::other("cache temporary names busy"))?;
    let result = (|| {
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        // Same-directory rename atomically replaces on Unix and Windows. Readers
        // therefore see a complete old or new blob, never a partial write.
        std::fs::rename(&temporary_path, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary_path);
    }
    result
}

/// Whether the driver's data must be written: unless it is byte for byte what `load_blob` handed
/// the driver (`loaded`), the stored shard is stale or missing.
#[cfg(not(target_arch = "wasm32"))]
fn needs_write(loaded: Option<&[u8]>, data: &[u8]) -> bool {
    loaded != Some(data)
}

/// Writes `data` atomically unless it equals `loaded`; returns whether a file was written.
/// An unchanged shard keeps its file, its modified time and its scan state untouched.
#[cfg(not(target_arch = "wasm32"))]
fn write_if_changed(
    path: &std::path::Path,
    loaded: Option<&[u8]>,
    data: &[u8],
) -> std::io::Result<bool> {
    if !needs_write(loaded, data) {
        return Ok(false);
    }
    write_atomic(path, data).map(|()| true)
}

/// One pipeline's cache shard during a build: its file, and the blob the file held when the
/// build began.
pub(crate) struct Shard {
    #[cfg(not(target_arch = "wasm32"))]
    key: String,
    #[cfg(not(target_arch = "wasm32"))]
    path: Option<PathBuf>,
    loaded: Option<Vec<u8>>,
}

impl Shard {
    /// The blob to hand the driver.
    pub(crate) fn loaded(&self) -> Option<&[u8]> {
        self.loaded.as_deref()
    }
}

#[cfg(target_arch = "wasm32")]
impl Shard {
    /// The browser has no cache file.
    pub(crate) const fn open(_folder: &Path, _info: &wgpu::AdapterInfo, _key: &str) -> Self {
        Self { loaded: None }
    }

    /// Nothing to persist in the browser.
    pub(crate) fn persist(&self, _cache: &wgpu::PipelineCache) {
        let _ = self.loaded();
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Shard {
    /// Loads the shard `key` below `folder` before its pipeline is built. A shard without a
    /// usable blob is counted as one fresh compile here, before the compile starts.
    pub(crate) fn open(folder: &Path, info: &wgpu::AdapterInfo, key: &str) -> Self {
        Self::at(cache_file(folder, info, key), key)
    }

    /// [`Self::open`] for the file at `path`.
    fn at(path: Option<PathBuf>, key: &str) -> Self {
        let loaded = path.as_deref().and_then(|path| load_blob(path, key));
        note_load_outcome(loaded.as_deref());
        Self {
            key: key.to_owned(),
            path,
            loaded,
        }
    }

    /// Saves the driver's data for this shard after its pipeline was built.
    pub(crate) fn persist(&self, cache: &wgpu::PipelineCache) {
        if let Some(data) = cache.get_data() {
            self.save(&data);
        }
    }

    /// Writes `data` unless it is the loaded blob, and counts a replaced blob.
    fn save(&self, data: &[u8]) {
        let Some(path) = &self.path else {
            return;
        };
        let (shard, loaded) = (self.key.as_str(), self.loaded());
        // A shard without a loaded blob (no file, or an empty or oversized one) was counted when
        // it was opened; only a blob the driver was handed and then replaced is counted here.
        count_if_replaced(loaded, data);
        match write_if_changed(path, loaded, data) {
            Ok(true) => {
                tracing::info!(
                    target: crate::diag::TRACER_TARGET,
                    shard,
                    bytes = data.len(),
                    "cache saved"
                );
            }
            Ok(false) => {
                tracing::info!(
                    target: crate::diag::TRACER_TARGET,
                    shard,
                    bytes = data.len(),
                    "cache unchanged"
                );
            }
            Err(error) => {
                // The first failure is a warning: a cache that cannot be written makes every
                // start compile the shaders again, which otherwise looks like a slow start and
                // nothing more.
                static WARNED: std::sync::atomic::AtomicBool =
                    std::sync::atomic::AtomicBool::new(false);
                if WARNED.swap(true, AtomicOrdering::Relaxed) {
                    tracing::debug!(%error, shard, "pipeline cache save skipped");
                } else {
                    tracing::warn!(
                        %error,
                        shard,
                        "the GPU pipeline cache cannot be saved; every start compiles the shaders \
                         again"
                    );
                }
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod fresh_tests {
    use super::{
        count_if_replaced, fresh_compiles_on_this_thread, needs_write, note_load_outcome,
        replaced_blob,
    };

    /// A shard with no stored blob is one fresh compile, counted once when it loads, and a
    /// loaded blob counts none: a decision that counts a hit, or misses a miss, changes one of the
    /// exact rises below.
    #[test]
    fn a_missing_blob_is_one_fresh_compile() {
        let before = fresh_compiles_on_this_thread();
        note_load_outcome(Some(&[7u8; 16]));
        assert_eq!(fresh_compiles_on_this_thread(), before);
        note_load_outcome(None);
        assert_eq!(fresh_compiles_on_this_thread(), before + 1);
    }

    /// A shard without a loaded blob is counted when it loads, so the save does not count
    /// it again however large the new data is.
    #[test]
    fn a_shard_without_a_loaded_blob_is_not_counted_again_on_save() {
        assert!(!replaced_blob(None, &[7u8; 4096]));
        assert!(!replaced_blob(None, &[]));
    }

    /// A blob the driver returns unchanged is a cache hit.
    #[test]
    fn an_unchanged_blob_is_a_cache_hit() {
        let blob = vec![7u8; 4096];
        assert!(!replaced_blob(Some(blob.as_slice()), &blob));
    }

    /// A blob replaced by data of any size, larger, equal or smaller, is a fresh compile.
    #[test]
    fn a_replaced_blob_of_any_size_is_a_fresh_compile() {
        let blob = vec![7u8; 4096];
        assert!(replaced_blob(Some(blob.as_slice()), &[7u8; 4097]));
        assert!(replaced_blob(Some(blob.as_slice()), &[8u8; 4096]));
        assert!(replaced_blob(Some(blob.as_slice()), &[7u8; 100]));
        assert!(replaced_blob(Some(blob.as_slice()), &[]));
    }

    /// The save counts a replaced blob once and the other cases not at all, and the write
    /// decision follows the content as well.
    #[test]
    fn persist_counts_a_replaced_blob_once() {
        let blob = vec![7u8; 4096];
        let before = fresh_compiles_on_this_thread();
        count_if_replaced(Some(blob.as_slice()), &blob);
        count_if_replaced(None, &blob);
        assert_eq!(fresh_compiles_on_this_thread(), before);
        count_if_replaced(Some(blob.as_slice()), &[8u8; 4096]);
        assert_eq!(fresh_compiles_on_this_thread(), before + 1);
        assert!(!needs_write(Some(blob.as_slice()), &blob));
        assert!(needs_write(None, &blob));
        assert!(needs_write(Some(blob.as_slice()), &[8u8; 4096]));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
