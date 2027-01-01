//! Tests of the on-disk store: metadata, folder handling and (with `path-cache-disk`) tiles.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

#[cfg(feature = "path-cache-disk")]
use super::tests_compress::{MODES, real_tiles};
use super::{
    key::{CACHE_FORMAT_VERSION, CODE_VERSION, CacheKey, CacheKeyInputs},
    persist::{
        CacheMeta, CreateError, HEARTBEAT_SECS, KeyFolder, MetaRead, RebuildReason,
        UNFINISHED_GRACE_SECS, put_back, read_meta_checked, temporary_path, unix_now, within_grace,
    },
    positions::BuildSettings,
    tests_support::{Rig, glass},
};
use crate::renderer::accel::CacheCompression;

/// A uniquely named folder under the system temp folder, removed when dropped.
pub(super) struct TempDir(PathBuf);

impl TempDir {
    pub(super) fn new(label: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "pleochroma_path_cache_{label}_{}_{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("temp folder");
        Self(path)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
        let mut lock = self.0.clone().into_os_string();
        lock.push(".lock");
        let _ = fs::remove_file(lock);
    }
}

/// The parsed `meta.json` of `dir`; `None` for every other outcome of reading it.
pub(super) fn read_meta(dir: &Path) -> Option<CacheMeta> {
    match read_meta_checked(dir) {
        MetaRead::Ok(meta) => Some(meta),
        MetaRead::Missing | MetaRead::Unreadable(_) | MetaRead::Malformed => None,
    }
}

/// The key and the metadata of a 12 x 12 cube frame with 8 pixel tiles (four tiles), created at
/// Unix second 1000.
pub(super) fn sample_meta(compression: CacheCompression) -> (CacheKey, CacheMeta) {
    let rig = Rig::cube_from_above(glass());
    let scene = rig.scene(12, 8);
    let settings = BuildSettings {
        tile: 8,
        ..BuildSettings::default()
    };
    let inputs = CacheKeyInputs::from_scene(&scene, &settings);
    let key = CacheKey::new(&inputs);
    let meta = CacheMeta::describe(&inputs, &key, compression, 1000);
    (key, meta)
}

#[test]
fn the_description_names_the_inputs() {
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    assert_eq!(meta.format_version, CACHE_FORMAT_VERSION);
    assert_eq!(meta.key, key.to_string());
    assert_eq!(meta.material, "cache test glass");
    assert_eq!(meta.plane_count, 6);
    assert_eq!((meta.width, meta.height), (12, 12));
    assert_eq!(meta.max_bounces, 8);
    assert_eq!(meta.tile, 8);
    assert_eq!(meta.tile_count, 4);
    assert_eq!(meta.stored_tiles, 0);
    assert_eq!(meta.compression, CacheCompression::Zstd);
    assert_eq!((meta.created_unix, meta.last_used_unix), (1000, 1000));
    assert_eq!(meta.size_bytes, 0);
    assert!(!meta.complete);
}

#[test]
fn meta_json_round_trips_and_stays_readable() {
    for mode in [
        CacheCompression::None,
        CacheCompression::Zstd,
        CacheCompression::Lz4,
    ] {
        let (_, mut meta) = sample_meta(mode);
        meta.size_bytes = u64::MAX;
        meta.complete = true;
        let text = meta.to_json();
        assert_eq!(CacheMeta::from_json(&text), Some(meta));
        assert!(text.contains("\"material\": \"cache test glass\""));
        assert!(text.contains("\"width\": 12"));
        assert!(text.contains("\"tile_count\": 4"));
        assert!(text.contains("\"complete\": true"));
        assert!(text.contains(&format!("\"format_version\": {CACHE_FORMAT_VERSION}")));
    }
}

