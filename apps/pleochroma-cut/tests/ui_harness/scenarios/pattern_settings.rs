//! Scenarios: every setting of the Color Pattern window reaches the pattern, each as one undo
//! step.

use super::{
    Scenario, existing_install,
    pattern_layers::layer_id,
    secondary_windows::{secondary_windows_pattern::drain_undo, wait_open},
};
use crate::support::{Ctx, SecondaryWindow, app::pump, effects::Credit};
use pleochroma_cut::{
    ColorPatternModel,
    harness_effects::judges::undo::{Seen, UndoStep},
    harness_support,
};
use slint::{ComponentHandle, Model};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "each_pattern_setting_is_one_undo_step",
        seed: existing_install,
        run: each_setting,
    }]
}

/// Runs `act`, which drives the callback `name`, and one Undo: `shows` says whether the value
/// that `act` sets is there.
fn one_step(
    ctx: &mut Ctx<'_>,
    model: &ColorPatternModel<'_>,
    name: &str,
    act: impl Fn(),
    shows: impl Fn() -> bool,
) {
    drain_undo(ctx, model);
    let credit = Credit::callback(&format!("ColorPatternModel.{name}"));
    let shown_before = shows();
    act();
    pump(200);
    let after = Seen {
        shown: shows(),
        can_undo: model.get_can_undo(),
    };
    model.invoke_undo();
    pump(200);
    let undone = Seen {
        shown: shows(),
        can_undo: model.get_can_undo(),
    };
    let step = UndoStep {
        shown_before,
        after,
        undone,
    };
    let problem = step.problem(name);
    let held = problem.is_none();
    ctx.expect(held, "pattern-setting", problem.unwrap_or_default());
    credit.judge(held);
}

/// The Size slider and the first parameter slider of the selected layer.
fn sliders(ctx: &mut Ctx<'_>, model: &ColorPatternModel<'_>) {
    let (min, max) = (model.get_size_min(), model.get_size_max());
    let step = model.get_size_step();
    let quarter = (max - min).mul_add(0.25, min).round();
    let size = if (quarter - model.get_size_value()).abs() < step {
        quarter + step
    } else {
        quarter
    };
    one_step(
        ctx,
        model,
        "size_changed",
        || model.invoke_size_changed(size),
        || (model.get_size_value() - size).abs() < 0.01,
    );

    let Some(row) = model.get_param_rows().row_data(0) else {
        ctx.expect(
            false,
            "pattern-setting",
            "the selected layer has no parameter row",
        );
        return;
    };
    let end = if row.max - row.value > 2.0 * row.step {
        row.max
    } else {
        row.min
    };
    let target = f32::midpoint(row.value, end);
    one_step(
        ctx,
        model,
        "param_changed",
        || model.invoke_param_changed(0, target),
        || {
            model
                .get_param_rows()
                .row_data(0)
                .is_some_and(|now| (now.value - target).abs() <= now.step)
        },
    );
}

/// The shape, the axis with its Tilt and Turn, the size rule and the softness.
fn toolbar(ctx: &mut Ctx<'_>, model: &ColorPatternModel<'_>) {
    let shape = i32::from(model.get_shape_index() == 0);
    one_step(
        ctx,
        model,
        "shape_changed",
        || model.invoke_shape_changed(shape),
        || model.get_shape_index() == shape,
    );
    one_step(
        ctx,
        model,
        "axis_changed",
        || model.invoke_axis_changed(1),
        || model.get_axis_index() == 1,
    );
    // Choosing Custom for a pattern on the table normal is no undo step, so it stays.
    model.invoke_axis_changed(3);
    pump(200);
    one_step(
        ctx,
        model,
        "tilt_turn_changed",
        || model.invoke_tilt_turn_changed(20.0, 30.0),
        || {
            (model.get_tilt_deg() - 20.0).abs() < 0.01
                && (model.get_turn_deg() - 30.0).abs() < 0.01
        },
    );
    one_step(
        ctx,
        model,
        "scale_mode_changed",
        || model.invoke_scale_mode_changed(false),
        || !model.get_scales_with_stone(),
    );
    one_step(
        ctx,
        model,
        "softness_changed",
        || model.invoke_softness_changed(0.5),
        || (model.get_softness() - 0.5).abs() < 0.01,
    );
}

/// The seeded pattern with its top layer selected: each setting changes it and one Undo takes
/// the change back.
fn each_setting(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let opened = wait_open(SecondaryWindow::ColorPattern, true, 10);
    ctx.expect(
        opened,
        "pattern-opens",
        "the Color Pattern window did not open",
    );
    let Some(window) = harness_support::color_pattern_window().filter(|_| opened) else {
        return;
    };
    pump(300);
    let model = window.global::<ColorPatternModel>();
    model.invoke_select_layer(layer_id(&model, 0));
    pump(200);
    sliders(ctx, &model);
    toolbar(ctx, &model);
    model.invoke_cancel();
    pump(200);
    ctx.check_health("the settings of the Color Pattern window");
}
