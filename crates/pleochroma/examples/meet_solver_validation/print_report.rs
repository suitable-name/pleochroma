//! Console-report formatting for one strategy's aggregate results.
//!
//! It prints a per-`SolveStrategy`
//! breakdown, exact/fallback rates by `ConstraintKind` and named-resolution bucket,
//! relative-error percentiles, and small median/percentage helpers shared with
//! `verified_extras`.

use pleochroma::{geometry::meet_solver::SolveStrategy, observation::Observation};

use crate::types::{ConstraintKind, TierResult};

/// Prints every aggregate table of the validation report.
pub fn print_report(
    parse_ok: usize,
    parse_err: usize,
    no_scale_reference_at_all: usize,
    tier_results: &[TierResult],
    design_worst_err: &[Observation<f64>],
    (designs_with_meet_named, designs_with_meet_existing, designs_with_scale_reference): (
        usize,
        usize,
        usize,
    ),
) {
    println!("\n=== Corpus coverage ===");
    println!("  designs parsed OK:  {parse_ok}");
    println!("  designs parse error: {parse_err}");
    println!(
        "  designs needing >=1 block's real-mast fallback (see this report's header): {no_scale_reference_at_all}"
    );
    println!("  designs with >=1 MeetNamed tier:      {designs_with_meet_named}");
    println!("  designs with >=1 MeetExisting tier:   {designs_with_meet_existing}");
    println!("  designs with >=1 ScaleReference tier: {designs_with_scale_reference}");

    let exact = print_strategy_usage(tier_results);
    print_overall(tier_results, exact);
    print_by_kind(tier_results);
    print_named_split(tier_results);
    print_error_distributions(tier_results);
    print_per_design(design_worst_err);
}

/// Whether the solver settled the tier by an exact strategy (`DependencyOrder` or `JointGroup`).
const fn is_exact(tier: &TierResult) -> bool {
    tier.rel_err.coverage.is_measured()
        && matches!(
            tier.strategy,
            SolveStrategy::DependencyOrder | SolveStrategy::JointGroup
        )
}

/// Prints how often each strategy was used; returns the number of exact tiers.
fn print_strategy_usage(tier_results: &[TierResult]) -> usize {
    println!(
        "\n=== Strategy usage ({} meet-derived tiers, scale-reference tiers excluded) ===",
        tier_results.len()
    );
    if tier_results.is_empty() {
        println!("  strategy shares unavailable");
        return 0;
    }
    for strategy in [
        SolveStrategy::DependencyOrder,
        SolveStrategy::JointGroup,
        SolveStrategy::LeastSquaresFallback,
        SolveStrategy::Failed,
    ] {
        let count = tier_results
            .iter()
            .filter(|tier| tier.strategy == strategy)
            .count();
        println!(
            "  {strategy:?}: {count} ({:.1}%)",
            pct(count, tier_results.len())
        );
    }
    let exact = tier_results.iter().filter(|tier| is_exact(tier)).count();
    let fallback = tier_results
        .iter()
        .filter(|tier| {
            matches!(
                tier.strategy,
                SolveStrategy::LeastSquaresFallback | SolveStrategy::Failed
            )
        })
        .count();
    println!(
        "  -- exact (DependencyOrder+JointGroup): {exact} ({:.1}%)",
        pct(exact, tier_results.len())
    );
    println!(
        "  -- fallback (LeastSquares+Failed):     {fallback} ({:.1}%)",
        pct(fallback, tier_results.len())
    );
    exact
}

/// Prints the blended share and median over all meet-derived tiers.
fn print_overall(tier_results: &[TierResult], exact: usize) {
    println!("\n=== Overall (all meet-derived tiers, blended) ===");
    let mut all_errs: Vec<f64> = tier_results
        .iter()
        .filter_map(|tier| tier.rel_err.measured_value())
        .collect();
    all_errs.sort_by(f64::total_cmp);
    if !tier_results.is_empty() {
        println!(
            "  share of requested tiers measured via DependencyOrder or JointGroup: {:.1}%",
            pct(exact, tier_results.len())
        );
    }
    let mut statuses = std::collections::BTreeMap::new();
    for tier in tier_results {
        *statuses
            .entry(format!("{:?}", tier.rel_err.coverage.status))
            .or_insert(0_u32) += 1;
    }
    println!(
        "  measured relative errors: {}/{}",
        all_errs.len(),
        tier_results.len()
    );
    for (status, count) in statuses {
        println!("    {status}: {count}");
    }
    println!("  median measured relative error: {}", median(&all_errs));
}

