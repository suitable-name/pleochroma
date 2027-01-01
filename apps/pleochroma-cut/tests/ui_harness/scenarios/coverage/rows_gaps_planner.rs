//! The direct-invoke rows of `RoughPlanModel.cut_plan_toggled` and of the three callbacks behind
//! the step lines (`step_inputs_changed`, `first_cut_error`, `open_findings`).
//!
//! The "Cut Plan" disclosure of a result card calls it with the card's row when the plan is folded
//! open and with -1 when it is folded shut; the click-through passes press that button, but a
//! pressed button is recorded as an element, not as the callback. The Rust handler only tells a
//! running tutorial (`ROUGH_CUT_PLAN_OPENED`, for a row of 0 or more), so nothing is observable in
//! the window: the row calls it both ways and the pass counts a panic or a closed window.

use super::table::{Invoke, Row, Setup};
use pleochroma_cut::{harness_effects::judges::captures::Captures, *};
use slint::ComponentHandle;

/// Planner setup, Planner window, shared state.
const PLANNER_CUT_PLAN: &[Row] = &[Row {
    model: "RoughPlanModel",
    callback: "invoke_cut_plan_toggled",
    setup: Setup::Planner,
    fresh: false,
    invoke: Invoke::Planner(|w: &RoughPlannerWindow| {
        let model = w.global::<RoughPlanModel>();
        model.invoke_cut_plan_toggled(0);
        model.invoke_cut_plan_toggled(-1);
    }),
    captures: Captures::Nothing,
}];

/// The window calls these by itself when its values change; called here directly.
const PLANNER_STEP_LINES: &[Row] = &[
    Row {
        model: "RoughPlanModel",
        callback: "invoke_step_inputs_changed",
        setup: Setup::Planner,
        fresh: false,
        invoke: Invoke::Planner(|w: &RoughPlannerWindow| {
            w.global::<RoughPlanModel>().invoke_step_inputs_changed();
        }),
        captures: Captures::Nothing,
    },
    Row {
        model: "RoughPlanModel",
        callback: "invoke_first_cut_error",
        setup: Setup::Planner,
        fresh: false,
        invoke: Invoke::Planner(|w: &RoughPlannerWindow| {
            let model = w.global::<RoughPlanModel>();
            let _ = model.invoke_first_cut_error(model.get_cuts());
        }),
        captures: Captures::Nothing,
    },
    Row {
        model: "RoughPlanModel",
        callback: "invoke_open_findings",
        setup: Setup::Planner,
        fresh: false,
        invoke: Invoke::Planner(|w: &RoughPlannerWindow| {
            let model = w.global::<RoughPlanModel>();
            let _ = model.invoke_open_findings(model.get_scan_findings());
        }),
        captures: Captures::Nothing,
    },
];

/// Every row of this file, in run order.
pub fn rows() -> Vec<&'static Row> {
    PLANNER_CUT_PLAN.iter().chain(PLANNER_STEP_LINES).collect()
}
