//! Oracle probe for the vertex-incidence meet model.
//!
//! For every tier of every corpus design, the other tiers are pinned at their recorded
//! masts, and the probe asks whether this tier's recorded mast is realized as `n . v` for a
//! vertex `v` of the arrangement of the other tiers' planes. Computed in f64, with no
//! convex-hull crate. It also gathers the statistics the incremental solver rebuild needs:
//!
//! - rank of the true vertex among candidate levels ordered by `n . v` descending
//!   (rank 0 is support-function tangency, the current solver's model);
//! - how much intersecting candidate values across a tier's symmetric index instances
//!   prunes the candidate list;
//! - whether the "deepest cut that leaves every other facet alive" identifies the true
//!   level (a candidate local selection rule);
//! - for stated `"Meet <names>"` tiers whose names resolve, whether restricting candidates
//!   to vertices incident to the named tiers pins the true value;
//! - an incremental-reachability ceiling: starting from the design's scale anchors, whether
//!   every tier's true vertex is pinned by already-reachable tiers plus the tier's own
//!   sibling instances;
//! - a global-solve ceiling: with the true incidence structure known, whether the whole
//!   mast vector is uniquely determined by the anchors alone (one linear system).
//!
//! Run from the workspace root (or pass `--db <path>`); the catalogue is opened read-only and a
//! missing file ends the run with a message:
//! ```text
//! cargo run --profile probe -p pleochroma --example meet_oracle_probe
//! ```

use std::collections::HashSet;

mod analyze;
mod candidates;
mod ceilings;
mod linalg;
#[cfg(test)]
mod process_tests;
mod report;
mod types;

use analyze::analyze_one;
use pleochroma_example_support::meet_oracle_db::{find_db_path, load_asc_rows, open_read_only};
use report::{
    comparison_rates, frac_below, pct, print_dist, print_rank_hist, rate, within_ten_percent,
};
use types::{AscRow, DesignResult, DesignStatus, MATCH_REL, TierStats, thread_count};

/// Parses `[--db <path>]`; any other argument is an error.
fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Option<String>, String> {
    let mut db_path = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--db" => db_path = Some(args.next().ok_or("--db needs a path")?),
            other => return Err(format!("unknown argument `{other}` (usage: [--db <path>])")),
        }
    }
    Ok(db_path)
}

/// How many designs ended in each status.
#[derive(Debug, PartialEq, Eq)]
struct DesignCounts {
    /// Designs whose schedule parsed (analysed, too big or degenerate).
    parsed: usize,
    /// Designs whose schedule did not parse.
    parse_failed: usize,
    /// Designs over `MAX_PLANES`.
    skipped_too_big: usize,
    /// Designs with a degenerate arrangement.
    degenerate: usize,
}

/// Counts the designs by status, so no design leaves a denominator without a line in the report.
fn count_designs(results: &[DesignResult]) -> DesignCounts {
    let with_status = |status: DesignStatus| {
        results
            .iter()
            .filter(|design| design.status == status)
            .count()
    };
    let parse_failed = with_status(DesignStatus::ParseFailed);
    DesignCounts {
        parsed: results.len() - parse_failed,
        parse_failed,
        skipped_too_big: with_status(DesignStatus::TooBig),
        degenerate: with_status(DesignStatus::Degenerate),
    }
}

/// Reads the catalogue named on the command line (or found by the default search) and returns
/// one row per design, keeping the first row of each `detail_id`.
///
/// # Errors
///
/// The message of a missing catalogue or a catalogue that cannot be opened.
fn load_unique_rows(explicit_db: Option<&str>) -> Result<Vec<AscRow>, String> {
    let db_path = find_db_path(explicit_db)?;
    println!("Using database: {db_path}");
    let conn = open_read_only(&db_path)?;
    let loaded = load_asc_rows(&conn);
    if loaded.dropped > 0 {
        eprintln!(
            "meet_oracle_probe: WARNING: {} row(s) of attached_files dropped because a column did \
             not convert; the first error: {}",
            loaded.dropped,
            loaded.first_error.as_deref().unwrap_or("?")
        );
    }
    let mut seen: HashSet<i64> = HashSet::new();
    let unique_rows: Vec<AscRow> = loaded
        .rows
        .into_iter()
        .filter(|row| seen.insert(row.detail_id))
        .collect();
    println!("{} unique designs.", unique_rows.len());
    Ok(unique_rows)
}

