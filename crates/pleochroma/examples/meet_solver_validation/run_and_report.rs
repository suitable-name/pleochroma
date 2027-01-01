//! Parallel dispatch: runs a solving strategy across every design (split across
//! `thread_count()` scoped worker threads, results re-slotted by original row index) and
//! prints the aggregate report under a given header.

use crate::{
    coverage::design_coverage_report,
    print_report::print_report,
    types::{AscRow, DesignResult, TierResult, thread_count},
};

/// Preserves a design's panic as a distinct failed outcome, while the other designs run.
fn solve_guarded(solve_fn: fn(&AscRow) -> DesignResult, row: &AscRow) -> DesignResult {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| solve_fn(row))).unwrap_or_else(|_| {
        DesignResult {
            panicked: true,
            ..DesignResult::default()
        }
    })
}

/// Runs `solve_fn` across every design in `rows` on [`thread_count`] scoped worker threads and
/// prints the aggregate report under the given header.
///
/// Results are re-slotted by original row index, so the reported statistics never depend on thread
/// scheduling.
///
/// Workers take rows interleaved (worker `w` solves rows `w`, `w + threads`, ...) rather
/// than in contiguous chunks. Per-design cost varies by orders of magnitude (the verified
/// repair search runs up to ~120 pipeline runs), so a contiguous chunk of heavy designs
/// would leave one thread busy while the others idle.
pub fn run_and_report(
    header: &str,
    rows: &[AscRow],
    solve_fn: fn(&AscRow) -> DesignResult,
    needed_fallback: fn(&DesignResult) -> bool,
) -> Vec<DesignResult> {
    println!("\n\n########## {header} ##########");
    let start = std::time::Instant::now();
    let total = rows.len();
    let mut slots: Vec<Option<DesignResult>> = Vec::with_capacity(total);
    slots.resize_with(total, || None);
    let threads = thread_count().min(total.max(1));
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|w| {
                s.spawn(move || {
                    let mut mine = Vec::new();
                    let mut idx = w;
                    while idx < total {
                        let result = solve_guarded(solve_fn, &rows[idx]);
                        mine.push((idx, result));
                        idx += threads;
                    }
                    mine
                })
            })
            .collect();
        for h in handles {
            for (idx, result) in h.join().expect("solver worker thread panicked") {
                slots[idx] = Some(result);
            }
        }
    });
    let design_results: Vec<DesignResult> = slots
        .into_iter()
        .map(|slot| slot.expect("every design slot filled"))
        .collect();
    println!(
        "Solved {} designs across {threads} threads in {:.2?}.",
        design_results.len(),
        start.elapsed()
    );

    let parse_ok = design_results.iter().filter(|d| d.parse_ok).count();
    let parse_err = design_results
        .iter()
        .filter(|d| !d.parse_ok && !d.panicked)
        .count();
    print!("{}", design_coverage_report(&design_results));
    let no_scale_reference_at_all = design_results.iter().filter(|d| needed_fallback(d)).count();
    let bucket_counts = (
        design_results
            .iter()
            .filter(|d| d.parse_ok && d.kinds.meet_named)
            .count(),
        design_results
            .iter()
            .filter(|d| d.parse_ok && d.kinds.meet_existing)
            .count(),
        design_results
            .iter()
            .filter(|d| d.parse_ok && d.kinds.scale_reference)
            .count(),
    );
    let design_worst_err: Vec<_> = design_results
        .iter()
        .filter(|d| {
            use pleochroma::observation::{ObservationReason, ObservationStatus};
            d.parse_ok
                && d.worst_err.coverage.status
                    != ObservationStatus::Unavailable(ObservationReason::NoGeometry)
        })
        .map(|d| d.worst_err)
        .collect();
    let tier_results: Vec<TierResult> = design_results
        .iter()
        .flat_map(|d| d.tier_results.iter().cloned())
        .collect();

    print_report(
        parse_ok,
        parse_err,
        no_scale_reference_at_all,
        &tier_results,
        &design_worst_err,
        bucket_counts,
    );
    design_results
}