#[test]
fn meta_strings_with_quotes_slashes_and_control_characters_survive() {
    let (_, mut meta) = sample_meta(CacheCompression::None);
    meta.material =
        "a \"quoted\" \\ name\nwith\ttab, {braces}, \"width\": 99 and \u{1} \u{e9}\u{4e2d}"
            .to_string();
    let parsed = CacheMeta::from_json(&meta.to_json()).expect("parses");
    assert_eq!(parsed, meta);
}

#[test]
fn a_malformed_meta_is_none() {
    let (_, meta) = sample_meta(CacheCompression::Zstd);
    let good = meta.to_json();
    assert_eq!(CacheMeta::from_json(""), None);
    assert_eq!(CacheMeta::from_json("{}"), None);
    assert_eq!(CacheMeta::from_json("not json"), None);
    assert_eq!(CacheMeta::from_json(&good[..good.len() / 2]), None);
    assert_eq!(
        CacheMeta::from_json(&good.replace("\"zstd\"", "\"gzip\"")),
        None
    );
    assert_eq!(
        CacheMeta::from_json(&good.replace("\"complete\": false", "\"complete\": maybe")),
        None
    );
    assert_eq!(
        CacheMeta::from_json(&good.replace("\"tile\": 8", "\"tile\": -1")),
        None
    );
}

#[test]
fn the_folder_types_can_cross_threads() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<KeyFolder>();
    assert_send_sync::<CacheMeta>();
}

#[test]
fn tile_files_are_numbered_and_carry_the_mode_extension() {
    let root = TempDir::new("paths");
    for (mode, expected) in [
        (CacheCompression::Zstd, "00007.zst"),
        (CacheCompression::Lz4, "00007.lz4"),
        (CacheCompression::None, "00007.bin"),
    ] {
        let (key, meta) = sample_meta(mode);
        let folder = KeyFolder::create(root.path(), &key, meta).expect("creates");
        let path = folder.tile_path(7);
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some(expected)
        );
        assert_eq!(path.parent(), Some(folder.dir().join("tiles").as_path()));
        assert_eq!(folder.dir(), KeyFolder::folder_path(root.path(), &key));
    }
}

#[test]
fn a_key_folder_is_named_by_the_key_hex() {
    let (key, _) = sample_meta(CacheCompression::Zstd);
    let path = KeyFolder::folder_path(Path::new("root"), &key);
    assert_eq!(
        path.file_name().and_then(|name| name.to_str()),
        Some(key.to_string().as_str())
    );
    assert_eq!(key.to_string().len(), 32);
}

#[test]
fn create_makes_an_unfinished_folder_that_open_refuses_and_deletes() {
    let root = TempDir::new("unfinished");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let folder = KeyFolder::create(root.path(), &key, meta.clone()).expect("creates");
    assert!(folder.dir().join("tiles").is_dir());
    assert_eq!(read_meta(folder.dir()), Some(meta));
    assert!(!folder.meta().complete);

    assert_eq!(
        KeyFolder::open(root.path(), &key).err(),
        Some(RebuildReason::Incomplete)
    );
    assert!(!folder.dir().exists(), "an unfinished cache is deleted");
}

#[test]
fn a_finished_folder_opens_with_its_meta() {
    let root = TempDir::new("finished");
    let (key, meta) = sample_meta(CacheCompression::Lz4);
    let mut folder = KeyFolder::create(root.path(), &key, meta).expect("creates");
    folder.finish(1234).expect("finishes");
    assert!(folder.meta().complete);

    let opened = KeyFolder::open(root.path(), &key).expect("opens");
    assert_eq!(opened.meta().size_bytes, 1234);
    assert!(opened.meta().complete);
    assert_eq!(opened.meta().compression, CacheCompression::Lz4);
    assert_eq!(opened.meta().created_unix, 1000);
    assert!(opened.meta().last_used_unix >= 1000);
}

