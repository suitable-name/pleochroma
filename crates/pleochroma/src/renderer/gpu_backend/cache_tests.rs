//! Tests of the host side of the GPU path cache (no GPU needed; they run in both builds).
//!
//! They cover the slab plan, the placement tiers from fake budgets, the split of a pass's live
//! pixels into the pixels phase B shades and the pixels the path tracer keeps, the order of the
//! host-side residual completion, and the declines of a backend with no GPU.

use std::sync::atomic::AtomicBool;

use glam::Vec3;

use super::{
    CacheTier, GpuBackend, GpuPass, GpuPathCache, GpuSceneRef, MemoryHints, RAM_SLAB_BYTES,
    SlabCancelled, SlabWalkError, VRAM_SLAB_BYTES, memory_budget, plan_span,
};
use crate::{
    geometry::{GpuFacetPlane, cuts::StandardGemCuts},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, build_plane_soa, surface::SurfaceScene},
    },
    renderer::{
        adaptive::LiveTiles,
        frame_scene::{FrameScene, StoneExtras},
        path_cache::{
            BuildSettings, CacheOptions, OffReason, PathCacheFrame, Placement, choose_placement,
        },
    },
    simd::PlanesSoA32,
};

mod residual;

const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;

/// Frame of the fixture: 24 x 16 pixels in 8-pixel tiles, 3 x 2 tiles.
const FRAME: (u32, u32) = (24, 16);
const TILE: u32 = 8;
const TILES: u32 = 6;

struct Fixture {
    camera: Camera,
    planes: Vec<GpuFacetPlane>,
    material: GemMaterial,
    soa: PlanesSoA32,
}

impl Fixture {
    fn new() -> Self {
        let planes = StandardGemCuts::standard_round_brilliant();
        let soa = build_plane_soa(&planes);
        Self {
            camera: Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera"),
            planes,
            material: GemMaterial::new_custom("cache host test glass", 1.6, 0.0, 0.0, [0.0; 3]),
            soa,
        }
    }

    fn scene(&self) -> FrameScene<'_> {
        FrameScene {
            camera: &self.camera,
            width: FRAME.0,
            height: FRAME.1,
            planes: &self.planes,
            facet_finishes: &[],
            material: &self.material,
            max_bounces: 4,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        }
    }

    fn options() -> CacheOptions {
        CacheOptions {
            settings: BuildSettings {
                tile: TILE,
                k_max: 8,
                ..BuildSettings::default()
            },
            ..CacheOptions::default()
        }
    }
}

fn frame<'s, 'a>(scene: &'s FrameScene<'a>, soa: &'s PlanesSoA32) -> PathCacheFrame<'s, 'a> {
    PathCacheFrame::new(scene, soa, StoneExtras::plain(), Fixture::options())
        .expect("a plain glass stone may use the cache")
}

/// [`frame`] with a coarse build cutoff: branches lighter than 5 % drop into the residual.
fn coarse_frame<'s, 'a>(scene: &'s FrameScene<'a>, soa: &'s PlanesSoA32) -> PathCacheFrame<'s, 'a> {
    let options = Fixture::options();
    let options = CacheOptions {
        settings: BuildSettings {
            cutoff: 0.05,
            ..options.settings
        },
        ..options
    };
    PathCacheFrame::new(scene, soa, StoneExtras::plain(), options)
        .expect("a plain glass stone may use the cache")
}

#[test]
fn a_slab_takes_tiles_while_they_fit_and_always_at_least_one() {
    let span = plan_span(5, [10, 10, 10, 10], 25);
    assert_eq!((span.first_tile, span.tile_count, span.bytes), (5, 2, 20));
    assert_eq!(span.end_tile(), 7);

    // A tile larger than the budget still forms a slab of its own.
    let big = plan_span(0, [100, 1, 1], 10);
    assert_eq!((big.tile_count, big.bytes), (1, 100));

    // Everything fits: one slab of all the tiles.
    assert_eq!(plan_span(0, [4, 4, 4], u64::MAX).tile_count, 3);
    // No tiles: an empty slab (the plan never asks for one).
    assert_eq!(plan_span(9, std::iter::empty::<u64>(), 10).tile_count, 0);
}

