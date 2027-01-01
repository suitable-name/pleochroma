//! Eviction under concurrent writers and readers: a folder is
//! claimed by a rename to a unique `.discard.` name and judged there, so an active writer, a
//! reader that used the cache after the scan and a newer generation always survive; a crash at
//! any step leaves nothing but a leftover the next pass sweeps. The clock is a parameter.

use std::{fs, path::Path};

use super::{
    key::CacheKey,
    lru::{EvictionReport, enforce_limit_at, enforce_limit_report},
    persist::{EvictStep, KeyFolder, UNFINISHED_GRACE_SECS, unix_now},
    tests_persist::{TempDir, read_meta, sample_meta},
};
use crate::renderer::accel::CacheCompression;

/// The injected clock of the passes.
const NOW: u64 = 1_000_000;

fn key(n: u8) -> CacheKey {
    CacheKey::from_bytes([n; 16])
}

fn meta_of(key: &CacheKey, stamp: u64) -> super::persist::CacheMeta {
    let (_, mut meta) = sample_meta(CacheCompression::Zstd);
    meta.key = key.to_string();
    meta.created_unix = stamp;
    meta.last_used_unix = stamp;
    meta
}

/// A finished cache of `size` bytes last used at `used`.
fn add(root: &Path, n: u8, size: u64, used: u64) -> CacheKey {
    let key = key(n);
    let mut folder = KeyFolder::create_at(root, &key, meta_of(&key, used), NOW).expect("creates");
    folder.finish(size).expect("finishes");
    folder.mark_used_at(used).expect("marks");
    key
}

/// An unfinished cache last stamped at `stamp`.
fn add_unfinished(root: &Path, n: u8, stamp: u64) -> (CacheKey, KeyFolder) {
    let key = key(n);
    let folder = KeyFolder::create_at(root, &key, meta_of(&key, stamp), NOW).expect("creates");
    (key, folder)
}

fn exists(root: &Path, key: &CacheKey) -> bool {
    root.join(key.to_string()).is_dir()
}

fn run(
    root: &Path,
    limit: u64,
    hook: &mut dyn FnMut(&CacheKey, EvictStep) -> bool,
) -> EvictionReport {
    enforce_limit_at(root, limit, None, NOW, hook).expect("enforces")
}

/// A reader that uses the cache between the scan and the removal keeps it, and the pass
/// frees the space with the next cache instead. Fails when the planned folder is deleted
/// without looking again.
#[test]
fn a_cache_used_after_the_scan_survives_the_eviction() {
    let root = TempDir::new("evict_reader");
    let stale = add(root.path(), 1, 500, 100);
    let other = add(root.path(), 2, 500, 200);
    let report = run(root.path(), 500, &mut |at, step| {
        if *at == stale && step == EvictStep::BeforeDetach {
            let mut reader = KeyFolder::open(root.path(), &stale).expect("opens");
            reader.mark_used_at(NOW - 5).expect("the reader stamps it");
        }
        true
    });
    assert!(exists(root.path(), &stale), "the used cache stays");
    assert_eq!(report.skipped, vec![stale.to_string()]);
    assert_eq!(report.skipped_bytes, 500);
    assert_eq!(
        report.evicted,
        vec![other.to_string()],
        "the space comes from the next cache"
    );
    assert_eq!(
        read_meta(&root.path().join(stale.to_string()))
            .expect("meta")
            .last_used_unix,
        NOW - 5
    );
}

/// A folder that turns fresh between the scan and the eviction is looked at before the
/// rename: it never leaves its path (the hook for the moved-aside step is never reached).
#[test]
fn a_folder_that_turns_fresh_never_leaves_its_path() {
    let root = TempDir::new("evict_prejudge");
    let (key, mut writer) = add_unfinished(root.path(), 8, NOW - UNFINISHED_GRACE_SECS - 10);
    let mut steps = Vec::new();
    let report = run(root.path(), 0, &mut |at, step| {
        if *at == key {
            steps.push(step);
            if step == EvictStep::BeforeDetach {
                assert!(writer.heartbeat_at(NOW).expect("the writer stamps"));
            }
        }
        true
    });
    assert_eq!(
        steps,
        vec![EvictStep::BeforeDetach],
        "no rename was attempted"
    );
    assert_eq!(report.skipped, vec![key.to_string()]);
    assert_eq!(report.evicted, [] as [String; 0]);
    assert!(exists(root.path(), &key));
    assert_eq!(discard_leftovers(root.path()), 0);
}

