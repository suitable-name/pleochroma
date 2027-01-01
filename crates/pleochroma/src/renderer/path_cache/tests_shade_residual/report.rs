//! The printed tables of the cache diagnostics (a child of `tests_shade_residual`): the branch
//! tally, the branch, difference and total tables and the merged-record comparison with the
//! per-wavelength trees.

use std::collections::BTreeMap;

use glam::Vec3;

use crate::renderer::path_cache::{
    ExitRecord,
    build::{Leaf, Tree},
    record::{COMB_LEN, COMB_NM, DEPTH_LEN, DispersionShift},
    shade::RESIDUAL_FLOOR,
    signature::fold_sig,
};

/// The most lines of the branch table of one position.
const DIAGNOSTIC_BRANCH_LINES: usize = 40;

/// The most lines of the kept-against-traced table of one position.
const DIAGNOSTIC_DIFFERENCE_LINES: usize = 12;

/// What the traced samples of one position add, per folded branch signature.
#[derive(Default)]
pub(super) struct BranchTally {
    covered: u32,
    uncovered: u32,
    covered_sum: [f64; 3],
    covered_squares: [f64; 3],
    uncovered_sum: [f64; 3],
}

impl BranchTally {
    /// Adds one traced sample of tristimulus `xyz`.
    pub(super) fn add(&mut self, covered: bool, xyz: Vec3) {
        let components = [f64::from(xyz.x), f64::from(xyz.y), f64::from(xyz.z)];
        if covered {
            self.covered += 1;
            for (axis, value) in components.into_iter().enumerate() {
                self.covered_sum[axis] += value;
                self.covered_squares[axis] = value.mul_add(value, self.covered_squares[axis]);
            }
        } else {
            self.uncovered += 1;
            for (axis, value) in components.into_iter().enumerate() {
                self.uncovered_sum[axis] += value;
            }
        }
    }

    /// The sum of the X, Y and Z of every sample of the branch.
    fn sum(&self) -> [f64; 3] {
        [
            self.covered_sum[0] + self.uncovered_sum[0],
            self.covered_sum[1] + self.uncovered_sum[1],
            self.covered_sum[2] + self.uncovered_sum[2],
        ]
    }
}

/// The leaf of `tree` with the folded branch signature `signature`, if the tree has one.
fn leaf_of(tree: &Tree, signature: u32) -> Option<&Leaf> {
    tree.leaves
        .iter()
        .find(|leaf| fold_sig(leaf.branch) == signature)
}

/// `value` with four decimals, or `-` where there is none.
fn four_decimals(value: Option<f32>) -> String {
    value.map_or_else(|| "-".to_owned(), |value| format!("{value:.4}"))
}

/// `value` with five decimals, or `-` where there is none.
fn five_decimals(value: Option<f32>) -> String {
    value.map_or_else(|| "-".to_owned(), |value| format!("{value:.5}"))
}

/// `numerator / denominator`, or `None` where the divisor is zero.
fn ratio(numerator: f32, denominator: f32) -> Option<f32> {
    (denominator != 0.0).then_some(numerator / denominator)
}

/// The absorption factor `exp(-depth . alphas)` of optical-depth coefficients `depth` at the
/// wavelength whose principal absorption coefficients are `alphas`: the operation order of
/// `ExitRecord::optical_depth`, which the shader's absorption follows.
fn absorption_factor(depth: &[f32; DEPTH_LEN], alphas: &[f32; DEPTH_LEN]) -> f32 {
    let first = depth[0] * alphas[0];
    let second = depth[1] * alphas[1];
    let third = depth[2] * alphas[2];
    (-(first + (second + third))).exp()
}

