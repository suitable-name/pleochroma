//! Scenarios: the wired Tier forms. A clicked segment holds the keyboard, a typed value stays with
//! its choice, and the concave form fits, judges and saves by the parser.

use super::super::existing_install;
use super::{
    super::design_helpers::{
        ANGLE_FIELD, TALL_WINDOW, advanced_mode, open_tier_form, text_field, type_into,
    },
    Scenario, press_for, tile_on,
};
use crate::support::{
    Ctx, HarnessApp,
    app::{MINIMUM_SIZE, pump},
    driving,
};
use pleochroma_cut::{EditorModel, MainWindow, harness_routes::control::Control};
use slint::{ComponentHandle, Model, platform::Key};
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "tab_goes_on_from_a_clicked_segment",
            seed: existing_install,
            run: tab_goes_on_from_a_clicked_segment,
        },
        Scenario {
            name: "text_typed_for_the_old_choice_is_not_moved_to_the_new_one",
            seed: existing_install,
            run: text_typed_for_the_old_choice_is_not_moved_to_the_new_one,
        },
        Scenario {
            name: "the_three_position_fields_fit_the_narrowest_window",
            seed: existing_install,
            run: the_three_position_fields_fit_the_narrowest_window,
        },
        Scenario {
            name: "a_concave_form_is_ready_only_when_the_parser_takes_it_in_the_app",
            seed: existing_install,
            run: a_concave_form_is_ready_only_when_the_parser_takes_it,
        },
        Scenario {
            name: "each_tool_tile_saves_its_own_code",
            seed: existing_install,
            run: each_tool_tile_saves_its_own_code,
        },
    ]
}

/// The value of the text field labelled `label`, `None` when it is not shown.
fn value_of(app: &HarnessApp, label: &str) -> Option<String> {
    app.main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .and_then(|field| field.accessible_value())
        .map(|text| text.to_string())
}

/// Whether the button labelled `label` is on, `None` when it is not shown.
fn button_on(app: &HarnessApp, label: &str) -> Option<bool> {
    app.main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Button))
        .and_then(|button| button.accessible_enabled())
}

fn shown(app: &HarnessApp, label: &str) -> bool {
    !app.main_view().by_label(label).is_empty()
}

/// The Tier form in the Advanced interface.
fn open_advanced_form(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = open_tier_form(ctx)?;
    advanced_mode(&ui);
    Some(ui)
}

/// Tab after a click on a segment goes on from that segment.
fn tab_goes_on_from_a_clicked_segment(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_advanced_form(ctx) else {
        return;
    };
    // A new tier, so the value field starts empty.
    ui.global::<EditorModel>().invoke_begin_new_tier(false);
    pump(300);
    let name = ctx
        .app
        .main_view()
        .by_label("Facet Name")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput));
    let focused = name.is_some_and(|name| {
        name.invoke_accessible_default_action();
        pump(150);
        true
    });
    let segment = Control::named("Exact Scale Value");
    let clicked = driving::pointer_press(ctx.app, segment);
    pump(200);
    // Depth, Girdle and Table follow Scale; one more Tab reaches the value field.
    for _ in 0..4 {
        driving::stroke(ui.window(), Key::Tab);
    }
    for key in ["0", ".", "5"] {
        driving::stroke(ui.window(), key);
    }
    let value = value_of(ctx.app, "Exact Scale Value");
    let reached = value.as_deref() == Some("0.5");
    let unpressed = clicked.map(|credit| credit.judge(reached)).err();
    ctx.expect(
        focused && unpressed.is_none() && reached,
        "tab-from-segment",
        format!("name {focused}, segment problem {unpressed:?}, value field {value:?}"),
    );
    ctx.check_health("tab from a clicked segment");
}

/// A value typed and not entered is saved for the choice it was typed for.
fn text_typed_for_the_old_choice_is_not_moved_to_the_new_one(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_advanced_form(ctx) else {
        return;
    };
    let segment = Control::named("Exact Scale Value");
    let picked = driving::pointer_press(ctx.app, segment);
    pump(300);
    let scale_shown = value_of(ctx.app, "Exact Scale Value").is_some();
    let unpicked = picked.map(|credit| credit.judge(scale_shown)).err();
    let typed = type_into(ctx, text_field("Exact Scale Value"), "0.9");
    let segment = Control::named("Cut to Depth (mm)");
    let switched = driving::pointer_press(ctx.app, segment);
    pump(500);
    let depth = value_of(ctx.app, "Value in Millimeters");
    let unswitched = switched.map(|credit| credit.judge(depth.is_some())).err();
    let editor = ui.global::<EditorModel>();
    let saved = editor
        .get_tiers()
        .row_data(0)
        .map(|row| (row.constraint_kind, row.constraint_text.to_string()));
    ctx.expect(
        unpicked.is_none()
            && typed
            && unswitched.is_none()
            && saved == Some((2, "0.9".to_owned())),
        "old-value-saved",
        format!("click problems {unpicked:?}/{unswitched:?}, typed {typed}, design {saved:?}"),
    );
    ctx.expect(
        depth.as_deref() == Some("") && editor.get_tier_form_error().is_empty(),
        "new-choice-empty",
        format!("depth {depth:?}, error {:?}", editor.get_tier_form_error()),
    );
    ctx.check_health("value saved before the choice");
}

