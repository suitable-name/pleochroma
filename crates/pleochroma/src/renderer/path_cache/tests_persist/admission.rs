//! A disk load respects the frame's byte budget before it decodes; a child of
//! `tests_persist`.

use std::sync::{Mutex, PoisonError};

use super::{CacheCompression, KeyFolder, RebuildReason, TempDir, fs, unix_now};
use crate::renderer::{
    frame_scene::{FrameScene, StoneExtras},
    path_cache::{
        frame::{CacheOptions, PathCacheFrame},
        layout::TileCache,
        positions::BuildSettings,
        tests_support::{MAX_BOUNCES, Rig, SIZE, glass},
    },
};

fn frame_of<'s, 'a>(
    scene: &'s FrameScene<'a>,
    rig: &'s Rig,
    budget_bytes: Option<u64>,
) -> PathCacheFrame<'s, 'a> {
    let options = CacheOptions {
        settings: BuildSettings {
            tile: 4,
            ..BuildSettings::default()
        },
        budget_bytes,
    };
    PathCacheFrame::new(scene, &rig.soa, StoneExtras::plain(), options).expect("eligible")
}

/// Writes every tile of `open` to a finished folder under `root`.
fn prime(root: &std::path::Path, open: &PathCacheFrame<'_, '_>) -> (KeyFolder, Vec<usize>) {
    let meta = open.disk_metadata(CacheCompression::Zstd, unix_now());
    let mut folder = KeyFolder::create(root, &open.fingerprint(), meta).expect("creates");
    let mut sizes = Vec::new();
    let mut total = 0;
    for index in 0..u32::try_from(open.tile_count()).expect("a small count") {
        let tile = open.tile(index).expect("builds");
        sizes.push(tile.byte_len());
        total += folder.write_tile(tile).expect("writes");
    }
    folder.finish(total).expect("finishes");
    (folder, sizes)
}

/// Preloads `frame` from `root` and returns what was taken and the `(tile, bytes)` decoded.
fn preload(
    frame: &PathCacheFrame<'_, '_>,
    root: &std::path::Path,
) -> (Result<usize, RebuildReason>, Vec<(u32, usize)>) {
    let decoded = Mutex::new(Vec::new());
    let taken = frame.preload_from_disk_observed(root, &|tile: &TileCache| {
        decoded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((tile.header().tile_index, tile.byte_len()));
    });
    let mut decoded = decoded.into_inner().unwrap_or_else(PoisonError::into_inner);
    decoded.sort_unstable();
    (taken, decoded)
}

/// The tiles the admission rule takes beside `resident` ones: one more, in ascending order, while
/// the bytes held do not exceed the limit.
fn expected(sizes: &[usize], limit: Option<u64>, resident: &[u32]) -> Vec<(u32, usize)> {
    let mut held: usize = resident.iter().map(|&i| sizes[i as usize]).sum();
    let mut taken = Vec::new();
    for (index, &size) in (0_u32..).zip(sizes) {
        if resident.contains(&index) {
            continue;
        }
        if limit.is_some_and(|limit| held as u64 > limit) {
            break;
        }
        held += size;
        taken.push((index, size));
    }
    taken
}

/// A primed disk cache is decoded only as far as the byte limit admits, for a
/// one-byte, an exact-fit, a partial and no limit. Fails when every tile is read before the
/// limit applies: the decoded tiles are then more than the admitted ones.
#[test]
fn a_disk_load_decodes_no_tile_past_the_limit() {
    let rig = Rig::brilliant(glass());
    let scene = rig.scene(SIZE, MAX_BOUNCES);
    let root = TempDir::new("limit");
    let open = frame_of(&scene, &rig, None);
    let (_, sizes) = prime(root.path(), &open);
    assert_eq!(sizes.len(), 16);
    let two = (sizes[0] + sizes[1]) as u64;
    let half = sizes.iter().sum::<usize>() as u64 / 2;
    for (limit, count) in [
        (Some(1), Some(1)),
        (Some(two - 1), Some(2)),
        (Some(two), Some(3)),
        (Some(half), None),
        (None, Some(16)),
    ] {
        let want = expected(&sizes, limit, &[]);
        if let Some(count) = count {
            assert_eq!(want.len(), count, "limit {limit:?}");
        }
        let frame = frame_of(&scene, &rig, limit);
        let (taken, decoded) = preload(&frame, root.path());
        assert_eq!(taken, Ok(want.len()), "limit {limit:?}");
        assert_eq!(decoded, want, "limit {limit:?}: what was decoded");
        assert_eq!(
            frame.built_bytes(),
            want.iter().map(|&(_, size)| size).sum::<usize>()
        );
        assert_eq!(frame.builds(), 0, "nothing is built by a load");
        for index in 0..16 {
            let tile = frame.tile(index);
            assert_eq!(tile.is_some(), (index as usize) < want.len());
            if let Some(tile) = tile {
                assert_eq!(Some(tile), open.tile(index), "tile {index}");
            }
        }
    }
}

/// Tiles a frame already shares are charged once and not decoded again.
#[test]
fn resident_tiles_are_charged_and_not_decoded_again() {
    let rig = Rig::brilliant(glass());
    let scene = rig.scene(SIZE, MAX_BOUNCES);
    let root = TempDir::new("shared");
    let open = frame_of(&scene, &rig, None);
    let (_, sizes) = prime(root.path(), &open);
    let single = frame_of(&scene, &rig, None);
    let _ = single.tile(15).expect("builds the one tile");
    let shared = single.shared_tiles();
    let one_more = (sizes[15] + sizes[0] - 1) as u64;
    for (limit, count) in [(Some(1), 0), (Some(one_more), 1), (None, 15)] {
        let want = expected(&sizes, limit, &[15]);
        assert_eq!(want.len(), count, "limit {limit:?}");
        let frame = frame_of(&scene, &rig, limit);
        assert_eq!(frame.preload(&shared), Ok(1));
        let (taken, decoded) = preload(&frame, root.path());
        assert_eq!(taken, Ok(count), "limit {limit:?}");
        assert_eq!(decoded, want, "limit {limit:?}");
        assert_eq!(frame.built_tiles(), count + 1);
    }
}

/// A chunk past the limit is still checked by its header, and a bad one
/// discards the folder without a tile being installed.
#[test]
fn a_bad_header_past_the_limit_discards_the_folder() {
    let rig = Rig::brilliant(glass());
    let scene = rig.scene(SIZE, MAX_BOUNCES);
    let root = TempDir::new("header");
    let open = frame_of(&scene, &rig, None);
    let (folder, _) = prime(root.path(), &open);
    fs::write(folder.tile_path(15), b"junk").expect("writes");
    let frame = frame_of(&scene, &rig, Some(1));
    let (taken, _) = preload(&frame, root.path());
    assert!(
        matches!(taken, Err(RebuildReason::Corrupt { tile: 15, .. })),
        "{taken:?}"
    );
    assert_eq!(frame.built_tiles(), 0);
    assert!(!folder.dir().exists());
}