/// Prints five lines for a merged record against the per-wavelength `trees` (one per comb slot).
///
/// `dir error deg` (five decimals) is the angle between the record's direction at each slot's
/// wavelength and the direction of the slot's leaf with the record's signature. `weight ratio` is
/// the record's stored weight of each slot over the absorption-free weight that slot's own tree
/// gives its own channel. `depth ratio` is the record's three optical-depth coefficients over the
/// leaf's, at the slots 0, 3 and 7. `absorbance own` is `-ln` of the absorption factor of the
/// leaf's own depths at each slot's wavelength, and `absorb ratio` the factor of the record's
/// stored depths over it. `alphas` are the material's principal absorption coefficients at the
/// comb wavelengths. `-` marks a missing leaf or a zero divisor.
pub(super) fn print_tree_comparison(
    record: &ExitRecord,
    shift: &DispersionShift,
    trees: &[Tree],
    alphas: &[[f32; DEPTH_LEN]; COMB_LEN],
) {
    let leaves: Vec<Option<&Leaf>> = trees
        .iter()
        .map(|tree| leaf_of(tree, record.signature))
        .collect();
    let weights = record.weights();
    let depths = record.depths();
    let mut angles = Vec::new();
    let mut weight_ratios = Vec::new();
    let mut absorbances = Vec::new();
    let mut absorb_ratios = Vec::new();
    for (slot, &leaf) in leaves.iter().enumerate() {
        let own = leaf.map(|leaf| absorption_factor(&leaf.depth, &alphas[slot]));
        let stored = (-record.optical_depth(alphas[slot])).exp();
        absorbances.push(four_decimals(own.map(|own| 0.0 - own.ln())));
        absorb_ratios.push(five_decimals(own.and_then(|own| ratio(stored, own))));
        // The angle between two nearby unit vectors comes from the cross product in `f64`: the
        // `acos` of an `f32` dot product cannot resolve an angle below about 0.02 degrees.
        let angle = leaf.map(|leaf| {
            let ours = record.direction_at(COMB_NM[slot], shift);
            ours.as_dvec3()
                .cross(leaf.dir.as_dvec3())
                .length()
                .asin()
                .to_degrees()
        });
        angles.push(angle.map_or_else(|| "-".to_owned(), |angle| format!("{angle:.5}")));
        weight_ratios.push(four_decimals(
            leaf.and_then(|leaf| ratio(weights[slot], leaf.smooth[slot])),
        ));
    }
    let mut depth_ratios = Vec::new();
    for slot in [0_usize, 3, 7] {
        let values: Vec<String> = (0..depths.len())
            .map(|axis| {
                four_decimals(
                    leaves
                        .get(slot)
                        .copied()
                        .flatten()
                        .and_then(|leaf| ratio(depths[axis], leaf.depth[axis])),
                )
            })
            .collect();
        depth_ratios.push(format!("slot {slot} ({})", values.join(", ")));
    }
    println!("      dir error deg {}", angles.join(" "));
    println!("      weight ratio {}", weight_ratios.join(" "));
    println!("      depth ratio {}", depth_ratios.join(" "));
    println!("      absorbance own {}", absorbances.join(" "));
    println!("      absorb ratio {}", absorb_ratios.join(" "));
}

/// The three components of `sum` divided by `samples`.
fn mean_of(sum: [f64; 3], samples: f64) -> [f64; 3] {
    [sum[0] / samples, sum[1] / samples, sum[2] / samples]
}

/// The sum of the tallies' per-component sums picked by `pick`.
fn total_of(tallies: &BTreeMap<u32, BranchTally>, pick: fn(&BranchTally) -> [f64; 3]) -> [f64; 3] {
    let mut total = [0.0_f64; 3];
    for tally in tallies.values() {
        for (sum, value) in total.iter_mut().zip(pick(tally)) {
            *sum += value;
        }
    }
    total
}

