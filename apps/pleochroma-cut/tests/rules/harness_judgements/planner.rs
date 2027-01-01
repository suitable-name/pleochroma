//! What the Rough Planner scenarios must do so that a broken app is a finding.

use pleochroma_cut_test_support::app_source::sources;

use super::{Held, held, scenario_source};
use crate::hits;

pub(super) const HELD: &[Held] = &[
    held(
        "planner_exclusions.rs",
        "fn plan_while_restoring(",
        &[
            "PlanRequest::send(",
            ".replace()",
            ".finish()",
            "replanned_problem(",
        ],
        &[],
    ),
    held(
        "planner_exclusions.rs",
        "",
        &["library_designs()"],
        &["sample_designs(", "get_results().row_count() > 0"],
    ),
    held(
        "planner_held_drag.rs",
        "fn click_then_lock_during_a_drag(",
        &["PlanRequest::send(", ".replace()", "release(", ".finish()"],
        &[],
    ),
    held(
        "planner_held_drag.rs",
        "",
        &["library_designs()"],
        &["sample_designs(", "get_results().row_count() > 0"],
    ),
    held(
        "planner_held_drag.rs",
        "fn planned(",
        &["rough_planner_view_unsettled()"],
        &["pump("],
    ),
    held(
        "planner_held_drag.rs",
        "fn hold_turn(",
        &[
            "get_free_stone()",
            "rough_planner_view_unsettled()",
            "press(",
        ],
        &[],
    ),
    held(
        "planner_pending.rs",
        "",
        &[
            r#""abc""#,
            r#""Ctrl+S""#,
            r#""Ctrl+Return""#,
            r#""42""#,
            r#""Ctrl+S""#,
            "width_problem(",
            r#""44""#,
            r#""Ctrl+Return""#,
            "stored_width_problem(",
        ],
        &[
            "set_rough_x(",
            "invoke_begin_save(",
            "get_results().row_count() > 0",
        ],
    ),
    held(
        "planner_pending.rs",
        "",
        &["library_designs()"],
        &["sample_designs("],
    ),
    held(
        "planner_hand_off.rs",
        "",
        &["library_designs()"],
        &[
            "sample_designs(",
            r#""color-failure-leaves-the-design-unchanged""#,
        ],
    ),
    held(
        "planner_hand_off.rs",
        "fn plain_load(",
        &[
            "design_revision()",
            "invoke_load_selected()",
            "design_revision()",
            "settle_solid_view(",
            "bench(",
        ],
        &[],
    ),
    held(
        "planner_hand_off.rs",
        "fn refused_hand_off(",
        &["settle_solid_view(", "bench("],
        &[],
    ),
    held(
        "planner_hand_off.rs",
        "fn switch_goes_through(",
        &["settle_solid_view(", "bench("],
        &[],
    ),
    held(
        "planner_hand_off.rs",
        "fn decline_first_question(",
        &["invoke_unsaved_dialog_cancel()", "stays("],
        &["pump("],
    ),
    held(
        "planner_hand_off.rs",
        "fn decline_second_question(",
        &["invoke_unsaved_dialog_cancel()", "stays("],
        &["pump("],
    ),
    held(
        "planner_hand_off.rs",
        "fn refuse_after_both_approvals(",
        &[r#""editor-refuses""#, r#""refusal-rolls-the-library-back""#],
        &["pump("],
    ),
];

/// The scenario helper is the only one that captures and reads a planner dispatch.
#[test]
fn one_file_knows_which_plan_it_waits_for() {
    let counting: Vec<String> = sources("tests/ui_harness/scenarios", "rs")
        .iter()
        .filter(|source| {
            !hits(
                "harness_plan-wait",
                source,
                &["capture_plan_dispatch(", "plan_completion("],
            )
            .is_empty()
        })
        .map(|source| source.path().to_owned())
        .collect();
    assert_eq!(counting, ["tests/ui_harness/scenarios/planner_runs.rs"]);
}

#[test]
fn one_function_loads_the_design_to_compare_with() {
    let loads = hits(
        "harness_plain-load",
        &scenario_source("planner_hand_off.rs"),
        &[".invoke_load_selected("],
    );
    assert_eq!(loads.len(), 1, "{loads:?}");
}
