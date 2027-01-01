//! The median vertex scale selects the middle element instead of sorting every vertex.

use super::GemDesign;
use std::cell::Cell;

/// A fixed pseudo-random sequence of positive values (a linear congruential generator).
fn scrambled(count: usize) -> Vec<f64> {
    let mut state = 12_345_u64;
    (0..count)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            f64::from(u32::try_from(state >> 40).expect("24 bits")) + 1.0
        })
        .collect()
}

/// The median comes from a selection, so it makes a few comparisons per value; a full
/// sort of this many values needs about `log2(n)` (16) per value. The result is the true
/// median, for an odd and an even count.
#[test]
fn the_median_vertex_scale_selects_instead_of_sorting() {
    let count = 65_536;
    for n in [count, count + 1] {
        let dots = scrambled(n);
        let mut sorted = dots.clone();
        sorted.sort_by(f64::total_cmp);
        let expected = if n.is_multiple_of(2) {
            f64::midpoint(sorted[n / 2 - 1], sorted[n / 2])
        } else {
            sorted[n / 2]
        };
        let compares = Cell::new(0_usize);
        let median = GemDesign::median_scale_of(dots, |a, b| {
            compares.set(compares.get() + 1);
            a.total_cmp(b)
        });
        assert!((median - expected).abs() < 1e-9, "n {n}");
        assert!(
            compares.get() < 10 * n,
            "n {n}: {} comparisons",
            compares.get()
        );
    }
}