/// Analyses every design on `thread_count()` workers; the results are in row order.
///
/// Workers take rows interleaved (worker `w` analyzes rows `w`, `w + threads`, ...), as the
/// sibling `meet_solver_validation` does, so a run of heavy designs does not leave one thread
/// busy while the others idle. Results are re-slotted by row index, so their order is the order
/// of `unique_rows`.
fn analyze_all(unique_rows: &[AscRow]) -> Vec<DesignResult> {
    let start = std::time::Instant::now();
    let total = unique_rows.len();
    let threads = thread_count();
    let mut slots: Vec<Option<DesignResult>> = Vec::with_capacity(total);
    slots.resize_with(total, || None);
    let mut panics = 0_usize;
    let mut first_panic: Option<usize> = None;
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|worker| {
                scope.spawn(move || {
                    let mut mine: Vec<(usize, DesignResult, bool)> = Vec::new();
                    let mut index = worker;
                    while index < total {
                        // A panicking design becomes a parse failure (the default result), not
                        // the loss of every other design's result.
                        let analyzed =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                analyze_one(&unique_rows[index])
                            }));
                        match analyzed {
                            Ok(result) => mine.push((index, result, false)),
                            Err(_) => mine.push((index, DesignResult::default(), true)),
                        }
                        index += threads;
                    }
                    mine
                })
            })
            .collect();
        for handle in handles {
            for (index, result, panicked) in handle.join().expect("worker thread panicked") {
                if panicked {
                    panics += 1;
                    first_panic = Some(first_panic.map_or(index, |first: usize| first.min(index)));
                }
                slots[index] = Some(result);
            }
        }
    });
    if let Some(index) = first_panic {
        println!(
            "{panics} designs panicked (counted as parse failures), first detail_id {}",
            unique_rows[index].detail_id
        );
    }
    let results: Vec<DesignResult> = slots
        .into_iter()
        .map(|slot| slot.expect("every design slot filled"))
        .collect();
    println!("Analyzed in {:.2?}.", start.elapsed());
    results
}

fn main() {
    std::process::exit(run_main(std::env::args().skip(1)));
}

/// [`run`] with its error written to standard error; returns the exit status.
fn run_main(args: impl IntoIterator<Item = String>) -> i32 {
    match run(args) {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("meet_oracle_probe: {message}");
            2
        }
    }
}

/// Runs the probe on the command line `args` (without the program name).
///
/// # Errors
///
/// The message of an unknown argument, a missing catalogue or a catalogue that cannot be opened.
fn run(args: impl IntoIterator<Item = String>) -> Result<(), String> {
    let explicit_db = parse_args(args)?;
    let unique_rows = load_unique_rows(explicit_db.as_deref())?;
    let results = analyze_all(&unique_rows);

    let counts = count_designs(&results);
    println!(
        "parsed={} parse_failed={} skipped_too_big={} degenerate={} \
         (parse-failed, too-big and degenerate designs are left out of every statistic below)",
        counts.parsed, counts.parse_failed, counts.skipped_too_big, counts.degenerate
    );

    let all_tiers: Vec<&TierStats> = results
        .iter()
        .flat_map(|design| design.tiers.iter())
        .filter(|tier| tier.scored)
        .collect();
    println!("scored meet-derived tiers: {}", all_tiers.len());

    print_errors_and_tangency(&all_tiers);
    let matched = print_ranks(&all_tiers);
    print_deepest_safe(&matched, &results);
    print_named_references(&all_tiers);
    print_reachability(&results, &all_tiers);
    print_selection_rules(&results, &all_tiers);
    print_global_solve(&results, &all_tiers);
    print_degeneracy_signal(&results);
    Ok(())
}

/// Relative mast error per tier, and the tangency overshoot.
fn print_errors_and_tangency(all_tiers: &[&TierStats]) {
    let err_first: Vec<f64> = all_tiers.iter().map(|tier| tier.err0).collect();
    let err_worst_all: Vec<f64> = all_tiers.iter().map(|tier| tier.err_worst).collect();
    print_dist("E3b err (instance 0)", &err_first);
    print_dist("E3b err (worst instance)", &err_worst_all);
    for (label, errors) in [
        ("instance 0", &err_first),
        ("worst instance", &err_worst_all),
    ] {
        let rates = comparison_rates(errors.iter().copied().map(Some), |value| value < MATCH_REL);
        println!("E3b error < 0.5% ({label}): {rates}");
    }

    let tangency: Vec<f64> = all_tiers
        .iter()
        .filter_map(|tier| tier.tangency_ratio)
        .collect();
    println!(
        "tangency coverage: {}",
        rate(tangency.len(), all_tiers.len())
    );
    print_dist(
        "tangency ratio (max feasible projection / recorded mast)",
        &tangency,
    );
}

