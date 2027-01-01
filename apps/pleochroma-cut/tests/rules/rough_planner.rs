//! The planner window runs the core's one pipeline.

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::SourceText;

use crate::hits;

const PIPELINE: &str = "PLANNER_PIPELINE";

/// A lane runner of the window's own.
const LANE_RUNNER: &[&str] = &["fn run_dynamic("];

#[test]
fn the_planner_run_has_no_copy_of_the_pipeline() {
    let run = sources("src/gui/rough_plan/run", "rs");
    assert!(
        !run.iter()
            .any(|source| source.path() == "src/gui/rough_plan/run/drive.rs"),
        "run/drive.rs would be a second copy of the core's pipeline"
    );
    let found: Vec<String> = run
        .iter()
        .flat_map(|source| hits(PIPELINE, source, LANE_RUNNER))
        .map(|hit| format!("{}:{}", hit.path, hit.line))
        .collect();
    assert_eq!(found, [] as [String; 0], "a lane runner of its own");

    for (sample, count) in [
        ("fn run_dynamic(a: i32) {}", 1),
        ("// fn run_dynamic(", 0),
        ("let s = \"fn run_dynamic(\";", 0),
    ] {
        let source = SourceText::new("a.rs", sample).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(hits(PIPELINE, &source, LANE_RUNNER).len(), count, "{sample}");
    }
}