#[test]
fn mark_used_stores_the_last_used_time() {
    let root = TempDir::new("used");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let mut folder = KeyFolder::create(root.path(), &key, meta).expect("creates");
    folder.finish(10).expect("finishes");
    folder.mark_used_at(5000).expect("marks");
    assert_eq!(
        read_meta(folder.dir()).map(|m| m.last_used_unix),
        Some(5000)
    );
    let opened = KeyFolder::open(root.path(), &key).expect("opens");
    assert_eq!(opened.meta().last_used_unix, 5000);
    assert_eq!(opened.meta().created_unix, 1000, "creation time is kept");
}

#[test]
fn a_missing_key_is_missing_and_nothing_is_created() {
    let root = TempDir::new("missing");
    let (key, _) = sample_meta(CacheCompression::Zstd);
    assert_eq!(
        KeyFolder::open(root.path(), &key).err(),
        Some(RebuildReason::Missing)
    );
    assert_eq!(fs::read_dir(root.path()).expect("lists").count(), 0);
}

#[test]
fn a_meta_that_is_not_json_deletes_the_folder() {
    let root = TempDir::new("badmeta");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let folder = KeyFolder::create(root.path(), &key, meta).expect("creates");
    fs::write(folder.dir().join("meta.json"), "garbage").expect("writes");
    assert_eq!(
        KeyFolder::open(root.path(), &key).err(),
        Some(RebuildReason::BadMeta)
    );
    assert!(!folder.dir().exists());
}

#[test]
fn a_meta_of_another_format_version_deletes_the_folder() {
    let root = TempDir::new("version");
    let (key, mut meta) = sample_meta(CacheCompression::Zstd);
    meta.format_version = CACHE_FORMAT_VERSION + 1;
    meta.complete = true;
    let folder = KeyFolder::create(root.path(), &key, meta.clone()).expect("creates");
    // `create` leaves the cache unfinished; rewrite the meta as a finished old-format one.
    fs::write(folder.dir().join("meta.json"), meta.to_json()).expect("writes");
    assert_eq!(
        KeyFolder::open(root.path(), &key).err(),
        Some(RebuildReason::VersionChanged {
            found: CACHE_FORMAT_VERSION + 1
        })
    );
    assert!(!folder.dir().exists());
}

#[test]
fn a_meta_that_names_another_key_deletes_the_folder() {
    let root = TempDir::new("otherkey");
    let (key, mut meta) = sample_meta(CacheCompression::Zstd);
    meta.key = CacheKey::from_bytes([9; 16]).to_string();
    let mut folder = KeyFolder::create(root.path(), &key, meta).expect("creates");
    folder.finish(1).expect("finishes");
    assert_eq!(
        KeyFolder::open(root.path(), &key).err(),
        Some(RebuildReason::BadMeta)
    );
    assert!(!folder.dir().exists());
}

