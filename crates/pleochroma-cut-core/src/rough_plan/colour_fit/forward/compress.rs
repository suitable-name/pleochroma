//! Deterministic compression of the path records of one (pixel, bin) to at most `R` records.
//!
//! The records are points in length space (one coordinate per zone) with a weight. The
//! compression
//!
//! 1. sorts them lexicographically (so the result does not depend on the order the samples were
//!    taken in) and merges exact duplicates, which is all a polished pixel needs;
//! 2. splits the cluster with the most weighted extent at its weighted median along its widest
//!    zone, until every cluster is narrower than the tolerance in every zone or `R` clusters
//!    exist (a polished pixel ends with one or two clusters, a frosted one uses all `R`);
//! 3. refines the cluster centres with two Lloyd (k-means) passes seeded by those clusters, and
//!    keeps the result when it is not wider than the median-cut one;
//! 4. replaces every cluster by one record at its weighted mean length with the summed weight.
//!
//! The per-channel color of the light (`PathRecord::chroma`) is merged so that the
//! weight of every color channel (`weight * chroma[c]`) is preserved as well: a cluster's chroma
//! is the weight-averaged chroma of its members. The color plays no part in the clustering.
//!
//! Total weight and the weighted first moment of every zone length are preserved exactly. The
//! second moment is not stored: a cluster whose zone-length range is `r` has a transmittance
//! error of about `(alpha r / 2)^2 / 2` (relative) for the absorption `alpha`, so the tolerance
//! `r <= 0.1 / alpha_ref` keeps the error under 0.13 % for `alpha <= alpha_ref`. When `R`
//! clusters are not narrow enough, the widest range reached is returned and ends up in the
//! trace statistics.

use std::cmp::Ordering;

use pleochroma::cast::f64_to_f32;

use super::records::{LENGTHS, PathRecord};

#[derive(Clone, Copy)]
struct Point {
    len: [f32; LENGTHS],
    weight: f64,
    /// `weight * chroma[c]` per channel.
    colour: [f64; 3],
}

fn lexicographic(a: &[f32; LENGTHS], b: &[f32; LENGTHS]) -> Ordering {
    for i in 0..LENGTHS {
        match a[i].total_cmp(&b[i]) {
            Ordering::Equal => {}
            other => return other,
        }
    }
    Ordering::Equal
}

/// The widest extent of `cluster` over the first `dims` zones: `(extent, zone)`.
fn widest(cluster: &[Point], dims: usize) -> (f32, usize) {
    let mut best = (0.0_f32, 0_usize);
    for d in 0..dims {
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for p in cluster {
            lo = lo.min(p.len[d]);
            hi = hi.max(p.len[d]);
        }
        let extent = hi - lo;
        if extent > best.0 {
            best = (extent, d);
        }
    }
    best
}

fn weight_of(cluster: &[Point]) -> f64 {
    cluster.iter().map(|p| p.weight).sum()
}

/// The weight-averaged chroma of a cluster; `[1; 3]` for a cluster without weight.
fn chroma_of(cluster: &[Point]) -> [f32; 3] {
    let total = weight_of(cluster);
    if total <= 0.0 {
        return [1.0; 3];
    }
    let mut sum = [0.0_f64; 3];
    for p in cluster {
        for (s, &c) in sum.iter_mut().zip(&p.colour) {
            *s += c;
        }
    }
    sum.map(|s| f64_to_f32(s / total))
}

/// The buffers of [`compress`], kept between calls so that compressing a (pixel, bin) allocates
/// nothing once they are big enough.
///
/// Every list of points lives in a pooled buffer; a buffer that a call is done with goes back to
/// `spare`, emptied.
#[derive(Default)]
pub struct CompressScratch {
    /// All points of the clusters, for the Lloyd passes.
    all: Vec<Point>,
    /// The centres of the Lloyd passes.
    centres: Vec<[f64; LENGTHS]>,
    /// The clusters of the median cut.
    clusters: Vec<Vec<Point>>,
    /// The clusters of the Lloyd passes.
    refined: Vec<Vec<Point>>,
    /// Emptied point buffers.
    spare: Vec<Vec<Point>>,
}

/// Moves every buffer of `list` to `spare`, emptied.
fn recycle(list: &mut Vec<Vec<Point>>, spare: &mut Vec<Vec<Point>>) {
    for mut buffer in list.drain(..) {
        buffer.clear();
        spare.push(buffer);
    }
}

