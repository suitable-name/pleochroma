//! [`AssetCache`]: the bounded on-disk LRU of asset bytes, keyed by content hash.
//!
//! - **Naming.** An asset lives at `<dir>/<64 lower-case hex digits>.hdr`, the name
//!   derived only from its SHA-256 ([`pleochroma_net::messages::hash_hex`]). A peer never
//!   supplies a path or a name, so nothing is ever written outside `dir`.
//! - **Integrity.** [`AssetCache::put`] refuses bytes whose SHA-256 is not the key; a
//!   file read back by [`AssetCache::get`] is re-hashed, and a corrupt one is deleted
//!   and reported as absent (the viewer is simply asked again).
//! - **Atomicity.** Bytes are written to a unique `*.tmp` file in `dir`, flushed, then
//!   renamed onto the final name, so a crash never leaves a truncated `*.hdr` behind.
//!   Leftover `*.tmp` files are removed when the cache is opened.
//! - **Bound.** The total size of the cached files stays at or below the byte cap: a
//!   `put` evicts least-recently-used entries (never the one being inserted) until the
//!   new one fits; an asset larger than the whole cap is refused.
//! - **Held.** The cache also remembers the hashes whose verified bytes most recently passed
//!   through it in this process ([`AssetCache::has_held`]), evicted or not, up to
//!   [`HELD_CAP`] of them (the oldest are forgotten first, so a peer cycling through many
//!   small maps cannot grow the set). The decoded-map registry is process-wide; this is
//!   what scopes its fast path to the node (the cache) that actually obtained the asset,
//!   so several nodes sharing one process (tests: a coordinator and its joined workers)
//!   each follow the protocol. A forgotten hash only means the node asks the protocol
//!   again.

use crate::blocks::atomic_write::write_atomic;
use pleochroma_net::messages::{ContentHash, content_hash, hash_hex};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// `wait` in whole milliseconds, saturating.
fn duration_millis(wait: Duration) -> u64 {
    u64::try_from(wait.as_millis()).unwrap_or(u64::MAX)
}

/// The default byte cap of the cache (2 GiB).
pub const DEFAULT_CACHE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// The file-name extension of a cached asset.
const ASSET_EXTENSION: &str = "hdr";

/// The file-name extension of an in-progress write.
const TEMP_EXTENSION: &str = "tmp";

/// The file in the cache folder that holds the folder's lock.
const LOCK_NAME: &str = "cache.lock";

/// How many hashes [`AssetCache::has_held`] remembers.
const HELD_CAP: usize = 4096;

/// The hashes that most recently passed through the cache, newest last, at most `cap`.
#[derive(Debug)]
struct HeldSet {
    cap: usize,
    order: VecDeque<ContentHash>,
    set: HashSet<ContentHash>,
}

impl HeldSet {
    fn new(cap: usize) -> Self {
        Self {
            cap,
            order: VecDeque::new(),
            set: HashSet::new(),
        }
    }

    /// Remembers `hash` as the newest; forgets the oldest hashes past the cap.
    fn insert(&mut self, hash: ContentHash) {
        if !self.set.insert(hash) {
            if self.order.back() == Some(&hash) {
                return;
            }
            self.order.retain(|held| *held != hash);
        }
        self.order.push_back(hash);
        while self.order.len() > self.cap {
            if let Some(oldest) = self.order.pop_front() {
                self.set.remove(&oldest);
            }
        }
    }

    fn contains(&self, hash: &ContentHash) -> bool {
        self.set.contains(hash)
    }
}

/// Why [`AssetCache::put`] refused or failed.
#[derive(Debug)]
pub enum CacheError {
    /// The bytes' SHA-256 is not the key they were offered under.
    HashMismatch,
    /// The asset alone is larger than the cache's whole byte cap.
    TooLarge {
        /// The asset's size.
        len: u64,
        /// The cache's cap.
        cap: u64,
    },
    /// Writing or renaming the file failed.
    Io(std::io::Error),
}

impl std::fmt::Display for CacheError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::HashMismatch => write!(f, "asset bytes do not match their SHA-256 key"),
            Self::TooLarge { len, cap } => {
                write!(
                    f,
                    "asset of {len} bytes exceeds the cache cap of {cap} bytes"
                )
            }
            Self::Io(e) => write!(f, "asset cache I/O error: {e}"),
        }
    }
}

