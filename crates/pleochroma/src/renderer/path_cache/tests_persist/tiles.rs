//! Tests of the on-disk store's tiles (`path-cache-disk`); a child of `tests_persist`.

use std::io;

use super::{
    AtomicU32, CacheCompression, KeyFolder, MODES, Ordering, RebuildReason, TempDir, fs, real_tiles,
};
use crate::renderer::path_cache::{
    frame::{CacheOptions, CacheSource, PathCacheFrame, load_cache_noting},
    key::CacheKey,
    layout::TileCache,
    persist::{Admission, CacheMeta, PersistError, read_tiles_in_parallel},
    positions::BuildSettings,
    tests_support::{Rig, glass},
};

fn nothing(_: u32) -> bool {
    false
}

/// A load that takes every tile.
fn unlimited() -> Admission<'static> {
    Admission {
        held: 0,
        limit: None,
        resident: &nothing,
    }
}

/// The production load of a whole cache.
fn load_cache(
    root: &super::Path,
    source: &CacheSource,
) -> Result<(CacheMeta, Vec<TileCache>), RebuildReason> {
    load_cache_noting(root, source, &unlimited(), &mut || {}, &|_| {})
}

fn bound_meta(mode: CacheCompression) -> (CacheKey, CacheMeta, CacheSource) {
    let rig = Rig::cube_from_above(glass());
    let scene = rig.scene(12, 8);
    let frame = PathCacheFrame::new(
        &scene,
        &rig.soa,
        crate::renderer::frame_scene::StoneExtras::plain(),
        CacheOptions {
            settings: BuildSettings {
                tile: 8,
                ..BuildSettings::default()
            },
            ..CacheOptions::default()
        },
    )
    .expect("the plain cube is cacheable");
    (
        frame.fingerprint(),
        frame.disk_metadata(mode, 1000),
        frame.source().clone(),
    )
}

/// Writes all tiles of a frame, one thread per tile, and finishes the folder.
fn write_all(root: &super::Path, mode: CacheCompression, order: &[usize]) -> KeyFolder {
    let tiles = real_tiles(8);
    let (key, meta, _) = bound_meta(mode);
    let mut folder = KeyFolder::create(root, &key, meta).expect("creates");
    let total: u64 = std::thread::scope(|scope| {
        let handles: Vec<_> = order
            .iter()
            .map(|&index| {
                let tile: &TileCache = &tiles[index];
                let folder = &folder;
                scope.spawn(move || folder.write_tile(tile).expect("writes"))
            })
            .collect();
        // Every writer is spawned above before the first join, so the tiles finish in any
        // order.
        let mut total = 0_u64;
        for handle in handles {
            total += handle.join().expect("joins");
        }
        total
    });
    folder.finish(total).expect("finishes");
    folder
}

#[test]
fn written_tiles_load_back_identical_in_every_mode() {
    for mode in MODES {
        let root = TempDir::new("roundtrip");
        let folder = write_all(root.path(), mode, &[0, 1, 2, 3]);
        let (_, _, source) = bound_meta(mode);
        let (meta, tiles) = load_cache(root.path(), &source).expect("loads");
        assert_eq!(tiles, real_tiles(8), "{mode:?}");
        assert_eq!(meta.tile_count, 4);
        assert_eq!(meta.compression, mode);
        assert!(meta.complete);
        assert!(meta.size_bytes > 0);
        assert!(meta.last_used_unix > 1000, "loading stamps the use time");
        assert!(folder.dir().is_dir());
    }
}