/// The folder of an active writer (unfinished, stamped within the grace period) is never
/// removed, the skipped bytes are reported, and the writer can keep stamping its folder.
#[test]
fn an_active_writer_is_skipped_and_keeps_its_folder() {
    let root = TempDir::new("evict_writer");
    let (writing, mut writer) = add_unfinished(root.path(), 3, NOW - 30);
    let (abandoned, _) = add_unfinished(root.path(), 4, NOW - UNFINISHED_GRACE_SECS - 10);
    let report = run(root.path(), 0, &mut |_, _| true);
    assert!(
        exists(root.path(), &writing),
        "an active writer's folder stays"
    );
    assert!(
        !exists(root.path(), &abandoned),
        "an abandoned unfinished folder goes"
    );
    assert_eq!(report.evicted, vec![abandoned.to_string()]);
    assert_eq!(report.skipped, vec![writing.to_string()]);
    assert!(
        report.skipped_bytes > 0,
        "the skipped folder's bytes are counted"
    );
    assert!(
        writer
            .heartbeat_at(NOW + 100)
            .expect("the writer still writes")
    );
}

/// A newer generation that replaced the planned folder between the scan and the removal
/// survives; the generation the scan saw is gone with it.
#[test]
fn a_generation_that_replaced_the_planned_one_survives() {
    let root = TempDir::new("evict_generation");
    let old = add(root.path(), 5, 500, 10);
    let report = run(root.path(), 0, &mut |at, step| {
        if *at == old && step == EvictStep::BeforeDetach {
            fs::remove_dir_all(root.path().join(old.to_string())).expect("the old one is replaced");
            let meta = meta_of(&old, NOW);
            KeyFolder::create_at(root.path(), &old, meta, NOW)
                .expect("a new writer claims the key");
        }
        true
    });
    assert_eq!(report.evicted, [] as [String; 0]);
    assert_eq!(report.skipped, vec![old.to_string()]);
    let meta = read_meta(&root.path().join(old.to_string())).expect("the new generation's meta");
    assert_eq!((meta.complete, meta.last_used_unix), (false, NOW));
}

/// A finished replacement with the same
/// last-used second as the planned cache survives the eviction, and a handle of the replaced
/// generation neither stamps nor deletes it. Fails when eviction compares the stamp alone: the
/// replacement is then reported evicted and its marker is gone.
#[test]
fn a_same_second_replacement_survives_the_eviction() {
    const USED: u64 = 100;
    let root = TempDir::new("evict_same_second");
    let replaced = add(root.path(), 12, 500, USED);
    let control = add(root.path(), 13, 500, USED + 1);
    let folder = root.path().join(replaced.to_string());
    let marker = folder.join("tiles").join("replacement");
    let mut reader = KeyFolder::open(root.path(), &replaced).expect("opens the old generation");
    let mut replacements = 0;
    let report = run(root.path(), 0, &mut |at, step| {
        if *at == replaced && step == EvictStep::BeforeDetach {
            fs::remove_dir_all(&folder).expect("the old one goes");
            add(root.path(), 12, 500, USED);
            fs::write(&marker, b"new contents").expect("writes the marker");
            replacements += 1;
        }
        true
    });
    assert_eq!(
        replacements, 1,
        "the replacement happened between scan and detach"
    );
    assert_eq!(report.skipped, vec![replaced.to_string()]);
    assert_eq!(
        report.evicted,
        vec![control.to_string()],
        "the control goes"
    );
    assert_eq!(
        fs::read(&marker).expect("the replacement stays"),
        b"new contents"
    );
    assert_eq!(discard_leftovers(root.path()), 0);

    assert!(
        reader.mark_used_at(USED + 7).is_err(),
        "a stale handle cannot stamp"
    );
    reader.delete();
    let meta = read_meta(&folder).expect("the replacement's meta");
    assert_eq!((meta.complete, meta.last_used_unix), (true, USED));
    assert!(
        marker.is_file(),
        "a stale handle cannot delete the replacement"
    );
}

fn discard_leftovers(root: &Path) -> usize {
    fs::read_dir(root)
        .expect("lists")
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().contains(".discard."))
        .count()
}

