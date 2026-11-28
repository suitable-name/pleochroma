//! What the shaped planner's test files share: the two designs of the mesh fixtures, the piece
//! cap of the cheap whole-plan tests, the helpers of the timing runs and the enumeration that
//! checks the positional dynamic programs.

use std::time::{Duration, Instant};

use super::{
    clip::{CLASS_EXTERIOR, CLASS_INTERIOR, CLASS_PARTIAL, ClippedTable},
    grid::ShapedGrid,
};
use crate::rough_plan::{
    CandidateDesign, DesignHull, NEG,
    shape::mesh_fixture::box_hull,
    tests::box_design,
    tests_brute::{ByCount, compositions, fold_parts, merge_counts},
};

/// The piece-table entries of a whole plan that checks a property no resolution changes.
///
/// 25,000 entries are seven cells an axis for a cube (21,952 entries) against sixteen (2.5
/// million) on the default grid, so a plan costs about a hundredth of the default one.
pub(super) const TEST_PIECE_CAP: usize = 25_000;

/// A cube design and a flat bar design: neither dominates the other.
pub(super) fn two_designs() -> Vec<CandidateDesign> {
    vec![
        box_design(1),
        CandidateDesign {
            entry_id: 2,
            width: 1.0,
            length: 1.6,
            height: 0.6,
            volume: 0.5,
            orientation: None,
        },
    ]
}

/// The outlines of [`two_designs`].
pub(super) fn two_hulls() -> Vec<DesignHull> {
    vec![box_hull(1, 1.0, 1.0, 1.0), box_hull(2, 1.0, 0.6, 1.6)]
}

/// How many entries have each class: `(interior, exterior, partial)`.
pub(super) fn class_counts(classes: &[u8]) -> (usize, usize, usize) {
    let mut counts = (0, 0, 0);
    for &class in classes {
        match class {
            CLASS_INTERIOR => counts.0 += 1,
            CLASS_EXTERIOR => counts.1 += 1,
            CLASS_PARTIAL => counts.2 += 1,
            _ => {}
        }
    }
    counts
}

/// The result of `work` and how long it took.
pub(super) fn timed<T>(work: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    let value = work();
    (value, start.elapsed())
}

/// The cells `start..end` of each run of `runs`, in position order.
fn spans(runs: &[usize]) -> Vec<(usize, usize)> {
    let mut start = 0;
    runs.iter()
        .map(|&len| {
            let span = (start, start + len);
            start += len;
            span
        })
        .collect()
}

/// Explicit enumeration of every positional staged layout of one cut order, by exact piece
/// count: every composition of every axis, every piece read from the clipped table (the sums
/// are those of `rough_plan::tests_brute`).
///
/// The best total of any number of pieces is `at_most(&brute.root(), usize::MAX)`.
pub(super) struct Brute<'a> {
    /// The unit grid of the table.
    pub(super) grid: &'a ShapedGrid,
    /// The clipped table the pieces are read from.
    pub(super) table: &'a ClippedTable,
    /// The cut order's axes.
    pub(super) ord: [usize; 3],
}

impl Brute<'_> {
    /// The table value of the piece over the ranges `a`, `b`, `c` of the three stages.
    fn piece(&self, a: (usize, usize), b: (usize, usize), c: (usize, usize)) -> f64 {
        let ord = self.ord;
        let mut range = [0; 3];
        range[ord[0]] = self.grid.range_index(ord[0], a.0, a.1);
        range[ord[1]] = self.grid.range_index(ord[1], b.0, b.1);
        range[ord[2]] = self.grid.range_index(ord[2], c.0, c.1);
        self.table.value(range[0], range[1], range[2])
    }

    /// The bar over the stage-A range `a` and stage-B range `b`, by piece count.
    fn bar(&self, a: (usize, usize), b: (usize, usize)) -> ByCount {
        let mut best = ByCount::new();
        for runs in compositions(self.grid.cells[self.ord[2]]) {
            let pieces: Vec<ByCount> = spans(&runs)
                .into_iter()
                .map(|c| vec![NEG, self.piece(a, b, c)])
                .collect();
            merge_counts(&mut best, &fold_parts(&pieces));
        }
        best
    }

    /// The slab over the stage-A range `a`, by piece count.
    fn slab(&self, a: (usize, usize)) -> ByCount {
        let mut best = ByCount::new();
        for runs in compositions(self.grid.cells[self.ord[1]]) {
            let bars: Vec<ByCount> = spans(&runs).into_iter().map(|b| self.bar(a, b)).collect();
            merge_counts(&mut best, &fold_parts(&bars));
        }
        best
    }

    /// The whole layout, by piece count.
    pub(super) fn root(&self) -> ByCount {
        let mut best = ByCount::new();
        for runs in compositions(self.grid.cells[self.ord[0]]) {
            let slabs: Vec<ByCount> = spans(&runs).into_iter().map(|a| self.slab(a)).collect();
            merge_counts(&mut best, &fold_parts(&slabs));
        }
        best
    }
}
