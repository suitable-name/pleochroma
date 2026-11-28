//! The scrambled Halton screening points of a multi-start run and their mapping into the
//! per-tier boxes.

use crate::optimize::search::splitmix64_next;

/// `index` read in `base` and mirrored about the radix point, each digit sent through
/// `permutation` (a bijection of `0..base` that fixes `0`, so the digit series stays finite):
/// the scrambled van der Corput term.
fn radical_inverse(mut index: u64, base: u64, permutation: &[u64]) -> f64 {
    let mut fraction = 1.0_f64;
    let mut value = 0.0_f64;
    let base_f = base as f64;
    while index > 0 {
        fraction /= base_f;
        // The remainder is below `base`, the length of `permutation`.
        let slot = usize::try_from(index % base).expect("a digit below a usize base fits");
        value = fraction.mul_add(permutation[slot] as f64, value);
        index /= base;
    }
    value
}

/// A seeded permutation of `0..base` that fixes `0`: a Fisher-Yates shuffle of `1..base`.
/// Without it a base above the draw count reads every draw as `index / base`, one linear
/// ramp shared by all such dimensions.
fn digit_permutation(base: u64, state: &mut u64) -> Vec<u64> {
    let mut permutation: Vec<u64> = (0..base).collect();
    for i in (2..base).rev() {
        // The remainder is below `i`, so the swap partner lies in `1..=i`.
        let partner = 1 + splitmix64_next(state) % i;
        permutation.swap(
            usize::try_from(i).expect("a base fits in usize"),
            usize::try_from(partner).expect("a base fits in usize"),
        );
    }
    permutation
}

/// The first `count` primes.
fn first_primes(count: usize) -> Vec<u64> {
    let mut primes: Vec<u64> = Vec::with_capacity(count);
    let mut candidate = 2_u64;
    while primes.len() < count {
        if primes.iter().all(|&p| !candidate.is_multiple_of(p)) {
            primes.push(candidate);
        }
        candidate += 1;
    }
    primes
}

/// A uniform `[0, 1)` value from 64 random bits.
fn unit_from_bits(bits: u64) -> f64 {
    (bits >> 11) as f64 / (1_u64 << 53) as f64
}

/// `count` points of a scrambled Halton sequence in `dims` dimensions, every
/// coordinate in `[0, 1)`: the first `dims` primes as bases, the points indexed from one,
/// each dimension's digits sent through a seeded permutation of its base (so a base larger
/// than the draw count does not read as the same linear ramp as its neighbours) and then
/// shifted modulo one by a constant drawn from `seed` (a Cranley-Patterson rotation).
/// Deterministic for `(seed, dims, count)`; the first `n` points do not depend on `count`.
/// More than 100 dimensions fall back to splitmix64 uniforms.
pub(in crate::optimize) fn halton_points(seed: u64, dims: usize, count: usize) -> Vec<Vec<f64>> {
    let mut state = seed ^ 0xA5A5_A5A5_A5A5_A5A5;
    if dims > MAX_HALTON_DIMS {
        return (0..count)
            .map(|_| {
                (0..dims)
                    .map(|_| unit_from_bits(splitmix64_next(&mut state)))
                    .collect()
            })
            .collect();
    }
    let shifts: Vec<f64> = (0..dims)
        .map(|_| unit_from_bits(splitmix64_next(&mut state)))
        .collect();
    let bases = first_primes(dims);
    let permutations: Vec<Vec<u64>> = bases
        .iter()
        .map(|&base| digit_permutation(base, &mut state))
        .collect();
    (0..count)
        .map(|point| {
            bases
                .iter()
                .zip(&shifts)
                .zip(&permutations)
                .map(|((&base, &shift), permutation)| {
                    let value = radical_inverse(point as u64 + 1, base, permutation) + shift;
                    value - value.floor()
                })
                .collect()
        })
        .collect()
}

/// Maps a unit-cube `point` into the per-tier `boxes`. A `local` draw uses a box shrunk
/// to 30 % of each side's reach from the incumbent's angle (still inside the original
/// box); a global draw uses the whole box.
pub(in crate::optimize) fn map_point(
    point: &[f64],
    incumbent: &[f64],
    boxes: &[(f64, f64)],
    local: bool,
) -> Vec<f64> {
    point
        .iter()
        .zip(incumbent)
        .zip(boxes)
        .map(|((&unit, &current), &(low, high))| {
            let (lo, hi) = if local {
                (
                    LOCAL_FRACTION
                        .mul_add(low - current, current)
                        .clamp(low, high),
                    LOCAL_FRACTION
                        .mul_add(high - current, current)
                        .clamp(low, high),
                )
            } else {
                (low, high)
            };
            unit.mul_add(hi - lo, lo).clamp(low, high)
        })
        .collect()
}

/// How much of the box a local draw spans, as a fraction of each side's reach from the
/// incumbent.
const LOCAL_FRACTION: f64 = 0.3;

/// The number of primes tabulated for the Halton bases; more free tiers than this fall
/// back to plain splitmix64 uniforms (such designs never multistart, see the cost rule).
const MAX_HALTON_DIMS: usize = 100;
