//! Area CG: what the two examples of this crate state and do.
//!
//! An example is not run by the test gate, so these tests read its source (`include_str!`) and
//! pin the decisions about the two examples.

/// The profile-guided training example.
const PGO_EXAMPLE: &str = include_str!("../../examples/pgo_train_cutcore.rs");

/// The corpus probe example.
const PROBE_EXAMPLE: &str = include_str!("../../examples/manufacturability_corpus_probe.rs");

/// The training run gives `optimize_design` a budget large enough for the coordinate
/// search and the polish stage (the nine templates gave 36 evaluations at most with a budget of
/// four), trains the templates in their own rough, runs what the editor asks of a solved design
/// on every refresh, and lists what it does not train.
#[test]
fn the_training_example_runs_a_real_search_in_the_templates_own_rough() {
    // Only the field `max_evaluations` itself: a line that starts with it, not
    // `polish_max_evaluations`.
    let budgets: Vec<String> = PGO_EXAMPLE
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("max_evaluations: "))
        .map(|rest| rest.chars().take_while(char::is_ascii_digit).collect())
        .collect();
    assert_eq!(budgets, vec!["40".to_owned()], "the evaluation budget");
    assert!(
        PGO_EXAMPLE.contains("polish_start_step_deg: Some("),
        "the polish stage is not trained"
    );
    assert!(
        PGO_EXAMPLE.contains("Design::new(spec.preform.clone(),"),
        "the templates are not trained in their own rough"
    );
    for call in [
        "check_manufacturability(",
        "yield_report(",
        "stone_proportions(",
        "check_concave_tools(",
        "try_cutting_sheet(",
        "History::new()",
        "plan_rough(",
    ] {
        assert!(PGO_EXAMPLE.contains(call), "the example never calls {call}");
    }
    let doc: String = PGO_EXAMPLE
        .lines()
        .take_while(|line| line.starts_with("//!"))
        .collect::<Vec<_>>()
        .join(" ");
    // Only what is still untrained is listed as a gap.
    for gap in ["projection repair", "shaped and zoned planners"] {
        assert!(doc.contains(gap), "the doc does not list the gap: {gap}");
    }
    assert!(
        !doc.contains("Not trained here: the rough planner"),
        "the doc lists a trained part as a gap"
    );
}

/// The probe example names its catalogue variable in its text and keeps its counting
/// rules (catalogue lookup, solve-error counters, divisors) in `corpus_probe`, which the
/// library's own tests cover; the example holds none of them.
#[test]
fn the_probe_example_takes_its_counting_rules_from_the_tested_module() {
    assert!(PROBE_EXAMPLE.contains("FACET_DIAGRAMS_DB"));
    assert!(PROBE_EXAMPLE.contains("corpus_probe::{"));
    for own_rule in ["fn pct(", "other_solve_error += 1", "missing_anchor += 1"] {
        assert!(
            !PROBE_EXAMPLE.contains(own_rule),
            "the example keeps its own copy of a counting rule: {own_rule}"
        );
    }
}
