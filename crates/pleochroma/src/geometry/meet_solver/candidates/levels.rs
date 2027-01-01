//! Grouping candidate `n . v` values into "levels" and pruning the levels that not every
//! index instance of a tier can realize. Split out of `candidates.rs` unchanged.

use super::{CandidateVertex, sort_total_order};
use crate::geometry::meet_solver::LEVEL_TOL;
use glam::DVec3;

/// Groups candidate `n . v` values into distinct "levels" (descending; values within
/// [`LEVEL_TOL`] of a level's head belong to it).
///
/// Callers pass only positive finite values (they filter `> 1e-9` first). For those,
/// descending `partial_cmp` order and reversed [`f64::total_cmp`] order coincide, so
/// [`sort_total_order`] gives the same output.
#[cfg(test)]
pub(in crate::geometry::meet_solver) fn group_levels(mut vals: Vec<f64>) -> Vec<f64> {
    group_levels_in(&mut vals)
}

/// `group_levels` on values the caller keeps: `vals` is sorted in place, so a caller that
/// groups many times can refill one buffer instead of handing over a new vector each time.
/// The levels are those of `group_levels` on the same values, bit for bit: a sort in a
/// total order has one result, whatever order the values came in.
pub(in crate::geometry::meet_solver) fn group_levels_in(vals: &mut [f64]) -> Vec<f64> {
    sort_total_order(vals);
    let mut levels: Vec<f64> = Vec::new();
    for &v in vals.iter().rev() {
        match levels.last() {
            Some(&head) if (head - v).abs() <= LEVEL_TOL => {}
            _ => levels.push(v),
        }
    }
    levels
}

/// Marks in `hit` (cleared first, one flag per level) every level of the descending
/// `levels` that some value of `values` supports, and returns how many values it read.
///
/// The values need no order. The levels a value supports form one contiguous run of
/// `levels` (found by two binary searches); the test per level is
/// the inclusive absolute difference for finite values. Non-finite values retain the endpoint
/// order of [`f64::total_cmp`]. Reading stops as soon as
/// every level is marked, so the rest of `values` is never touched.
pub(super) fn mark_levels_hit_by_values(
    levels: &[f64],
    tol: f64,
    values: impl IntoIterator<Item = f64>,
    hit: &mut [bool],
) -> usize {
    hit.fill(false);
    let mut marked = 0usize;
    let mut read = 0usize;
    for val in values {
        read += 1;
        // Levels whose lower bound is above `val` come first, then those whose upper
        // bound is still at or above it; the run between the two partitions is hit.
        let first = levels.partition_point(|&head| {
            if head.is_finite() && val.is_finite() {
                head - val > tol
            } else {
                (head - tol).total_cmp(&val).is_gt()
            }
        });
        let end = levels.partition_point(|&head| {
            if head.is_finite() && val.is_finite() {
                val - head <= tol
            } else {
                (head + tol).total_cmp(&val).is_ge()
            }
        });
        for flag in hit.iter_mut().take(end).skip(first) {
            if !*flag {
                *flag = true;
                marked += 1;
            }
        }
        if marked == levels.len() {
            break;
        }
    }
    read
}

/// Keeps only the levels realizable for *every* index instance of the tier. A level
/// (derived from instance 0) survives if each other instance also has a candidate value
/// within tolerance of it. This prunes levels that would place the tier's symmetric
/// copies off any meet vertex. Falls back to the unfiltered list when the filter would
/// empty it.
///
/// `levels` must be descending, as `group_levels_in` returns them. For each other instance
/// the values `n_j . v` are scanned once, unsorted: the levels a value supports form one
/// contiguous run of `levels` (found by two binary searches) and are marked. The test per
/// level uses the inclusive absolute difference for finite values, with non-finite endpoints
/// ordered by [`f64::total_cmp`].
pub(in crate::geometry::meet_solver) fn filter_levels_by_instance_support(
    levels: Vec<f64>,
    normals_i: &[DVec3],
    usable: &[&CandidateVertex],
) -> Vec<f64> {
    if normals_i.len() < 2 || levels.is_empty() {
        return levels;
    }
    filter_levels_by_value_streams(
        levels,
        4.0 * LEVEL_TOL,
        normals_i[1..]
            .iter()
            .map(|&nj| usable.iter().map(move |c| nj.dot(c.v))),
    )
}

/// The core of [`filter_levels_by_instance_support`]: `streams` yields, per other index
/// instance, the values that instance's normal takes on the candidate vertices. A stream is
/// created only when its instance is reached, read once and unsorted, and left unread as soon
/// as every level is marked; the first instance that leaves no level ends the walk (the
/// unfiltered `levels` come back).
pub(super) fn filter_levels_by_value_streams<I>(
    levels: Vec<f64>,
    tol: f64,
    streams: impl IntoIterator<Item = I>,
) -> Vec<f64>
where
    I: IntoIterator<Item = f64>,
{
    let mut supported = vec![true; levels.len()];
    let mut hit = vec![false; levels.len()];
    for stream in streams {
        mark_levels_hit_by_values(&levels, tol, stream, &mut hit);
        let mut any_left = false;
        for (keep, &was_hit) in supported.iter_mut().zip(&hit) {
            *keep &= was_hit;
            any_left |= *keep;
        }
        if !any_left {
            return levels;
        }
    }
    levels
        .iter()
        .zip(&supported)
        .filter(|&(_, &keep)| keep)
        .map(|(&head, _)| head)
        .collect()
}