/// `meta.json` names the code version that wrote the cache, and the field round-trips.
#[test]
fn the_meta_names_the_code_version_that_wrote_the_cache() {
    let (_, meta) = sample_meta(CacheCompression::Zstd);
    assert_eq!(meta.code_version, CODE_VERSION);
    assert_ne!(meta.code_version, "");
    let text = meta.to_json();
    assert!(text.contains(&format!("\"code_version\": \"{CODE_VERSION}\"")));
    let parsed = CacheMeta::from_json(&text).expect("parses");
    assert_eq!(parsed.code_version, CODE_VERSION);
    // A meta of an older build has no such field and is not usable.
    let old: String = text
        .lines()
        .filter(|line| !line.contains("code_version"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(CacheMeta::from_json(&old), None);
}

/// A finished folder written by another code version is deleted, even under the right key
/// (the key embeds the version, so this only guards a folder that was moved or edited).
#[test]
fn a_meta_of_another_code_version_deletes_the_folder() {
    let root = TempDir::new("codeversion");
    let (key, mut meta) = sample_meta(CacheCompression::Zstd);
    meta.code_version = format!("{CODE_VERSION}-other");
    let mut folder = KeyFolder::create(root.path(), &key, meta).expect("creates");
    folder.finish(1).expect("finishes");
    assert_eq!(
        KeyFolder::open(root.path(), &key).err(),
        Some(RebuildReason::BadMeta)
    );
    assert!(!folder.dir().exists());
}

#[test]
fn create_replaces_what_was_there() {
    let root = TempDir::new("replace");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let first = KeyFolder::create(root.path(), &key, meta.clone()).expect("creates");
    let stray = first.dir().join("tiles").join("00000.zst");
    fs::write(&stray, "old").expect("writes");
    let second = KeyFolder::create(root.path(), &key, meta).expect("creates again");
    assert!(!stray.exists());
    assert!(second.dir().join("tiles").is_dir());
}

/// `create` does not wipe an unfinished folder another process is writing (stamped within
/// the grace period): it reports `InUse` and keeps every file and the meta; a stale unfinished
/// folder (stamp 1000) and a finished folder that is invalid for the key are replaced, but a
/// finished valid folder is kept (`Exists`). This is the call `cache_run::open_persist` makes: on
/// `InUse` it renders without persisting, on `Exists` it loads the cache or renders without
/// persisting.
#[test]
fn create_refuses_a_fresh_unfinished_folder_and_keeps_its_files() {
    let root = TempDir::new("in_use");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let first = KeyFolder::create_at(root.path(), &key, meta.clone(), 1000).expect("creates");
    let stray = first.dir().join("tiles").join("00000.zst");
    fs::write(&stray, "being written").expect("writes");

    let refused = KeyFolder::create_at(root.path(), &key, meta.clone(), 1010);
    assert!(refused.as_ref().err().is_some_and(CreateError::is_in_use));
    assert!(stray.exists(), "the other writer's tile is kept");
    assert_eq!(read_meta(first.dir()), Some(meta.clone()));
    let at_the_limit = 1000 + UNFINISHED_GRACE_SECS - 1;
    assert!(KeyFolder::create_at(root.path(), &key, meta.clone(), at_the_limit).is_err());
    assert!(stray.exists());

    // Stamped 1000 and far in the past: replaced, as an abandoned folder.
    let second = KeyFolder::create_at(
        root.path(),
        &key,
        meta.clone(),
        1000 + UNFINISHED_GRACE_SECS,
    )
    .expect("a stale folder is replaced");
    assert!(!stray.exists());
    assert!(second.dir().join("tiles").is_dir());

    // A finished valid cache is never wiped, whatever its stamp: `Exists`, files kept.
    let mut finished = second;
    finished.finish(10).expect("finishes");
    let tile = finished.dir().join("tiles").join("00000.zst");
    fs::write(&tile, "finished").expect("writes");
    let exists = KeyFolder::create_at(root.path(), &key, meta.clone(), 1_000_000_000_000);
    assert!(exists.as_ref().err().is_some_and(CreateError::is_exists));
    assert!(tile.exists(), "a finished cache is kept");
    assert!(read_meta(finished.dir()).expect("meta").complete);

    // A finished folder of another code version is invalid for the key and is replaced.
    let mut other = read_meta(finished.dir()).expect("meta");
    other.code_version = "another build".to_owned();
    fs::write(finished.dir().join("meta.json"), other.to_json()).expect("writes");
    KeyFolder::create_at(root.path(), &key, meta, 1000).expect("an invalid folder is replaced");
    assert!(!tile.exists());
}

/// A folder moved aside that cannot be put back (the key was
/// claimed meanwhile) stays, with its bytes, and the claimant's folder is untouched. Fails when
/// a failed restore deletes the moved folder.
#[test]
fn a_moved_aside_folder_that_cannot_be_put_back_is_kept() {
    let root = TempDir::new("orphan");
    let moved = root.path().join("moved");
    let claimed = root.path().join("claimed");
    fs::create_dir_all(moved.join("tiles")).expect("creates");
    fs::write(moved.join("tiles").join("00000.zst"), "displaced").expect("writes");
    fs::create_dir_all(claimed.join("tiles")).expect("creates");
    fs::write(claimed.join("keep.txt"), "x").expect("writes");
    put_back(&moved, &claimed);
    assert_eq!(
        fs::read(moved.join("tiles").join("00000.zst")).expect("the displaced folder stays"),
        b"displaced"
    );
    assert!(
        claimed.join("keep.txt").is_file(),
        "the claimant is untouched"
    );
    // When the key is free the folder is simply put back.
    let free = root.path().join("free");
    fs::create_dir_all(&free).expect("creates");
    let target = root.path().join("target");
    put_back(&free, &target);
    assert!(target.is_dir() && !free.exists());
}

#[cfg(feature = "path-cache-disk")]
mod admission;
mod claim;
mod limits;
mod unreadable;

/// The claim is atomic. A second `create_at` on a key whose folder was just claimed gets
/// `InUse` and the first caller's folder (files and meta) stays intact.
#[test]
fn a_second_create_on_a_fresh_key_is_in_use_and_leaves_the_first_folder_intact() {
    let root = TempDir::new("claim");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let first = KeyFolder::create_at(root.path(), &key, meta.clone(), 1000).expect("claims");
    let stray = first.dir().join("tiles").join("00000.zst");
    fs::write(&stray, "tile").expect("writes");
    let second = KeyFolder::create_at(root.path(), &key, meta.clone(), 1000);
    assert!(second.as_ref().err().is_some_and(CreateError::is_in_use));
    assert!(stray.exists());
    assert_eq!(read_meta(first.dir()), Some(meta));
    let leftovers = fs::read_dir(root.path())
        .expect("lists")
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().contains(".discard."))
        .count();
    assert_eq!(leftovers, 0, "nothing was moved aside");
}

/// Of many threads that create one fresh key at the same moment, exactly one wins; the
/// others get `InUse` and the folder is the winner's.
#[test]
fn of_many_simultaneous_creates_of_one_key_exactly_one_succeeds() {
    use std::sync::{Arc, Barrier};

    const THREADS: usize = 8;
    let root = TempDir::new("race");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let barrier = Arc::new(Barrier::new(THREADS));
    let outcomes: Vec<Result<KeyFolder, CreateError>> = std::thread::scope(|scope| {
        // Every thread starts before the first join: the barrier waits for all of them.
        let mut handles = Vec::new();
        for _ in 0..THREADS {
            let barrier = Arc::clone(&barrier);
            let meta = meta.clone();
            let (root, key) = (root.path(), &key);
            handles.push(scope.spawn(move || {
                barrier.wait();
                KeyFolder::create_at(root, key, meta, 1000)
            }));
        }
        handles
            .into_iter()
            .map(|handle| handle.join().expect("no panic"))
            .collect()
    });
    let won = outcomes.iter().filter(|outcome| outcome.is_ok()).count();
    assert_eq!(won, 1, "{outcomes:?}");
    assert!(
        outcomes
            .iter()
            .filter_map(|outcome| outcome.as_ref().err())
            .all(CreateError::is_in_use)
    );
    assert_eq!(
        read_meta(&KeyFolder::folder_path(root.path(), &key)),
        Some(meta)
    );
}

/// A running writer stamps its folder at most once a `HEARTBEAT_SECS`, with an injected
/// clock, so a build longer than the grace period is never taken for an abandoned one.
#[test]
fn a_running_writer_stamps_its_folder_so_a_long_build_is_never_abandoned() {
    let root = TempDir::new("heartbeat");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let mut folder = KeyFolder::create_at(root.path(), &key, meta.clone(), 1000).expect("creates");
    let stamp = |folder: &KeyFolder| read_meta(folder.dir()).expect("meta").last_used_unix;
    assert_eq!(stamp(&folder), 1000);

    assert!(
        !folder
            .heartbeat_at(1000 + HEARTBEAT_SECS - 1)
            .expect("heartbeat")
    );
    assert_eq!(stamp(&folder), 1000, "too early: nothing is written");
    assert!(
        folder
            .heartbeat_at(1000 + HEARTBEAT_SECS)
            .expect("heartbeat")
    );
    assert_eq!(stamp(&folder), 1000 + HEARTBEAT_SECS);
    assert!(!read_meta(folder.dir()).expect("meta").complete);

    // A build that runs for ten times the grace period, one beat a minute.
    let mut now = 1000 + HEARTBEAT_SECS;
    while now < 1000 + 10 * UNFINISHED_GRACE_SECS {
        now += HEARTBEAT_SECS;
        folder.heartbeat_at(now).expect("heartbeat");
        assert!(
            KeyFolder::create_at(root.path(), &key, meta.clone(), now + 1).is_err(),
            "a live writer's folder is in use at {now}"
        );
    }
    // The writer died: after the grace period the folder is replaced.
    assert!(KeyFolder::create_at(root.path(), &key, meta, now + UNFINISHED_GRACE_SECS).is_ok());
}

/// A `meta.json` tile count that is not the frame's (or is absurd) sizes no allocation and no
/// read loop; the folder is deleted instead.
#[test]
fn a_tile_count_that_is_not_the_frames_deletes_the_folder() {
    let root = TempDir::new("tilecount");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    for tile_count in [3, 5, u32::MAX] {
        let mut wrong = meta.clone();
        wrong.tile_count = tile_count;
        let mut folder = KeyFolder::create(root.path(), &key, wrong).expect("creates");
        folder.finish(10).expect("finishes");
        assert_eq!(
            KeyFolder::open(root.path(), &key).err(),
            Some(RebuildReason::BadMeta),
            "tile count {tile_count}"
        );
        assert!(!folder.dir().exists());
    }
}

/// Two processes writing one key never share a temporary file, and a finished write
/// leaves no temporary behind.
#[test]
fn temporary_files_are_named_per_process_and_leave_nothing_behind() {
    let target = Path::new("folder").join("meta.json");
    let first = temporary_path(&target, 1);
    let second = temporary_path(&target, 2);
    assert_ne!(first, second);
    assert_eq!(first.parent(), target.parent());
    assert!(first.to_string_lossy().ends_with(".1.tmp"));
    let root = TempDir::new("temporary");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let folder = KeyFolder::create(root.path(), &key, meta).expect("creates");
    let names: Vec<String> = fs::read_dir(folder.dir())
        .expect("lists")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names.iter().all(|name| {
            !std::path::Path::new(name)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("tmp"))
        }),
        "{names:?}"
    );
}