/// A crash at each step of an eviction loses at most the planned cache: the other cache is
/// intact, the leftover is a `.discard.` folder, and the next pass sweeps it once it is older
/// than the grace period.
#[test]
fn a_crash_at_any_step_leaves_only_a_leftover_the_next_pass_sweeps() {
    for stop in [
        EvictStep::BeforeDetach,
        EvictStep::Detached,
        EvictStep::Judged,
    ] {
        let root = TempDir::new("evict_crash");
        let planned = add(root.path(), 6, 100, 10);
        let kept = add(root.path(), 7, 100, NOW - 1);
        let report = run(root.path(), 100, &mut |at, step| {
            !(*at == planned && step == stop)
        });
        assert!(
            report.evicted.is_empty(),
            "{stop:?}: the crashed eviction did not finish"
        );
        assert!(
            exists(root.path(), &kept),
            "{stop:?}: the other cache is intact"
        );
        if stop == EvictStep::BeforeDetach {
            assert!(
                KeyFolder::open(root.path(), &planned).is_ok(),
                "{stop:?}: nothing was touched"
            );
            assert_eq!(discard_leftovers(root.path()), 0);
            continue;
        }
        assert!(
            !exists(root.path(), &planned),
            "{stop:?}: the key folder was moved aside"
        );
        assert_eq!(discard_leftovers(root.path()), 1, "{stop:?}: one leftover");
        let later = unix_now() + UNFINISHED_GRACE_SECS + 10;
        enforce_limit_at(root.path(), 1000, None, later, &mut |_, _| true).expect("sweeps");
        assert_eq!(
            discard_leftovers(root.path()),
            0,
            "{stop:?}: the leftover is swept"
        );
        assert!(
            exists(root.path(), &kept),
            "{stop:?}: the other cache survives the sweep"
        );
    }
}

/// Two evictors at the same moment never delete a folder twice and never both claim it: the
/// evicted lists are disjoint and together are exactly the planned set.
#[test]
fn two_concurrent_evictors_split_the_planned_folders() {
    let root = TempDir::new("evict_two");
    let planned: Vec<String> = (1..=8)
        .map(|n| add(root.path(), n, 100, u64::from(n)))
        .map(|k| k.to_string())
        .collect();
    add(root.path(), 9, 100, NOW - 1);
    let barrier = std::sync::Barrier::new(2);
    let reports: Vec<EvictionReport> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..2)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    enforce_limit_report(root.path(), 100, None).expect("enforces")
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("joins"))
            .collect()
    });
    let mut all: Vec<String> = reports.iter().flat_map(|r| r.evicted.clone()).collect();
    all.sort();
    let mut expected = planned;
    expected.sort();
    assert_eq!(
        all, expected,
        "each planned folder is deleted by exactly one evictor"
    );
    assert!(exists(root.path(), &key(9)), "the recent cache stays");
}

/// A key folder that holds stray files beside its tiles still opens: opening never reads a stray
/// file as a tile (the tile paths are the tile folder's numbered files only), and the
/// generation-checked eviction removes the whole folder, stray files included, leaving no
/// `.discard.` leftover and leaving the other cache intact.
#[test]
fn a_folder_with_stray_files_is_never_read_as_a_tile_and_is_removed_whole() {
    let root = TempDir::new("evict_stray_files");
    let old = add(root.path(), 10, 500, 10);
    let kept = add(root.path(), 11, 100, NOW - 1);
    let folder_dir = root.path().join(old.to_string());
    let tiles_dir = folder_dir.join("tiles");
    fs::create_dir_all(&tiles_dir).expect("the tile folder");
    let stray = [
        folder_dir.join("stray_00000.bin"),
        tiles_dir.join("stray_00000.bin"),
    ];
    for path in &stray {
        fs::write(path, b"STRAYFIL not a path cache tile").expect("writes a stray file");
    }
    let opened = KeyFolder::open(root.path(), &old).expect("the folder still opens");
    for index in 0..opened.meta().tile_count {
        assert!(
            !stray.contains(&opened.tile_path(index)),
            "tile {index} is not a stray file"
        );
    }
    let report = run(root.path(), 100, &mut |_, _| true);
    assert_eq!(
        report.evicted,
        vec![old.to_string()],
        "the old folder is evicted"
    );
    assert!(
        !exists(root.path(), &old),
        "the folder is gone with its stray files"
    );
    assert!(
        stray.iter().all(|path| !path.exists()),
        "no stray file is left"
    );
    assert_eq!(discard_leftovers(root.path()), 0);
    assert!(exists(root.path(), &kept), "the other cache is intact");
}