#[test]
fn the_tier_follows_the_free_memory_numbers() {
    // 4K frame: 8.3 M pixels x 48 B + 256 MiB reserved is about 650 MB of video memory.
    let (width, height) = (3840, 2160);
    let estimate = GIB;

    let roomy = memory_budget(
        MemoryHints {
            vram_free: Some(32 * GIB),
            ram_available: Some(64 * GIB),
            shared_memory: false,
        },
        width,
        height,
    );
    assert_eq!(choose_placement(estimate, &roomy), Placement::Vram);

    // Video memory is almost taken by the render itself: the cache goes to system RAM.
    let tight_vram = memory_budget(
        MemoryHints {
            vram_free: Some(700 * MIB),
            ram_available: Some(64 * GIB),
            shared_memory: false,
        },
        width,
        height,
    );
    assert_eq!(
        choose_placement(estimate, &tight_vram),
        Placement::SystemRam
    );

    // Neither fits (RAM less than its 4 GiB headroom plus the cache): off, with the reason.
    let nothing = memory_budget(
        MemoryHints {
            vram_free: Some(700 * MIB),
            ram_available: Some(5 * GIB),
            shared_memory: false,
        },
        width,
        height,
    );
    assert!(matches!(
        choose_placement(estimate, &nothing),
        Placement::Off(OffReason::TooLarge { .. })
    ));

    // Nothing known at all: off, never an error.
    let unknown = memory_budget(MemoryHints::default(), width, height);
    assert_eq!(
        choose_placement(estimate, &unknown),
        Placement::Off(OffReason::MemoryUnknown)
    );
}

/// A video-memory cache has a host copy; unknown RAM or one shared pool must leave room
/// for it. The hint reaches the budget the placement reads.
#[test]
fn the_memory_budget_carries_the_shared_memory_hint() {
    let shared = memory_budget(
        MemoryHints {
            shared_memory: true,
            ..Default::default()
        },
        64,
        64,
    );
    assert!(shared.shared_memory);
    let separate = memory_budget(MemoryHints::default(), 64, 64);
    assert!(!separate.shared_memory);
}

#[test]
fn the_tiers_name_their_slab_size_and_residency() {
    assert_eq!(CacheTier::of(&Placement::Vram), Some(CacheTier::Vram));
    assert_eq!(
        CacheTier::of(&Placement::SystemRam),
        Some(CacheTier::SystemRam)
    );
    assert_eq!(
        CacheTier::of(&Placement::Off(OffReason::NothingToCache)),
        None
    );
    assert!(CacheTier::Vram.keeps_slabs_resident());
    assert!(!CacheTier::SystemRam.keeps_slabs_resident());
    assert_eq!(CacheTier::Vram.slab_budget_bytes(), VRAM_SLAB_BYTES);
    assert_eq!(CacheTier::SystemRam.slab_budget_bytes(), RAM_SLAB_BYTES);
    const {
        assert!(RAM_SLAB_BYTES < VRAM_SLAB_BYTES);
    }
}

#[test]
fn the_slab_plan_covers_every_tile_once_and_does_not_depend_on_the_asker() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let cache_frame = frame(&scene, &fixture.soa);

    // One byte of budget: a slab per tile.
    let singles = GpuPathCache::new(&cache_frame, CacheTier::SystemRam).with_slab_budget_bytes(1);
    let mut next = 0;
    let mut index = 0;
    while let Some(span) = singles.slab(index) {
        assert_eq!(span.first_tile, next);
        assert_eq!(span.tile_count, 1);
        next = span.end_tile();
        index += 1;
    }
    assert_eq!((next, singles.planned_slabs()), (TILES, TILES as usize));

    // A huge budget: everything in one slab, however it is asked for.
    let whole = GpuPathCache::new(&cache_frame, CacheTier::Vram);
    let span = whole.slab(0).expect("one slab");
    assert_eq!((span.first_tile, span.tile_count), (0, TILES));
    assert_eq!(whole.slab(1), None);
    assert_eq!(whole.slab(0), Some(span));
    assert_eq!(usize::try_from(span.bytes), Ok(cache_frame.built_bytes()));

    // A second cache over the same frame plans the same slabs.
    let again = GpuPathCache::new(&cache_frame, CacheTier::SystemRam).with_slab_budget_bytes(1);
    for index in 0..TILES as usize {
        assert_eq!(again.slab(index), singles.slab(index));
    }
    assert_ne!(again.id(), singles.id());
}