/// Median-cut: splits the most important cluster wider than `tolerance` until none is or
/// `max_records` clusters exist. `clusters` holds the one starting cluster on entry.
fn median_cut(
    clusters: &mut Vec<Vec<Point>>,
    spare: &mut Vec<Vec<Point>>,
    max_records: usize,
    tolerance: f32,
    dims: usize,
) {
    while clusters.len() < max_records {
        let mut pick: Option<(usize, f64)> = None;
        for (i, cluster) in clusters.iter().enumerate() {
            if cluster.len() < 2 {
                continue;
            }
            let (extent, _) = widest(cluster, dims);
            if extent <= tolerance {
                continue;
            }
            let score = f64::from(extent) * weight_of(cluster);
            if pick.is_none_or(|(_, best)| score > best) {
                pick = Some((i, score));
            }
        }
        let Some((index, _)) = pick else { break };
        let (_, dim) = widest(&clusters[index], dims);
        let cluster = &mut clusters[index];
        cluster.sort_by(|a, b| {
            a.len[dim]
                .total_cmp(&b.len[dim])
                .then_with(|| lexicographic(&a.len, &b.len))
        });
        let half = 0.5 * weight_of(cluster);
        let mut cumulative = 0.0;
        let mut split = cluster.len() - 1;
        for (k, p) in cluster.iter().enumerate() {
            cumulative += p.weight;
            if cumulative >= half {
                split = k + 1;
                break;
            }
        }
        let split = split.clamp(1, cluster.len() - 1);
        let mut tail = spare.pop().unwrap_or_default();
        tail.extend_from_slice(&cluster[split..]);
        cluster.truncate(split);
        clusters.push(tail);
    }
}

fn centroid(cluster: &[Point]) -> [f64; LENGTHS] {
    let total = weight_of(cluster);
    let mut out = [0.0_f64; LENGTHS];
    for p in cluster {
        let w = if total > 0.0 {
            p.weight / total
        } else {
            1.0 / cluster.len() as f64
        };
        for (o, &len) in out.iter_mut().zip(&p.len) {
            *o = w.mul_add(f64::from(len), *o);
        }
    }
    out
}

/// Two Lloyd passes from the given clusters; the new clusters, empty ones dropped, are left in
/// `scratch.refined`.
fn lloyd(clusters: &[Vec<Point>], dims: usize, scratch: &mut CompressScratch) {
    scratch.centres.clear();
    scratch.centres.extend(clusters.iter().map(|c| centroid(c)));
    scratch.all.clear();
    scratch.all.extend(clusters.iter().flatten().copied());
    for _ in 0..2 {
        recycle(&mut scratch.refined, &mut scratch.spare);
        for _ in 0..scratch.centres.len() {
            let buffer = scratch.spare.pop().unwrap_or_default();
            scratch.refined.push(buffer);
        }
        for p in &scratch.all {
            let mut best = (f64::INFINITY, 0_usize);
            for (k, c) in scratch.centres.iter().enumerate() {
                let mut d2 = 0.0;
                for (&len, &centre) in p.len.iter().zip(c.iter()).take(dims) {
                    let diff = f64::from(len) - centre;
                    d2 = diff.mul_add(diff, d2);
                }
                if d2 < best.0 {
                    best = (d2, k);
                }
            }
            scratch.refined[best.1].push(*p);
        }
        // Drop the empty groups, keeping the order of the others.
        let mut at = 0;
        while at < scratch.refined.len() {
            if scratch.refined[at].is_empty() {
                let empty = scratch.refined.remove(at);
                scratch.spare.push(empty);
            } else {
                at += 1;
            }
        }
        scratch.centres.clear();
        scratch
            .centres
            .extend(scratch.refined.iter().map(|g| centroid(g)));
    }
}

fn max_extent(clusters: &[Vec<Point>], dims: usize) -> f32 {
    clusters
        .iter()
        .map(|c| widest(c, dims).0)
        .fold(0.0, f32::max)
}

