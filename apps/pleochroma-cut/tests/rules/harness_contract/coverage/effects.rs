//! Source facts about what the checked rows of the direct-invoke pass read.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::flat;

use crate::settle::body;

const CHECKED: &str = "tests/ui_harness/scenarios/coverage/rows_checked.rs";
const CANCELS: &str = "tests/ui_harness/scenarios/coverage/rows_cancel.rs";

/// What one cancel row has to do, in this order.
struct Cancel {
    row: &'static str,
    start: &'static str,
    look: &'static str,
    stop: &'static str,
    /// Whether the look follows the start before any pump.
    at_once: bool,
}

const fn cancel_row(
    row: &'static str,
    start: &'static str,
    look: &'static str,
    stop: &'static str,
) -> Cancel {
    Cancel {
        row,
        start,
        look,
        stop,
        at_once: true,
    }
}

const ROWS: [Cancel; 7] = [
    cancel_row(
        "fn solve_cancel(",
        "invoke_solve(",
        "waiting() == 1",
        "invoke_solve_cancel(",
    ),
    cancel_row(
        "fn cancel_export(",
        "invoke_start_export(",
        "get_is_exporting()",
        "invoke_cancel_export(",
    ),
    cancel_row(
        "fn cancel_video_export(",
        "invoke_start_video_export(",
        "get_is_exporting()",
        "invoke_cancel_video_export(",
    ),
    cancel_row(
        "fn sweep_cancel(",
        "invoke_run(",
        "get_running()",
        "invoke_cancel(",
    ),
    cancel_row(
        "fn cancel_optimize(",
        "invoke_search(",
        "get_is_busy()",
        "invoke_cancel_optimize(",
    ),
    cancel_row(
        "fn drag_cancel(",
        "press_and_pull(",
        "get_dragging()",
        "invoke_drag_cancel(",
    ),
    Cancel {
        row: "fn slice_cancel(",
        start: "invoke_slice_begin(",
        look: "get_slice_line_visible()",
        stop: "invoke_slice_cancel(",
        at_once: false,
    },
];

/// What is wrong with the order in which `body` starts, looks and cancels.
fn order_problem(body: &str, row: &Cancel) -> Option<&'static str> {
    let Some(start) = body.find(row.start) else {
        return Some("never starts");
    };
    let rest = &body[start..];
    let Some(look) = rest.find(row.look) else {
        return Some("never looks");
    };
    let between = &rest[..look];
    if row.at_once && between.contains("pump(") {
        Some("pumps before it looks")
    } else if between.contains(row.stop) || !rest[look..].contains(row.stop) {
        Some("does not cancel after the look")
    } else {
        None
    }
}

/// Each row reads the state its callback owns, and a cancel has something to cancel.
#[test]
fn no_checked_row_takes_the_answer_for_the_effect() {
    let checked = source(CHECKED);
    assert!(!checked.code().contains("fn leaves_state_alone("));
    for (row, judge) in [
        ("fn add_facet(", "facet_added("),
        ("fn offset_selected(", "offset_applied("),
        ("fn rotate_tier(", "rotation_applied("),
        ("fn camera_pan_moves_the_stone(", "panned_right("),
    ] {
        let code = body(&checked, row).expect("a checked row");
        assert!(code.contains(judge), "{row} does not ask {judge}");
    }

    let sweep = &ROWS[3];
    for (sample, expected) in [
        ("invoke_run(); get_running(); invoke_cancel();", None),
        (
            "invoke_run(); invoke_cancel(); get_running();",
            Some("does not cancel after the look"),
        ),
        ("invoke_run(); invoke_cancel();", Some("never looks")),
    ] {
        assert_eq!(order_problem(sample, sweep), expected, "{sample}");
    }

    let cancels = source(CANCELS);
    for row in &ROWS {
        let code = body(&cancels, row.row).expect("a cancel row");
        assert_eq!(order_problem(&flat(&code), row), None, "{}", row.row);
    }
}