/// Loading stamps the use time before the first tile is read, so an eviction that runs
/// during the load sees a used cache. Fails when the stamp comes after the tiles.
#[test]
fn loading_a_cache_stamps_its_use_before_reading_the_tiles() {
    let root = TempDir::new("stamp_first");
    write_all(root.path(), CacheCompression::Zstd, &[0, 1, 2, 3]);
    let (key, _, source) = bound_meta(CacheCompression::Zstd);
    let mut seen = Vec::new();
    let mut note = || {
        let reader = KeyFolder::open(root.path(), &key).expect("opens");
        seen.push(reader.meta().last_used_unix);
    };
    let (_, tiles) =
        load_cache_noting(root.path(), &source, &unlimited(), &mut note, &|_| {}).expect("loads");
    assert_eq!(tiles.len(), 4);
    assert_eq!(seen.len(), 1, "the stamp is reported once");
    assert!(
        seen[0] > 1000,
        "the stamp is in place before any tile is read"
    );
}

#[test]
fn the_files_do_not_depend_on_the_order_tiles_finish_in() {
    let forward = TempDir::new("forward");
    let reverse = TempDir::new("reverse");
    let a = write_all(forward.path(), CacheCompression::Zstd, &[0, 1, 2, 3]);
    let b = write_all(reverse.path(), CacheCompression::Zstd, &[3, 2, 1, 0]);
    for index in 0..4 {
        assert_eq!(
            fs::read(a.tile_path(index)).expect("reads"),
            fs::read(b.tile_path(index)).expect("reads"),
            "tile {index}"
        );
    }
    assert_eq!(a.meta().size_bytes, b.meta().size_bytes);
}

#[test]
fn one_tile_can_be_read_alone() {
    let root = TempDir::new("single");
    let folder = write_all(root.path(), CacheCompression::Lz4, &[0, 1, 2, 3]);
    let tiles = real_tiles(8);
    assert_eq!(folder.read_tile(2).expect("reads"), tiles[2]);
    assert!(folder.read_tile(9).is_err(), "there is no tile 9");
}

#[test]
fn a_corrupt_chunk_deletes_the_folder_and_asks_for_a_rebuild() {
    let root = TempDir::new("corrupt");
    let folder = write_all(root.path(), CacheCompression::None, &[0, 1, 2, 3]);
    let path = folder.tile_path(2);
    let mut bytes = fs::read(&path).expect("reads");
    let last = bytes.len() - 1;
    bytes[last] ^= 0x10;
    fs::write(&path, bytes).expect("writes");

    let (key, _, source) = bound_meta(CacheCompression::None);
    let reason = load_cache(root.path(), &source).expect_err("must not load");
    assert!(
        matches!(reason, RebuildReason::Corrupt { tile: 2, .. }),
        "{reason:?}"
    );
    assert!(!folder.dir().exists(), "the key folder is deleted");
    assert_eq!(
        KeyFolder::open(root.path(), &key).err(),
        Some(RebuildReason::Missing)
    );
}

/// A chunk with a foreign magic is not a tile of this store: the production load
/// discards the whole key folder as corrupt and loads nothing from it, while a normal folder
/// in a fresh root still loads.
#[test]
fn a_chunk_with_a_foreign_magic_discards_the_folder_as_corrupt() {
    let root = TempDir::new("foreign-magic");
    let folder = write_all(root.path(), CacheCompression::None, &[0, 1, 2, 3]);
    // A foreign magic padded past any header.
    let mut foreign = [0_u8; 256];
    foreign[..8].copy_from_slice(b"OLDCHNK1");
    fs::write(folder.tile_path(1), foreign).expect("writes");

    let (key, _, _) = bound_meta(CacheCompression::None);
    let reopened = KeyFolder::open(root.path(), &key).expect("opens");
    let loaded = reopened.load_admitted(&unlimited(), &|_| {});
    assert!(
        matches!(loaded, Err(RebuildReason::Corrupt { tile: 1, .. })),
        "{loaded:?}"
    );
    assert!(!folder.dir().exists(), "the key folder is deleted");

    // A normal tile folder in a fresh root still loads.
    let fresh = TempDir::new("foreign-magic-fresh");
    write_all(fresh.path(), CacheCompression::None, &[0, 1, 2, 3]);
    let (_, _, source) = bound_meta(CacheCompression::None);
    let (_, tiles) = load_cache(fresh.path(), &source).expect("loads");
    assert_eq!(tiles, real_tiles(8));
}

