//! Reports C/D extras: the externally-verified repair search's own acceptance/score
//! accounting, and printed-ratio coverage among catalogued designs that have no
//! attached `.asc` file at all.

use rusqlite::Connection;

use crate::{
    coverage::is_fully_solved,
    print_report::{median, pct},
    types::DesignResult,
};

fn is_accepted(design: &DesignResult) -> bool {
    design.verify.is_some_and(|report| {
        report.accepted && report.scores.final_score.measured_value().is_some()
    }) && is_fully_solved(design)
}

/// Reports acceptance, search cost and measured score distributions.
pub fn print_verified_extras(results: &[DesignResult]) {
    const fn report_of(
        d: &DesignResult,
    ) -> &pleochroma::geometry::meet_solver::VerifiedSolveReport {
        match &d.verify {
            Some(r) => r,
            None => panic!("filtered to Some above"),
        }
    }
    let with_report: Vec<&DesignResult> = results.iter().filter(|d| d.verify.is_some()).collect();
    let attempted = results.len();
    let expected = results.iter().filter(|design| design.parse_ok).count();
    let accepted = results.iter().filter(|design| is_accepted(design)).count();
    let total_runs: usize = with_report.iter().map(|d| report_of(d).pipeline_runs).sum();
    let total_overrides: usize = with_report
        .iter()
        .map(|d| report_of(d).overrides_applied)
        .sum();
    let total_anchor_moves: usize = with_report
        .iter()
        .map(|d| report_of(d).anchor_moves_applied)
        .sum();
    println!("\n=== Verified-search accounting ===");
    if expected == 0 {
        println!("  acceptance unavailable");
    } else {
        println!(
            "  accepted with complete measured tier coverage: {accepted}/{attempted} attempted ({:.1}%); {accepted}/{expected} parsed ({:.1}%)",
            pct(accepted, attempted),
            pct(accepted, expected),
        );
    }
    println!(
        "  verified search reports: {}/{expected}",
        with_report.len()
    );
    let forward_matches = with_report
        .iter()
        .filter(|d| {
            report_of(d)
                .scores
                .final_score
                .proportions
                .measured_value()
                .is_some()
        })
        .count();
    let measured_masts = with_report
        .iter()
        .filter(|d| report_of(d).scores.final_score.masts.is_measured())
        .count();
    println!("  complete forward-proportion comparisons: {forward_matches}/{expected}");
    println!("  designs with complete mast evidence: {measured_masts}/{expected}");
    if with_report.is_empty() {
        println!("  pipeline runs unavailable");
    } else {
        println!(
            "  pipeline runs: {total_runs} total, mean {:.1}/design | level overrides committed: \
             {total_overrides} | anchor moves committed: {total_anchor_moves}",
            total_runs as f64 / with_report.len() as f64,
        );
    }
    let stage_median = |stage: fn(
        pleochroma::geometry::meet_solver::VerificationScores,
    ) -> pleochroma::geometry::meet_solver::VerificationScore| {
        let scores: Vec<_> = with_report
            .iter()
            .filter_map(|d| stage(report_of(d).scores).measured_value())
            .collect();
        format!("{} ({}/{expected} measured)", median(&scores), scores.len())
    };
    println!(
        "  combined-score medians: initial {} | after anchor calibration {} | final {}",
        stage_median(|scores| scores.initial),
        stage_median(|scores| scores.calibrated),
        stage_median(|scores| scores.final_score),
    );
    print_acceptance_subsets(results);
}

/// Prints the pass rate and pooled tier error for the accepted and the unaccepted designs.
fn print_acceptance_subsets(results: &[DesignResult]) {
    for (label, want) in [("accepted", true), ("unaccepted", false)] {
        let subset: Vec<_> = results
            .iter()
            .filter(|d| {
                d.parse_ok && d.worst_err.coverage.expected_samples > 0 && is_accepted(d) == want
            })
            .collect();
        if subset.is_empty() {
            println!("  {label} designs: 0 | pass rate unavailable");
            continue;
        }
        let passing = subset
            .iter()
            .filter(|d| d.worst_err.measured_value().is_some_and(|w| w <= 0.10))
            .count();
        let errs: Vec<_> = subset
            .iter()
            .flat_map(|d| {
                d.tier_results
                    .iter()
                    .filter_map(|t| t.rel_err.measured_value())
            })
            .collect();
        println!(
            "  {label} designs: {} | every meet-derived tier within 10%: {passing}/{} ({:.1}%) | pooled measured tier median rel err: {}",
            subset.len(),
            subset.len(),
            pct(passing, subset.len()),
            median(&errs),
        );
    }
}

/// Counts the `diagram_details` rows with no `.asc` attachment (the population that ratio-anchoring
/// serves) that have `cw_ratio`, `pw_ratio`, and both.
///
/// These designs have no recorded masts, so this is their only coverage measure.
pub fn count_ratio_coverage_for_designs_without_asc(conn: &Connection) -> (i64, i64, i64, i64) {
    conn.query_row(
        "SELECT COUNT(*), \
                SUM(CASE WHEN cw_ratio IS NOT NULL THEN 1 ELSE 0 END), \
                SUM(CASE WHEN pw_ratio IS NOT NULL THEN 1 ELSE 0 END), \
                SUM(CASE WHEN cw_ratio IS NOT NULL AND pw_ratio IS NOT NULL THEN 1 ELSE 0 END) \
         FROM diagram_details dd \
         WHERE NOT EXISTS ( \
             SELECT 1 FROM attached_files af WHERE af.detail_id = dd.id AND af.name LIKE '%.asc' \
         )",
        [],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<i64>>(1)?.unwrap_or(0),
                row.get::<_, Option<i64>>(2)?.unwrap_or(0),
                row.get::<_, Option<i64>>(3)?.unwrap_or(0),
            ))
        },
    )
    .expect("count ratio coverage for no-asc designs")
}