impl std::error::Error for CacheError {}

/// One cached file's bookkeeping.
#[derive(Debug, Clone, Copy)]
struct Entry {
    /// File size in bytes.
    len: u64,
    /// Recency stamp: larger is more recently used.
    used: u64,
}

/// Every entry plus the running total, under one lock.
#[derive(Debug, Default)]
struct Index {
    entries: HashMap<ContentHash, Entry>,
    total: u64,
    clock: u64,
}

impl Index {
    const fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// Marks `hash` most recently used; `false` if it is not indexed.
    fn touch(&mut self, hash: &ContentHash) -> bool {
        let used = self.tick();
        if let Some(entry) = self.entries.get_mut(hash) {
            entry.used = used;
            return true;
        }
        false
    }

    /// Indexes `hash` (`len` bytes) as most recently used.
    fn insert(&mut self, hash: ContentHash, len: u64) {
        let used = self.tick();
        if let Some(previous) = self.entries.insert(hash, Entry { len, used }) {
            self.total -= previous.len;
        }
        self.total += len;
    }

    /// Forgets `hash`.
    fn remove(&mut self, hash: &ContentHash) {
        if let Some(entry) = self.entries.remove(hash) {
            self.total -= entry.len;
        }
    }
}

/// The bounded on-disk LRU of asset bytes -- see the module doc comment.
#[derive(Debug)]
pub struct AssetCache {
    dir: PathBuf,
    cap_bytes: u64,
    index: Mutex<Index>,
    /// The hashes whose verified bytes this cache stored or returned most recently (see the
    /// module doc comment's "Held").
    held: Mutex<HeldSet>,
    /// The bytes some live holder has in memory, by hash (see [`Self::pinned_bytes`]).
    pinned: Mutex<HashMap<ContentHash, Weak<Vec<u8>>>>,
    /// How long (milliseconds) the viewer has to start sending a map this cache asked it for
    /// ([`Self::asset_wait`]).
    asset_wait_millis: AtomicU64,
    /// The lock on the folder, held for as long as the cache is open.
    _lock: fs::File,
}

/// Takes the exclusive lock on `dir` (the file [`LOCK_NAME`]).
///
/// # Errors
///
/// The I/O error of creating the lock file, or an error saying another process holds the
/// folder.
fn lock_folder(dir: &Path) -> std::io::Result<fs::File> {
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(LOCK_NAME))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(fs::TryLockError::WouldBlock) => Err(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            format!(
                "the asset cache folder {} is in use by another process (it holds {LOCK_NAME}); \
                 give each process its own folder",
                dir.display()
            ),
        )),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

