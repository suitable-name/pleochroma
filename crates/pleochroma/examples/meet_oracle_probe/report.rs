//! Console-report formatting helpers used by `main`.
//!
//! A distribution summary (nearest-rank p10/p25/median/p75/p90), a rank histogram, and small
//! percentage helpers.

/// Prints a percentile summary of the finite values.
pub fn print_dist(label: &str, vals: &[f64]) {
    let mut v: Vec<f64> = vals.iter().copied().filter(|x| x.is_finite()).collect();
    let inf = vals.len() - v.len();
    v.sort_by(f64::total_cmp);
    if v.is_empty() {
        println!("{label}: no data");
        return;
    }
    let at = |per_cent: usize| v[nearest_rank_index(v.len(), per_cent)];
    println!(
        "{label}: n={} (+{inf} non-finite) p10={:.4} p25={:.4} med={:.4} p75={:.4} p90={:.4}",
        v.len(),
        at(10),
        at(25),
        at(50),
        at(75),
        at(90)
    );
}

/// Index of the nearest-rank percentile `per_cent` (0..=100) in `n` sorted values: the smallest
/// value with at least that share of the values at or below it, `ceil(p * n) - 1` in integers.
/// `n` must be positive.
fn nearest_rank_index(n: usize, per_cent: usize) -> usize {
    (n * per_cent).div_ceil(100).saturating_sub(1).min(n - 1)
}

/// A named rank bucket: the label and its membership test.
type RankBucket = (&'static str, fn(usize) -> bool);

/// Prints a histogram of rank values.
pub fn print_rank_hist(label: &str, ranks: &[usize]) {
    let n = ranks.len();
    if n == 0 {
        println!("{label}: no data");
        return;
    }
    let buckets: [RankBucket; 7] = [
        ("0", |rank| rank == 0),
        ("1", |rank| rank == 1),
        ("2", |rank| rank == 2),
        ("3", |rank| rank == 3),
        ("4", |rank| rank == 4),
        ("5", |rank| rank == 5),
        (">5", |rank| rank > 5),
    ];
    print!("{label} (n={n}): ");
    for (name, in_bucket) in buckets {
        let count = ranks.iter().filter(|&&rank| in_bucket(rank)).count();
        print!("{name}:{count}({:.1}%) ", pct(count, n));
    }
    println!();
}

/// Fraction of values strictly below the threshold.
pub fn frac_below(vals: &[f64], thresh: f64) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.iter().filter(|&&v| v < thresh).count() as f64 / vals.len() as f64
}

/// Prints a denominator only when its population exists.
pub fn rate(n: usize, total: usize) -> String {
    if total == 0 {
        return "unavailable".into();
    }
    format!("{n}/{total} ({:.1}%)", pct(n, total))
}

pub const fn within_ten_percent(error: f64) -> bool {
    error.is_finite() && error <= 0.10
}

/// Shows evidence coverage and the conditional rate on measured values.
pub fn comparison_rates(
    values: impl IntoIterator<Item = Option<f64>>,
    wanted: impl Fn(f64) -> bool,
) -> String {
    let (mut measured, mut attempted, mut accepted) = (0, 0, 0);
    for value in values {
        attempted += 1;
        if let Some(value) = value.filter(|value| value.is_finite()) {
            measured += 1;
            accepted += usize::from(wanted(value));
        }
    }
    format!(
        "coverage {}; conditional rate {}",
        rate(measured, attempted),
        rate(accepted, measured)
    )
}

/// Percentage of `n` in `total`, zero when `total` is zero.
pub fn pct(n: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        100.0 * n as f64 / total as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The probe's percentiles are nearest rank, as its doc says; for n = 10 the p90
    /// is the ninth value, not the maximum.
    #[test]
    fn percentiles_use_the_nearest_rank_not_one_rank_high() {
        assert_eq!(nearest_rank_index(10, 10), 0);
        assert_eq!(nearest_rank_index(10, 50), 4);
        assert_eq!(nearest_rank_index(10, 90), 8);
        assert_eq!(nearest_rank_index(1, 90), 0);
    }

    /// A NaN in the values is counted as non-finite and does not panic the summary.
    #[test]
    fn a_nan_value_does_not_panic_the_summary() {
        print_dist("nan", &[0.2, f64::NAN, 0.1, f64::INFINITY]);
    }

    #[test]
    fn ten_percent_is_inclusive_and_missing_comparisons_have_no_conditional_rate() {
        let threshold = 0.10_f64;
        let values = [
            Some(threshold.next_down()),
            Some(threshold),
            Some(threshold.next_up()),
            None,
            Some(f64::NAN),
        ];
        assert_eq!(
            comparison_rates(values, within_ten_percent),
            "coverage 3/5 (60.0%); conditional rate 2/3 (66.7%)",
        );
        assert_eq!(
            comparison_rates([None, Some(f64::NAN)], within_ten_percent),
            "coverage 0/2 (0.0%); conditional rate unavailable",
        );
    }

    /// The share helpers count what their docs say, and the printers return on empty and
    /// non-finite-only input.
    #[test]
    fn the_share_helpers_count_what_their_docs_say() {
        assert_eq!(frac_below(&[], 1.0), 0.0);
        assert_eq!(frac_below(&[0.1, 0.5, 0.5, 0.9], 0.5), 0.25);
        assert_eq!(frac_below(&[f64::NAN, 0.1], 0.5), 0.5);
        assert_eq!(pct(0, 0), 0.0);
        assert_eq!(pct(1, 4), 25.0);
        print_rank_hist("r", &[]);
        print_rank_hist("r", &[0, 1, 5, 6, 60]);
        print_dist("all nan", &[f64::NAN, f64::INFINITY]);
    }
}
