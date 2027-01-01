//! The scenario of `benches/merge_fold.rs`, shared with the unit tests.
//!
//! The bench's self-check and the test that guards it can never drift apart: the same chunk
//! buffers, the same merger and the same assertions. Compiled for the unit tests and, as the
//! `bench-support` feature, for the bench.

use crate::{Merger, SampleRange};
use glam::Vec3;

/// Samples per benchmarked chunk.
pub const CHUNK: u32 = 64;
/// Pixels of the one-off self-check (a small frame; the bench itself runs at 1080p and 4K).
pub const CHECK_PIXELS: usize = 1024;

/// A finite, non-negative chunk buffer of `pixels` pixels (the merge zeroes anything else).
#[must_use]
pub fn chunk(pixels: usize, seed: f32) -> Vec<Vec3> {
    (0..pixels)
        .map(|i| {
            let t = u16::try_from(i % 1024).map_or(0.0, f32::from) * (1.0 / 1024.0);
            Vec3::new(t + seed, 0.5f32.mul_add(t, seed), 0.25 + seed)
        })
        .collect()
}

/// A merger over two consecutive chunks of [`CHUNK`] samples.
#[must_use]
pub const fn merger(pixels: usize) -> Merger {
    Merger::new(pixels, SampleRange::clamped(0, 2 * CHUNK))
}

/// Runs the three benchmarked scenarios once on a [`CHECK_PIXELS`] frame.
///
/// Asserts that every `add` is accepted with the total the scenario expects: a refused chunk
/// would make the benchmarks time the error path. Returns the two finished mergers (in order,
/// parked) so a test can compare what they merged.
///
/// # Panics
///
/// When an `add` is refused or answers another total than the scenario expects.
#[must_use]
pub fn assert_every_add_is_accepted() -> (Merger, Merger) {
    let in_order = merger(CHECK_PIXELS);
    assert_eq!(
        in_order.add(0, CHUNK, chunk(CHECK_PIXELS, 1.0)),
        Ok(CHUNK),
        "first_fold: the first chunk is accepted"
    );
    assert_eq!(
        in_order.add(CHUNK, CHUNK, chunk(CHECK_PIXELS, 2.0)),
        Ok(2 * CHUNK),
        "second_fold: the second chunk is accepted"
    );
    assert_eq!(in_order.total(), 2 * CHUNK);
    let parked = merger(CHECK_PIXELS);
    assert_eq!(
        parked.add(CHUNK, CHUNK, chunk(CHECK_PIXELS, 2.0)),
        Ok(CHUNK),
        "parked_fold: the second chunk parks"
    );
    assert_eq!(parked.frontier(), 0, "parked ahead of the frontier");
    assert_eq!(
        parked.add(0, CHUNK, chunk(CHECK_PIXELS, 1.0)),
        Ok(2 * CHUNK),
        "parked_fold: the first chunk folds the parked one"
    );
    assert_eq!((parked.total(), parked.frontier()), (2 * CHUNK, 2 * CHUNK));
    (in_order, parked)
}
