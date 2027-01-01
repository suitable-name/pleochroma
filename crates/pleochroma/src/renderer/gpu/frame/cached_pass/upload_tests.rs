//! The slab upload of the cached pass (`gpu` feature, adapter needed).

use std::f32::consts::FRAC_PI_2;

use super::{CachedSlabJob, CachedSlabProgress, SlabGeometry, upload::Transfer};
use crate::{
    geometry::GpuFacetPlane,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, build_plane_soa},
    },
    renderer::{
        frame_scene::{FrameScene, StoneExtras},
        gpu::{frame::renderer::GpuFrameRenderer, merge_tests::renderer_or_skip},
        gpu_backend::{HostSlab, SlabSpan},
        path_cache::{BuildSettings, CacheOptions, PathCacheFrame, TileCache},
        test_stats::smooth_environment,
    },
};

/// Pixels per side of the frame.
const SIZE: u32 = 16;

/// Tile edge in pixels: a 2 x 2 tile frame.
const TILE: u32 = 8;

/// The id of the test's cache.
const CACHE_ID: u64 = 7;

/// A slab of `tiles` with the offsets a slab plan gives them, and the words it must hold.
fn host_slab<'f>(index: usize, tiles: &[&'f TileCache]) -> (HostSlab<'f>, Vec<u32>) {
    let mut tile_offsets = Vec::new();
    let mut words: Vec<u32> = Vec::new();
    for tile in tiles {
        tile_offsets.push(u32::try_from(words.len()).expect("small slab"));
        words.extend_from_slice(tile.as_words());
    }
    let host = HostSlab {
        index,
        span: SlabSpan {
            first_tile: 0,
            tile_count: u32::try_from(tiles.len()).expect("few tiles"),
            bytes: words.len() as u64 * 4,
        },
        tiles: tiles.to_vec(),
        tile_offsets,
        pixels: Vec::new(),
        rest: Vec::new(),
        has_residual: false,
    };
    (host, words)
}

/// The two transfers one slab of `words` words in `tiles` tiles costs.
fn transfers_of(words: usize, tiles: usize) -> [Transfer; 2] {
    [
        Transfer {
            buffer: "words",
            range: 0..words as u64 * 4,
        },
        Transfer {
            buffer: "tile offsets",
            range: 0..tiles as u64 * 4,
        },
    ]
}

/// Uploads `slab` as the turn that needs it does and stages `next` as the chunk loop does, and
/// returns the transfers that took.
fn upload_pass(
    renderer: &mut GpuFrameRenderer,
    slab: &HostSlab<'_>,
    next: Option<&HostSlab<'_>>,
) -> Vec<Transfer> {
    let job = CachedSlabJob {
        cache_id: CACHE_ID,
        resident: true,
        slab,
        next,
        geometry: SlabGeometry {
            tile: TILE,
            tiles_x: SIZE / TILE,
            width: SIZE,
        },
        fire: false,
        stage_delay: std::time::Duration::ZERO,
        cpu_completion: false,
    };
    renderer
        .ensure_slab_resident(&job)
        .expect("the slab uploads");
    renderer.stage_next_slab(&job, &mut CachedSlabProgress::default());
    std::mem::take(&mut renderer.live.cached.transfers)
}

/// Checks the buffers of the resident slab `host` against its words and offsets.
fn assert_on_device(renderer: &GpuFrameRenderer, host: &HostSlab<'_>, words: &[u32]) {
    let slab = &renderer.live.cached.resident[&(CACHE_ID, host.index)];
    let read = |buffer: &wgpu::Buffer, count: usize| {
        renderer
            .ctx
            .checked_readback::<u32>(buffer, count, "upload_tests::assert_on_device")
            .expect("the slab reads back")
    };
    assert_eq!(
        read(&slab.words, words.len()),
        words,
        "the tiles lie back to back in the buffer"
    );
    assert_eq!(
        read(&slab.tile_offsets, host.tile_offsets.len()),
        host.tile_offsets,
        "one word offset per tile"
    );
}

/// A slab costs one transfer per buffer however many tiles it
/// holds, a second slab two more and a resident one none; every tile lands back to back, bit for
/// bit. A transfer per tile changes the recorded list; copying only the first tile changes the
/// range and the words read back.
#[test]
fn a_slab_is_written_through_the_creation_mapping_tile_after_tile() {
    let name = "a_slab_is_written_through_the_creation_mapping_tile_after_tile";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let planes: Vec<GpuFacetPlane> = [
        glam::Vec3::X,
        glam::Vec3::NEG_X,
        glam::Vec3::Y,
        glam::Vec3::NEG_Y,
        glam::Vec3::Z,
        glam::Vec3::NEG_Z,
    ]
    .iter()
    .map(|&normal| GpuFacetPlane::new(normal, -1.0))
    .collect();
    let soa = build_plane_soa(&planes);
    let camera = Camera::new(0.0, FRAC_PI_2, 8.0, 24.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::new_custom("upload test glass", 1.6, 0.0, 0.0, [0.0; 3]);
    let scene = FrameScene {
        camera: &camera,
        width: SIZE,
        height: SIZE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 12,
        environment: smooth_environment(),
    };
    let options = CacheOptions {
        settings: BuildSettings {
            tile: TILE,
            k_max: 8,
            ..BuildSettings::default()
        },
        ..CacheOptions::default()
    };
    let frame = PathCacheFrame::new(&scene, &soa, StoneExtras::plain(), options)
        .expect("a colorless isotropic cube may use the cache");
    let tile_total = u32::try_from(frame.tile_count()).expect("a small frame");
    let tiles: Vec<&TileCache> = (0..tile_total)
        .map(|index| frame.tile(index).expect("no budget, so every tile builds"))
        .collect();
    assert!(tiles.len() >= 3, "a slab of several tiles and a split");

    for count in [1, tiles.len()] {
        let (host, words) = host_slab(0, &tiles[..count]);
        assert_eq!(
            upload_pass(&mut renderer, &host, None),
            transfers_of(words.len(), count),
            "{count} tiles"
        );
        assert_on_device(&renderer, &host, &words);
        renderer.release_cached_slabs(CACHE_ID);
    }

    let (first, first_words) = host_slab(0, &tiles[..2]);
    let (second, second_words) = host_slab(1, &tiles[2..]);
    let mut split = Vec::from(transfers_of(first_words.len(), 2));
    split.extend(transfers_of(second_words.len(), tiles.len() - 2));
    assert_eq!(upload_pass(&mut renderer, &first, Some(&second)), split);
    assert_on_device(&renderer, &first, &first_words);
    assert_on_device(&renderer, &second, &second_words);
    assert_eq!(
        upload_pass(&mut renderer, &first, Some(&second)),
        [] as [Transfer; 0],
        "resident slabs are not sent again"
    );
    renderer.release_cached_slabs(CACHE_ID);

    let (empty, _) = host_slab(0, &[]);
    assert_eq!(upload_pass(&mut renderer, &empty, None), transfers_of(0, 0));
}