/// Prints the branches of a position by the luminance they add, largest first; the means are X, Y
/// and Z over `samples` traced samples.
pub(super) fn print_branches(tallies: &BTreeMap<u32, BranchTally>, samples: f64) {
    let mut rows: Vec<(u32, &BranchTally)> = tallies
        .iter()
        .map(|(&signature, tally)| (signature, tally))
        .collect();
    rows.sort_by(|a, b| b.1.sum()[1].total_cmp(&a.1.sum()[1]));
    for (signature, tally) in rows.iter().take(DIAGNOSTIC_BRANCH_LINES) {
        let (covered, uncovered) = (tally.covered, tally.uncovered);
        let mean = mean_of(tally.sum(), samples);
        println!(
            "  branch {signature:08x} samples {:6} covered {covered:6} not covered {uncovered:6} mean (x, y, z) ({:.6}, {:.6}, {:.6})",
            covered + uncovered,
            mean[0],
            mean[1],
            mean[2]
        );
    }
    if rows.len() > DIAGNOSTIC_BRANCH_LINES {
        let mut rest = [0.0_f64; 3];
        for row in rows.iter().skip(DIAGNOSTIC_BRANCH_LINES) {
            for (sum, value) in rest.iter_mut().zip(row.1.sum()) {
                *sum += value;
            }
        }
        let rest = mean_of(rest, samples);
        println!(
            "  ... {} more branches, mean (x, y, z) ({:.6}, {:.6}, {:.6})",
            rows.len() - DIAGNOSTIC_BRANCH_LINES,
            rest[0],
            rest[1],
            rest[2]
        );
    }
}

/// One line of the kept-against-traced table: a signature, the kept mean, the traced covered mean
/// and its standard error.
struct DifferenceRow {
    signature: u32,
    kept: [f64; 3],
    traced: [f64; 3],
    error: [f64; 3],
    exact: [f64; 3],
    exact_error: [f64; 3],
}

/// The covered mean of a branch tally over `samples` samples and its standard error.
fn covered_mean_and_error(tally: &BranchTally, samples: f64) -> ([f64; 3], [f64; 3]) {
    let mean = mean_of(tally.covered_sum, samples);
    let mut error = [0.0_f64; 3];
    for (axis, slot) in error.iter_mut().enumerate() {
        let variance = mean[axis]
            .mul_add(-mean[axis], tally.covered_squares[axis] / samples)
            .max(0.0);
        *slot = (variance / samples).sqrt();
    }
    (mean, error)
}

impl DifferenceRow {
    /// The kept mean minus the traced covered mean, per component.
    fn difference(&self) -> [f64; 3] {
        [
            self.kept[0] - self.traced[0],
            self.kept[1] - self.traced[1],
            self.kept[2] - self.traced[2],
        ]
    }

    /// The kept mean minus the exact covered mean, per component.
    fn difference_to_exact(&self) -> [f64; 3] {
        [
            self.kept[0] - self.exact[0],
            self.kept[1] - self.exact[1],
            self.kept[2] - self.exact[2],
        ]
    }

    /// The largest absolute difference of any component.
    fn largest(&self) -> f64 {
        self.difference()
            .into_iter()
            .map(f64::abs)
            .fold(0.0, f64::max)
    }
}

/// Prints the kept mean of every covered signature against both tracers.
///
/// The first line per signature is the kept mean against the traced covered mean and its standard
/// error as X, Y and Z, the largest absolute difference of any component first. A second line
/// gives the exact (single-wavelength) covered mean, the kept mean minus it and its standard
/// error. `tallies` are the production tracer's and the reference tracer's tallies, `samples`
/// their sample counts.
pub(super) fn print_differences(
    kept: &BTreeMap<u32, [f64; 3]>,
    (tallies, exact_tallies): (&BTreeMap<u32, BranchTally>, &BTreeMap<u32, BranchTally>),
    (samples, exact_samples): (f64, f64),
) {
    let empty = BranchTally::default();
    let mut rows: Vec<DifferenceRow> = kept
        .iter()
        .map(|(&signature, &kept_mean)| {
            let tally = tallies.get(&signature).unwrap_or(&empty);
            let (traced, error) = covered_mean_and_error(tally, samples);
            let exact_tally = exact_tallies.get(&signature).unwrap_or(&empty);
            let (exact, exact_error) = covered_mean_and_error(exact_tally, exact_samples);
            DifferenceRow {
                signature,
                kept: kept_mean,
                traced,
                error,
                exact,
                exact_error,
            }
        })
        .collect();
    rows.sort_by(|a, b| b.largest().total_cmp(&a.largest()));
    for row in rows.iter().take(DIAGNOSTIC_DIFFERENCE_LINES) {
        let (kept, traced, error) = (row.kept, row.traced, row.error);
        let difference = row.difference();
        println!(
            "  cover {:08x} kept ({:.6}, {:.6}, {:.6}) traced covered ({:.6}, {:.6}, {:.6}) difference ({:+.6}, {:+.6}, {:+.6}) stderr ({:.6}, {:.6}, {:.6})",
            row.signature,
            kept[0],
            kept[1],
            kept[2],
            traced[0],
            traced[1],
            traced[2],
            difference[0],
            difference[1],
            difference[2],
            error[0],
            error[1],
            error[2]
        );
        let (exact, exact_error) = (row.exact, row.exact_error);
        let to_exact = row.difference_to_exact();
        println!(
            "        exact ({:.6}, {:.6}, {:.6}) kept - exact ({:+.6}, {:+.6}, {:+.6}) exact stderr ({:.6}, {:.6}, {:.6})",
            exact[0],
            exact[1],
            exact[2],
            to_exact[0],
            to_exact[1],
            to_exact[2],
            exact_error[0],
            exact_error[1],
            exact_error[2]
        );
    }
}

