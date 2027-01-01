//! The planner states and the seeded plan on the built-in template designs.

use crate::{
    scenarios::{
        coverage::{
            planner_axis,
            windows_reach::{plan_block, press_to_show},
        },
        planner_runs::{PlanRequest, open_ready_planner, set_block},
        rough_planner::STONE_CAP,
    },
    support::{
        Ctx, SecondaryWindow, app::pump, effects, fixtures::template_designs, relaunch_on_designs,
    },
};
use pleochroma_cut::{RoughPlanModel, RoughPlannerWindow, harness_routes::control::Control};
use pleochroma_editor::rough_planner::axis::{
    panel::FIELD_TILT,
    rules::{FIELD_CHOICE, FIELD_HOLD, FIELD_KIND, FIELD_TOLERANCE},
};
use slint::{ComponentHandle, Model};

/// The planner on a library of the built-in templates; `None` with a finding.
fn template_planner(ctx: &mut Ctx<'_>) -> Option<RoughPlannerWindow> {
    let designs = template_designs();
    ctx.expect(
        designs.len() == 2,
        "harness-infra",
        format!("{} template designs, wanted 2", designs.len()),
    );
    let loaded = relaunch_on_designs(ctx.app, ctx.profile, &ctx.seed, &designs);
    if !ctx.expect(
        loaded.is_ok(),
        "harness-infra",
        format!("the template library did not load: {loaded:?}"),
    ) {
        return None;
    }
    match open_ready_planner(ctx.app) {
        Ok(window) => Some(window),
        Err(why) => {
            ctx.expect(false, "harness-infra", why);
            None
        }
    }
}

/// A machine without the published designs plans a block, also a long thin one where a cap of
/// two stones binds.
pub(in super::super) fn the_planner_states_run_on_template_designs(ctx: &mut Ctx<'_>) {
    let Some(window) = template_planner(ctx) else {
        return;
    };
    let planned = plan_block(2).map(|()| {
        window
            .global::<RoughPlanModel>()
            .get_results()
            .row_count()
    });
    if !ctx.expect(
        planned.as_ref().is_ok_and(|&layouts| layouts >= 1),
        "harness-infra",
        format!("the template library planned {planned:?}"),
    ) || !configure_cap_fixture(ctx, &window)
    {
        return;
    }

    let free = replan_with_stone_cap(&window, 0);
    if !ctx.expect(
        free.as_ref().is_ok_and(|counts| counts.first().is_some_and(|&stones| stones > STONE_CAP)),
        "harness-infra",
        format!("the uncapped bar must fit more than {STONE_CAP} stones. Result {free:?}"),
    ) {
        return;
    }
    let capped = replan_with_stone_cap(&window, STONE_CAP);
    ctx.expect(
        capped.as_ref().is_ok_and(|counts| {
            counts.first() == Some(&STONE_CAP)
                && counts.iter().all(|stones| (1..=STONE_CAP).contains(stones))
        }),
        "harness-infra",
        format!("the same bar capped at {STONE_CAP} stones returned {capped:?}; uncapped {free:?}"),
    );
}

/// The round templates fit repeatedly along X with their tables perpendicular to Y.
fn configure_cap_fixture(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) -> bool {
    let model = window.global::<RoughPlanModel>();
    if let Err(why) = planner_axis::axis_set(&model) {
        return ctx.expect(false, "harness-infra", why);
    }
    set_block(window, ["100", "7", "10"]);
    model.set_max_designs(2);
    model.set_kerf_mm("0".into());
    model.set_allowance_mm("0".into());
    model.set_skin_mm("0".into());
    model.set_min_width_mm("1".into());
    // Align the table normal with Y so a single stone cannot profit by tipping along X.
    model.invoke_axis_edit(FIELD_TILT, "0".into());
    model.invoke_rule_edit(-1, FIELD_CHOICE, "2".into());
    model.invoke_rule_edit(-1, FIELD_KIND, "0".into());
    model.invoke_rule_edit(-1, FIELD_HOLD, "1".into());
    model.invoke_rule_edit(-1, FIELD_TOLERANCE, "1".into());
    ctx.expect(
        model.get_axis_set()
            && model.get_axis_tilt() == "0"
            && model.get_plan_rule_choice() == 2
            && model.get_plan_rule_kind() == 0
            && model.get_plan_rule_hold() == 1
            && model.get_plan_rule_tolerance() == "1",
        "harness-infra",
        format!(
            "The cap fixture needs the Y axis and required Table Across within 1 degree. \
             Observed axis set {}, tilt {:?}, rule choice {}, kind {}, hold {}, tolerance {:?}.",
            model.get_axis_set(),
            model.get_axis_tilt(),
            model.get_plan_rule_choice(),
            model.get_plan_rule_kind(),
            model.get_plan_rule_hold(),
            model.get_plan_rule_tolerance(),
        ),
    )
}

