//! The byte budget of a frame: tiles are admitted in ascending
//! index order, so the admitted set, the re-shade and the held bytes do not depend on the number
//! of workers or on the order their requests arrive in.

use std::sync::{Barrier, atomic::AtomicBool};

use super::{
    BuildSettings, CacheOptions, PathCacheFrame, Reshaded, reshade,
    tests_support::{MAX_BOUNCES, Rig, SIZE, glass},
};
use crate::{
    optics::raytracer::{pixel_rotations, transport::PreparedMaterial},
    renderer::{
        adaptive::LiveTiles,
        cpu_frame::{trace_live_tiles_surface_cached, trace_pixels_interleaved_surface_cached},
        frame_scene::{FrameScene, PixelPartition, SampleRange, StoneExtras},
    },
};
use glam::Vec3;

const TILE: u32 = 4;

/// A count of this test's small frames as the `u32` the tile index takes.
fn word(count: usize) -> u32 {
    u32::try_from(count).expect("a small tile count fits u32")
}

/// The `XYZ` bits of one buffer.
type Bits = Vec<[u32; 3]>;

/// What one worker returns: its interleaved partitions and its live pass (sum, half).
type WorkerRun = (Vec<(u32, Bits)>, (Bits, Bits));

fn options(budget_bytes: Option<u64>) -> CacheOptions {
    CacheOptions {
        settings: BuildSettings {
            tile: TILE,
            ..BuildSettings::default()
        },
        budget_bytes,
    }
}

/// The byte size of every tile of the scene, from a frame without a limit.
fn tile_sizes(scene: &FrameScene<'_>, rig: &Rig) -> Vec<usize> {
    let open = PathCacheFrame::new(scene, &rig.soa, StoneExtras::plain(), options(None))
        .expect("eligible");
    (0..word(open.tile_count()))
        .map(|index| open.tile(index).expect("builds").byte_len())
        .collect()
}

/// The tiles the rule admits: in ascending order, one more while the bytes held do not exceed
/// the limit (the tile that crosses it is kept).
fn admitted(sizes: &[usize], limit: Option<u64>) -> usize {
    let mut held = 0_usize;
    let mut count = 0;
    for &size in sizes {
        if limit.is_some_and(|limit| held as u64 > limit) {
            break;
        }
        held += size;
        count += 1;
    }
    count
}

/// The budgets of the leaf: zero, tiny, exactly the first tiles, in between, unlimited.
fn budgets(sizes: &[usize]) -> Vec<(&'static str, Option<u64>)> {
    let total: usize = sizes.iter().sum();
    vec![
        ("zero", Some(0)),
        ("tiny", Some(1)),
        ("exact", Some(sizes.iter().take(3).sum::<usize>() as u64)),
        ("intermediate", Some(total as u64 / 2)),
        ("unlimited", None),
    ]
}

/// Every worker asks for every tile, in a different rotation (odd workers in reverse), all
/// released together by a barrier: the arrival order at the admission is whatever the system
/// makes it, and the result must not depend on it.
fn hammer(frame: &PathCacheFrame<'_, '_>, workers: usize) {
    let count = word(frame.tile_count());
    let barrier = Barrier::new(workers);
    std::thread::scope(|scope| {
        for worker in 0..workers {
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                for step in 0..count {
                    let rotated = (step + word(worker) * 3) % count;
                    let index = if worker % 2 == 1 {
                        count - 1 - rotated
                    } else {
                        rotated
                    };
                    let _ = frame.tile(index);
                }
            });
        }
    });
}

/// With any number of workers asking in any order, the frame holds exactly the tiles the
/// ascending rule admits, builds each once, and refuses the rest, for every budget.
#[test]
fn the_admitted_tiles_do_not_depend_on_the_workers_or_their_order() {
    let rig = Rig::brilliant(glass());
    let scene = rig.scene(SIZE, MAX_BOUNCES);
    let sizes = tile_sizes(&scene, &rig);
    assert_eq!(sizes.len(), 16);
    for (name, limit) in budgets(&sizes) {
        let expected = admitted(&sizes, limit);
        let expected_bytes: usize = sizes.iter().take(expected).sum();
        for workers in [1, 2, 8] {
            let frame = PathCacheFrame::new(&scene, &rig.soa, StoneExtras::plain(), options(limit))
                .expect("eligible");
            hammer(&frame, workers);
            let label = format!("budget {name}, {workers} workers");
            assert_eq!(frame.built_tiles(), expected, "{label}: tiles");
            assert_eq!(frame.built_bytes(), expected_bytes, "{label}: bytes");
            assert_eq!(frame.builds(), expected, "{label}: builds");
            for index in 0..word(frame.tile_count()) {
                assert_eq!(
                    frame.tile(index).is_some(),
                    (index as usize) < expected,
                    "{label}: tile {index}"
                );
            }
        }
    }
}