/// An unfinished folder used a moment ago may be another process's work in progress,
/// so `open` reports it and keeps it.
#[test]
fn an_unfinished_folder_used_a_moment_ago_is_left_alone() {
    let root = TempDir::new("grace");
    let (key, mut meta) = sample_meta(CacheCompression::Zstd);
    meta.created_unix = unix_now();
    meta.last_used_unix = unix_now();
    let folder = KeyFolder::create(root.path(), &key, meta).expect("creates");
    assert_eq!(
        KeyFolder::open(root.path(), &key).err(),
        Some(RebuildReason::Incomplete)
    );
    assert!(
        folder.dir().exists(),
        "another process may be writing this folder"
    );
}

#[test]
fn the_grace_period_ends_exactly_at_the_limit() {
    let now = 10_000;
    assert_eq!(UNFINISHED_GRACE_SECS, 600);
    assert!(within_grace(now, now - 599));
    assert!(!within_grace(now, now - 600));
    assert!(!within_grace(now, now - 601));
    // A folder stamped in the future has age zero.
    assert!(within_grace(now, now + 5));
    // The clock before the epoch reads 0: every unfinished folder looks fresh.
    assert!(within_grace(0, 1000));
    assert!(within_grace(0, 0));
}

#[test]
fn delete_removes_the_folder() {
    let root = TempDir::new("delete");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let folder = KeyFolder::create(root.path(), &key, meta).expect("creates");
    let dir = folder.dir().to_path_buf();
    folder.delete();
    assert!(!dir.exists());
}

