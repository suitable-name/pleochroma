//! The tiles of a pass: the threads live as long as the pass, the tile bytes alive at one time
//! are bounded at 4K and 8192 x 8192, a refused thread costs speed only and every end is what it
//! says.
//!
//! The tiles are filled with values that depend only on their pixel instead of being traced, so
//! the large frames are walked in little time. The real tracers run the same loop on small frames
//! in the two passes' own tests.

use super::*;
use crate::harness_support::refuse_next_thread;
use pleochroma::{optics::raytracer::FieldSolveFailures, renderer::adaptive::LiveTiles};
use std::{
    collections::HashSet,
    thread::{self, ThreadId},
};

/// The tile edge of the viewport's and the export's adaptive settings.
const TILE: u32 = 16;
/// The thread count of the walks, fixed so the bound does not depend on the machine.
const THREADS: usize = 4;
/// Four tiles per thread, each `TILE * TILE` pixels of two colors of three 4-byte floats.
const BOUND: usize = 4 * THREADS * (16 * 16) * 24;
/// The 4K and the 8192 square frame.
const FRAMES: [(u32, u32); 2] = [(3840, 2160), (8192, 8192)];

/// The pass sum of pixel `(x, y)`; its odd sum is twice that.
fn value(x: u32, y: u32) -> Vec3 {
    let part = |n: u32| f32::from(u16::try_from(n % 251).expect("below 251"));
    Vec3::new(part(x), part(y), 1.0)
}

/// Every tile of a `width` x `height` frame, one sample.
fn whole_frame(width: u32, height: u32) -> Pass {
    Pass {
        first_sample: 0,
        spp: 1,
        live: LiveTiles::all(width, height, TILE),
    }
}

/// Walks every tile of `pass` with filled tiles; `cancel` is raised after `cancel_after` merged
/// tiles. Returns the number of merged tiles and how the walk ended.
fn walk(
    pass: &Pass,
    gauge: &TileGauge,
    cancel_after: Option<usize>,
    mut merge: impl FnMut(usize, &TileBuffer),
) -> (usize, TilesEnd) {
    let cancel = AtomicBool::new(false);
    let mut merged = 0;
    let ended = run_tiles(
        (pass.live.indices(), THREADS),
        (&cancel, gauge),
        |tile, _| {
            let (x0, y0, x1, y1) = pass.live.tile_rect(tile);
            let mut pairs = Vec::with_capacity(((x1 - x0) * (y1 - y0)) as usize);
            for y in y0..y1 {
                for x in x0..x1 {
                    pairs.push((value(x, y), value(x, y) * 2.0));
                }
            }
            Some(pairs)
        },
        |position, buffer| {
            merge(position, buffer);
            merged += 1;
            if Some(merged) == cancel_after {
                cancel.store(true, Ordering::Relaxed);
            }
        },
    );
    (merged, ended)
}

/// One pass over `pass` with four threads and one-pair tiles: the threads that traced, the merged
/// positions and how it ended. `cancel` is raised at the merge number `cancel_at`.
fn ids_and_positions(pass: &Pass, cancel_at: Option<usize>) -> (HashSet<ThreadId>, Vec<usize>, TilesEnd) {
    let ids = Mutex::new(HashSet::new());
    let cancel = AtomicBool::new(false);
    let mut positions = Vec::new();
    let ended = run_tiles(
        (pass.live.indices(), THREADS),
        (&cancel, &TileGauge::default()),
        |_, _| {
            ids.lock().unwrap().insert(thread::current().id());
            Some(vec![(Vec3::ONE, Vec3::ONE)])
        },
        |position, _| {
            positions.push(position);
            if Some(positions.len()) == cancel_at {
                cancel.store(true, Ordering::Relaxed);
            }
        },
    );
    (ids.into_inner().unwrap(), positions, ended)
}

/// Fails if a pass starts new threads while it runs.
#[test]
fn a_pass_starts_its_threads_once() {
    let pass = whole_frame(3840, 2160);
    let (ids, positions, ended) = ids_and_positions(&pass, None);
    assert!(matches!(ended, TilesEnd::Finished(_)));
    assert_eq!(positions.len(), 32_400);
    assert!((1..=THREADS).contains(&ids.len()), "{}", ids.len());
    assert!(!ids.contains(&thread::current().id()));
}

/// Fails if more than four tiles per thread are alive, or if a tile's pairs are merged anywhere
/// but at its own pixels.
#[test]
fn the_tile_bytes_alive_at_4k_and_8192_square_never_exceed_four_tiles_per_thread() {
    for (width, height) in FRAMES {
        let pass = whole_frame(width, height);
        let tiles = pass.live.indices().len();
        let gauge = TileGauge::default();
        // The sums are compared at 4K only: two full buffers of the 8192 square would be 1.6 GB.
        let full = width == 3840;
        let pixels = (width * height) as usize;
        let mut sum = vec![Vec3::ZERO; if full { pixels } else { 0 }];
        let mut half_b = sum.clone();
        let mut covered = 0_usize;
        let (merged, ended) = walk(&pass, &gauge, None, |position, buffer| {
            covered += buffer.pairs().len();
            if full {
                merge_tile(&pass, position, buffer, (&mut sum, &mut half_b));
            }
        });
        assert!(matches!(ended, TilesEnd::Finished(_)));
        assert_eq!(merged, tiles, "{width}x{height}");
        assert_eq!(covered, pixels, "every pixel was in exactly one tile");
        assert!(gauge.peak_bytes() > 0 && gauge.peak_bytes() <= BOUND, "{width}x{height}");
        assert_eq!(gauge.live_bytes(), 0, "every tile was released");
        for (pixel, (total, odd)) in (0_u32..).zip(sum.iter().zip(&half_b)) {
            let want = value(pixel % width, pixel / width);
            assert_eq!((*total, *odd), (want, want * 2.0), "pixel {pixel}");
        }
    }
}

