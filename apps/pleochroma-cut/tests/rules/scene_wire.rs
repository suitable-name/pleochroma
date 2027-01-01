//! One place of the app turns a picture's snapshot into the scene a remote computer traces.

use crate::hits;
use pleochroma_cut_test_support::app_source::production_sources;
use pleochroma_rules::SourceText;

/// The files that build a wire scene, in path order. The pattern score builds its request from a
/// stored design, not from a snapshot, so it has a builder of its own.
const BUILDERS: [&str; 2] = [
    "src/bridge/export_thread/remote/dispatch/scene_state.rs",
    "src/gui/batch/pattern_score/remote_lane.rs",
];

/// The calls of the first thing every builder of a wire scene does.
fn calls(source: &SourceText) -> usize {
    hits("scene_wire", source, &["finishes_wire_form("]).len()
}

#[test]
fn one_function_puts_a_snapshot_into_wire_form() {
    let mut found: Vec<String> = production_sources()
        .iter()
        .filter(|source| calls(source) > 0)
        .map(|source| source.path().to_owned())
        .collect();
    found.sort();
    assert_eq!(found, BUILDERS);

    let sample = SourceText::new(
        "x.rs",
        "// finishes_wire_form( in a comment\nfn f() { geometry::finishes_wire_form(a, b); }",
    )
    .expect("a Rust file is read");
    assert_eq!(calls(&sample), 1);
}