#[test]
fn a_tile_the_frame_cannot_build_ends_the_plan_and_is_reported() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    // A zero byte budget: tile 0 builds (the tile that crosses the limit is kept), the rest are
    // refused.
    let options = CacheOptions {
        budget_bytes: Some(0),
        ..Fixture::options()
    };
    let cache_frame = PathCacheFrame::new(&scene, &fixture.soa, StoneExtras::plain(), options)
        .expect("a plain glass stone may use the cache");
    let cache = GpuPathCache::new(&cache_frame, CacheTier::Vram);

    assert_eq!(cache.unbuildable_from(), None, "nothing planned yet");
    let first = cache.slab(0).expect("tile 0 builds");
    assert_eq!((first.first_tile, first.tile_count), (0, 1));
    assert_eq!(cache.slab(1), None);
    assert_eq!(cache.unbuildable_from(), Some(1));
    assert_eq!(cache.planned_slabs(), 1);
}

#[test]
fn the_host_completion_hook_is_off_unless_asked_for() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let cache_frame = frame(&scene, &fixture.soa);
    assert!(!GpuPathCache::new(&cache_frame, CacheTier::Vram).cpu_completion());
    assert!(
        GpuPathCache::new(&cache_frame, CacheTier::Vram)
            .with_cpu_completion()
            .cpu_completion()
    );
}

/// The cached pixels are ascending by tile and then strictly row-major inside a tile
/// (the whole `(tile, y, x)` key increases, not only the row).
#[test]
fn a_prepared_slab_splits_the_live_pixels_without_loss() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let cache_frame = frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&cache_frame, CacheTier::Vram);

    // Tiles 1 and 4: an interior-ish column of the 3 x 2 grid.
    let live = LiveTiles::from_indices(FRAME.0, FRAME.1, TILE, vec![1, 4]);
    let host = cache.prepare_slab(0, &live).expect("slab 0");
    assert_eq!(host.tiles.len(), TILES as usize);
    assert_eq!(host.tile_offsets.len(), TILES as usize);
    assert_eq!(host.tile_offsets[0], 0);
    assert!(host.tile_offsets.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(host.words(), cache_frame.built_bytes() / 4);

    let mut all: Vec<u32> = host.pixels.iter().chain(&host.rest).copied().collect();
    all.sort_unstable();
    let mut expected: Vec<u32> = (0..FRAME.1)
        .flat_map(|y| (0..FRAME.0).map(move |x| (y, x)))
        .filter(|&(_, x)| (TILE..2 * TILE).contains(&x))
        .map(|(y, x)| y * FRAME.0 + x)
        .collect();
    expected.sort_unstable();
    assert_eq!(all, expected, "each live pixel is in exactly one list");

    // The cached pixels are those the tiles hold positions for.
    for &pixel in &host.pixels {
        let (x, y) = (pixel % FRAME.0, pixel / FRAME.0);
        let tile_index = cache_frame.tile_of((x, y));
        let tile = cache_frame.tile(tile_index).expect("tile");
        let local = ((y - (y / TILE) * TILE) * TILE + (x - (x / TILE) * TILE)) as usize;
        assert!(!tile.pixel_positions(local).is_empty());
    }
    // Ascending by tile, then row-major inside a tile.
    let key = |pixel: u32| {
        let (x, y) = (pixel % FRAME.0, pixel / FRAME.0);
        (cache_frame.tile_of((x, y)), y, x)
    };
    assert!(host.pixels.windows(2).all(|w| key(w[0]) < key(w[1])));
}

#[test]
fn prefetch_workers_leave_the_plan_and_the_value_of_the_body_alone() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let cache_frame = frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&cache_frame, CacheTier::SystemRam).with_slab_budget_bytes(1);
    let never_cancel = AtomicBool::new(false);
    let planned = cache.with_prefetch(TILES - 1, &never_cancel, || {
        for index in 0..TILES as usize {
            cache.slab(index).expect("slab");
        }
        cache.planned_slabs()
    });
    assert_eq!(planned, TILES as usize);
    assert_eq!(cache_frame.built_tiles(), TILES as usize);
    // Every tile planned: no thread starts and the body still runs.
    assert_eq!(cache.with_prefetch(TILES - 1, &never_cancel, || 7), 7);
}