/// Compresses `raw` (any order) into at most `max_records` records using the first `dims` zone
/// lengths for distances, appending them to `out`.
///
/// Returns the widest zone-length range inside one resulting cluster, in mm (0 when
/// everything merged exactly).
///
/// `raw` is sorted in place. `scratch` only holds buffers; the result does not depend on what it
/// held before.
pub fn compress(
    raw: &mut [PathRecord],
    max_records: usize,
    tolerance_mm: f32,
    dims: usize,
    out: &mut Vec<PathRecord>,
    scratch: &mut CompressScratch,
) -> f32 {
    if raw.is_empty() {
        return 0.0;
    }
    let dims = dims.clamp(1, LENGTHS);
    // Ties on the lengths and the weight are broken by the chroma, so the sum order of the merge
    // below (and with it the result) never depends on the order the samples came in.
    raw.sort_by(|a, b| {
        lexicographic(&a.lengths, &b.lengths)
            .then_with(|| a.weight.total_cmp(&b.weight))
            .then_with(|| {
                a.chroma
                    .iter()
                    .zip(&b.chroma)
                    .map(|(x, y)| x.total_cmp(y))
                    .find(|order| order.is_ne())
                    .unwrap_or(Ordering::Equal)
            })
    });
    let mut points = scratch.spare.pop().unwrap_or_default();
    for r in &*raw {
        let weight = f64::from(r.weight);
        let colour = r.chroma.map(|c| weight * f64::from(c));
        // Samples are merged only when their path lengths are identical; the sort above makes
        // equal keys adjacent.
        let same_as_last = points
            .last()
            .is_some_and(|last| lexicographic(&last.len, &r.lengths) == Ordering::Equal);
        match points.last_mut() {
            Some(last) if same_as_last => {
                last.weight += weight;
                for (total, c) in last.colour.iter_mut().zip(colour) {
                    *total += c;
                }
            }
            _ => points.push(Point {
                len: r.lengths,
                weight,
                colour,
            }),
        }
    }
    let max_records = max_records.max(1);
    let mut clusters = std::mem::take(&mut scratch.clusters);
    clusters.push(points);
    median_cut(
        &mut clusters,
        &mut scratch.spare,
        max_records,
        tolerance_mm,
        dims,
    );
    let mut extent = max_extent(&clusters, dims);
    if clusters.len() > 1 && clusters.iter().any(|c| c.len() > 1) {
        lloyd(&clusters, dims, scratch);
        let refined_extent = max_extent(&scratch.refined, dims);
        if refined_extent <= extent.max(tolerance_mm) && scratch.refined.len() <= max_records {
            std::mem::swap(&mut clusters, &mut scratch.refined);
            extent = refined_extent;
        }
    }
    for cluster in &clusters {
        let centre = centroid(cluster);
        let (lengths, weight32): ([f32; LENGTHS], f32) = (
            std::array::from_fn(|d| f64_to_f32(centre[d])),
            f64_to_f32(weight_of(cluster)),
        );
        out.push(PathRecord {
            lengths,
            weight: weight32,
            chroma: chroma_of(cluster),
        });
    }
    recycle(&mut clusters, &mut scratch.spare);
    recycle(&mut scratch.refined, &mut scratch.spare);
    scratch.clusters = clusters;
    extent
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records spread over two zone lengths, from plain arithmetic (no random numbers).
    fn spread_records(count: usize) -> Vec<PathRecord> {
        (0..count)
            .map(|i| {
                let t = i as f32;
                PathRecord {
                    lengths: std::array::from_fn(|z| {
                        if z < 2 {
                            (t * 0.54_f32.mul_add(z as f32, 0.37)).rem_euclid(3.0)
                        } else {
                            0.0
                        }
                    }),
                    weight: ((i % 5) as f32).mul_add(0.1, 1.0),
                    chroma: [1.0; 3],
                }
            })
            .collect()
    }

    /// Compressing a (pixel, bin) allocates no point buffer once the scratch has been
    /// through one call of the same size: every buffer a call takes goes back to the pool, empty,
    /// and the next call takes it from there instead of creating one.
    #[test]
    fn compress_takes_its_buffers_from_the_scratch_and_returns_them() {
        let raw = spread_records(400);
        let mut scratch = CompressScratch::default();
        let mut buffers = Vec::new();
        let mut results = Vec::new();
        for _ in 0..4 {
            let mut input = raw.clone();
            let mut out = Vec::new();
            compress(&mut input, 16, 0.2, 2, &mut out, &mut scratch);
            assert!(scratch.clusters.is_empty() && scratch.refined.is_empty());
            assert!(scratch.spare.iter().all(Vec::is_empty), "returned empty");
            buffers.push(scratch.spare.len());
            results.push(out);
        }
        assert!(buffers[0] > 1, "a frosted pixel splits into clusters");
        assert!(
            buffers.iter().all(|&count| count == buffers[0]),
            "no buffer is created after the first call: {buffers:?}"
        );
        assert!(results.iter().all(|out| *out == results[0]));
    }

    /// A scratch that earlier calls dirtied (other records, other length) gives the same
    /// result, bit for bit, as a fresh one.
    #[test]
    fn a_reused_scratch_compresses_as_a_fresh_one() {
        let mut checked = spread_records(300);
        let mut fresh_out = Vec::new();
        let mut fresh = CompressScratch::default();
        let fresh_extent = compress(&mut checked.clone(), 12, 0.2, 2, &mut fresh_out, &mut fresh);

        let mut dirty = CompressScratch::default();
        for (count, max_records, dims) in [(500_usize, 24_usize, 3_usize), (37, 5, 1), (211, 9, 2)]
        {
            let mut other: Vec<PathRecord> = spread_records(count)
                .into_iter()
                .map(|mut r| {
                    r.weight *= 1.7;
                    r.lengths[0] += 0.31;
                    r.chroma = [0.2, 0.5, 0.9];
                    r
                })
                .collect();
            compress(
                &mut other,
                max_records,
                0.1,
                dims,
                &mut Vec::new(),
                &mut dirty,
            );
        }
        let mut reused_out = Vec::new();
        let reused_extent = compress(&mut checked, 12, 0.2, 2, &mut reused_out, &mut dirty);

        assert_eq!(fresh_extent.to_bits(), reused_extent.to_bits());
        assert_eq!(fresh_out.len(), reused_out.len());
        for (a, b) in fresh_out.iter().zip(&reused_out) {
            assert_eq!(a.weight.to_bits(), b.weight.to_bits());
            assert!(
                a.lengths
                    .iter()
                    .zip(&b.lengths)
                    .all(|(x, y)| x.to_bits() == y.to_bits())
            );
            assert!(
                a.chroma
                    .iter()
                    .zip(&b.chroma)
                    .all(|(x, y)| x.to_bits() == y.to_bits())
            );
        }
    }
}