/// Prints the exact/fallback rates split by `ConstraintKind`.
fn print_by_kind(tier_results: &[TierResult]) {
    println!("\n=== Split by ConstraintKind (do not blend) ===");
    for kind in [
        ConstraintKind::ScaleReference,
        ConstraintKind::MeetNamed,
        ConstraintKind::MeetExisting,
    ] {
        let subset: Vec<&TierResult> = tier_results
            .iter()
            .filter(|tier| tier.kind == kind)
            .collect();
        if subset.is_empty() {
            println!("  {kind:?}: 0 tiers (excluded from scoring, or none present)");
            continue;
        }
        let exact = subset.iter().filter(|tier| is_exact(tier)).count();
        let joint = subset
            .iter()
            .filter(|tier| is_exact(tier) && tier.strategy == SolveStrategy::JointGroup)
            .count();
        println!(
            "  {kind:?}: {} tiers, {:.1}% exact ({:.1}% via JointGroup specifically), median measured rel. err {}",
            subset.len(),
            pct(exact, subset.len()),
            pct(joint, subset.len()),
            median(
                &subset
                    .iter()
                    .filter_map(|tier| tier.rel_err.measured_value())
                    .collect::<Vec<_>>()
            )
        );
    }
}

/// Prints the `MeetNamed` tiers split by name resolution, and by use of the named references.
fn print_named_split(tier_results: &[TierResult]) {
    println!("\n=== MeetNamed split by name resolution (the real gate is on -resolved) ===");
    println!(
        "  (resolution measured against the solver's own name_to_tier/girdle_tier logic \
         -- see classify_named_resolution -- not a post-hoc filter)"
    );
    for (label, want_resolved) in [
        ("MeetNamed-resolved", true),
        ("MeetNamed-unresolved", false),
    ] {
        let subset: Vec<&TierResult> = tier_results
            .iter()
            .filter(|tier| {
                tier.kind == ConstraintKind::MeetNamed && tier.named_resolved == Some(want_resolved)
            })
            .collect();
        if subset.is_empty() {
            println!("  {label}: 0 tiers");
            continue;
        }
        let exact = subset.iter().filter(|tier| is_exact(tier)).count();
        let used: Vec<&&TierResult> = subset.iter().filter(|tier| tier.used_named).collect();
        let unused: Vec<&&TierResult> = subset.iter().filter(|tier| !tier.used_named).collect();
        println!(
            "  {label}: {} tiers, {:.1}% exact (DependencyOrder+JointGroup), median measured rel. err {}",
            subset.len(),
            pct(exact, subset.len()),
            median(
                &subset
                    .iter()
                    .filter_map(|tier| tier.rel_err.measured_value())
                    .collect::<Vec<_>>()
            )
        );
        println!(
            "    of which constructively used named refs: {} (median measured rel. err {}); \
             fell back to rank-1: {} (median measured rel. err {})",
            used.len(),
            median(
                &used
                    .iter()
                    .filter_map(|tier| tier.rel_err.measured_value())
                    .collect::<Vec<_>>()
            ),
            unused.len(),
            median(
                &unused
                    .iter()
                    .filter_map(|tier| tier.rel_err.measured_value())
                    .collect::<Vec<_>>()
            )
        );
        for (cause, tag) in [
            ("refs not settled at release", 'u'),
            ("no incident feasible level", 'n'),
        ] {
            let tiers: Vec<_> = unused
                .iter()
                .filter(|tier| tier.fallback_cause == tag)
                .collect();
            let errs: Vec<f64> = tiers
                .iter()
                .filter_map(|tier| tier.rel_err.measured_value())
                .collect();
            println!(
                "      fallback cause `{cause}`: {} tiers (median measured rel. err {})",
                tiers.len(),
                median(&errs)
            );
        }
    }
}

/// Prints the per-tier relative error distribution, for all tiers and for the exact strategies.
fn print_error_distributions(tier_results: &[TierResult]) {
    println!("\n=== Per-tier relative error distribution (meet-derived tiers only) ===");
    let mut errs: Vec<f64> = tier_results
        .iter()
        .filter_map(|tier| tier.rel_err.measured_value())
        .collect();
    errs.sort_by(f64::total_cmp);
    print_percentiles(&errs);

    println!(
        "\n=== Per-tier relative error, exact strategies only (DependencyOrder+JointGroup) ==="
    );
    let mut exact_errs: Vec<f64> = tier_results
        .iter()
        .filter(|tier| is_exact(tier))
        .filter_map(|tier| tier.rel_err.measured_value())
        .collect();
    exact_errs.sort_by(f64::total_cmp);
    print_percentiles(&exact_errs);
}

