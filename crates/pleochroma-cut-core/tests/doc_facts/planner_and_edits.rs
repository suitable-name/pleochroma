//! Doc facts of `pleochroma-cut-core`, edits, the refine event and the prism error: the points the
//! first round's lanes of waves 2 and 3 saw in passing, pinned against the text and code they
//! are about.

use super::doc_before;

const CUT_MEETS: &str = include_str!("../../src/design/cut_meets.rs");
const PLANES: &str = include_str!("../../src/design/export/planes.rs");
const ORBIT_EDIT: &str = include_str!("../../src/orbit/edit.rs");
const ORBIT_MODEL: &str = include_str!("../../src/orbit/model.rs");
const EDIT_APPLY: &str = include_str!("../../src/edit/apply.rs");
const EDIT_FROSTING: &str = include_str!("../../src/edit/apply_frosting.rs");
const PLAN_TYPES: &str = include_str!("../../src/rough_plan/types.rs");
const INCLUSIONS: &str = include_str!("../../src/rough_plan/shape/tests_inclusions_analytic.rs");
const MESH_TESTS: &str = include_str!("../../src/rough_plan/shape/mesh/tests.rs");
const METRICS: &str = include_str!("../zoning_validation/synth/metrics.rs");
const MODELS: &str = include_str!("../../src/rough_plan/colour_fit/solve/models.rs");
const CHROMOPHORE: &str =
    include_str!("../../src/rough_plan/colour_fit/solve/models/chromophore.rs");

/// `cut_meets.rs` stays under the 800-line limit because its place tests
/// live in the file `cut_meets/place_tests.rs`, declared as a module and not written inline.
#[test]
fn cut_meets_keeps_its_place_tests_in_their_own_file() {
    let lines = CUT_MEETS.lines().count();
    assert!(
        lines <= 800,
        "cut_meets.rs has {lines} lines, the limit is 800"
    );
    assert!(
        CUT_MEETS.lines().any(|line| line == "mod place_tests;"),
        "cut_meets.rs does not declare the place_tests file"
    );
    assert!(
        !CUT_MEETS.contains("mod place_tests {"),
        "the place tests are inline in cut_meets.rs again"
    );
}

/// The doc of `tier_for_plane_index` says the plane index is compared as it
/// is and no plane count is subtracted, which is what the code does.
#[test]
fn the_tier_for_plane_index_doc_says_no_plane_count_is_subtracted() {
    let doc = doc_before(PLANES, "pub fn tier_for_plane_index").join(" ");
    assert!(
        !doc.is_empty(),
        "the doc of tier_for_plane_index was not found"
    );
    assert!(
        !doc.contains("is subtracted here"),
        "the doc still says the preform's plane count is subtracted: {doc}"
    );
    assert!(
        doc.contains("no plane count is subtracted from it"),
        "the doc lost its statement that nothing is subtracted: {doc}"
    );
}

/// The orbit edit builders and the edit apply step share one rule for "the
/// same position": the constant is defined once, in `orbit/model.rs`, and neither user keeps a
/// copy.
#[test]
fn the_same_position_epsilon_is_defined_once() {
    let definition = "const SAME_POSITION_EPSILON";
    assert_eq!(ORBIT_MODEL.matches(definition).count(), 1);
    for (file, text) in [
        ("orbit/edit.rs", ORBIT_EDIT),
        ("edit/apply.rs", EDIT_APPLY),
        ("edit/apply_frosting.rs", EDIT_FROSTING),
    ] {
        assert!(!text.contains(definition), "{file} keeps its own epsilon");
    }
    for (file, text) in [
        ("orbit/edit.rs", ORBIT_EDIT),
        ("edit/apply.rs", EDIT_APPLY),
        ("edit/apply_frosting.rs", EDIT_FROSTING),
    ] {
        let code = pleochroma_rules::code_view(file, text);
        assert!(
            !code.contains("fn ring_gap"),
            "{file} keeps its own ring distance"
        );
        assert!(
            code.lines().any(|line| {
                line.contains("ring_distance(") && line.contains("< SAME_POSITION_EPSILON")
            }),
            "{file} must use the shared ring distance and epsilon together"
        );
        if file != "orbit/edit.rs" {
            // rustfmt can group the orbit import with other imports from this crate.
            let compact: String = code.split_whitespace().collect();
            assert!(
                compact.split(';').any(|item| {
                    let import = "orbit::{SAME_POSITION_EPSILON,ring_distance}";
                    item.ends_with(&format!("usecrate::{import}"))
                        || (item.contains("usecrate::{") && item.contains(import))
                }),
                "{file} must import both names from crate::orbit"
            );
        }
    }
    assert!(ORBIT_MODEL.contains("SAME_POSITION_EPSILON: f64 = 1e-6;"));
}

