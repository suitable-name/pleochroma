//! The redesigned Rough Planner window: the steps of the left column, their summaries, check
//! marks and headers.

use super::super::{Scenario, existing_install};
use super::open_planner;
use crate::support::{
    Ctx, SecondaryWindow, WindowView, app::pump, driving, effects::Credit, library_designs,
};
use pleochroma_cut::{
    RoughPlanModel, RoughPlannerWindow,
    harness_effects::judges::planner_runs::{TypedField, typed_problem},
    harness_routes::control::Control,
};
use slint::{ComponentHandle, Model, SharedString, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "planner_steps_summary",
        seed: existing_install,
        run: planner_steps_summary,
    }]
}

/// The folded line of step `step` (0 Rough, 1 Crystal Axis, 2 Shape Cuts, 3 Plan Settings).
pub(super) fn step_summary(model: &RoughPlanModel<'_>, step: usize) -> String {
    model
        .get_step_summary()
        .row_data(step)
        .map_or_default(|text| text.to_string())
}

/// Whether step `step` is complete (its number shows a check).
fn step_done(model: &RoughPlanModel<'_>, step: usize) -> bool {
    model.get_step_done().row_data(step).unwrap_or(false)
}

/// Presses the header of the step called `title` the way a click does (its default accessible
/// action), whatever number the window gives it (the numbers shift when the material has no
/// crystal axis); `false` when no such header is on screen.
fn press_step_header(window: &RoughPlannerWindow, title: &str) -> bool {
    let view = WindowView::of("RoughPlannerWindow", window);
    let header = (1..=4).find_map(|number| {
        view.by_label(&format!("Step {number}: {title}"))
            .into_iter()
            .next()
    });
    header.is_some_and(|element| {
        element.invoke_accessible_default_action();
        pump(250);
        true
    })
}

/// Whether a control with this accessible label is in the planner's tree (a closed step builds no
/// body, so the controls of a closed step are not).
pub(super) fn on_screen(window: &RoughPlannerWindow, label: &str) -> bool {
    !WindowView::of("RoughPlannerWindow", window)
        .by_label(label)
        .is_empty()
}