/// The control of the bound: the same walk, with the merged buffers kept, passes it. Fails if the
/// count cannot see retained buffers.
#[test]
fn retained_tiles_break_the_tile_byte_bound() {
    for (width, height) in FRAMES {
        let pass = whole_frame(width, height);
        let gauge = TileGauge::retaining();
        let (merged, ended) = walk(&pass, &gauge, Some(48), |_, _| {});
        assert!(matches!(ended, TilesEnd::Cancelled));
        assert_eq!(merged, 48);
        assert_eq!(gauge.live_bytes(), 48 * 256 * 24, "{width}x{height}");
        assert!(gauge.peak_bytes() > BOUND);
    }
}

/// Fails if a refused thread ends the pass or the calling thread's own pass ignores a cancel.
#[test]
fn a_pass_without_helpers_is_traced_by_the_caller() {
    let pass = whole_frame(64, 64);
    let own = thread::current().id();

    let fault = refuse_next_thread("adaptive-tiles");
    let (ids, positions, ended) = ids_and_positions(&pass, None);
    assert!(matches!(ended, TilesEnd::Finished(_)));
    assert_eq!(positions, (0..16).collect::<Vec<_>>());
    assert_eq!(ids, HashSet::from([own]));
    assert!(fault.reached());

    let (ids, _, ended) = ids_and_positions(&pass, None);
    assert!(matches!(ended, TilesEnd::Finished(_)));
    assert!(!ids.contains(&own));

    let fault = refuse_next_thread("adaptive-tiles");
    let (_, positions, ended) = ids_and_positions(&pass, Some(3));
    assert!(matches!(ended, TilesEnd::Cancelled));
    assert_eq!(positions.len(), 3);
    assert!(fault.reached());
}

/// Fails if a thread stays in `send` after a cancel, or a tile is merged after it.
#[test]
fn a_cancel_with_a_full_channel_ends_the_pass() {
    let pass = whole_frame(512, 512);
    let gauge = TileGauge::default();
    let cancel = AtomicBool::new(false);
    let traced = AtomicUsize::new(0);
    let mut merges = 0;
    let ended = run_tiles(
        (pass.live.indices(), THREADS),
        (&cancel, &gauge),
        |_, _| {
            traced.fetch_add(1, Ordering::SeqCst);
            Some(vec![(Vec3::ONE, Vec3::ONE)])
        },
        |_, _| {
            merges += 1;
            // The channel's eleven places must be full or nearly so.
            while traced.load(Ordering::SeqCst) < 13 {
                thread::yield_now();
            }
            cancel.store(true, Ordering::Relaxed);
        },
    );
    assert!(matches!(ended, TilesEnd::Cancelled));
    assert_eq!(merges, 1);
    assert_eq!(gauge.live_bytes(), 0);
    assert!(traced.load(Ordering::SeqCst) <= 16);
}

/// Fails if a missing tile looks finished, an empty pass does not, or the failures of the
/// threads are lost.
#[test]
fn a_missing_tile_and_an_empty_pass_end_as_what_they_are() {
    let pass = whole_frame(64, 64);
    let gauge = TileGauge::default();
    let run = |tiles: &[u32], cancelled: bool, missing: Option<u32>| {
        let mut merges = 0;
        let ended = run_tiles(
            (tiles, 2),
            (&AtomicBool::new(cancelled), &gauge),
            |tile, report| {
                if tile == 1 || tile == 9 {
                    let mut failures = FieldSolveFailures::NONE;
                    failures.record(3);
                    report.record(tile, failures);
                }
                (Some(tile) != missing).then(|| vec![(Vec3::ONE, Vec3::ONE)])
            },
            |_, _| merges += 1,
        );
        (ended, merges)
    };

    let (ended, _) = run(pass.live.indices(), false, Some(5));
    assert!(matches!(ended, TilesEnd::Cancelled), "tile 5 never came");

    let (ended, merges) = run(&[], false, None);
    assert!(matches!(ended, TilesEnd::Finished(report) if report.is_clean()));
    assert_eq!(merges, 0);

    let (ended, _) = run(pass.live.indices(), false, None);
    assert!(matches!(ended, TilesEnd::Finished(report) if report.pixel_count() == 2));

    let (ended, merges) = run(pass.live.indices(), true, None);
    assert!(matches!(ended, TilesEnd::Cancelled));
    assert_eq!(merges, 0);
}