/// The previous layouts are unsaved. Replace them and count only the new request's layouts.
fn replan_with_stone_cap(window: &RoughPlannerWindow, cap: i32) -> Result<Vec<i32>, String> {
    let model = window.global::<RoughPlanModel>();
    model.set_max_stones(cap);
    let request = PlanRequest::send(window, || model.invoke_plan());
    request.replace()?;
    request.finish()?;
    Ok(model.get_results().iter().map(|layout| layout.stone_count).collect())
}

/// A request for a plan counts the runs that ended before its press: nothing older answers it.
pub(in super::super) fn a_plan_request_does_not_count_an_older_run(ctx: &mut Ctx<'_>) {
    let Some(window) = template_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    set_block(&window, ["40", "30", "25"]);
    model.set_max_designs(2);
    let first = PlanRequest::send(&window, || model.invoke_plan()).finish();
    if !ctx.expect(
        first.is_ok(),
        "harness-infra",
        format!("the first plan did not finish: {first:?}"),
    ) {
        return;
    }
    let request = PlanRequest::send(&window, || {});
    let settled = request.read(effects::plan_settled);
    let failure = request.read(effects::plan_failure);
    ctx.expect(
        !settled
            && failure
                .as_deref()
                .is_some_and(|why| why.ends_with("no run of this request ended")),
        "harness-infra",
        format!("an older run answered a new request: settled {settled}, {failure:?}"),
    );
}

/// The seeded plan is made on a machine that has only the built-in templates.
pub(in super::super) fn the_seeded_plan_works_on_template_designs(ctx: &mut Ctx<'_>) {
    let designs = template_designs();
    let (loaded, report) =
        ctx.with_scratch_report(|inner| inner.relaunch_with_library_seeded(&designs, true));
    ctx.expect(
        loaded && report.is_empty(),
        "harness-infra",
        format!("the seeded plan on {} templates: {loaded}, {:?}", designs.len(), report.findings()),
    );
}

/// A missing button and a button that brings nothing are told apart.
pub(in super::super) fn a_state_that_is_not_reached_names_the_missing_step(ctx: &mut Ctx<'_>) {
    const PLANNER: SecondaryWindow = SecondaryWindow::RoughPlanner;
    let Some(window) = template_planner(ctx) else {
        return;
    };
    let axis = planner_axis::axis_set(&window.global::<RoughPlanModel>());
    if let Err(why) = axis {
        ctx.expect(false, "harness-infra", why);
        return;
    }
    window
        .window()
        .set_size(slint::LogicalSize::new(1100.0, 480.0));
    pump(100);

    let missing = press_to_show(ctx.app, PLANNER, Control::named("No Such Button"), "Rename");
    let size = window.window().size();
    let tall = size.to_logical(window.window().scale_factor()).height > 480.0;
    ctx.expect(
        tall
            && missing.as_ref().is_err_and(|why| {
                why.contains("no visible, enabled control \"No Such Button\"")
            }),
        "harness-infra",
        format!("a missing button: {missing:?}, window made tall: {tall}"),
    );

    let shown = press_to_show(
        ctx.app,
        PLANNER,
        Control::named("Find the Axis"),
        "Align to Face",
    );
    let ledger = effects::take_findings();
    ctx.expect(
        shown.is_ok() && ledger.is_empty(),
        "harness-infra",
        format!("a button with its effect: {shown:?}, the ledger holds {ledger:?}"),
    );

    let (without, _) = ctx.with_scratch_report(|inner| {
        press_to_show(
            inner.app,
            PLANNER,
            Control::named("Find the Axis"),
            "No Such Entry",
        )
    });
    let ledger = effects::take_findings();
    let said = "\"No Such Entry\" after \"Find the Axis\": not reached within 5000 ms";
    ctx.expect(
        without.as_ref().is_err_and(|why| why == said)
            && matches!(ledger.as_slice(), [only] if only.contains("Find the Axis")),
        "harness-infra",
        format!("a button without its effect: {without:?}, the ledger holds {ledger:?}"),
    );
}