/// The names under `root` that are not the key folder itself.
fn siblings(root: &Path, key: &CacheKey) -> Vec<String> {
    fs::read_dir(root)
        .expect("lists")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| *name != key.to_string())
        .collect()
}

/// A `meta.json` that cannot be read proves nothing about the folder, so it stays.
#[test]
fn an_unreadable_meta_keeps_the_folder() {
    let root = TempDir::new("unreadable");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let folder = KeyFolder::create(root.path(), &key, meta).expect("creates");
    let meta_path = folder.dir().join("meta.json");
    fs::remove_file(&meta_path).expect("removes");
    // A directory in place of the file: reading it fails with an error other than "not found".
    fs::create_dir(&meta_path).expect("creates the directory");
    assert!(
        matches!(read_meta_checked(folder.dir()), MetaRead::Unreadable(_)),
        "premise: the metadata is unreadable"
    );
    assert_eq!(
        KeyFolder::open(root.path(), &key).err(),
        Some(RebuildReason::Unreadable)
    );
    assert!(folder.dir().join("tiles").is_dir(), "the folder is kept");
    assert!(meta_path.is_dir());
    assert_eq!(siblings(root.path(), &key), Vec::<String>::new());
}

/// A `meta.json` that was read and is not valid removes the folder, without a leftover.
#[test]
fn a_malformed_meta_removes_the_folder() {
    let root = TempDir::new("malformed");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let folder = KeyFolder::create(root.path(), &key, meta).expect("creates");
    fs::write(folder.dir().join("meta.json"), "{ cut off").expect("writes");
    assert!(matches!(
        read_meta_checked(folder.dir()),
        MetaRead::Malformed
    ));
    assert_eq!(
        KeyFolder::open(root.path(), &key).err(),
        Some(RebuildReason::BadMeta)
    );
    assert!(!folder.dir().exists());
    assert!(siblings(root.path(), &key).is_empty(), "no `.discard` left");
}