/// Prints the totals of a position as X, Y and Z: kept, traced covered, traced not covered and the
/// completion, over `samples` traced samples; a second line gives the reference tracer's covered
/// and not covered totals over `exact_samples` samples and `kept + completion` against its total.
pub(super) fn print_totals(
    kept: [f64; 3],
    residual: f32,
    (tallies, exact_tallies): (&BTreeMap<u32, BranchTally>, &BTreeMap<u32, BranchTally>),
    (samples, exact_samples): (f64, f64),
) {
    let covered = mean_of(total_of(tallies, |t| t.covered_sum), samples);
    let uncovered = mean_of(total_of(tallies, |t| t.uncovered_sum), samples);
    // The completion fires with probability p and keeps the sample over p, so its mean is the
    // traced mean of the paths no record covers, when the position completes at all.
    let completion = if residual >= RESIDUAL_FLOOR {
        uncovered
    } else {
        [0.0; 3]
    };
    let with_completion = [
        kept[0] + completion[0],
        kept[1] + completion[1],
        kept[2] + completion[2],
    ];
    let traced = [
        covered[0] + uncovered[0],
        covered[1] + uncovered[1],
        covered[2] + uncovered[2],
    ];
    println!(
        "  totals kept ({:.6}, {:.6}, {:.6}) traced covered ({:.6}, {:.6}, {:.6}) traced not covered ({:.6}, {:.6}, {:.6}) completion ({:.6}, {:.6}, {:.6}); kept + completion ({:.6}, {:.6}, {:.6}) against traced ({:.6}, {:.6}, {:.6})",
        kept[0],
        kept[1],
        kept[2],
        covered[0],
        covered[1],
        covered[2],
        uncovered[0],
        uncovered[1],
        uncovered[2],
        completion[0],
        completion[1],
        completion[2],
        with_completion[0],
        with_completion[1],
        with_completion[2],
        traced[0],
        traced[1],
        traced[2]
    );
    let exact_covered = mean_of(total_of(exact_tallies, |t| t.covered_sum), exact_samples);
    let exact_uncovered = mean_of(total_of(exact_tallies, |t| t.uncovered_sum), exact_samples);
    let exact = [
        exact_covered[0] + exact_uncovered[0],
        exact_covered[1] + exact_uncovered[1],
        exact_covered[2] + exact_uncovered[2],
    ];
    println!(
        "  exact totals covered ({:.6}, {:.6}, {:.6}) not covered ({:.6}, {:.6}, {:.6}); kept + completion ({:.6}, {:.6}, {:.6}) against exact ({:.6}, {:.6}, {:.6})",
        exact_covered[0],
        exact_covered[1],
        exact_covered[2],
        exact_uncovered[0],
        exact_uncovered[1],
        exact_uncovered[2],
        with_completion[0],
        with_completion[1],
        with_completion[2],
        exact[0],
        exact[1],
        exact[2]
    );
}
