//! The census reads the search counters through the core's own subtraction.

use pleochroma_cut_core::meet_preservation::SearchDiagnostics;

/// `measure.rs` takes what a run spent from `SearchDiagnostics::since` and holds
/// no copy of it (the copy dropped `phase_calls` and `turn_reach_fallbacks`); the core's
/// subtraction is per counter and floored at zero.
#[test]
fn the_census_spends_through_search_diagnostics_since() {
    let source = include_str!("measure.rs");
    let local = ["fn ", "since("].concat();
    assert!(!source.contains(&local), "measure.rs holds a copy of since");
    assert!(
        source.contains(".diagnostics().since(&before)"),
        "the shift row subtracts the snapshot with the core's function"
    );

    let before = SearchDiagnostics {
        phase_ns: [1, 2, 3, 4, 5, 6, 7],
        phase_calls: [1, 1, 1, 1, 1, 1, 1],
        iterations: 5,
        rejected: 2,
        turn_reach_fallbacks: 1,
    };
    let now = SearchDiagnostics {
        phase_ns: [1, 12, 33, 4, 50, 60, 0],
        phase_calls: [1, 4, 9, 1, 3, 2, 1],
        iterations: 9,
        rejected: 1,
        turn_reach_fallbacks: 4,
    };
    let spent = now.since(&before);
    assert_eq!(spent.phase_ns, [0, 10, 30, 0, 45, 54, 0]);
    assert_eq!(spent.phase_calls, [0, 3, 8, 0, 2, 1, 0]);
    assert_eq!(spent.iterations, 4);
    assert_eq!(spent.rejected, 0, "floored at zero");
    assert_eq!(spent.turn_reach_fallbacks, 3);
}