/// The re-shade of a budgeted frame is the same image for 1, 2 and many workers: covered
/// mask, XYZ, mean residual (bit for bit), held bytes and builds.
#[test]
fn a_budgeted_reshade_is_identical_for_one_two_and_many_workers() {
    let rig = Rig::brilliant(glass());
    let scene = rig.scene(SIZE, MAX_BOUNCES);
    let sizes = tile_sizes(&scene, &rig);
    for (name, limit) in budgets(&sizes) {
        let run = |threads: usize| -> (Reshaded, usize, usize, usize) {
            let frame = PathCacheFrame::new(&scene, &rig.soa, StoneExtras::plain(), options(limit))
                .expect("eligible");
            let image = reshade(
                &frame,
                &scene,
                StoneExtras::plain(),
                threads,
                &AtomicBool::new(false),
            )
            .expect("a re-shade");
            (
                image,
                frame.built_tiles(),
                frame.built_bytes(),
                frame.builds(),
            )
        };
        let (one, tiles, bytes, builds) = run(1);
        assert!(tiles <= admitted(&sizes, limit), "budget {name}");
        for threads in [2, 8] {
            let (image, t, b, n) = run(threads);
            assert_eq!(image, one, "budget {name}, {threads} threads: image");
            assert_eq!(
                image.mean_residual.to_bits(),
                one.mean_residual.to_bits(),
                "budget {name}, {threads} threads: residual"
            );
            assert_eq!(
                (t, b, n),
                (tiles, bytes, builds),
                "budget {name}, {threads} threads: held"
            );
        }
    }
}

const PARTITIONS: u32 = 4;
const SAMPLES: SampleRange = SampleRange {
    offset: 0,
    count: 2,
};

fn bits(values: &[Vec3]) -> Vec<[u32; 3]> {
    values
        .iter()
        .map(|v| v.to_array().map(f32::to_bits))
        .collect()
}

/// What the cached CPU entries of a budgeted frame produced, as bits.
#[derive(Debug, PartialEq, Eq)]
struct CachedRun {
    partitions: Vec<Vec<[u32; 3]>>,
    live_sum: Vec<[u32; 3]>,
    live_half: Vec<[u32; 3]>,
    covered: Vec<bool>,
    tiles: usize,
    bytes: usize,
}

/// The interleaved partitions (one per `p`) and the live-tile entry of `frame`, run on `workers`
/// threads at once: thread `t` takes the partitions `p` with `p % workers == t` and runs the live
/// entry on buffers of its own.
fn cached_run(rig: &Rig, scene: &FrameScene<'_>, limit: Option<u64>, workers: usize) -> CachedRun {
    let frame = PathCacheFrame::new(scene, &rig.soa, StoneExtras::plain(), options(limit))
        .expect("eligible");
    let live = LiveTiles::all(SIZE, SIZE, 8);
    let pixels = (SIZE * SIZE) as usize;
    let barrier = Barrier::new(workers);
    let results: Vec<WorkerRun> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|worker| {
                let (frame, live, barrier) = (&frame, &live, &barrier);
                scope.spawn(move || {
                    barrier.wait();
                    let mine: Vec<(u32, Vec<[u32; 3]>)> = (0..PARTITIONS)
                        .filter(|p| *p as usize % workers == worker)
                        .map(|p| {
                            let partition = PixelPartition {
                                first_pixel: p,
                                stride: PARTITIONS,
                            };
                            let values = trace_pixels_interleaved_surface_cached(
                                scene,
                                StoneExtras::plain(),
                                &rig.soa,
                                partition,
                                SAMPLES,
                                Some(frame),
                            )
                            .expect("a valid frame");
                            (p, bits(&values))
                        })
                        .collect();
                    let (mut sum, mut half) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
                    trace_live_tiles_surface_cached(
                        scene,
                        StoneExtras::plain(),
                        &rig.soa,
                        live,
                        SAMPLES,
                        (&mut sum, &mut half),
                        Some(frame),
                    )
                    .expect("a valid frame");
                    (mine, (bits(&sum), bits(&half)))
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("joins"))
            .collect()
    });
    let (tiles, bytes) = (frame.built_tiles(), frame.built_bytes());
    let first_live = results[0].1.clone();
    assert!(
        results.iter().all(|(_, live)| *live == first_live),
        "every worker's live pass agrees"
    );
    let mut partitions: Vec<(u32, Vec<[u32; 3]>)> =
        results.into_iter().flat_map(|(mine, _)| mine).collect();
    partitions.sort_by_key(|(p, _)| *p);
    let shader = frame
        .current_shader(
            scene,
            &rig.soa,
            StoneExtras::plain(),
            &PreparedMaterial::new(&rig.material),
        )
        .expect("the frame serves its own scene");
    let covered = (0..SIZE * SIZE)
        .map(|pixel| {
            let rot = pixel_rotations(pixel);
            frame
                .shade_sample(&shader, (pixel % SIZE, pixel / SIZE), 0, &rot)
                .is_some()
        })
        .collect();
    CachedRun {
        partitions: partitions.into_iter().map(|(_, values)| values).collect(),
        live_sum: first_live.0,
        live_half: first_live.1,
        covered,
        tiles,
        bytes,
    }
}

