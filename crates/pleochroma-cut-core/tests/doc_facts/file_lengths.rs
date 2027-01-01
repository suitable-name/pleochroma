//! Length of two files of `pleochroma-cut-core`.

/// `design/hinge.rs` keeps its tests in `hinge/tests.rs`
/// and the file stays within the 800-line limit.
#[test]
fn the_hinge_module_stays_within_the_file_length_limit() {
    let lines = include_str!("../../src/design/hinge.rs").lines().count();
    assert!(
        lines <= 800,
        "design/hinge.rs has {lines} lines, the limit is 800"
    );
    assert!(
        include_str!("../../src/design/hinge.rs").contains("mod tests;"),
        "the hinge tests moved out of the module file"
    );
    let test_lines = include_str!("../../src/design/hinge/tests.rs")
        .lines()
        .count();
    assert!(
        test_lines <= 800,
        "design/hinge/tests.rs has {test_lines} lines, the limit is 800"
    );
}

/// `forward/tests_more.rs` keeps to 800 lines: its light, record cache and
/// spectral tests now live in `forward/tests_more/` and each file stays within the limit.
#[test]
fn the_forward_tracer_test_files_stay_within_the_file_length_limit() {
    let files = [
        (
            "forward/tests_more.rs",
            include_str!("../../src/rough_plan/colour_fit/forward/tests_more.rs"),
        ),
        (
            "forward/tests_more/light.rs",
            include_str!("../../src/rough_plan/colour_fit/forward/tests_more/light.rs"),
        ),
        (
            "forward/tests_more/record_cache.rs",
            include_str!("../../src/rough_plan/colour_fit/forward/tests_more/record_cache.rs"),
        ),
        (
            "forward/tests_more/spectral.rs",
            include_str!("../../src/rough_plan/colour_fit/forward/tests_more/spectral.rs"),
        ),
    ];
    for (name, text) in files {
        let lines = text.lines().count();
        assert!(lines <= 800, "{name} has {lines} lines, the limit is 800");
    }
}