/// X, Y and Z of the concave form stay inside the panel.
fn the_three_position_fields_fit_the_narrowest_window(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    ui.global::<EditorModel>().invoke_add_concave_tier();
    pump(300);
    for width in [MINIMUM_SIZE.0, TALL_WINDOW.0] {
        ctx.app.set_size(width, TALL_WINDOW.1);
        pump(400);
        let view = ctx.app.main_view();
        let edge = view
            .by_label("Concave tier form")
            .first()
            .map(|panel| panel.absolute_position().x + panel.size().width);
        let boxes: Vec<(f32, f32)> = ["X", "Y", "Z"]
            .iter()
            .filter_map(|axis| {
                view.by_label(&format!("Position {axis}, Tool Displacement"))
                    .first()
                    .map(|field| (field.absolute_position().x, field.size().width))
            })
            .collect();
        let fits = edge.is_some_and(|edge| {
            boxes.len() == 3
                && boxes.iter().all(|(left, own)| {
                    left + own <= edge - 16.0 && *own >= 60.0 && (own - boxes[0].1).abs() <= 1.0
                })
        });
        ctx.expect(
            fits,
            "position-fields-fit",
            format!("at {width} px: fields {boxes:?}, panel edge {edge:?}"),
        );
    }
    ctx.check_health("position fields");
}

/// Starts a concave tier and types its angle and indices.
fn start_concave_tier(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    ui.global::<EditorModel>().invoke_add_concave_tier();
    pump(300);
    type_into(ctx, ANGLE_FIELD, "-42") && type_into(ctx, text_field("Index Positions"), "0, 24")
}

/// "Add Concave Tier" is on only for a form the parser takes, and the form says why not.
fn a_concave_form_is_ready_only_when_the_parser_takes_it(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let add = "Add Concave Tier";
    let missing = "Not ready to add: D/W is required.";
    let typed = start_concave_tier(ctx, &ui);
    ctx.expect(
        typed && button_on(ctx.app, add) == Some(false) && shown(ctx.app, missing),
        "diameter-missing",
        format!("typed {typed}, button {:?}", button_on(ctx.app, add)),
    );
    let filled = type_into(ctx, text_field("D/W, Tool Diameter over Girdle Width"), "0.25");
    ctx.expect(
        filled && button_on(ctx.app, add) == Some(true) && !shown(ctx.app, missing),
        "complete",
        format!("button {:?}", button_on(ctx.app, add)),
    );
    let cone = press_for(ctx, Control::named("Cone (CON)"), 200, || {
        button_on(ctx.app, add) == Some(false)
    });
    ctx.expect(
        cone.is_ok(),
        "cone-needs-angle",
        format!("press {cone:?}, button {:?}", button_on(ctx.app, add)),
    );
    let saved = press_for(ctx, Control::named("Cylinder (CYL)"), 0, || {
        button_on(ctx.app, add) == Some(true)
    })
    .and_then(|()| {
        press_for(ctx, Control::named(add), 400, || {
            shown(ctx.app, "Save Concave Tier")
        })
    });
    let cleared = type_into(ctx, ANGLE_FIELD, "");
    ctx.expect(
        saved.is_ok() && cleared && shown(ctx.app, "Not ready to save: Angle is required."),
        "saved-tier-without-angle",
        format!("saved {saved:?}, cleared {cleared}"),
    );
    ctx.check_health("concave form readiness");
}

/// Each tool tile writes its own code into the design.
fn each_tool_tile_saves_its_own_code(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    for (tile, code, takes_angle) in [
        ("Cylinder (CYL)", "CYL", false),
        ("Cone (CON)", "CON", true),
        ("Circle (CIR)", "CIR", false),
        ("Disc (DSC)", "DSC", true),
        ("Sphere (SPH)", "SPH", false),
    ] {
        let mut filled = start_concave_tier(ctx, &ui)
            && type_into(ctx, text_field("D/W, Tool Diameter over Girdle Width"), "0.25");
        let picked = if filled {
            press_for(ctx, Control::named(tile), 0, || tile_on(ctx.app, tile))
        } else {
            Err("the concave form was not filled".to_owned())
        };
        filled &= picked.is_ok();
        if takes_angle {
            filled &= type_into(ctx, text_field("Tool Angle, Included Angle in Degrees"), "60");
        }
        let added = if filled {
            let add = Control::named("Add Concave Tier");
            press_for(ctx, add, 400, || {
                editor
                    .invoke_concave_form_data(editor.get_selected_tier_index())
                    .tool
                    == code
            })
        } else {
            picked.and_then(|()| Err("the tool angle was not typed".to_owned()))
        };
        let saved = editor
            .invoke_concave_form_data(editor.get_selected_tier_index())
            .tool;
        ctx.expect(
            added.is_ok() && saved == code,
            "tool-code",
            format!("{tile}: added {added:?}, the design has {saved:?}"),
        );
    }
    ctx.check_health("tool codes");
}