/// The steps of the left column: their summary lines and check marks follow the model (a typed
/// block, a cut, the plan settings, a size that is no number), the header line follows the rough,
/// a click on a header opens that step and closes the others, and a closed step builds no
/// controls.
fn planner_steps_summary(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(window) = open_planner(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    ctx.expect(
        model.get_open_step() == 0
            && model.get_step_done().row_count() == 4
            && model.get_step_summary().row_count() == 4
            && model.get_step_error().row_count() == 4,
        "steps-start",
        format!(
            "a fresh planner should open step 0 with four entries per step list, not step {} / {} done / {} summaries / {} errors",
            model.get_open_step(),
            model.get_step_done().row_count(),
            model.get_step_summary().row_count(),
            model.get_step_error().row_count()
        ),
    );
    ctx.wait_for(
        "the Rough step asks for a shape and a size",
        Duration::from_secs(5),
        || !step_done(&model, 0) && step_summary(&model, 0).starts_with("Pick a shape"),
    );

    // A typed block: the Rough step is done and sums the block up, the header line names it.
    model.invoke_set_base(0);
    model.set_rough_x("40".into());
    model.set_rough_y("30".into());
    model.set_rough_z("25".into());
    model.invoke_base_field_committed();
    let sized = ctx.wait_for(
        "the Rough step sums up the block",
        Duration::from_secs(10),
        || step_done(&model, 0) && step_summary(&model, 0).starts_with("Block "),
    );
    if sized {
        ctx.expect(
            model.get_rough_subtitle().contains("block"),
            "steps-subtitle",
            format!(
                "the header line {:?} does not name the block",
                model.get_rough_subtitle()
            ),
        );
    }

    // A size that is no number takes the check back; the block comes back with the number.
    model.set_rough_x("abc".into());
    model.invoke_base_field_committed();
    ctx.wait_for(
        "the Rough step loses its check for a size that is no number",
        Duration::from_secs(10),
        || !step_done(&model, 0),
    );
    model.set_rough_x("40".into());
    model.invoke_base_field_committed();
    ctx.wait_for(
        "the Rough step is done again",
        Duration::from_secs(10),
        || step_done(&model, 0),
    );

    // Shape cuts: the count follows the model.
    model.invoke_add_cut(0);
    ctx.wait_for(
        "the Shape Cuts step counts the cut",
        Duration::from_secs(5),
        || step_summary(&model, 2) == "1 cut",
    );
    model.invoke_remove_cut(0);
    ctx.wait_for(
        "the Shape Cuts step has no cut again",
        Duration::from_secs(5),
        || step_summary(&model, 2) == "No cuts yet",
    );

    // Plan settings: the caps and the candidate set, and the step is never open to complaint.
    model.set_max_designs(2);
    model.set_max_stones(0);
    model.set_use_filter(false);
    ctx.wait_for(
        "the Plan Settings step names the caps and the whole library",
        Duration::from_secs(5),
        || {
            let line = step_summary(&model, 3);
            line.starts_with("Up to 2 designs") && line.contains("whole library")
        },
    );
    ctx.expect(
        step_done(&model, 3),
        "steps-settings-done",
        "the Plan Settings step is not done",
    );

    step_headers(ctx, &window, &model);
    ctx.check_health("planner steps");
}

/// A number field of the left column, the text to type into it and where the planner keeps it.
struct Typed {
    label: &'static str,
    value: &'static str,
    read: fn(&RoughPlanModel<'_>) -> SharedString,
}

// What the planner holds for each of the eight fields.
fn rough_x(model: &RoughPlanModel<'_>) -> SharedString {
    model.get_rough_x()
}

fn rough_y(model: &RoughPlanModel<'_>) -> SharedString {
    model.get_rough_y()
}

fn rough_z(model: &RoughPlanModel<'_>) -> SharedString {
    model.get_rough_z()
}

fn carat(model: &RoughPlanModel<'_>) -> SharedString {
    model.get_weighed_ct()
}

fn saw_kerf(model: &RoughPlanModel<'_>) -> SharedString {
    model.get_kerf_mm()
}

fn allowance(model: &RoughPlanModel<'_>) -> SharedString {
    model.get_allowance_mm()
}

fn rough_skin(model: &RoughPlanModel<'_>) -> SharedString {
    model.get_skin_mm()
}

fn min_width(model: &RoughPlanModel<'_>) -> SharedString {
    model.get_min_width_mm()
}

/// Brings the field called `label` into view, types `text` over it and presses Enter; a step
/// that fails is the finding `planner-field`.
fn enter_text(
    ctx: &mut Ctx<'_>,
    window: &RoughPlannerWindow,
    label: &'static str,
    text: &str,
) -> Option<Credit> {
    // A text field is not clickable, so it has to be named by its role.
    let control = Control::named(label)
        .role(AccessibleRole::TextInput)
        .in_window(SecondaryWindow::RoughPlanner);
    // The first scroll area of the planner window is its left column.
    let typed = driving::scroll_to(ctx.app, "ScrollView", control)
        .and_then(|()| driving::focus_field(ctx.app, control))
        .and_then(|()| driving::type_into(ctx.app, control, text));
    match typed {
        Ok(credit) => {
            driving::stroke(window.window(), Key::Return);
            Some(credit)
        }
        Err(why) => {
            ctx.expect(false, "planner-field", why);
            None
        }
    }
}

/// Types `field.value` with Enter, checks that the model and `effect` follow, and types the old
/// text again. The fields of a step exist only while its step is open.
fn type_and_restore(
    ctx: &mut Ctx<'_>,
    window: &RoughPlannerWindow,
    field: &Typed,
    effect: &dyn Fn() -> bool,
) {
    let model = window.global::<RoughPlanModel>();
    let before = (field.read)(&model);
    ctx.expect(
        before.as_str() != field.value,
        "planner-field",
        format!("{:?} already holds {:?}", field.label, field.value),
    );
    let Some(credit) = enter_text(ctx, window, field.label, field.value) else {
        return;
    };
    ctx.wait_for(
        &format!("the planner follows {:?}", field.label),
        Duration::from_secs(10),
        || (field.read)(&model) == field.value && effect(),
    );
    let held = (field.read)(&model);
    let problem = typed_problem(&TypedField {
        label: field.label,
        before: &before,
        typed: field.value,
        model: &held,
        effect: effect(),
    });
    let follows = problem.is_none();
    if let Some(why) = problem {
        ctx.expect(false, "planner-field-follows", why);
    }
    credit.judge(follows);

    let Some(restored) = enter_text(ctx, window, field.label, &before) else {
        return;
    };
    let back = ctx.wait_for(
        &format!("{:?} holds its old text again", field.label),
        Duration::from_secs(10),
        || (field.read)(&model) == before,
    );
    restored.judge(back);
}

/// The three sizes of the block and the weighed carat: each is named by the line or the check
/// that follows it. The block has no weighed carat afterwards.
fn type_the_size_fields(
    ctx: &mut Ctx<'_>,
    window: &RoughPlannerWindow,
    model: &RoughPlanModel<'_>,
) {
    let x = Typed {
        label: "Rough X (mm)",
        value: "41",
        read: rough_x,
    };
    type_and_restore(ctx, window, &x, &|| {
        step_summary(model, 0).starts_with("Block 41 ")
    });
    let y = Typed {
        label: "Rough Y (mm)",
        value: "31",
        read: rough_y,
    };
    type_and_restore(ctx, window, &y, &|| step_summary(model, 0).contains(" 31 "));
    let z = Typed {
        label: "Rough Z (mm)",
        value: "26",
        read: rough_z,
    };
    type_and_restore(ctx, window, &z, &|| step_summary(model, 0).contains(" 26 mm"));
    let weighed = Typed {
        label: "Carat (ct)",
        value: "90",
        read: carat,
    };
    type_and_restore(ctx, window, &weighed, &|| model.get_weight_check_level() != 0);
    model.set_weighed_ct("".into());
    model.invoke_base_field_committed();
}

/// The four losses: they have no callback, Plan reads the model.
fn type_the_loss_fields(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow) {
    let fields = [
        Typed {
            label: "Saw Kerf (mm)",
            value: "0.35",
            read: saw_kerf,
        },
        Typed {
            label: "Allowance / Side (mm)",
            value: "0.25",
            read: allowance,
        },
        Typed {
            label: "Rough Skin (mm)",
            value: "0.15",
            read: rough_skin,
        },
        Typed {
            label: "Min Girdle Width (mm)",
            value: "1.25",
            read: min_width,
        },
    ];
    for field in &fields {
        type_and_restore(ctx, window, field, &|| true);
    }
}

/// The headers: Plan Settings opens (its controls exist now, the Rough step's do not), the same
/// header closes it, and the Rough header opens the first step again.
fn step_headers(ctx: &mut Ctx<'_>, window: &RoughPlannerWindow, model: &RoughPlanModel<'_>) {
    ctx.expect(
        on_screen(window, "Rough X (mm)") && !on_screen(window, "Most Designs per Layout"),
        "steps-body-of-open-step",
        "step 0 should build its fields and the closed Plan Settings step none",
    );
    type_the_size_fields(ctx, window, model);
    ctx.expect(
        press_step_header(window, "Plan Settings") && model.get_open_step() == 3,
        "steps-open-by-header",
        format!(
            "a press on the Plan Settings header left step {} open",
            model.get_open_step()
        ),
    );
    ctx.expect(
        on_screen(window, "Most Designs per Layout") && !on_screen(window, "Rough X (mm)"),
        "steps-body-follows-open-step",
        "the opened Plan Settings step should build its controls and the closed Rough step none",
    );
    // The four losses fields sit behind the Losses "Edit" link.
    model.set_losses_open(true);
    pump(200);
    type_the_loss_fields(ctx, window);
    ctx.sweep_secondary(SecondaryWindow::RoughPlanner, "plan settings step open");
    ctx.expect(
        press_step_header(window, "Plan Settings") && model.get_open_step() == -1,
        "steps-close-by-header",
        format!(
            "a second press on the open step's header left step {} open",
            model.get_open_step()
        ),
    );
    ctx.expect(
        press_step_header(window, "Rough") && model.get_open_step() == 0,
        "steps-reopen-rough",
        format!(
            "a press on the Rough header left step {} open",
            model.get_open_step()
        ),
    );
    ctx.sweep_secondary(SecondaryWindow::RoughPlanner, "rough step open");
}