#[test]
fn a_truncated_missing_or_misplaced_chunk_also_rebuilds() {
    // Truncated.
    let root = TempDir::new("truncated");
    let folder = write_all(root.path(), CacheCompression::Zstd, &[0, 1, 2, 3]);
    let bytes = fs::read(folder.tile_path(1)).expect("reads");
    fs::write(folder.tile_path(1), &bytes[..20]).expect("writes");
    let (_, _, source) = bound_meta(CacheCompression::Zstd);
    assert!(matches!(
        load_cache(root.path(), &source).err(),
        Some(RebuildReason::Corrupt { tile: 1, .. })
    ));
    assert!(!folder.dir().exists());

    // Missing.
    let root = TempDir::new("missingchunk");
    let folder = write_all(root.path(), CacheCompression::Zstd, &[0, 1, 2, 3]);
    fs::remove_file(folder.tile_path(3)).expect("removes");
    assert!(matches!(
        load_cache(root.path(), &source).err(),
        Some(RebuildReason::Corrupt { tile: 3, .. })
    ));
    assert!(!folder.dir().exists());

    // A valid chunk in the wrong slot.
    let root = TempDir::new("misplaced");
    let folder = write_all(root.path(), CacheCompression::Zstd, &[0, 1, 2, 3]);
    fs::copy(folder.tile_path(0), folder.tile_path(1)).expect("copies");
    assert!(matches!(
        load_cache(root.path(), &source).err(),
        Some(RebuildReason::Corrupt { tile: 1, .. })
    ));
    assert!(!folder.dir().exists());
}

/// The read loop stops above the first failure, and the lowest failing tile is reported.
#[test]
fn the_lowest_failing_tile_is_the_one_reported() {
    let root = TempDir::new("lowest");
    let folder = write_all(root.path(), CacheCompression::None, &[0, 1, 2, 3]);
    for index in [3, 1] {
        fs::write(folder.tile_path(index), b"junk").expect("writes");
    }
    let (_, _, source) = bound_meta(CacheCompression::None);
    assert!(matches!(
        load_cache(root.path(), &source).err(),
        Some(RebuildReason::Corrupt { tile: 1, .. })
    ));
}

/// The tile reader reads no tile above the first failure: with one thread over 1000 tiles
/// a failure at tile `f` costs exactly `f + 1` reads, and the failing tile is the one reported.
/// A reader without the stop reads all 1000 tiles.
#[test]
fn the_read_loop_reads_nothing_above_the_first_failure() {
    for failing in [0_u32, 5] {
        let calls = AtomicU32::new(0);
        let results = read_tiles_in_parallel(1000, 1, &|index| {
            calls.fetch_add(1, Ordering::Relaxed);
            if index == failing {
                Err(PersistError::Io(io::Error::other("a planted failure")))
            } else {
                Ok(index)
            }
        });
        assert_eq!(
            calls.load(Ordering::Relaxed),
            failing + 1,
            "fails at {failing}"
        );
        let lowest = results
            .iter()
            .filter(|(_, result)| result.is_err())
            .map(|&(index, _)| index)
            .min();
        assert_eq!(lowest, Some(failing));
        assert_eq!(results.len(), failing as usize + 1);
    }
    // Without a failure every tile is read, on any number of threads.
    let calls = AtomicU32::new(0);
    let results = read_tiles_in_parallel(1000, 4, &|index| {
        calls.fetch_add(1, Ordering::Relaxed);
        Ok::<u32, PersistError>(index)
    });
    assert_eq!(calls.load(Ordering::Relaxed), 1000);
    assert_eq!(results.len(), 1000);
}