/// The rank histograms; returns the tiers with a matching level (rank defined).
fn print_ranks<'a>(all_tiers: &[&'a TierStats]) -> Vec<&'a TierStats> {
    let matched: Vec<&TierStats> = all_tiers
        .iter()
        .copied()
        .filter(|tier| tier.rank.is_some())
        .collect();
    println!(
        "\ntiers with a matching level (rank defined): {}",
        matched.len()
    );
    let ranks: Vec<usize> = matched.iter().filter_map(|tier| tier.rank).collect();
    print_rank_hist("rank (inst 0)", &ranks);
    let sym_matched: Vec<usize> = all_tiers.iter().filter_map(|tier| tier.rank_sym).collect();
    print_rank_hist("rank_sym (symmetry-intersected)", &sym_matched);
    matched
}

/// The deepest-safe rule against the true rank, over the tiers with a matching level.
fn print_deepest_safe(matched: &[&TierStats], results: &[DesignResult]) {
    let with_safe: Vec<(usize, usize)> = matched
        .iter()
        .filter_map(|tier| Some((tier.rank?, tier.deepest_safe_rank?)))
        .collect();
    let safe_hits = with_safe.iter().filter(|(rank, safe)| rank == safe).count();
    let safe_off1 = with_safe
        .iter()
        .filter(|(rank, safe)| rank.abs_diff(*safe) <= 1)
        .count();
    let mut failures = results
        .iter()
        .filter_map(|design| design.corner_error.as_ref());
    if let Some(first) = failures.next() {
        let refused = 1 + failures.count();
        println!("checked corner reconstruction refused {refused} designs. First error: {first}");
    }
    println!(
        "\ndeepest-safe coverage {}; conditional exact {}; conditional within 1 level {}",
        rate(with_safe.len(), matched.len()),
        rate(safe_hits, with_safe.len()),
        rate(safe_off1, with_safe.len()),
    );
}

/// The named-reference restriction.
fn print_named_references(all_tiers: &[&TierStats]) {
    let e4_all: Vec<f64> = all_tiers.iter().filter_map(|tier| tier.e4_err).collect();
    let e4_full: Vec<f64> = all_tiers
        .iter()
        .filter(|tier| {
            tier.named_resolved
                .is_some_and(|(resolved, total)| resolved == total && total > 0)
        })
        .filter_map(|tier| tier.e4_err)
        .collect();
    print_dist("E4 err (>=1 resolved named ref)", &e4_all);
    println!(
        "E4 frac < 0.5%: {:.1}% (n={})",
        frac_below(&e4_all, MATCH_REL) * 100.0,
        e4_all.len()
    );
    print_dist("E4 err (all names resolved)", &e4_full);
    println!(
        "E4-fully-resolved frac < 0.5%: {:.1}% (n={})",
        frac_below(&e4_full, MATCH_REL) * 100.0,
        e4_full.len()
    );
    let named_tiers = all_tiers
        .iter()
        .filter(|tier| tier.named_resolved.is_some())
        .count();
    let named_some = all_tiers
        .iter()
        .filter(|tier| {
            tier.named_resolved
                .is_some_and(|(resolved, _)| resolved > 0)
        })
        .count();
    println!("MeetNamed tiers: {named_tiers}, with >=1 exact-resolved ref: {named_some}");
}

/// The incremental-reachability ceiling.
fn print_reachability(results: &[DesignResult], all_tiers: &[&TierStats]) {
    let reachable = all_tiers.iter().filter(|tier| tier.reachable).count();
    println!(
        "\nincremental reachability ceiling: {}/{} tiers ({:.1}%)",
        reachable,
        all_tiers.len(),
        pct(reachable, all_tiers.len())
    );
    let designs_scored = results.iter().filter(|design| design.any_scored).count();
    let designs_all = results.iter().filter(|design| design.all_reachable).count();
    println!(
        "designs with every scored tier reachable: {}/{} ({:.1}%)",
        designs_all,
        designs_scored,
        pct(designs_all, designs_scored)
    );
}

/// The scored tiers of every design that has any.
fn scored_per_design(results: &[DesignResult]) -> impl Iterator<Item = Vec<&TierStats>> + '_ {
    results
        .iter()
        .map(|design| {
            design
                .tiers
                .iter()
                .filter(|tier| tier.scored)
                .collect::<Vec<&TierStats>>()
        })
        .filter(|scored| !scored.is_empty())
}