/// A folder without `meta.json` may be one being moved or written; it waits for the grace
/// period before it goes.
#[test]
fn a_folder_without_meta_waits_for_the_grace() {
    let root = TempDir::new("nometa");
    let (key, meta) = sample_meta(CacheCompression::Zstd);
    let folder = KeyFolder::create(root.path(), &key, meta).expect("creates");
    fs::remove_file(folder.dir().join("meta.json")).expect("removes");
    let modified = fs::metadata(folder.dir())
        .expect("metadata")
        .modified()
        .expect("modified")
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after the epoch")
        .as_secs();
    assert!(matches!(read_meta_checked(folder.dir()), MetaRead::Missing));
    assert_eq!(
        KeyFolder::open_at(root.path(), &key, modified).err(),
        Some(RebuildReason::Incomplete)
    );
    assert!(folder.dir().exists(), "inside the grace period it stays");
    assert_eq!(
        KeyFolder::open_at(root.path(), &key, modified + UNFINISHED_GRACE_SECS + 1).err(),
        Some(RebuildReason::BadMeta)
    );
    assert!(!folder.dir().exists(), "after the grace period it goes");
    assert_eq!(siblings(root.path(), &key), Vec::<String>::new());
}

/// A meta that names another key was read and is wrong: the folder is removed.
#[test]
fn a_wrong_key_in_the_meta_removes_the_folder() {
    let root = TempDir::new("wrongkey");
    let (key, mut meta) = sample_meta(CacheCompression::Zstd);
    meta.key = CacheKey::from_bytes([7; 16]).to_string();
    let mut folder = KeyFolder::create(root.path(), &key, meta).expect("creates");
    folder.finish(1).expect("finishes");
    assert_eq!(
        KeyFolder::open(root.path(), &key).err(),
        Some(RebuildReason::BadMeta)
    );
    assert!(!folder.dir().exists());
    assert_eq!(siblings(root.path(), &key), Vec::<String>::new());
}

#[cfg(feature = "path-cache-disk")]
mod tiles;
