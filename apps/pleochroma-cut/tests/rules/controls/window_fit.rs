//! The windows are fitted to their monitor by one rule.

use pleochroma_cut_test_support::app_source::{production_sources, source};

#[test]
fn both_windows_use_one_fit() {
    let files = production_sources();
    let count = |word: &str| -> usize {
        files
            .iter()
            .map(|file| file.code().matches(word).count())
            .sum()
    };
    assert_eq!(count("fn fitted_size("), 1);
    assert_eq!(count("MAX_WIDTH_FRACTION: f32"), 1);
    let sizing = source("src/gui/window_sizing.rs").code();
    for name in ["PREFERRED_WIDTH", "PREFERRED_HEIGHT"] {
        assert!(!sizing.contains(name), "{name}");
    }
    let planner = source("src/gui/rough_plan/host/fit.rs").code();
    assert_eq!(
        planner.matches("window_sizing::fit_to_monitor(").count(),
        1
    );
}