#[test]
fn a_prefetch_without_helpers_still_runs_the_body() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let never_cancel = AtomicBool::new(false);
    let refused = crate::share_out::refuse_helpers(0);
    let cache_frame = frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&cache_frame, CacheTier::SystemRam).with_slab_budget_bytes(1);
    let planned = cache.with_prefetch(TILES - 1, &never_cancel, || {
        for index in 0..TILES as usize {
            cache.slab(index).expect("slab");
        }
        cache.planned_slabs()
    });
    assert_eq!(planned, TILES as usize);
    assert_eq!(cache_frame.built_tiles(), TILES as usize);

    let fresh_frame = frame(&scene, &fixture.soa);
    let fresh = GpuPathCache::new(&fresh_frame, CacheTier::SystemRam).with_slab_budget_bytes(1);
    let built = fresh.with_prefetch(TILES - 1, &never_cancel, || fresh_frame.built_tiles());
    assert_eq!(built, 0, "nobody worked ahead");
    assert_eq!(refused.refused(), 2);
}

#[test]
fn a_cancelled_prefetch_builds_no_tile_and_still_runs_the_body() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let cache_frame = frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&cache_frame, CacheTier::SystemRam).with_slab_budget_bytes(1);
    let cancelled = AtomicBool::new(true);
    assert_eq!(cache.with_prefetch(TILES - 1, &cancelled, || 7), 7);
    assert_eq!(cache_frame.built_tiles(), 0);
}

/// A cancelled pass builds no tile of the slab it was about to plan, leaves the plan as it
/// was, and the next uncancelled call plans the same slab as an uncancelled cache does.
#[test]
fn a_cancelled_slab_plan_builds_no_tile_and_leaves_the_plan_alone() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let cache_frame = frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&cache_frame, CacheTier::Vram);
    let cancelled = AtomicBool::new(true);
    assert_eq!(cache.slab_until(0, Some(&cancelled)), Err(SlabCancelled));
    assert_eq!(cache_frame.built_tiles(), 0, "no tile built after cancel");
    assert_eq!(cache.planned_slabs(), 0);
    assert_eq!(cache.unbuildable_from(), None);

    let never_cancel = AtomicBool::new(false);
    let planned = cache.slab_until(0, Some(&never_cancel));
    let reference_frame = frame(&scene, &fixture.soa);
    let reference = GpuPathCache::new(&reference_frame, CacheTier::Vram).slab(0);
    assert!(reference.is_some(), "the fixture frame builds");
    assert_eq!(planned, Ok(reference));
}

/// A cancel that arrives after some tiles of a span were built stops the build at the next
/// tile, plans nothing, and the next call plans the same slab an undisturbed cache plans.
#[test]
fn a_cancel_in_the_middle_of_a_span_stops_the_build_and_leaves_the_plan_alone() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let cache_frame = frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&cache_frame, CacheTier::Vram);
    let reference_frame = frame(&scene, &fixture.soa);
    let reference = GpuPathCache::new(&reference_frame, CacheTier::Vram)
        .slab(0)
        .expect("the fixture frame builds");
    assert!(
        reference.tile_count > 2,
        "the fixture's first span holds more than two tiles"
    );

    let mut polls = 0_u32;
    let outcome = cache.slab_until_probed(0, &mut || {
        polls += 1;
        polls > 2
    });
    assert_eq!(outcome, Err(SlabCancelled));
    assert_eq!(
        polls, 3,
        "the probe is asked once per tile and the third answer stops the span"
    );
    assert_eq!(
        cache_frame.built_tiles(),
        2,
        "two tiles were built before the cancel, none after it"
    );
    assert_eq!(cache.planned_slabs(), 0);
    assert_eq!(cache.unbuildable_from(), None);

    let never_cancel = AtomicBool::new(false);
    assert_eq!(
        cache.slab_until(0, Some(&never_cancel)),
        Ok(Some(reference))
    );
    assert_eq!(
        cache_frame.built_tiles(),
        reference_frame.built_tiles(),
        "the two tiles built before the cancel are reused, not built twice"
    );
}