#[test]
fn a_refused_helper_changes_no_result() {
    let read = |failing: Option<u32>, panicking: Option<u32>| {
        let mut results = read_tiles_in_parallel(1000, 4, &|index| {
            assert!(Some(index) != panicking, "a planted panic");
            if Some(index) == failing {
                Err(PersistError::Io(io::Error::other("a planted failure")))
            } else {
                Ok(index)
            }
        });
        results.sort_by_key(|&(index, _)| index);
        results
    };
    // Every tile read, and the lowest failure: how far the other runs get depends on the
    // threads.
    let all = || {
        read(None, None)
            .into_iter()
            .map(|(index, result)| (index, result.expect("every tile is read")))
            .collect::<Vec<_>>()
    };
    let lowest = |failing, panicking| {
        read(failing, panicking)
            .into_iter()
            .find_map(|(index, result)| match result {
                Err(PersistError::Io(error)) => Some((index, error.to_string())),
                _ => None,
            })
    };
    let expected = (
        all(),
        lowest(Some(400), None),
        lowest(None, Some(300)),
    );
    assert_eq!(expected.0, (0..1000).map(|i| (i, i)).collect::<Vec<_>>());
    assert_eq!(expected.1, Some((400, "a planted failure".to_owned())));
    assert_eq!(
        expected.2,
        Some((250, "a tile reader thread panicked".to_owned()))
    );
    let refused = crate::share_out::refuse_helpers(0);
    assert_eq!(
        (all(), lowest(Some(400), None), lowest(None, Some(300))),
        expected
    );
    assert_eq!(refused.refused(), 3);
}

/// A read error that is not a missing chunk or a format failure (a sharing
/// violation, a handle limit) must not delete the cache folder.
#[test]
fn a_tile_that_cannot_be_read_for_another_reason_keeps_the_folder() {
    let root = TempDir::new("transient");
    let folder = write_all(root.path(), CacheCompression::None, &[0, 1, 2, 3]);
    // A directory where the file belongs: opening it fails, but not with "not found".
    fs::remove_file(folder.tile_path(0)).expect("removes");
    fs::create_dir(folder.tile_path(0)).expect("creates a directory");
    let (key, _, _) = bound_meta(CacheCompression::None);
    let reopened = KeyFolder::open(root.path(), &key).expect("opens");
    assert!(matches!(
        reopened.load_admitted(&unlimited(), &|_| {}).err(),
        Some(RebuildReason::Corrupt { tile: 0, .. })
    ));
    assert!(
        folder.dir().is_dir(),
        "a transient read error keeps the cache"
    );
}

/// A finished folder of `bound_meta` that holds the tiles 0 and 1 of the four.
fn two_tiles(root: &super::Path) -> (KeyFolder, CacheKey, CacheSource) {
    let tiles = real_tiles(8);
    let (key, meta, source) = bound_meta(CacheCompression::Zstd);
    let mut folder = KeyFolder::create(root, &key, meta).expect("creates");
    let total: u64 = tiles[..2]
        .iter()
        .map(|tile| folder.write_tile(tile).expect("writes"))
        .sum();
    folder.finish_first(2, total).expect("finishes");
    (folder, key, source)
}

#[test]
fn the_first_tiles_of_a_frame_are_stored_and_loaded_as_a_part() {
    let root = TempDir::new("first_tiles");
    let (folder, key, source) = two_tiles(root.path());
    let (meta, tiles) = load_cache(root.path(), &source).expect("loads");
    assert_eq!(tiles, real_tiles(8)[..2]);
    assert_eq!((meta.stored_tiles, meta.tile_count, meta.complete), (2, 4, true));

    let limited = Admission {
        held: 0,
        limit: Some(0),
        resident: &nothing,
    };
    let (_, tiles) =
        load_cache_noting(root.path(), &source, &limited, &mut || {}, &|_| {}).expect("loads");
    assert_eq!(tiles.len(), 1);
    assert_eq!(tiles[0].header().tile_index, 0);
    assert!(folder.dir().is_dir());
    let (_, again, _) = bound_meta(CacheCompression::Zstd);
    let refused = KeyFolder::create(root.path(), &key, again);
    assert!(refused.err().is_some_and(|error| error.is_exists()));

    let whole = TempDir::new("all_tiles");
    let folder = write_all(whole.path(), CacheCompression::Zstd, &[0, 1, 2, 3]);
    assert_eq!(folder.meta().stored_tiles, 4);
}