/// Prints the per-design success rates (the worst meet-derived tier's relative error).
fn print_per_design(design_worst_err: &[Observation<f64>]) {
    println!("\n=== Per-design success (worst meet-derived tier's relative error) ===");
    let expected = design_worst_err
        .iter()
        .filter(|score| score.coverage.expected_samples > 0)
        .count();
    let mut scored: Vec<f64> = design_worst_err
        .iter()
        .filter_map(|score| score.measured_value())
        .collect();
    println!(
        "  designs with every requested tier measured: {}/{expected}",
        scored.len()
    );
    println!(
        "  designs with no requested tiers: {}",
        design_worst_err.len() - expected
    );
    if scored.is_empty() {
        println!("  pass rate unavailable (no fully measured designs)");
    } else {
        for threshold in [0.01, 0.10] {
            let within = scored.iter().filter(|&&err| err <= threshold).count();
            println!(
                "  every meet-derived tier within {:.0}%: {within}/{expected} requested ({:.1}%); {within}/{} measured ({:.1}%)",
                threshold * 100.0,
                pct(within, expected),
                scored.len(),
                pct(within, scored.len()),
            );
        }
    }
    scored.sort_by(f64::total_cmp);
    println!("  worst-tier-per-design distribution:");
    print_percentiles(&scored);
}

fn print_percentiles(sorted: &[f64]) {
    if sorted.is_empty() {
        println!("  (unavailable, no measured data)");
        return;
    }
    let n = sorted.len();
    let at = |per_cent: usize| sorted[nearest_rank_index(n, per_cent)];
    println!(
        "  p10={:.4} p25={:.4} median={:.4} p75={:.4} p90={:.4} p99={:.4} max={:.4}",
        at(10),
        at(25),
        at(50),
        at(75),
        at(90),
        at(99),
        sorted[n - 1]
    );
}

/// Index of the nearest-rank percentile `per_cent` (0..=100) in `n` sorted values: the smallest
/// value with at least that share of the values at or below it, `ceil(p * n) - 1` in integers.
/// `n` must be positive.
fn nearest_rank_index(n: usize, per_cent: usize) -> usize {
    (n * per_cent).div_ceil(100).saturating_sub(1).min(n - 1)
}

/// Formats the median of measured finite values for a report.
pub fn median(vals: &[f64]) -> String {
    let mut v: Vec<_> = vals
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .collect();
    v.sort_by(f64::total_cmp);
    let value = match v.len() {
        0 => return "unavailable".to_string(),
        n if n % 2 == 1 => v[n / 2],
        n => f64::midpoint(v[n / 2 - 1], v[n / 2]),
    };
    format!("{value:.4}")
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
    use pleochroma::observation::{ObservationCoverage, ObservationReason, ObservationStatus};

    /// Percentiles are nearest rank, `ceil(p * n) - 1`; for n = 10 the p10 is the
    /// smallest value and the p90 the ninth, not the maximum.
    #[test]
    fn percentiles_use_the_nearest_rank_not_one_rank_high() {
        assert_eq!(nearest_rank_index(10, 10), 0);
        assert_eq!(nearest_rank_index(10, 50), 4);
        assert_eq!(nearest_rank_index(10, 90), 8);
        assert_eq!(nearest_rank_index(10, 99), 9);
        assert_eq!(nearest_rank_index(1, 10), 0);
        assert_eq!(nearest_rank_index(4, 25), 0);
        assert_eq!(nearest_rank_index(100, 99), 98);
        assert_eq!(nearest_rank_index(3, 0), 0);
    }

    fn score(value: f64) -> Observation<f64> {
        if value.is_finite() {
            Observation::new(
                Some(value),
                ObservationCoverage::new(ObservationStatus::Measured, 1, 1),
            )
        } else {
            Observation::new(
                None,
                ObservationCoverage::new(
                    ObservationStatus::Failed(ObservationReason::NonFinite),
                    0,
                    1,
                ),
            )
        }
    }

    fn tier(rel_err: f64, strategy: SolveStrategy) -> TierResult {
        TierResult {
            strategy,
            rel_err: score(rel_err),
            kind: ConstraintKind::MeetExisting,
            named_resolved: None,
            used_named: false,
            fallback_cause: ' ',
        }
    }

    /// A NaN error among the tier results does not panic the report: the real entry
    /// `print_report` sorts the errors itself (unsorted input here), also with no data at all.
    #[test]
    fn a_nan_error_does_not_panic_the_report() {
        let tiers = [
            tier(0.2, SolveStrategy::DependencyOrder),
            tier(f64::NAN, SolveStrategy::JointGroup),
            tier(0.1, SolveStrategy::LeastSquaresFallback),
        ];
        print_report(
            3,
            0,
            0,
            &tiers,
            &[score(0.2), score(f64::NAN), score(0.1)],
            (1, 1, 0),
        );
        print_report(0, 0, 0, &[], &[], (0, 0, 0));
        assert_eq!(median(&[0.3, f64::NAN, 0.1]), "0.2000");
    }

    #[test]
    fn median_of_no_values_is_unavailable() {
        assert_eq!(median(&[]), "unavailable");
    }

    #[test]
    fn median_of_an_odd_count_is_the_middle_value() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), "2.0000");
    }

    #[test]
    fn median_of_an_even_count_is_the_mean_of_the_middle_two() {
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), "2.5000");
    }
}