/// A slab the plan holds that cannot be prepared fails the walk with `PrepareFailed` and
/// does not move the index; only the end of the plan (or of the live tiles) ends it with `None`.
#[test]
fn a_slab_of_the_plan_that_cannot_be_prepared_fails_the_walk_instead_of_ending_it() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let cache_frame = frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&cache_frame, CacheTier::SystemRam).with_slab_budget_bytes(1);
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let last_live = *live.indices().last().expect("live tiles");
    let (mut index, mut rest) = (0_usize, Vec::new());

    let failed = cache.next_slab_with((&live, last_live), None, (&mut index, &mut rest), |_| None);
    assert!(matches!(failed, Err(SlabWalkError::PrepareFailed)));
    assert_eq!(index, 0, "a failed slab is not walked past");

    let calls = std::cell::Cell::new(0_usize);
    loop {
        let step = cache.next_slab_with((&live, last_live), None, (&mut index, &mut rest), |i| {
            calls.set(calls.get() + 1);
            cache.prepare_slab(i, &live)
        });
        match step {
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(error) => panic!("a healthy plan walks to its end: {error:?}"),
        }
    }
    assert_eq!(
        calls.get(),
        TILES as usize,
        "every planned slab is prepared once"
    );
    assert_eq!(index, TILES as usize);

    let cancelled = AtomicBool::new(true);
    let stopped = cache.next_slab_with(
        (&live, last_live),
        Some(&cancelled),
        (&mut index, &mut rest),
        |_| None,
    );
    assert!(matches!(stopped, Err(SlabWalkError::Cancelled)));
}

/// A fired entry whose virtual pixel is not a pixel of the slab (a corrupt readback
/// word) is dropped by the host completion, so the caller never indexes the slab with it.
#[test]
fn a_fired_entry_outside_the_slab_is_dropped() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let cache_frame = frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&cache_frame, CacheTier::Vram);
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let host = cache.prepare_slab(0, &live).expect("slab 0");
    let past_the_end = u32::try_from(host.pixels.len()).expect("a small slab");

    let shader = current_shader_of(&cache_frame, &scene, &fixture);
    let mut fired = vec![[1, 2, 0, 0], [past_the_end, 3, 0, 0], [u32::MAX, 4, 0, 0]];
    let completed = cache.complete_residuals(&shader, &host, FRAME.0, &mut fired);
    let keys: Vec<(usize, u32)> = completed.iter().map(|&(v, s, _)| (v, s)).collect();
    assert_eq!(keys, vec![(1, 2)], "only entries of a slab pixel survive");
    assert!(completed.iter().all(|&(v, _, _)| v < host.pixels.len()));
}

/// The frame's shader for `scene` (the scene the frame was built for).
fn current_shader_of<'v>(
    frame: &'v crate::renderer::path_cache::PathCacheFrame<'v, 'v>,
    scene: &crate::renderer::frame_scene::FrameScene<'v>,
    fixture: &Fixture,
) -> crate::renderer::path_cache::Shader<'v, 'v> {
    frame
        .current_shader(
            scene,
            &fixture.soa,
            crate::renderer::frame_scene::StoneExtras::plain(),
            &crate::optics::raytracer::transport::PreparedMaterial::new(&fixture.material),
        )
        .expect("the cache serves its own scene")
}

/// The bit pattern of `value`, for an exact comparison with zero.
fn bits(value: Vec3) -> [u32; 3] {
    value.to_array().map(f32::to_bits)
}

/// Out-of-range pixel and position on the frame itself: the host completion is zero
/// for a pixel outside the frame and for a position the pixel does not have.
#[test]
fn a_residual_of_a_pixel_or_position_the_cache_does_not_have_is_zero_host() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let cache_frame = frame(&scene, &fixture.soa);
    let rot = crate::optics::raytracer::pixel_rotations(0);
    let shader = current_shader_of(&cache_frame, &scene, &fixture);
    for outside in [(FRAME.0, 0), (0, FRAME.1), (u32::MAX, u32::MAX)] {
        let value = cache_frame.complete_residual(&shader, outside, (3, 0), &rot);
        assert_eq!(bits(value), [0; 3], "pixel {outside:?}");
    }

    let mut covered = None;
    let mut uncovered = None;
    for y in 0..FRAME.1 {
        for x in 0..FRAME.0 {
            let tile = cache_frame
                .tile(cache_frame.tile_of((x, y)))
                .expect("every tile builds");
            let local = ((y % TILE) * TILE + (x % TILE)) as usize;
            let count = tile.pixel_positions(local).len();
            if count > 0 && covered.is_none() {
                covered = Some(((x, y), count));
            }
            if count == 0 && uncovered.is_none() {
                uncovered = Some((x, y));
            }
        }
    }
    let ((x, y), count) = covered.expect("the stone covers a pixel");
    assert!(
        cache_frame
            .complete_residual(&shader, (x, y), (3, 0), &rot)
            .is_finite()
    );
    for position in [count, usize::MAX] {
        let value = cache_frame.complete_residual(&shader, (x, y), (3, position), &rot);
        assert_eq!(bits(value), [0; 3], "position {position} of ({x}, {y})");
    }
    let uncovered = uncovered.expect("the frame has a pixel the stone does not cover");
    let value = cache_frame.complete_residual(&shader, uncovered, (3, 0), &rot);
    assert_eq!(bits(value), [0; 3], "an uncovered pixel has no position 0");
}