/// The cached CPU entries (interleaved partitions on threads, and the live-tile entry) of a
/// budgeted frame give the same XYZ bits, the same covered pixels and the same held tiles and
/// bytes for 1, 2 and 4 workers, for every budget.
#[test]
fn budgeted_cached_passes_are_identical_for_one_two_and_many_workers() {
    let rig = Rig::brilliant(glass());
    let scene = rig.scene(SIZE, MAX_BOUNCES);
    let sizes = tile_sizes(&scene, &rig);
    for (name, limit) in budgets(&sizes) {
        let one = cached_run(&rig, &scene, limit, 1);
        let expected = admitted(&sizes, limit);
        assert_eq!(one.tiles, expected, "budget {name}: the admitted prefix");
        assert_eq!(
            one.bytes,
            sizes.iter().take(expected).sum::<usize>(),
            "budget {name}: bytes"
        );
        for workers in [2, 4] {
            let run = cached_run(&rig, &scene, limit, workers);
            assert_eq!(
                run.covered, one.covered,
                "budget {name}, {workers} workers: covered"
            );
            assert_eq!(run, one, "budget {name}, {workers} workers");
        }
    }
}

/// The tiles a frame ends up holding when the tiles of `preloaded` were installed first: the
/// preloaded bytes count, then the others are admitted in ascending order while the bytes held
/// do not exceed `limit`.
fn held_with_preloaded(sizes: &[usize], limit: Option<u64>, preloaded: &[usize]) -> Vec<bool> {
    let mut held: Vec<bool> = (0..sizes.len()).map(|i| preloaded.contains(&i)).collect();
    let mut bytes: usize = preloaded.iter().map(|&i| sizes[i]).sum();
    for index in 0..sizes.len() {
        if held[index] {
            continue;
        }
        if limit.is_some_and(|limit| bytes as u64 > limit) {
            break;
        }
        held[index] = true;
        bytes += sizes[index];
    }
    held
}

/// A snapshot holding only a HIGH tile counts against the lower tiles: the same lower tiles
/// are admitted whatever the number of workers or their order, and the preloaded tile stays.
#[test]
fn a_preloaded_high_tile_counts_against_the_lower_tiles_deterministically() {
    let rig = Rig::brilliant(glass());
    let scene = rig.scene(SIZE, MAX_BOUNCES);
    let sizes = tile_sizes(&scene, &rig);
    let high = sizes.len() - 1;
    let open = PathCacheFrame::new(&scene, &rig.soa, StoneExtras::plain(), options(None))
        .expect("eligible");
    let _ = open.tile(word(high)).expect("builds the one tile");
    let partial = open.shared_tiles();
    assert_eq!(partial.len(), 1);
    let limits = [
        Some(0),
        Some(sizes[high] as u64 - 1),
        Some(sizes[high] as u64),
        Some((sizes[high] + sizes[0]) as u64),
        Some((sizes[high] + sizes[0] + sizes[1]) as u64 + 1),
        None,
    ];
    for limit in limits {
        let expected = held_with_preloaded(&sizes, limit, &[high]);
        for workers in [1, 2, 8] {
            let frame = PathCacheFrame::new(&scene, &rig.soa, StoneExtras::plain(), options(limit))
                .expect("eligible");
            assert_eq!(frame.preload(&partial), Ok(1));
            hammer(&frame, workers);
            let label = format!("limit {limit:?}, {workers} workers");
            let held: Vec<bool> = (0..word(sizes.len()))
                .map(|index| frame.tile(index).is_some())
                .collect();
            assert_eq!(held, expected, "{label}: held tiles");
            let bytes: usize = expected
                .iter()
                .zip(&sizes)
                .filter(|(h, _)| **h)
                .map(|(_, s)| *s)
                .sum();
            assert_eq!(frame.built_bytes(), bytes, "{label}: bytes");
            assert_eq!(
                frame.builds(),
                expected.iter().filter(|h| **h).count() - 1,
                "{label}: builds"
            );
        }
    }
}

/// Tiles preloaded from a snapshot count against the budget: a frame that took the whole
/// snapshot admits nothing more beyond its own tiles, and keeps the preloaded ones readable.
#[test]
fn preloaded_tiles_count_against_the_budget() {
    let rig = Rig::brilliant(glass());
    let scene = rig.scene(SIZE, MAX_BOUNCES);
    let sizes = tile_sizes(&scene, &rig);
    let open = PathCacheFrame::new(&scene, &rig.soa, StoneExtras::plain(), options(None))
        .expect("eligible");
    for index in 0..word(open.tile_count()) {
        let _ = open.tile(index);
    }
    let saved = open.shared_tiles();
    let limited = PathCacheFrame::new(&scene, &rig.soa, StoneExtras::plain(), options(Some(1)))
        .expect("eligible");
    assert_eq!(limited.preload(&saved), Ok(sizes.len()));
    hammer(&limited, 4);
    assert_eq!(
        limited.built_tiles(),
        sizes.len(),
        "every preloaded tile stays readable"
    );
    assert_eq!(limited.builds(), 0, "nothing was built beyond the snapshot");
}
