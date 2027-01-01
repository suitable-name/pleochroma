//! Doc facts of `pleochroma-cut-core`, the recovery tests: the points the
//! lanes `RC_4A`, `RC_4B` and `RC_5` of the follow-up round saw in passing (seams, line endings, lint
//! attributes and test paths of the color fit and the zoning validation), pinned against the
//! text they are about.

use super::doc_before;

const ZONES_TESTS: &str = include_str!("../../src/rough_plan/colour_fit/zones/tests.rs");
const ZONES_AXIS: &str = include_str!("../../src/rough_plan/colour_fit/zones/tests/axis.rs");
const ZONES_EDIT: &str = include_str!("../../src/rough_plan/colour_fit/zones/tests/edit.rs");
const ZONES_OVERLAY: &str = include_str!("../../src/rough_plan/colour_fit/zones/tests/overlay.rs");
const ZONES_REFINE: &str = include_str!("../../src/rough_plan/colour_fit/zones/tests/refine.rs");
const ZONES_REFINE_BASE: &str =
    include_str!("../../src/rough_plan/colour_fit/zones/tests/refine_base.rs");
const SOLVE_TESTS: &str = include_str!("../../src/rough_plan/colour_fit/solve/tests.rs");
const FIT: &str = include_str!("../../src/rough_plan/colour_fit/zones/fit.rs");
const FIT_RADIAL: &str = include_str!("../../src/rough_plan/colour_fit/zones/fit/radial.rs");
const RECOVERY: &str = include_str!("../zoning_validation/recovery.rs");
const RECOVERY_REPORT: &str = include_str!("../zoning_validation/recovery/report.rs");
const RECOVERY_GENERATOR: &str = include_str!("../zoning_validation/recovery/tests_generator.rs");
const RECOVERY_MATRIX: &str = include_str!("../zoning_validation/recovery/tests_matrix.rs");

/// The 1-based numbers of the lines that open a run of two or more blank lines.
fn doubled_blank_lines(text: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let mut previous_blank = false;
    for (at, line) in text.lines().enumerate() {
        let blank = line.trim().is_empty();
        if blank && previous_blank {
            found.push(at + 1);
        }
        previous_blank = blank;
    }
    found
}

/// One line ending for the whole file: every line ends in CRLF, or none does.
fn assert_one_line_ending(name: &str, text: &str) {
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count();
    assert!(
        crlf == 0 || crlf == lf,
        "{name}: mixed line endings, {crlf} CRLF of {lf} lines"
    );
}

/// Whether `line` is a rule line of a section header (`// ----...`).
fn is_rule(line: &str) -> bool {
    line.trim_start().starts_with("// ------")
}

/// Two test files hold no doubled blank line, every section
/// header of `zones/tests.rs` has a blank line above it, and no header names only the one fixture
/// below it (the bare `// Overlay`).
#[test]
fn the_zone_and_solve_test_seams_hold_one_blank_line_and_honest_headers() {
    for (file, text) in [
        ("zones/tests.rs", ZONES_TESTS),
        ("solve/tests.rs", SOLVE_TESTS),
    ] {
        let found = doubled_blank_lines(text);
        assert!(found.is_empty(), "{file}: doubled blank lines at {found:?}");
        let lines: Vec<&str> = text.lines().collect();
        for (at, line) in lines.iter().enumerate() {
            let opens_header = is_rule(line)
                && lines
                    .get(at + 1)
                    .is_some_and(|l| !is_rule(l) && !l.trim().is_empty());
            if opens_header && at > 0 {
                assert!(
                    lines[at - 1].trim().is_empty(),
                    "{file}:{}: a section header starts right under code",
                    at + 1
                );
            }
        }
    }
    assert!(
        !ZONES_TESTS.lines().any(|line| line.trim() == "// Overlay"),
        "zones/tests.rs has the header `// Overlay` above the shared bicolor fixture"
    );
    assert!(
        ZONES_TESTS.contains("fn bicolour(offset: f64) -> ZonedAbsorption {"),
        "the bicolor fixture of the overlay tests moved"
    );
}

/// A set of files (the zone and solve tests, the fit module
/// and its `radial` child) each have one line ending throughout, no CRLF lines mixed with LF ones.
#[test]
fn the_colour_fit_files_have_one_line_ending_each() {
    for (file, text) in [
        ("zones/tests.rs", ZONES_TESTS),
        ("zones/tests/axis.rs", ZONES_AXIS),
        ("zones/tests/edit.rs", ZONES_EDIT),
        ("zones/tests/overlay.rs", ZONES_OVERLAY),
        ("zones/tests/refine.rs", ZONES_REFINE),
        ("zones/tests/refine_base.rs", ZONES_REFINE_BASE),
        ("solve/tests.rs", SOLVE_TESTS),
        ("zones/fit.rs", FIT),
        ("zones/fit/radial.rs", FIT_RADIAL),
    ] {
        assert_one_line_ending(file, text);
    }
}

/// `zones/fit.rs` and its child `radial` carry no `allow` and no `expect`
/// attribute (the former `#![allow(clippy::too_many_lines, ...)]` is gone), and `radial` is still
/// the child module of `fit.rs`.
#[test]
fn the_fit_module_and_its_radial_child_carry_no_lint_attribute() {
    assert!(
        FIT.lines().any(|line| line == "mod radial;"),
        "radial is no longer a child module of fit.rs"
    );
    for (file, text) in [("zones/fit.rs", FIT), ("zones/fit/radial.rs", FIT_RADIAL)] {
        for (at, line) in text.lines().enumerate() {
            let attr = line.trim_start();
            let lint = ["#[allow", "#![allow", "#[expect", "#![expect", "cfg_attr"]
                .iter()
                .any(|prefix| attr.starts_with(prefix));
            assert!(!lint, "{file}:{}: a lint attribute: {attr}", at + 1);
        }
    }
}