#[test]
fn fired_samples_complete_in_sorted_order_whatever_order_the_gpu_reported() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let cache_frame = frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&cache_frame, CacheTier::Vram);
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let host = cache.prepare_slab(0, &live).expect("slab 0");
    assert!(
        host.pixels.len() > 4,
        "the fixture stone covers some pixels"
    );

    let shader = current_shader_of(&cache_frame, &scene, &fixture);
    let mut shuffled = vec![[3, 5, 0, 0], [1, 2, 0, 0], [3, 4, 0, 0], [1, 2, 0, 0]];
    let mut sorted = vec![[1, 2, 0, 0], [3, 4, 0, 0], [3, 5, 0, 0]];
    let from_shuffled = cache.complete_residuals(&shader, &host, FRAME.0, &mut shuffled);
    let from_sorted = cache.complete_residuals(&shader, &host, FRAME.0, &mut sorted);
    let keys: Vec<(usize, u32)> = from_shuffled.iter().map(|&(v, s, _)| (v, s)).collect();
    assert_eq!(keys, vec![(1, 2), (3, 4), (3, 5)]);
    assert_eq!(from_shuffled, from_sorted, "same samples, same values");
    assert!(from_shuffled.iter().all(|(_, _, value)| value.is_finite()));
    assert_eq!(
        cache.complete_residuals(&shader, &host, FRAME.0, &mut Vec::new()),
        Vec::new()
    );
}

#[test]
fn a_refused_helper_changes_no_result() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let cache_frame = frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&cache_frame, CacheTier::Vram);
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let host = cache.prepare_slab(0, &live).expect("slab 0");
    let shader = current_shader_of(&cache_frame, &scene, &fixture);
    let run = || {
        let mut fired = vec![[3, 5, 0, 0], [1, 2, 0, 0], [3, 4, 0, 0], [1, 2, 0, 0]];
        cache
            .complete_residuals(&shader, &host, FRAME.0, &mut fired)
            .into_iter()
            .map(|(pixel, sample, value)| (pixel, sample, value.to_array().map(f32::to_bits)))
            .collect::<Vec<_>>()
    };
    let expected = run();
    assert_eq!(expected.len(), 3);
    let refused = crate::share_out::refuse_helpers(0);
    assert_eq!(run(), expected);
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    assert_eq!(refused.refused(), usize::from(cores >= 2));
}

/// After an exposure change the host completion of a warm cache, taken with the shader of the
/// relit scene (`GpuPathCache::complete_residuals`), equals the completion of a cold cache built
/// for the relit scene, bit for bit; and it differs from the completion under the lighting the
/// frame was built with. Fails when `complete_residuals` shades with the build-time lighting.
#[test]
fn a_relit_scene_completes_its_residuals_like_a_cold_cache() {
    let fixture = Fixture::new();
    let built_for = fixture.scene();
    let relit = FrameScene {
        environment: LightingPreset::Daylight.studio(3.0, 0.4, 0.35),
        ..fixture.scene()
    };
    // A coarse cutoff, so the build drops branches into the residual. With the
    // default cutoff this plain glass stone keeps every branch, its residual is zero at every
    // position, and the completion is zero whatever the lighting: the test would say nothing.
    let warm = coarse_frame(&built_for, &fixture.soa);
    let cold = coarse_frame(&relit, &fixture.soa);
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let warm_cache = GpuPathCache::new(&warm, CacheTier::Vram);
    let cold_cache = GpuPathCache::new(&cold, CacheTier::Vram);
    let warm_host = warm_cache.prepare_slab(0, &live).expect("slab 0");
    let cold_host = cold_cache.prepare_slab(0, &live).expect("slab 0");
    assert_eq!(
        warm_host.pixels, cold_host.pixels,
        "the lighting does not move the records"
    );

    let relit_shader = current_shader_of(&warm, &relit, &fixture);
    let stale_shader = current_shader_of(&warm, &built_for, &fixture);
    let cold_shader = current_shader_of(&cold, &relit, &fixture);
    let fired = |pixels: usize| -> Vec<[u32; 4]> {
        (0..u32::try_from(pixels).expect("a small pixel count"))
            .flat_map(|pixel| (0..64_u32).map(move |sample| [pixel, sample, 0, 0]))
            .collect()
    };
    // Every pixel of the slab, 64 samples each. The first eight pixels of the
    // slab carry few uncovered residual paths, so 8 x 16 draws could all be covered and complete
    // to zero, which says nothing about the lighting this test is about.
    let pixels = warm_host.pixels.len();
    assert!(pixels > 0, "the fixture stone covers some pixels");
    let completion = |cache: &GpuPathCache<'_, '_, '_>, shader, host| {
        cache.complete_residuals(shader, host, FRAME.0, &mut fired(pixels))
    };
    let relit_done = completion(&warm_cache, &relit_shader, &warm_host);
    let cold_done = completion(&cold_cache, &cold_shader, &cold_host);
    let stale_done = completion(&warm_cache, &stale_shader, &warm_host);
    assert_eq!(
        relit_done, cold_done,
        "a relit warm cache equals a cold cache"
    );
    assert!(
        relit_done.iter().any(|&(_, _, value)| value != Vec3::ZERO),
        "some sample fires"
    );
    assert_ne!(
        relit_done, stale_done,
        "the build-time lighting is not the relit one"
    );
}