/// A named selection rule: the label and its hit test.
type SelectionRule = (&'static str, fn(&TierStats) -> bool);

/// The selection-rule experiment (all other tiers at truth).
fn print_selection_rules(results: &[DesignResult], all_tiers: &[&TierStats]) {
    let n_scored = all_tiers.len();
    println!("\nselection rules (others at truth), hit = pred within 0.5% of true:");
    let rules: [SelectionRule; 4] = [
        ("rank1          ", |tier| tier.rank1.plain),
        ("named->rank1   ", |tier| tier.rank1.named),
        ("degree         ", |tier| tier.degree.plain),
        ("named->degree  ", |tier| tier.degree.named),
    ];
    for (name, rule) in rules {
        let hits = all_tiers.iter().filter(|tier| rule(tier)).count();
        println!("  {name}: {hits}/{n_scored} ({:.1}%)", pct(hits, n_scored));
    }
    let named_err: Vec<f64> = all_tiers
        .iter()
        .filter_map(|tier| tier.named_rank1_err)
        .collect();
    print_dist("  named->rank1 pred rel err", &named_err);
    let rates = comparison_rates(
        all_tiers.iter().map(|tier| tier.named_rank1_err),
        within_ten_percent,
    );
    println!("  named->rank1 err <=10%: {rates}");
    // Per design: every scored tier within 10% / hit, under named->rank1.
    let mut designs_hit = 0usize;
    let mut designs_within_10 = 0usize;
    let mut designs_measured = 0usize;
    let mut designs_total = 0usize;
    for scored in scored_per_design(results) {
        designs_total += 1;
        if scored.iter().all(|tier| tier.rank1.named) {
            designs_hit += 1;
        }
        if scored
            .iter()
            .all(|tier| tier.named_rank1_err.is_some_and(f64::is_finite))
        {
            designs_measured += 1;
            if scored
                .iter()
                .all(|tier| tier.named_rank1_err.is_some_and(within_ten_percent))
            {
                designs_within_10 += 1;
            }
        }
    }
    println!(
        "  designs all-hit under named->rank1: {}; coverage {}; conditional all within 10%: {}",
        rate(designs_hit, designs_total),
        rate(designs_measured, designs_total),
        rate(designs_within_10, designs_measured),
    );
}

/// The global-solve ceiling.
fn print_global_solve(results: &[DesignResult], all_tiers: &[&TierStats]) {
    let global_err: Vec<f64> = all_tiers
        .iter()
        .filter_map(|tier| tier.global_err)
        .collect();
    print_dist("\nglobal true-incidence solve err", &global_err);
    println!(
        "global-solve frac < 0.5%: {:.1}%  < 5%: {:.1}%  (n={}, of {} scored)",
        frac_below(&global_err, MATCH_REL) * 100.0,
        frac_below(&global_err, 0.05) * 100.0,
        global_err.len(),
        all_tiers.len()
    );
    // Per design: every scored tier under 10% via the global solve.
    let mut designs_global_ok = 0usize;
    let mut designs_global_total = 0usize;
    for scored in scored_per_design(results) {
        designs_global_total += 1;
        if scored
            .iter()
            .all(|tier| tier.global_err.is_some_and(|err| err <= 0.10))
        {
            designs_global_ok += 1;
        }
    }
    println!(
        "designs with every scored tier within 10% via global solve: {}/{} ({:.1}%)",
        designs_global_ok,
        designs_global_total,
        pct(designs_global_ok, designs_global_total)
    );
}

/// The degeneracy signal: whether the true masts are more degenerate than the solved ones where
/// the solver is meaningfully wrong.
fn print_degeneracy_signal(results: &[DesignResult]) {
    let mut ratios: Vec<f64> = Vec::new();
    let mut separated = 0usize;
    let mut compared = 0usize;
    for design in results {
        let (Some(truth), Some(solved), Some(err)) = (
            design.degeneracy_truth,
            design.degeneracy_solved,
            design.solver_median_err,
        ) else {
            continue;
        };
        if !truth.is_finite() || !solved.is_finite() {
            continue;
        }
        // Only designs where the solver is meaningfully wrong are informative.
        if err > 0.05 {
            compared += 1;
            if truth > solved {
                separated += 1;
            }
            ratios.push(if truth > 0.0 {
                solved / truth
            } else {
                f64::NAN
            });
        }
    }
    print_dist(
        "\nD(solved)/D(truth) on designs where solver median err > 5%",
        &ratios,
    );
    println!(
        "degeneracy separates (D(truth) > D(solved)) on {}/{} such designs ({:.1}%)",
        separated,
        compared,
        pct(separated, compared)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn design(status: DesignStatus) -> DesignResult {
        DesignResult {
            status,
            ..DesignResult::default()
        }
    }

    /// The probe rejects every argument but `--db <path>`.
    #[test]
    fn unknown_arguments_are_rejected() {
        let args = |list: &[&str]| {
            list.iter()
                .map(|arg| (*arg).to_string())
                .collect::<Vec<_>>()
                .into_iter()
        };
        assert_eq!(parse_args(args(&[])), Ok(None));
        assert_eq!(
            parse_args(args(&["--db", "x.sqlite"])),
            Ok(Some("x.sqlite".to_string()))
        );
        assert!(parse_args(args(&["verified"])).is_err());
        assert!(parse_args(args(&["--db"])).is_err());
    }

    /// Parse-failed, too-big and degenerate designs are counted apart, and `parsed`
    /// holds every design whose schedule parsed, so no design drops out of a denominator
    /// without a line in the report.
    #[test]
    fn every_status_is_counted_apart() {
        let results = [
            design(DesignStatus::ParseFailed),
            design(DesignStatus::ParseFailed),
            design(DesignStatus::TooBig),
            design(DesignStatus::Degenerate),
            design(DesignStatus::Degenerate),
            design(DesignStatus::Degenerate),
            design(DesignStatus::Analyzed),
        ];
        assert_eq!(
            count_designs(&results),
            DesignCounts {
                parsed: 5,
                parse_failed: 2,
                skipped_too_big: 1,
                degenerate: 3,
            }
        );
    }

    /// No designs count as zero everywhere, and designs that all failed to parse leave
    /// `parsed` at zero without an underflow.
    #[test]
    fn no_designs_count_as_zero_everywhere() {
        assert_eq!(
            count_designs(&[]),
            DesignCounts {
                parsed: 0,
                parse_failed: 0,
                skipped_too_big: 0,
                degenerate: 0,
            }
        );
        let failed: Vec<DesignResult> = (0..7).map(|_| design(DesignStatus::ParseFailed)).collect();
        let counts = count_designs(&failed);
        assert_eq!(counts.parsed, 0);
        assert_eq!(counts.parse_failed, 7);
    }

    /// A scratch catalogue file that is removed when it goes out of scope.
    struct ScratchFile(std::path::PathBuf);

    impl Drop for ScratchFile {
        fn drop(&mut self) {
            std::fs::remove_file(&self.0).unwrap_or_default();
        }
    }

    fn scratch_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("pleochroma_lk2_14p_{}_{name}", std::process::id()))
    }

    /// A catalogue with the one table the probe reads and one small 8-fold design.
    fn scratch_catalogue(name: &str) -> ScratchFile {
        let file = ScratchFile(scratch_path(name));
        std::fs::remove_file(&file.0).unwrap_or_default();
        let conn = rusqlite::Connection::open(&file.0).expect("create the scratch catalogue");
        conn.execute_batch(
            "CREATE TABLE attached_files (id INTEGER, detail_id INTEGER, name TEXT, content BLOB);",
        )
        .expect("create the table");
        let schedule = "g 96 0.0\ny 8 y\nI 1.54\n\
                        a -42.0 0.9 12 36 60 84 n P1\n\
                        a 90.0 1.0 12 36 60 84 n G1\n\
                        a 35.0 0.7 12 36 60 84 n C1\n\
                        a 0.0 0.5 96 n T1\n";
        conn.execute(
            "INSERT INTO attached_files VALUES (1, 7, 'small.asc', ?1)",
            [schedule.as_bytes()],
        )
        .expect("insert the design");
        file
    }

    /// The probe refuses every argument but `--db <path>` before it opens a catalogue,
    /// runs on a catalogue and names a missing one.
    #[test]
    fn the_probe_runs_on_a_scratch_catalogue_and_refuses_unknown_arguments() {
        let message = run(vec!["verified".to_string()]).expect_err("an unknown argument");
        assert!(message.contains("unknown argument"), "{message}");
        let missing = scratch_path("absent.sqlite");
        let text = missing.to_str().expect("a UTF-8 temp path").to_string();
        let message = run(vec!["--db".to_string(), text.clone()]).expect_err("a missing catalogue");
        assert!(message.contains(&text), "{message}");
        assert!(!missing.exists(), "no catalogue file may be created");

        let catalogue = scratch_catalogue("catalogue.sqlite");
        let path = catalogue.0.to_str().expect("a UTF-8 temp path").to_string();
        assert_eq!(run(vec!["--db".to_string(), path]), Ok(()));
    }
}