impl AssetCache {
    /// Opens (creating it if needed) the cache in `dir` with a total byte cap of
    /// `cap_bytes`, indexing the `*.hdr` files already there (oldest modification first
    /// in LRU order), deleting leftover `*.tmp` files and anything over the cap.
    ///
    /// # Errors
    ///
    /// The I/O error when `dir` cannot be created or listed.
    pub fn open(dir: &Path, cap_bytes: u64) -> std::io::Result<Self> {
        fs::create_dir_all(dir)?;
        // One process per folder: the leftovers removed below are only leftovers when nobody
        // else is writing here.
        let lock = lock_folder(dir)?;
        let mut found: Vec<(ContentHash, u64, std::time::SystemTime)> = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let extension = path.extension().and_then(|e| e.to_str());
            if extension == Some(TEMP_EXTENSION) {
                let _ = fs::remove_file(&path);
                continue;
            }
            let Some(hash) = parse_asset_name(&path) else {
                // An `.hdr` file the cache would never read (not named by a lower-case hash)
                // only takes room: it is foreign.
                if extension == Some(ASSET_EXTENSION) {
                    let _ = fs::remove_file(&path);
                }
                continue;
            };
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_file() {
                let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                found.push((hash, meta.len(), modified));
            }
        }
        found.sort_by_key(|(_, _, modified)| *modified);
        let cache = Self {
            dir: dir.to_path_buf(),
            cap_bytes,
            index: Mutex::new(Index::default()),
            held: Mutex::new(HeldSet::new(HELD_CAP)),
            pinned: Mutex::new(HashMap::new()),
            asset_wait_millis: AtomicU64::new(duration_millis(super::ASSET_WAIT)),
            _lock: lock,
        };
        cache.with_index(|index| {
            for (hash, len, _) in found {
                index.insert(hash, len);
            }
            cache.evict_to_fit(index, None);
        });
        Ok(cache)
    }

    /// How long a client has to START sending a map this cache asks it for: [`super::ASSET_WAIT`]
    /// unless [`Self::set_asset_wait`] changed it.
    #[must_use]
    pub fn asset_wait(&self) -> Duration {
        Duration::from_millis(self.asset_wait_millis.load(Ordering::Relaxed))
    }

    /// Sets how long a client has to start sending a requested map (a test shortens it to see
    /// the wait end without waiting a minute).
    pub fn set_asset_wait(&self, wait: Duration) {
        self.asset_wait_millis
            .store(duration_millis(wait), Ordering::Relaxed);
    }

    /// The directory this cache stores its files in.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The total byte cap.
    #[must_use]
    pub const fn cap_bytes(&self) -> u64 {
        self.cap_bytes
    }

    /// The bytes currently cached, in total.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.lock().total
    }

    /// Whether `hash` is cached (without touching its recency).
    #[must_use]
    pub fn contains(&self, hash: &ContentHash) -> bool {
        self.lock().entries.contains_key(hash)
    }

    /// Whether verified bytes of `hash` passed through this cache in this process
    /// ([`Self::put`] accepted their hash, or [`Self::get`] returned them) -- even if the
    /// file has since been evicted or could not be stored.
    #[must_use]
    pub fn has_held(&self, hash: &ContentHash) -> bool {
        self.lock_held().contains(hash)
    }

    fn note_held(&self, hash: &ContentHash) {
        self.lock_held().insert(*hash);
    }

    fn lock_held(&self) -> std::sync::MutexGuard<'_, HeldSet> {
        crate::blocks::lock::lock(&self.held)
    }

    /// The path an asset with `hash` is stored at -- always directly inside
    /// [`Self::dir`], named only by the hash's hex digits.
    #[must_use]
    pub fn path_for(&self, hash: &ContentHash) -> PathBuf {
        self.dir
            .join(format!("{}.{ASSET_EXTENSION}", hash_hex(hash)))
    }

    /// The cached bytes of `hash`, marking it most recently used; `None` if absent,
    /// unreadable, or corrupt (a file whose SHA-256 no longer matches is deleted).
    #[must_use]
    pub fn get(&self, hash: &ContentHash) -> Option<Vec<u8>> {
        if !self.with_index(|index| index.touch(hash)) {
            return None;
        }
        let path = self.path_for(hash);
        match fs::read(&path) {
            Ok(bytes) if content_hash(&bytes) == *hash => {
                self.note_held(hash);
                Some(bytes)
            }
            Ok(_) => self.settle_failed_read(hash),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                self.settle_failed_read(hash)
            }
            Err(error) => {
                // A read that failed is not proof the file is bad: it stays.
                tracing::warn!("asset cache: could not read {}: {error}", path.display());
                None
            }
        }
    }

    /// The bytes of `hash` once more, under the index lock, after a read that found the file
    /// corrupt or not there. What the read saw may be stale (a `put` can have written the file
    /// since), so the decision is made on this second read: a file whose bytes still do not
    /// hash to `hash` is deleted and forgotten; a file that is still not there is forgotten;
    /// one that now holds the right bytes is returned and left alone, indexed as it is.
    fn settle_failed_read(&self, hash: &ContentHash) -> Option<Vec<u8>> {
        let path = self.path_for(hash);
        let bytes = self.with_index(|index| match fs::read(&path) {
            Ok(bytes) if content_hash(&bytes) == *hash => Some(bytes),
            Ok(_) => {
                tracing::warn!("asset cache: {} is corrupt; dropping it", path.display());
                let _ = fs::remove_file(&path);
                index.remove(hash);
                None
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                index.remove(hash);
                None
            }
            Err(_) => None,
        });
        if bytes.is_some() {
            self.note_held(hash);
        }
        bytes
    }

    /// The bytes of `hash` that some holder still has in memory (pinned with
    /// [`Self::pin_bytes`]), so a second request for the same map reads and hashes nothing.
    #[must_use]
    pub fn pinned_bytes(&self, hash: &ContentHash) -> Option<Arc<Vec<u8>>> {
        self.lock_pinned().get(hash)?.upgrade()
    }

    /// Remembers that `bytes` (verified, the map `hash` names) are in memory for as long as a
    /// holder keeps the `Arc`. Entries whose holders are gone are dropped.
    pub fn pin_bytes(&self, hash: &ContentHash, bytes: &Arc<Vec<u8>>) {
        let mut pinned = self.lock_pinned();
        pinned.retain(|_, held| held.strong_count() > 0);
        pinned.insert(*hash, Arc::downgrade(bytes));
    }

    fn lock_pinned(&self) -> std::sync::MutexGuard<'_, HashMap<ContentHash, Weak<Vec<u8>>>> {
        crate::blocks::lock::lock(&self.pinned)
    }

    /// Stores `bytes` under `hash` (atomically, see the module doc comment), then evicts
    /// least-recently-used entries until the total fits the cap. Storing an asset that
    /// is already cached only refreshes its recency.
    ///
    /// # Errors
    ///
    /// [`CacheError::HashMismatch`] when `bytes` do not hash to `hash`;
    /// [`CacheError::TooLarge`] when `bytes` alone exceed the cap; [`CacheError::Io`]
    /// when writing fails (nothing partial is left behind).
    pub fn put(&self, hash: &ContentHash, bytes: &[u8]) -> Result<(), CacheError> {
        if content_hash(bytes) != *hash {
            return Err(CacheError::HashMismatch);
        }
        self.note_held(hash);
        let len = bytes.len() as u64;
        if len > self.cap_bytes {
            return Err(CacheError::TooLarge {
                len,
                cap: self.cap_bytes,
            });
        }
        if self.path_for(hash).is_file() && self.with_index(|index| index.touch(hash)) {
            return Ok(());
        }
        self.write_atomically(hash, bytes).map_err(CacheError::Io)?;
        self.with_index(|index| {
            index.insert(*hash, len);
            self.evict_to_fit(index, Some(hash));
        });
        Ok(())
    }

    /// Runs `f` on the index under its lock.
    fn with_index<R>(&self, f: impl FnOnce(&mut Index) -> R) -> R {
        f(&mut self.lock())
    }

    /// Writes `bytes` to a unique temp file in [`Self::dir`], flushes it to disk, and
    /// renames it onto the asset's final path ([`Self::path_for`]).
    fn write_atomically(&self, hash: &ContentHash, bytes: &[u8]) -> std::io::Result<()> {
        write_atomic(&self.path_for(hash), bytes)
    }

    /// Evicts least-recently-used entries (never `keep`) until `index.total` fits the
    /// cap, deleting their files.
    fn evict_to_fit(&self, index: &mut Index, keep: Option<&ContentHash>) {
        while index.total > self.cap_bytes {
            let victim = index
                .entries
                .iter()
                .filter(|(hash, _)| Some(*hash) != keep)
                .min_by_key(|(_, entry)| entry.used)
                .map(|(hash, _)| *hash);
            let Some(victim) = victim else {
                break;
            };
            if let Some(entry) = index.entries.remove(&victim) {
                index.total -= entry.len;
            }
            let path = self.path_for(&victim);
            if let Err(e) = fs::remove_file(&path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!("asset cache: could not evict {}: {e}", path.display());
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Index> {
        crate::blocks::lock::lock(&self.index)
    }
}

/// The hash a cached file's name encodes, if `path` is named `<64 hex digits>.hdr`.
fn parse_asset_name(path: &Path) -> Option<ContentHash> {
    if path.extension().and_then(|e| e.to_str()) != Some(ASSET_EXTENSION) {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    // Lower-case digits only: that is how `path_for` writes the name, so an upper-case name
    // would be indexed but never found.
    if stem.len() != 64 || !stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let mut hash = [0u8; 32];
    for (i, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&stem[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(hash)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    /// The files in `dir` other than the folder's lock.
    fn files(dir: &Path) -> usize {
        fs::read_dir(dir)
            .unwrap()
            .filter(|entry| entry.as_ref().unwrap().file_name() != LOCK_NAME)
            .count()
    }

    fn blob(tag: u8, len: usize) -> (ContentHash, Vec<u8>) {
        let bytes = vec![tag; len];
        (content_hash(&bytes), bytes)
    }

    #[test]
    fn put_then_get_round_trips_and_names_the_file_by_hex_hash_inside_the_dir() {
        let temp = TempDir::new("asset-cache-roundtrip");
        let dir = temp.path().to_path_buf();
        let cache = AssetCache::open(&dir, 1024).unwrap();
        let (hash, bytes) = blob(1, 100);
        cache.put(&hash, &bytes).unwrap();
        assert_eq!(cache.get(&hash).unwrap(), bytes);
        let path = cache.path_for(&hash);
        assert_eq!(path.parent(), Some(dir.as_path()));
        assert_eq!(
            path.file_name().unwrap().to_str().unwrap(),
            format!("{}.hdr", hash_hex(&hash))
        );
        assert_eq!(parse_asset_name(&path), Some(hash));
        // Nothing but the one asset file (no temp leftovers).
        assert_eq!(files(&dir), 1);
    }

    #[test]
    fn bytes_offered_under_the_wrong_hash_are_refused_and_not_stored() {
        let temp = TempDir::new("asset-cache-mismatch");
        let dir = temp.path().to_path_buf();
        let cache = AssetCache::open(&dir, 1024).unwrap();
        let (hash, _) = blob(1, 10);
        assert!(matches!(
            cache.put(&hash, b"other bytes"),
            Err(CacheError::HashMismatch)
        ));
        assert!(!cache.contains(&hash));
        assert_eq!(files(&dir), 0);
    }

    #[test]
    fn the_least_recently_used_entry_is_evicted_to_stay_under_the_cap() {
        let temp = TempDir::new("asset-cache-lru");
        let cache = AssetCache::open(temp.path(), 250).unwrap();
        let (a, a_bytes) = blob(1, 100);
        let (b, b_bytes) = blob(2, 100);
        let (c, c_bytes) = blob(3, 100);
        cache.put(&a, &a_bytes).unwrap();
        cache.put(&b, &b_bytes).unwrap();
        // Touching `a` makes `b` the least recently used.
        assert!(cache.get(&a).is_some());
        cache.put(&c, &c_bytes).unwrap();
        assert!(cache.contains(&a) && cache.contains(&c));
        assert!(!cache.contains(&b));
        assert!(!cache.path_for(&b).exists());
        assert!(cache.total_bytes() <= cache.cap_bytes());
    }

    #[test]
    fn an_asset_larger_than_the_whole_cap_is_refused() {
        let temp = TempDir::new("asset-cache-cap");
        let cache = AssetCache::open(temp.path(), 50).unwrap();
        let (hash, bytes) = blob(4, 51);
        assert!(matches!(
            cache.put(&hash, &bytes),
            Err(CacheError::TooLarge { len: 51, cap: 50 })
        ));
        assert_eq!(cache.total_bytes(), 0);
    }

    #[test]
    fn reopening_indexes_existing_files_ignores_foreign_names_and_drops_temp_files() {
        let temp = TempDir::new("asset-cache-reopen");
        let dir = temp.path().to_path_buf();
        let (hash, bytes) = blob(5, 40);
        {
            let cache = AssetCache::open(&dir, 1024).unwrap();
            cache.put(&hash, &bytes).unwrap();
        }
        fs::write(dir.join("notes.txt"), b"not an asset").unwrap();
        fs::write(dir.join("abc.hdr"), b"short name").unwrap();
        fs::write(dir.join("partial.tmp"), b"half a write").unwrap();
        let cache = AssetCache::open(&dir, 1024).unwrap();
        assert!(cache.contains(&hash));
        assert_eq!(cache.total_bytes(), 40);
        assert!(!dir.join("partial.tmp").exists());
        // A foreign `.hdr` only takes room; any other foreign file is left alone.
        assert!(!dir.join("abc.hdr").exists());
        assert!(dir.join("notes.txt").exists());
        assert_eq!(cache.get(&hash).unwrap(), bytes);
    }

    #[test]
    fn a_corrupted_file_is_dropped_on_read() {
        let temp = TempDir::new("asset-cache-corrupt");
        let cache = AssetCache::open(temp.path(), 1024).unwrap();
        let (hash, bytes) = blob(6, 30);
        cache.put(&hash, &bytes).unwrap();
        fs::write(cache.path_for(&hash), b"tampered").unwrap();
        assert!(cache.get(&hash).is_none());
        assert!(!cache.contains(&hash));
        assert!(!cache.path_for(&hash).exists());
    }

    #[test]
    fn the_held_set_is_bounded_and_forgets_its_oldest_hashes_first() {
        let hashes: Vec<ContentHash> = (0u8..5).map(|tag| [tag; 32]).collect();
        let mut held = HeldSet::new(3);
        for hash in &hashes {
            held.insert(*hash);
        }
        assert!(!held.contains(&hashes[0]) && !held.contains(&hashes[1]));
        assert!(hashes[2..].iter().all(|hash| held.contains(hash)));
        // Using an old hash again renews it, so the next oldest is forgotten instead.
        held.insert(hashes[2]);
        held.insert([9; 32]);
        assert!(held.contains(&hashes[2]));
        assert!(!held.contains(&hashes[3]));
        assert_eq!(held.set.len(), 3);
        assert_eq!(held.order.len(), 3);
    }

    #[test]
    fn the_cache_remembers_a_hash_it_stored_and_keeps_its_memory_bounded() {
        let temp = TempDir::new("asset-cache-held");
        let cache = AssetCache::open(temp.path(), 1024).unwrap();
        for tag in 0..=u8::MAX {
            let (hash, bytes) = blob(tag, 1);
            cache.put(&hash, &bytes).unwrap();
        }
        let (newest, _) = blob(u8::MAX, 1);
        assert!(cache.has_held(&newest));
        assert!(cache.lock_held().order.len() <= HELD_CAP);
    }

    /// The held set of a cache is bounded by `HELD_CAP`: one hash more forgets the oldest.
    #[test]
    fn the_cache_forgets_the_oldest_held_hash_past_its_bound() {
        let temp = TempDir::new("asset-cache-held-bound");
        let cache = AssetCache::open(temp.path(), 1024).unwrap();
        let tagged = |n: usize| content_hash(&n.to_le_bytes());
        (0..=HELD_CAP).for_each(|n| cache.note_held(&tagged(n)));
        assert!(!cache.has_held(&tagged(0)));
        assert!(cache.has_held(&tagged(1)) && cache.has_held(&tagged(HELD_CAP)));
    }

    #[test]
    fn only_exact_64_hex_digit_names_parse() {
        let hash = [0xA5u8; 32];
        let name = format!("{}.hdr", hash_hex(&hash));
        assert_eq!(parse_asset_name(Path::new(&name)), Some(hash));
        for bad in [
            "a5.hdr",
            "../a5a5.hdr",
            &format!("{}.tmp", hash_hex(&hash)),
            &format!("{}x.hdr", &hash_hex(&hash)[..63]),
        ] {
            assert_eq!(parse_asset_name(Path::new(bad)), None, "{bad}");
        }
        // The cache writes lower-case names, so an upper-case one would never be found.
        let upper = format!("{}.hdr", hash_hex(&hash).to_uppercase());
        assert_eq!(parse_asset_name(Path::new(&upper)), None);
    }

    /// A read that fails is not proof the file is bad, so it is neither deleted
    /// nor forgotten.
    #[test]
    fn a_read_that_fails_does_not_delete_the_asset() {
        let temp = TempDir::new("asset-cache-read-error");
        let cache = AssetCache::open(temp.path(), 1024).unwrap();
        let (hash, bytes) = blob(7, 30);
        cache.put(&hash, &bytes).unwrap();
        // A folder where the file goes: reading it fails, but not with "not found".
        fs::remove_file(cache.path_for(&hash)).unwrap();
        fs::create_dir(cache.path_for(&hash)).unwrap();
        assert!(cache.get(&hash).is_none());
        assert!(cache.contains(&hash), "the entry stays: nothing was proven");
        assert!(cache.path_for(&hash).is_dir());
    }

    /// A file that is simply gone is forgotten.
    #[test]
    fn a_file_that_is_gone_is_forgotten() {
        let temp = TempDir::new("asset-cache-gone");
        let cache = AssetCache::open(temp.path(), 1024).unwrap();
        let (hash, bytes) = blob(8, 30);
        cache.put(&hash, &bytes).unwrap();
        fs::remove_file(cache.path_for(&hash)).unwrap();
        assert!(cache.get(&hash).is_none());
        assert!(!cache.contains(&hash));
        assert_eq!(cache.total_bytes(), 0);
    }

    /// A reader that saw bad bytes must not delete the good file a `put` has
    /// written since.
    #[test]
    fn a_late_reader_does_not_delete_a_file_that_was_replaced() {
        let temp = TempDir::new("asset-cache-late-reader");
        let cache = AssetCache::open(temp.path(), 1024).unwrap();
        let (hash, bytes) = blob(9, 30);
        cache.put(&hash, &bytes).unwrap();
        // The reader's first read saw this ...
        fs::write(cache.path_for(&hash), b"torn").unwrap();
        // ... and a `put` replaced it before the reader got to decide.
        fs::write(cache.path_for(&hash), &bytes).unwrap();
        assert_eq!(cache.settle_failed_read(&hash), Some(bytes));
        assert!(cache.contains(&hash));
        assert!(cache.path_for(&hash).is_file());
    }

    /// A reader whose read found the file gone (an eviction) must not drop the index
    /// entry of the file a `put` has written again since: the bytes would stay on disk
    /// uncounted. Fails if the not-found decision removes the entry without looking again.
    #[test]
    fn a_late_reader_does_not_forget_a_file_that_was_written_again() {
        let temp = TempDir::new("asset-cache-late-not-found");
        let cache = AssetCache::open(temp.path(), 1024).unwrap();
        let (hash, bytes) = blob(11, 30);
        cache.put(&hash, &bytes).unwrap();
        // The reader's read found the file gone ...
        fs::remove_file(cache.path_for(&hash)).unwrap();
        // ... and a `put` wrote it again before the reader got to decide.
        cache.put(&hash, &bytes).unwrap();
        assert_eq!(cache.settle_failed_read(&hash), Some(bytes));
        assert!(cache.contains(&hash));
        assert_eq!(cache.total_bytes(), 30);
        assert!(cache.path_for(&hash).is_file());
    }

    /// A second process on the same folder is refused and leaves the first one's
    /// in-flight files alone.
    #[test]
    fn a_second_open_of_the_same_folder_is_refused_and_removes_nothing() {
        let temp = TempDir::new("asset-cache-two-openers");
        let first = AssetCache::open(temp.path(), 1024).unwrap();
        let in_flight = temp.join("being-written.tmp");
        fs::write(&in_flight, b"half").unwrap();
        let error = AssetCache::open(temp.path(), 1024).unwrap_err();
        assert!(error.to_string().contains("another process"), "{error}");
        assert!(in_flight.is_file());
        drop(first);
        // Once the first is closed the folder is free again (and the leftover goes).
        AssetCache::open(temp.path(), 1024).unwrap();
        assert!(!in_flight.exists());
    }

    /// An upper-case name is foreign: not counted, and its room is given back.
    #[test]
    fn an_upper_case_file_name_is_not_indexed_and_is_removed() {
        let temp = TempDir::new("asset-cache-upper");
        let hash = [0xABu8; 32];
        let upper = temp.join(format!("{}.hdr", hash_hex(&hash).to_uppercase()));
        fs::write(&upper, vec![1u8; 40]).unwrap();
        let cache = AssetCache::open(temp.path(), 1024).unwrap();
        assert_eq!(cache.total_bytes(), 0);
        assert!(!cache.contains(&hash));
        assert!(!upper.exists());
    }

    /// A second holder of the same map reuses the bytes a live holder pinned; once
    /// nobody holds them they are read again.
    #[test]
    fn pinned_bytes_are_shared_while_a_holder_lives_and_forgotten_after() {
        let temp = TempDir::new("asset-cache-pinned");
        let cache = AssetCache::open(temp.path(), 1024).unwrap();
        let (hash, bytes) = blob(10, 30);
        assert!(cache.pinned_bytes(&hash).is_none());
        let held = Arc::new(bytes);
        cache.pin_bytes(&hash, &held);
        let shared = cache.pinned_bytes(&hash).unwrap();
        assert!(Arc::ptr_eq(&held, &shared));
        drop((held, shared));
        assert!(cache.pinned_bytes(&hash).is_none());
    }
}
