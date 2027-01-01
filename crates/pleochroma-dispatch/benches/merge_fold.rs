//! Benchmarks the per-chunk merge on the coordinator: `Merger::add` at full-frame size.
//!
//! The merger adopts the first chunk's buffer as the frame (a move, after the
//! invalid-pixel scan), and every later chunk is scanned and added into it with
//! `add_assign`. Each benchmark builds what it needs in `with_inputs`, outside the timed
//! region, and times exactly one `add`:
//!
//! - `first_fold`: the first chunk of an epoch (scan and adoption, no add pass);
//! - `second_fold`: the second chunk, which is the steady state of a run (scan and one
//!   add pass; the first chunk is merged in `with_inputs`);
//! - `parked_fold`: the first chunk arriving while the second is parked ahead of the
//!   frontier, so one call adopts the first buffer and folds the parked one.
//!
//! The chunk buffers are built outside the timed region too. At 1080p one buffer is 24 MB
//! (12 bytes x 2 073 600 pixels), at 4K 100 MB, so the cost is memory-bandwidth bound. The
//! result of every timed `add` is returned from the closure, so the benchmark does not
//! hide an error path (it is checked once in `main`, outside the timed region, by the same
//! code the unit tests run: `bench_support::assert_every_add_is_accepted`). Returning the
//! merger from the closure keeps the drop of the frame out of the timed region; the buffer
//! of a folded chunk is freed by `Merger::add` itself, inside the call, after it released
//! its lock, and that free is part of what is timed.
//!
//! Run: `cargo bench -p pleochroma-dispatch --features bench-support --bench merge_fold`.

use divan::black_box;
use pleochroma_dispatch::bench_support::{CHUNK, assert_every_add_is_accepted, chunk, merger};

fn main() {
    drop(assert_every_add_is_accepted());
    divan::main();
}

/// 1080p pixel count.
const PIXELS_1080P: usize = 1920 * 1080;
/// 4K (UHD) pixel count.
const PIXELS_4K: usize = 3840 * 2160;

/// The first chunk of an epoch: scan and adoption.
#[divan::bench(sample_count = 8, args = [PIXELS_1080P, PIXELS_4K])]
fn first_fold(bencher: divan::Bencher, pixels: usize) {
    bencher
        .with_inputs(|| (merger(pixels), chunk(pixels, 1.0)))
        .bench_values(|(merger, first)| {
            let added = black_box(merger.add(0, CHUNK, first));
            (merger, added)
        });
}

/// The second chunk: scan and one add pass into the adopted frame.
#[divan::bench(sample_count = 8, args = [PIXELS_1080P, PIXELS_4K])]
fn second_fold(bencher: divan::Bencher, pixels: usize) {
    bencher
        .with_inputs(|| {
            let merger = merger(pixels);
            merger
                .add(0, CHUNK, chunk(pixels, 1.0))
                .expect("the first chunk is accepted");
            (merger, chunk(pixels, 2.0))
        })
        .bench_values(|(merger, second)| {
            let added = black_box(merger.add(CHUNK, CHUNK, second));
            (merger, added)
        });
}

/// The parked path: the first chunk arrives while the second waits ahead of the frontier,
/// so one call adopts the first buffer and folds the parked chunk behind it.
#[divan::bench(sample_count = 8, args = [PIXELS_1080P, PIXELS_4K])]
fn parked_fold(bencher: divan::Bencher, pixels: usize) {
    bencher
        .with_inputs(|| {
            let merger = merger(pixels);
            merger
                .add(CHUNK, CHUNK, chunk(pixels, 2.0))
                .expect("the second chunk parks");
            (merger, chunk(pixels, 1.0))
        })
        .bench_values(|(merger, first)| {
            let added = black_box(merger.add(0, CHUNK, first));
            (merger, added)
        });
}