#[test]
fn a_stored_part_only_grows() {
    let root = TempDir::new("grows");
    let (_, key, source) = two_tiles(root.path());
    let tiles = real_tiles(8);
    let mut stale = KeyFolder::open(root.path(), &key).expect("opens");
    let mut grower = KeyFolder::open(root.path(), &key).expect("opens");
    let loaded = || load_cache(root.path(), &source).expect("loads").1;
    let stored = |folder: &KeyFolder| super::read_meta(folder.dir()).expect("meta");

    grower.write_tile(&tiles[2]).expect("writes");
    assert_eq!(loaded(), tiles[..2]);

    grower.grow_to(3).expect("grows");
    assert_eq!(loaded(), tiles[..3]);

    let later = super::unix_now() + 5;
    stale.mark_used_at(later).expect("stamps");
    let meta = stored(&stale);
    assert_eq!((meta.stored_tiles, meta.last_used_unix), (3, later));

    stale.grow_to(2).expect("grows");
    assert_eq!(stored(&stale).stored_tiles, 3);

    grower.write_tile(&tiles[3]).expect("writes");
    grower.grow_to(4).expect("grows");
    assert_eq!(loaded(), tiles[..4]);
    let bytes: u64 = (0..4)
        .map(|index| fs::metadata(grower.tile_path(index)).expect("a chunk").len())
        .sum();
    assert_eq!(stored(&grower).size_bytes, bytes);
}

#[test]
fn a_folder_whose_writer_never_finished_is_rebuilt() {
    let root = TempDir::new("cancelled");
    let tiles = real_tiles(8);
    let (key, meta, source) = bound_meta(CacheCompression::Zstd);
    let folder = KeyFolder::create(root.path(), &key, meta).expect("creates");
    folder.write_tile(&tiles[0]).expect("writes");
    assert_eq!(
        load_cache(root.path(), &source).err(),
        Some(RebuildReason::Incomplete)
    );
    assert!(!folder.dir().exists());
}

#[test]
fn finished_folders_with_a_foreign_source_or_tile_shape_never_load() {
    use super::super::persist::META_FILE_NAME;

    let root = TempDir::new("source-and-shape");
    let (key, _, source) = bound_meta(CacheCompression::None);
    let folder = write_all(root.path(), CacheCompression::None, &[0, 1, 2, 3]);
    assert!(load_cache(root.path(), &source).is_ok());
    let path = folder.dir().join(META_FILE_NAME);
    let correct = fs::read_to_string(&path).expect("metadata");
    let mut altered = folder.meta().clone();
    altered.width = 11;
    fs::write(&path, altered.to_json()).expect("plant foreign extent");
    assert_eq!(
        load_cache(root.path(), &source).err(),
        Some(RebuildReason::BadMeta)
    );
    let foreign = folder
        .meta()
        .clone()
        .with_source(b"same digest, foreign source");
    fs::write(&path, foreign.to_json()).expect("plant foreign source");
    assert_eq!(
        load_cache(root.path(), &source).err(),
        Some(RebuildReason::BadMeta)
    );
    fs::write(&path, &correct).expect("restore the exact source");
    assert!(load_cache(root.path(), &source).is_ok());

    let wrong = TileCache::from_parts(0, &[0, 0], &[0], &[], &[]);
    folder
        .write_tile(&wrong)
        .expect("write a valid chunk of the wrong shape");
    assert!(matches!(
        load_cache(root.path(), &source).err(),
        Some(RebuildReason::Corrupt { tile: 0, .. })
    ));

    let mut old = folder.meta().clone();
    old.format_version = 4;
    fs::write(&path, old.to_json()).expect("plant the prior version");
    assert_eq!(
        load_cache(root.path(), &source).err(),
        Some(RebuildReason::VersionChanged { found: 4 })
    );
    assert!(matches!(
        KeyFolder::open(root.path(), &key),
        Err(RebuildReason::Missing)
    ));
}
