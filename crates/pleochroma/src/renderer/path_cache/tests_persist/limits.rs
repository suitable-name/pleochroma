//! The absolute tile limit of a folder's metadata, apart from the layout check;
//! a child of `tests_persist`.

use super::{CacheCompression, KeyFolder, RebuildReason, TempDir, sample_meta};
use crate::renderer::path_cache::{
    layout::tile_count,
    persist::{CacheMeta, MAX_TILE_COUNT},
};

/// A finished folder says how many of its tiles are there: at least one and at most all.
#[test]
fn a_finished_folder_holds_at_least_one_and_at_most_all_of_its_tiles() {
    for (tiles, admitted) in [(0, false), (1, true), (4, true), (5, false)] {
        let root = TempDir::new("stored_tiles");
        let (key, meta) = sample_meta(CacheCompression::Zstd);
        let mut folder = KeyFolder::create(root.path(), &key, meta).expect("creates");
        folder.finish_first(tiles, 10).expect("finishes");
        let opened = KeyFolder::open(root.path(), &key).map(drop);
        let expected = if admitted {
            Ok(())
        } else {
            Err(RebuildReason::BadMeta)
        };
        assert_eq!(opened, expected, "{tiles} stored tiles");
        assert_eq!(folder.dir().exists(), admitted, "{tiles} stored tiles");
    }
    let (_, mut meta) = sample_meta(CacheCompression::Zstd);
    meta.complete = true;
    let without: String = meta
        .to_json()
        .lines()
        .filter(|line| !line.contains("\"stored_tiles\""))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(CacheMeta::from_json(&without), None);
}

/// Writes a finished folder of a `width` x `height` frame of one-pixel tiles whose metadata says
/// `claimed` tiles (no tile payload) and opens it.
fn open_claiming(width: u32, height: u32, claimed: u32) -> Result<(), RebuildReason> {
    let root = TempDir::new("tile_limit");
    let (key, mut meta) = sample_meta(CacheCompression::Zstd);
    (meta.width, meta.height, meta.tile, meta.tile_count) = (width, height, 1, claimed);
    let mut folder = KeyFolder::create(root.path(), &key, meta).expect("creates");
    folder.finish(10).expect("finishes");
    let opened = KeyFolder::open(root.path(), &key).map(drop);
    assert_eq!(
        folder.dir().exists(),
        opened.is_ok(),
        "a refused folder goes"
    );
    opened
}

/// Metadata whose layout and tile count agree is admitted below and at
/// `1 << 24` tiles and refused one above. Fails when the absolute bound is removed: the layout
/// check alone accepts the last frame.
#[test]
fn a_tile_count_above_the_cap_is_refused_even_when_the_layout_agrees() {
    assert_eq!(MAX_TILE_COUNT, 1 << 24);
    // 4096 * 4095, 4096 * 4096 and 24929 * 673 = (1 << 24) + 1.
    for (width, height, count, admitted) in [
        (4096, 4095, (1_u32 << 24) - 4096, true),
        (4096, 4096, 1_u32 << 24, true),
        (24_929, 673, (1_u32 << 24) + 1, false),
    ] {
        assert_eq!(u64::from(width) * u64::from(height), u64::from(count));
        assert_eq!(tile_count(width, height, 1), count, "the layout agrees");
        let opened = open_claiming(width, height, count);
        if admitted {
            assert_eq!(opened, Ok(()), "{count} tiles");
        } else {
            assert_eq!(opened, Err(RebuildReason::BadMeta), "{count} tiles");
        }
    }
    // A small count that is not the layout's is the other rule.
    assert_eq!(open_claiming(4, 4, 15), Err(RebuildReason::BadMeta));
    assert_eq!(open_claiming(4, 4, 16), Ok(()));
}