/// The recovery tests live in `recovery::tests_generator` and
/// `recovery::tests_matrix`, and `scripts/run_tests_on_request.sh` does not depend on their full
/// path: it takes the tests from the binary's own `--ignored --list` and filters by a substring
/// (`recovery::` matches both new modules), so the move needs no change there.
#[test]
fn the_moved_recovery_tests_are_found_by_the_on_request_script_without_a_path() {
    assert!(RECOVERY.lines().any(|line| line == "mod tests_generator;"));
    assert!(RECOVERY.lines().any(|line| line == "mod tests_matrix;"));
    for name in [
        "fn a_flat_field_survives_the_jpeg_round_trip_within_quantisation(",
        "fn the_physical_truths_are_representable_on_the_fit_basis(",
        "fn a_uniform_cube_recovers_its_face_up_color_within_the_figure(",
        "fn a_uniform_cube_stays_within_the_metamer_cap(",
    ] {
        assert!(
            RECOVERY_GENERATOR.contains(name),
            "tests_generator lost {name}"
        );
    }
    for name in [
        "fn a_saturated_cube_recovers_its_face_up_colour_in_the_raw_tier(",
        "fn narrow_line_bicolour_is_judged_against_its_projection(",
        "    raw_cube_pale => (Cube, UniformPale),",
        "    jpeg_cube_pale => (Cube, UniformPale),",
        "    main_tracer_photos_pale => UniformPale,",
    ] {
        assert!(RECOVERY_MATRIX.contains(name), "tests_matrix lost {name}");
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts");
    let script = std::fs::read_to_string(root.join("run_tests_on_request.sh"))
        .expect("scripts/run_tests_on_request.sh is part of the workspace");
    assert!(
        script.contains("--ignored --list"),
        "the script no longer lists the tests itself"
    );
    assert!(
        script.contains("`recovery::`"),
        "the script lost its recovery:: filter example"
    );
    for module in ["tests_generator", "tests_matrix"] {
        assert!(
            !script.contains(module),
            "the script names the module {module}: a move of the tests would break it"
        );
    }
}

/// The recovery files hold no line that rustfmt would wrap: every line of code
/// (not a string literal line, a comment or an attribute with a string) fits the 100 columns of
/// the default width. The one import line that was too long is wrapped.
#[test]
fn the_recovery_files_hold_no_code_line_over_the_rustfmt_width() {
    for (file, text) in [
        ("recovery.rs", RECOVERY),
        ("recovery/report.rs", RECOVERY_REPORT),
        ("recovery/tests_generator.rs", RECOVERY_GENERATOR),
        ("recovery/tests_matrix.rs", RECOVERY_MATRIX),
    ] {
        for (at, line) in text.lines().enumerate() {
            let trimmed = line.trim_start();
            let unwrappable = trimmed.starts_with("//")
                || trimmed.starts_with('"')
                || trimmed.starts_with("#[ignore");
            assert!(
                unwrappable || line.chars().count() <= 100,
                "{file}:{}: a code line of {} columns: {trimmed}",
                at + 1,
                line.chars().count()
            );
        }
    }
    assert!(
        RECOVERY_REPORT
            .replace("\r\n", "\n")
            .contains("    projection_max_alpha_error,\n};"),
        "report.rs lost the wrapped synth import"
    );
}

/// The recovery files (the parent and the three children, new ones included) have
/// one line ending each, no mixed CRLF and LF lines.
#[test]
fn the_recovery_files_have_one_line_ending_each() {
    for (file, text) in [
        ("recovery.rs", RECOVERY),
        ("recovery/report.rs", RECOVERY_REPORT),
        ("recovery/tests_generator.rs", RECOVERY_GENERATOR),
        ("recovery/tests_matrix.rs", RECOVERY_MATRIX),
    ] {
        assert_one_line_ending(file, text);
    }
}

/// `recovery/report.rs` links `Judgement::metamer_limit` and the link resolves
/// there: `Judgement` is imported into the child (`use super::{Judgement, ...}`), and the method
/// is defined on it in the parent. A link written as `Self::` would not resolve in the child.
#[test]
fn the_metamer_limit_links_of_the_report_resolve_through_the_judgement_import() {
    assert!(
        RECOVERY_REPORT.contains("use super::{Judgement, Run, SPREAD_COMPLETENESS};"),
        "report.rs no longer imports Judgement from its parent"
    );
    assert!(
        RECOVERY_REPORT.contains("[`Judgement::metamer_limit`]"),
        "report.rs no longer links Judgement::metamer_limit"
    );
    assert!(!RECOVERY_REPORT.contains("[`Self::metamer_limit`]"));
    assert!(
        RECOVERY.contains("impl Judgement {"),
        "Judgement lost its impl in the parent"
    );
    assert!(
        RECOVERY.contains("fn metamer_limit(&self, spread: f64) -> f64 {"),
        "metamer_limit moved away from Judgement"
    );
    let doc = doc_before(RECOVERY, "fn metamer_limit(").join(" ");
    assert!(!doc.is_empty(), "metamer_limit lost its doc");
}
