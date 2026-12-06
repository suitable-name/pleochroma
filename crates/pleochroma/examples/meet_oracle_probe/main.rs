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

// Measurement tooling: readability wins over the production lint bar here.
// The allowed lints are style and performance shape, not correctness.
#![allow(
    clippy::doc_markdown,
    clippy::suboptimal_flops,
    clippy::many_single_char_names,
    clippy::needless_range_loop,
    clippy::option_if_let_else,
    clippy::too_many_lines,
    clippy::type_complexity,
    clippy::too_long_first_doc_paragraph,
    clippy::useless_let_if_seq
)]

use std::collections::HashSet;

mod analyze;
mod candidates;
mod db;
mod linalg;
mod report;
mod types;

use analyze::analyze_one;
use db::{find_db_path, load_asc_rows, open_read_only};
use report::{frac_below, pct, print_dist, print_rank_hist};
use types::{AscRow, DesignResult, MATCH_REL, TierStats, thread_count};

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

fn main() {
    let explicit_db = parse_args(std::env::args().skip(1)).unwrap_or_else(|message| {
        eprintln!("meet_oracle_probe: {message}");
        std::process::exit(2);
    });
    let db_path = find_db_path(explicit_db.as_deref()).unwrap_or_else(|message| {
        eprintln!("meet_oracle_probe: {message}");
        std::process::exit(2);
    });
    println!("Using database: {db_path}");
    let conn = open_read_only(&db_path).unwrap_or_else(|message| {
        eprintln!("meet_oracle_probe: {message}");
        std::process::exit(2);
    });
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
        .filter(|r| seen.insert(r.detail_id))
        .collect();
    println!("{} unique designs.", unique_rows.len());

    let start = std::time::Instant::now();
    // Workers take rows interleaved (worker `w` analyzes rows `w`, `w + threads`, ...), as the
    // sibling `meet_solver_validation` does, so a run of heavy designs does not leave one thread
    // busy while the others idle. Results are re-slotted by row index, so their order is the
    // order of `unique_rows`.
    let total = unique_rows.len();
    let threads = thread_count();
    let rows = &unique_rows;
    let mut slots: Vec<Option<DesignResult>> = Vec::with_capacity(total);
    slots.resize_with(total, || None);
    let mut panics = 0_usize;
    let mut first_panic: Option<usize> = None;
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|w| {
                s.spawn(move || {
                    let mut mine: Vec<(usize, DesignResult, bool)> = Vec::new();
                    let mut idx = w;
                    while idx < total {
                        // A panicking design becomes a parse failure (the default result), not
                        // the loss of every other design's result.
                        let analyzed =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                analyze_one(&rows[idx])
                            }));
                        match analyzed {
                            Ok(result) => mine.push((idx, result, false)),
                            Err(_) => mine.push((idx, DesignResult::default(), true)),
                        }
                        idx += threads;
                    }
                    mine
                })
            })
            .collect();
        for h in handles {
            for (idx, result, panicked) in h.join().expect("worker thread panicked") {
                if panicked {
                    panics += 1;
                    first_panic = Some(first_panic.map_or(idx, |first: usize| first.min(idx)));
                }
                slots[idx] = Some(result);
            }
        }
    });
    if let Some(idx) = first_panic {
        println!(
            "{panics} designs panicked (counted as parse failures), first detail_id {}",
            rows[idx].detail_id
        );
    }
    let results: Vec<DesignResult> = slots
        .into_iter()
        .map(|slot| slot.expect("every design slot filled"))
        .collect();
    println!("Analyzed in {:.2?}.", start.elapsed());

    let parsed = results.iter().filter(|d| d.parsed).count();
    let skipped = results.iter().filter(|d| d.skipped_too_big).count();
    let degenerate = results.iter().filter(|d| d.degenerate).count();
    println!(
        "parsed={parsed} parse_failed={} skipped_too_big={skipped} degenerate={degenerate} \
         (parse-failed, too-big and degenerate designs are left out of every statistic below)",
        results.len() - parsed
    );

    let all_tiers: Vec<&TierStats> = results
        .iter()
        .flat_map(|d| d.tiers.iter())
        .filter(|t| t.scored)
        .collect();
    println!("scored meet-derived tiers: {}", all_tiers.len());

    // Relative mast error per tier.
    let err_first: Vec<f64> = all_tiers.iter().map(|t| t.err0).collect();
    let err_worst_all: Vec<f64> = all_tiers.iter().map(|t| t.err_worst).collect();
    print_dist("E3b err (instance 0)", &err_first);
    print_dist("E3b err (worst instance)", &err_worst_all);
    println!(
        "E3b frac < 0.5% (inst 0): {:.1}%   (worst inst): {:.1}%",
        frac_below(&err_first, MATCH_REL) * 100.0,
        frac_below(&err_worst_all, MATCH_REL) * 100.0
    );

    // Tangency
    let tang: Vec<f64> = all_tiers
        .iter()
        .filter(|t| t.tangency_ratio.is_finite())
        .map(|t| t.tangency_ratio)
        .collect();
    print_dist("tangency ratio (max cand / true)", &tang);

    // Ranks
    let matched: Vec<&TierStats> = all_tiers
        .iter()
        .copied()
        .filter(|t| t.rank.is_some())
        .collect();
    println!(
        "\ntiers with a matching level (rank defined): {}",
        matched.len()
    );
    print_rank_hist(
        "rank (inst 0)",
        &matched.iter().map(|t| t.rank.unwrap()).collect::<Vec<_>>(),
    );
    let sym_matched: Vec<usize> = all_tiers.iter().filter_map(|t| t.rank_sym).collect();
    print_rank_hist("rank_sym (symmetry-intersected)", &sym_matched);

    // Deepest-safe rule
    let with_safe: Vec<&TierStats> = matched
        .iter()
        .copied()
        .filter(|t| t.deepest_safe_rank.is_some())
        .collect();
    let safe_hits = with_safe
        .iter()
        .filter(|t| t.deepest_safe_rank == t.rank)
        .count();
    let safe_off1 = with_safe
        .iter()
        .filter(|t| {
            let (r, s) = (t.rank.unwrap(), t.deepest_safe_rank.unwrap());
            r.abs_diff(s) <= 1
        })
        .count();
    println!(
        "\ndeepest-safe rule: true==deepest_safe {}/{} ({:.1}%), within 1 level {:.1}%",
        safe_hits,
        with_safe.len(),
        pct(safe_hits, with_safe.len()),
        pct(safe_off1, with_safe.len())
    );

    // Named-reference restriction.
    let e4_all: Vec<f64> = all_tiers.iter().filter_map(|t| t.e4_err).collect();
    let e4_full: Vec<f64> = all_tiers
        .iter()
        .filter(|t| {
            t.named_resolved
                .is_some_and(|(res, tot)| res == tot && tot > 0)
        })
        .filter_map(|t| t.e4_err)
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
        .filter(|t| t.named_resolved.is_some())
        .count();
    let named_some = all_tiers
        .iter()
        .filter(|t| t.named_resolved.is_some_and(|(r, _)| r > 0))
        .count();
    println!("MeetNamed tiers: {named_tiers}, with >=1 exact-resolved ref: {named_some}");

    // Reachability
    let reachable = all_tiers.iter().filter(|t| t.reachable).count();
    println!(
        "\nincremental reachability ceiling: {}/{} tiers ({:.1}%)",
        reachable,
        all_tiers.len(),
        pct(reachable, all_tiers.len())
    );
    let designs_scored = results.iter().filter(|d| d.any_scored).count();
    let designs_all = results.iter().filter(|d| d.all_reachable).count();
    println!(
        "designs with every scored tier reachable: {}/{} ({:.1}%)",
        designs_all,
        designs_scored,
        pct(designs_all, designs_scored)
    );

    // Selection-rule experiment
    let n_scored = all_tiers.len();
    let hits = |f: &dyn Fn(&TierStats) -> bool| all_tiers.iter().filter(|t| f(t)).count();
    println!("\nselection rules (others at truth), hit = pred within 0.5% of true:");
    for (name, f) in [
        (
            "rank1          ",
            &(|t: &TierStats| t.hit_rank1) as &dyn Fn(&TierStats) -> bool,
        ),
        ("named->rank1   ", &|t: &TierStats| t.hit_named_rank1),
        ("degree         ", &|t: &TierStats| t.hit_degree),
        ("named->degree  ", &|t: &TierStats| t.hit_named_degree),
    ] {
        let h = hits(f);
        println!("  {name}: {h}/{n_scored} ({:.1}%)", pct(h, n_scored));
    }
    let nr_err: Vec<f64> = all_tiers.iter().filter_map(|t| t.named_rank1_err).collect();
    print_dist("  named->rank1 pred rel err", &nr_err);
    println!(
        "  named->rank1 err <=10%: {:.1}%",
        frac_below(&nr_err, 0.10) * 100.0
    );
    // Per-design: every scored tier within 10% / hit, under named->rank1.
    let mut d_hit = 0usize;
    let mut d_10 = 0usize;
    let mut d_tot = 0usize;
    for d in &results {
        let scored: Vec<&TierStats> = d.tiers.iter().filter(|t| t.scored).collect();
        if scored.is_empty() {
            continue;
        }
        d_tot += 1;
        if scored.iter().all(|t| t.hit_named_rank1) {
            d_hit += 1;
        }
        if scored
            .iter()
            .all(|t| t.named_rank1_err.is_some_and(|e| e <= 0.10))
        {
            d_10 += 1;
        }
    }
    println!(
        "  designs all-hit under named->rank1: {d_hit}/{d_tot} ({:.1}%); all within 10%: {d_10} ({:.1}%)",
        pct(d_hit, d_tot),
        pct(d_10, d_tot)
    );

    // Global-solve ceiling
    let gerr: Vec<f64> = all_tiers.iter().filter_map(|t| t.global_err).collect();
    print_dist("\nglobal true-incidence solve err", &gerr);
    println!(
        "global-solve frac < 0.5%: {:.1}%  < 5%: {:.1}%  (n={}, of {} scored)",
        frac_below(&gerr, MATCH_REL) * 100.0,
        frac_below(&gerr, 0.05) * 100.0,
        gerr.len(),
        all_tiers.len()
    );
    // Per-design: every scored tier under 10% via the global solve.
    let mut designs_global_ok = 0usize;
    let mut designs_global_tot = 0usize;
    for d in &results {
        let scored: Vec<&TierStats> = d.tiers.iter().filter(|t| t.scored).collect();
        if scored.is_empty() {
            continue;
        }
        designs_global_tot += 1;
        if scored
            .iter()
            .all(|t| t.global_err.is_some_and(|e| e <= 0.10))
        {
            designs_global_ok += 1;
        }
    }
    println!(
        "designs with every scored tier within 10% via global solve: {}/{} ({:.1}%)",
        designs_global_ok,
        designs_global_tot,
        pct(designs_global_ok, designs_global_tot)
    );

    // Degeneracy signal
    let mut ratios: Vec<f64> = Vec::new();
    let mut sep_ok = 0usize;
    let mut sep_tot = 0usize;
    for d in &results {
        let (Some(dt), Some(ds), Some(err)) =
            (d.degeneracy_truth, d.degeneracy_solved, d.solver_median_err)
        else {
            continue;
        };
        if !dt.is_finite() || !ds.is_finite() {
            continue;
        }
        // Only designs where the solver is meaningfully wrong are informative.
        if err > 0.05 {
            sep_tot += 1;
            if dt > ds {
                sep_ok += 1;
            }
            ratios.push(if dt > 0.0 { ds / dt } else { f64::NAN });
        }
    }
    print_dist(
        "\nD(solved)/D(truth) on designs where solver median err > 5%",
        &ratios,
    );
    println!(
        "degeneracy separates (D(truth) > D(solved)) on {}/{} such designs ({:.1}%)",
        sep_ok,
        sep_tot,
        pct(sep_ok, sep_tot)
    );
}
