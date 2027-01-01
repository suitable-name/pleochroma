//! Subsets of the free items and the evaluation bounds of a stage.

use super::{GRID_POINTS, LM_ITERS, RESCORE_ITERS};

/// `n` choose `k`: the subsets of `k` a stage over `n` ids has.
pub(super) fn binomial(n: usize, k: usize) -> usize {
    if k > n {
        return 0;
    }
    (0..k).fold(1, |acc: usize, i| acc.saturating_mul(n - i) / (i + 1))
}

/// Upper bound on the evaluations of one grid + LM candidate of `size` items.
pub(super) fn candidate_bound(size: usize) -> usize {
    GRID_POINTS[size - 1].pow(u32::try_from(size).unwrap_or(u32::MAX)) + 2 + LM_ITERS * (size + 4)
}

/// Evaluations reserved for the final re-scoring (WYSIWYG) after the last candidate, when a
/// candidate has `deepest` items at the most.
pub(super) const fn finalise_reserve(deepest: usize) -> usize {
    1 + RESCORE_ITERS * (deepest + 4) + 8
}

/// All `size`-element index subsets of `0..n` in lexicographic order.
pub(super) fn subsets(n: usize, size: usize) -> Vec<Vec<usize>> {
    fn rec(start: usize, n: usize, size: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if cur.len() == size {
            out.push(cur.clone());
            return;
        }
        for i in start..n {
            cur.push(i);
            rec(i + 1, n, size, cur, out);
            cur.pop();
        }
    }
    let mut out = Vec::new();
    rec(0, n, size, &mut Vec::new(), &mut out);
    out
}

/// The `size`-element index subsets of `0..n` in the order of [`subsets`], made one at a time: a
/// stage of many items can have too many to hold at once.
pub(super) struct Combinations {
    n: usize,
    following: Option<Vec<usize>>,
}

impl Combinations {
    pub(super) fn new(n: usize, size: usize) -> Self {
        Self {
            n,
            following: (size > 0 && size <= n).then(|| (0..size).collect()),
        }
    }
}

impl Iterator for Combinations {
    type Item = Vec<usize>;

    fn next(&mut self) -> Option<Vec<usize>> {
        let current = self.following.take()?;
        let size = current.len();
        // The rightmost index that can still move right, with the ones after it close behind.
        let mut at = size;
        while at > 0 {
            at -= 1;
            if current[at] < self.n - (size - at) {
                let mut moved = current.clone();
                moved[at] += 1;
                for later in at + 1..size {
                    moved[later] = moved[later - 1] + 1;
                }
                self.following = Some(moved);
                break;
            }
        }
        Some(current)
    }
}