/// The `Refine` event comes many times per layout (before every boundary of
/// its refinement), and its doc tells a progress callback to be cheap.
#[test]
fn the_refine_event_documents_that_a_callback_must_be_cheap() {
    let doc = doc_before(PLAN_TYPES, "Refine,").join(" ");
    assert!(
        !doc.is_empty(),
        "the doc of PlanProgress::Refine was not found"
    );
    assert!(doc.contains("before every boundary"), "{doc}");
    assert!(doc.contains("a progress callback must be cheap"), "{doc}");
}

/// The three ignored tests of `tests_inclusions_analytic.rs` stay ignored
/// as they were, each with a default-run twin on the small table that runs the same check, and
/// `shape/mesh/tests.rs` has no ignored test.
#[test]
fn the_ignored_inclusion_tests_keep_a_small_table_twin_in_the_default_run() {
    let lines: Vec<&str> = INCLUSIONS.lines().collect();
    let ignored: Vec<&str> = lines
        .windows(2)
        .filter(|pair| pair[0].starts_with("#[ignore"))
        .filter_map(|pair| pair[1].strip_prefix("fn "))
        .filter_map(|rest| rest.split('(').next())
        .collect();
    assert_eq!(ignored.len(), 3, "ignored tests: {ignored:?}");
    for name in ignored {
        let twin = format!("fn {name}_on_a_small_table()");
        assert!(INCLUSIONS.contains(&twin), "{name} has no small-table twin");
    }
    assert!(
        !MESH_TESTS.contains("#[ignore"),
        "mesh/tests.rs ignores a test"
    );
}

/// The prism error of the zoning validation is measured against the finite
/// sides of the fitted polygon (distance to a segment), not against planes extended past its
/// corners; the tests that use it (`boundary.rs`) call it.
#[test]
fn the_prism_error_is_measured_against_the_finite_sides() {
    let doc = doc_before(METRICS, "pub fn prism_error_mm").join(" ");
    assert!(
        doc.contains("the finite sides of its cross-section"),
        "{doc}"
    );
    assert!(
        doc.contains("not the planes extended past its corners"),
        "{doc}"
    );
    let body = METRICS
        .split("pub fn prism_error_mm")
        .nth(1)
        .expect("the function exists");
    assert!(
        body.contains("segment_distance("),
        "the metric lost its segment distance"
    );
}

/// The smoothness prior that cannot be built is an error, not a silent
/// fallback (`prior_rows`), and the clear-stone fallback of `resolve_zone` is not silent: the
/// model's `resolver_notes` runs the same resolution and reports its outcome once.
#[test]
fn the_colour_fit_fallbacks_are_an_error_and_a_reported_note() {
    assert!(
        MODELS.contains("the smoothness prior of the smooth basis cannot be built"),
        "prior_rows no longer fails when the prior cannot be built"
    );
    let doc = doc_before(CHROMOPHORE, "fn resolve_zone").join(" ");
    assert!(doc.contains("FitModel::resolver_notes"), "{doc}");
    let notes = CHROMOPHORE
        .split("fn resolver_notes")
        .nth(1)
        .expect("resolver_notes exists");
    assert!(
        notes.contains("resolution_notes(&outcome)"),
        "resolver_notes does not report a failed resolution"
    );
}