/// A backend with no GPU declines a cached pass and leaves both buffers alone, in either build.
#[test]
fn a_backend_without_a_gpu_declines_a_cached_pass_and_touches_nothing() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let cache_frame = frame(&scene, &fixture.soa);
    let cache = GpuPathCache::new(&cache_frame, CacheTier::Vram);
    let gpu_scene = GpuSceneRef {
        camera: &fixture.camera,
        width: FRAME.0,
        height: FRAME.1,
        planes: &fixture.planes,
        facet_finishes: &[],
        material: &fixture.material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        estimator: None,
        interior_extent: None,
    };
    let live = LiveTiles::all(FRAME.0, FRAME.1, TILE);
    let sentinel = Vec3::new(1.5, -2.5, 3.5);
    let len = (FRAME.0 * FRAME.1) as usize;
    let mut accum = vec![sentinel; len];
    let mut half_b = vec![sentinel; len];
    let never_cancel = AtomicBool::new(false);
    let backend = GpuBackend::disabled();
    let outcome = backend.try_accumulate_cached_live_cancellable(
        GpuPass {
            scene: &gpu_scene,
            tools: &[],
            surface: &SurfaceScene::IDEAL,
            sample_offset: 0,
            spp: 4,
        },
        &live,
        &cache,
        &mut accum,
        &mut half_b,
        &never_cancel,
    );
    assert!(outcome.is_declined(), "{outcome:?}");
    assert!(accum.iter().chain(&half_b).all(|p| *p == sentinel));
    assert_eq!(backend.path_cache_slab_limit(), None);
    backend.release_path_cache(&cache);
}

/// Releasing a path cache never waits for a render. While another render holds the
/// renderer the release is handed over (it is pending), and the next lock of the renderer frees it.
#[cfg(feature = "gpu")]
#[test]
fn releasing_a_path_cache_does_not_wait_for_a_busy_renderer() {
    let Some(backend) =
        super::tests::acquire_or_skip("releasing_a_path_cache_does_not_wait_for_a_busy_renderer")
    else {
        return;
    };
    let mutex = backend.renderer.as_ref().expect("a renderer");
    // The cache is built on the helper thread, so only the backend crosses threads.
    let done = super::backend_state_tests::finishes_while_held(
        mutex.lock().expect("a fresh mutex"),
        || {
            let fixture = Fixture::new();
            let scene = fixture.scene();
            let cache_frame = frame(&scene, &fixture.soa);
            let cache = GpuPathCache::new(&cache_frame, CacheTier::Vram);
            backend.release_path_cache(&cache);
        },
    );
    assert!(done.is_some(), "the release waited for the busy renderer");
    assert_eq!(backend.pending_releases(), 1, "the release is handed over");
    drop(backend.lock_renderer(mutex));
    assert_eq!(
        backend.pending_releases(),
        0,
        "the next lock of the renderer frees it"
    );
}
