//! Parallel dispatch: runs a solving strategy across every design (split across
//! `thread_count()` scoped worker threads, results re-slotted by original row index) and
//! prints the aggregate report under a given header.

use crate::{
    print_report::print_report,
    types::{AscRow, DesignResult, TierResult, thread_count},
};

/// Solves one design; a panic becomes a parse failure (the default result) and `true`, so it does
/// not cost every other design's result.
fn solve_guarded(solve_fn: fn(&AscRow) -> DesignResult, row: &AscRow) -> (DesignResult, bool) {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| solve_fn(row))).map_or_else(
        |_| (DesignResult::default(), true),
        |result| (result, false),
    )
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
    let threads = thread_count();
    let mut panics = 0_usize;
    let mut first_panic: Option<usize> = None;
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|w| {
                s.spawn(move || {
                    let mut mine: Vec<(usize, DesignResult, bool)> = Vec::new();
                    let mut idx = w;
                    while idx < total {
                        let (result, panicked) = solve_guarded(solve_fn, &rows[idx]);
                        mine.push((idx, result, panicked));
                        idx += threads;
                    }
                    mine
                })
            })
            .collect();
        for h in handles {
            for (idx, result, panicked) in h.join().expect("solver worker thread panicked") {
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
    let parse_err = design_results.len() - parse_ok;
    let no_scale_reference_at_all = design_results.iter().filter(|d| needed_fallback(d)).count();
    let bucket_counts = (
        design_results
            .iter()
            .filter(|d| d.parse_ok && d.has_meet_named)
            .count(),
        design_results
            .iter()
            .filter(|d| d.parse_ok && d.has_meet_existing)
            .count(),
        design_results
            .iter()
            .filter(|d| d.parse_ok && d.has_scale_reference)
            .count(),
    );
    let design_worst_err: Vec<Option<f64>> = design_results
        .iter()
        .filter(|d| d.parse_ok)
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
