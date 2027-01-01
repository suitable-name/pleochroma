//! Scenarios: the Color Pattern window's "Start From" gallery under the pointer and the keys, in
//! the wired window with the real library behind it.

use super::{
    Scenario, existing_install,
    pattern_presets::{has_tile, opened_window, restart_seeded},
};
use crate::support::{
    Ctx, SecondaryWindow,
    app::pump,
    driving, effects::Credit,
};
use pleochroma_cut::{ColorPatternModel, ColorPatternWindow, harness_routes::control::Control, harness_support};
use pleochroma_cut_ui_units::{keys, type_text};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle};

/// How long an answer of the library is waited for.
const ANSWER_BOUND: Duration = Duration::from_secs(15);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_click_on_a_tiles_name_picks_it",
            seed: existing_install,
            run: a_click_on_a_tiles_name_picks_it,
        },
        Scenario {
            name: "a_built_in_preset_offers_no_delete",
            seed: existing_install,
            run: a_built_in_preset_offers_no_delete,
        },
        Scenario {
            name: "the_delete_question_is_in_view_in_a_small_window",
            seed: existing_install,
            run: the_delete_question_is_in_view,
        },
        Scenario {
            name: "a_saved_preset_is_deleted_only_after_the_answer",
            seed: existing_install,
            run: a_saved_preset_is_deleted_only_after_the_answer,
        },
        Scenario {
            name: "escape_closes_the_name_field_and_then_the_gallery",
            seed: existing_install,
            run: escape_closes_the_field_and_then_the_gallery,
        },
    ]
}

/// Saves the current layers as `name` from the open gallery.
pub(super) fn save_named_preset(ctx: &mut Ctx<'_>, window: &ColorPatternWindow, name: &str) -> bool {
    let model = window.global::<ColorPatternModel>();
    if !ctx.wait_for("the open gallery has a finished pattern to save", ANSWER_BOUND, || {
        window.window().is_visible()
            && model.get_gallery_open()
            && !model.get_preset_busy()
            && !model.get_solving_colors()
            && model.get_save_refusal().is_empty()
    }) {
        return false;
    }
    model.invoke_save_preset();
    if !ctx.wait_for("the preset name field is open", ANSWER_BOUND, || model.get_preset_naming()) {
        return false;
    }
    keys(window, "Ctrl+A");
    type_text(window, name);
    pump(100);
    if !ctx.expect(
        model.get_preset_name() == name,
        "pattern-preset-name",
        format!("the name field reads {:?}, expected {name:?}", model.get_preset_name()),
    ) {
        return false;
    }
    let mark = harness_support::message_mark();
    let callback = Credit::callback("ColorPatternModel.preset_name_committed");
    let save = Control::named("Save")
        .role(AccessibleRole::Button)
        .inside_component("PatternGallery")
        .in_window(SecondaryWindow::ColorPattern);
    let credit = match driving::press(ctx.app, save) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "pattern-preset-save", why),
    };
    let sentence = format!("Saved the preset '{name}'.");
    let answered = ctx.wait_for("the preset write answers in the gallery", ANSWER_BOUND, || {
        !model.get_preset_busy()
            && (has_tile(&model, name, name) || !model.get_preset_name_problem().is_empty())
    });
    let saved = answered && !model.get_preset_naming() && has_tile(&model, name, name)
        && harness_support::messages_since(mark).iter().any(|message| {
            message.kind == "success" && message.text == sentence
        });
    callback.judge(saved);
    credit.judge(saved);
    ctx.expect(
        saved,
        "pattern-preset-saved",
        format!("{name:?}: {:?}, {:?}", model.get_preset_name_problem(), harness_support::messages_since(mark)),
    )
}

/// After every form of the gallery one Escape does one step, and the keyboard is back on the
/// tile that was used last.
fn escape_closes_the_field_and_then_the_gallery(ctx: &mut Ctx<'_>) {
    let Some(window) = open_gallery(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    if !tab_to(ctx, &window, "Save Current...") {
        return;
    }
    keys(&window, "Space");
    pump(300);
    if !ctx.expect(model.get_preset_naming(), "pattern-name-open", "Space did not open the name field") {
        return;
    }
    keys(&window, "Escape");
    pump(150);
    if !ctx.expect(
        !model.get_preset_naming() && model.get_gallery_open() && window.window().is_visible(),
        "pattern-escape-name",
        "the first Escape did not leave the gallery open with its name field closed",
    ) {
        return;
    }
    keys(&window, "Escape");
    pump(300);
    if !ctx.expect(
        !model.get_gallery_open() && window.window().is_visible(),
        "pattern-escape-twice",
        "the second Escape did not close only the gallery",
    ) {
        return;
    }

    model.invoke_open_gallery();
    pump(400);
    if !save_named_preset(ctx, &window, "A") || !save_named_preset(ctx, &window, "B") {
        return;
    }
    // C has one layer more, so its pick can be told apart.
    model.invoke_add_zone(1);
    pump(300);
    let with_c = model.get_zone_rows().row_count();
    if !save_named_preset(ctx, &window, "C") {
        return;
    }
    model.invoke_undo();
    pump(300);
    if !tab_to(ctx, &window, "B") {
        return;
    }
    keys(&window, "Delete");
    pump(300);
    let Some(delete) = button(ctx, "Delete") else {
        return;
    };
    let size = delete.size();
    press_at(&window, point(&delete, size.width / 2.0, size.height / 2.0));
    if !ctx.wait_for("the deleted preset is gone", ANSWER_BOUND, || {
        !model.get_preset_busy() && !has_tile(&model, "B", "B")
    }) {
        return;
    }
    pump(150);
    pump(150);
    keys(&window, "Space");
    pump(300);
    let picked = model.get_zone_rows().row_count();
    ctx.expect(
        !model.get_gallery_open() && picked == with_c,
        "pattern-home-after-delete",
        format!("Space picked a pattern of {picked} rows, C has {with_c}"),
    );
    model.invoke_cancel();
    pump(200);
    model.invoke_discard_confirmed();
    pump(300);
    ctx.check_health("Escape and the keyboard in the gallery");
}

/// The pattern window, with the gallery open.
fn open_gallery(ctx: &mut Ctx<'_>) -> Option<ColorPatternWindow> {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let window = opened_window(ctx)?;
    pump(300);
    window.global::<ColorPatternModel>().invoke_open_gallery();
    pump(400);
    Some(window)
}

/// The button `label` of the pattern window; `None` records the finding.
fn button(ctx: &mut Ctx<'_>, label: &str) -> Option<ElementHandle> {
    let found = Ctx::secondary_view(SecondaryWindow::ColorPattern)
        .and_then(|view| view.find_role(AccessibleRole::Button, label).ok());
    ctx.expect(
        found.is_some(),
        "pattern-gallery-button",
        format!("the button '{label}' is not showing"),
    );
    found
}

/// The pointer at `dx`, `dy` from the top left corner of `element`.
fn point(element: &ElementHandle, dx: f32, dy: f32) -> LogicalPosition {
    let at = element.absolute_position();
    LogicalPosition::new(at.x + dx, at.y + dy)
}

fn hover(window: &ColorPatternWindow, position: LogicalPosition) {
    window
        .window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    pump(200);
}

fn press_at(window: &ColorPatternWindow, position: LogicalPosition) {
    hover(window, position);
    let button = PointerEventButton::Left;
    window
        .window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    window
        .window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    pump(300);
}

/// Tabs until the tile `label` has the keyboard.
fn tab_to(ctx: &mut Ctx<'_>, window: &ColorPatternWindow, label: &str) -> bool {
    for _ in 0..40 {
        let held = Ctx::secondary_view(SecondaryWindow::ColorPattern)
            .and_then(|view| view.find_role(AccessibleRole::Button, label).ok())
            .is_some_and(|element| harness_support::focus_is_in(window.window(), &element));
        if held {
            return true;
        }
        keys(window, "Tab");
        pump(50);
    }
    ctx.expect(
        false,
        "pattern-gallery-focus",
        format!("Tab never reached the tile '{label}'"),
    )
}

/// Saves the preset "Mine" from the open gallery and opens the gallery again.
fn save_mine(ctx: &mut Ctx<'_>, window: &ColorPatternWindow) -> bool {
    save_named_preset(ctx, window, "Mine")
}

fn a_click_on_a_tiles_name_picks_it(ctx: &mut Ctx<'_>) {
    let Some(window) = open_gallery(ctx) else {
        return;
    };
    let Some(banded) = button(ctx, "Banded") else {
        return;
    };
    let size = banded.size();
    press_at(&window, point(&banded, size.width / 2.0, size.height - 10.0));
    let model = window.global::<ColorPatternModel>();
    ctx.expect(
        !model.get_gallery_open()
            && model.get_can_undo()
            && model.get_zone_rows().row_count() == 5,
        "pattern-tile-name-picks",
        "a press on the name of the Banded tile did not put the template in place",
    );
    model.invoke_cancel();
    pump(200);
    model.invoke_discard_confirmed();
    pump(300);
    ctx.check_health("a press on a tile's name");
}

fn a_built_in_preset_offers_no_delete(ctx: &mut Ctx<'_>) {
    let Some(window) = open_gallery(ctx) else {
        return;
    };
    if !save_mine(ctx, &window) || !tab_to(ctx, &window, "Ametrine") {
        return;
    }
    let mark = harness_support::message_mark();
    keys(&window, "Delete");
    pump(300);
    let model = window.global::<ColorPatternModel>();
    let said = harness_support::messages_since(mark);
    ctx.expect(
        model.get_preset_delete_prompt().is_empty()
            && said
                .iter()
                .all(|message| message.window != "ColorPatternWindow"),
        "pattern-built-in-delete",
        format!("Delete on Ametrine said {said:?}"),
    );
    let Some(mine) = button(ctx, "Mine") else {
        return;
    };
    let size = mine.size();
    hover(&window, point(&mine, size.width / 2.0, size.height / 2.0));
    let Some(cross) = button(ctx, "Delete preset Mine") else {
        return;
    };
    ctx.expect(
        cross.accessible_enabled() == Some(true),
        "pattern-saved-cross",
        "the cross of a saved preset is off under the pointer",
    );
    model.invoke_close_gallery();
    model.invoke_cancel();
    pump(300);
    ctx.check_health("a built-in preset offers no delete");
}

/// Whether the button `label` lies inside a 640 px high window, above its last 12 px.
fn button_is_in_view(ctx: &mut Ctx<'_>, label: &str) {
    let control = Control::named(label)
        .role(AccessibleRole::Button)
        .inside_component("PatternGallery");
    let Some(element) = Ctx::secondary_view(SecondaryWindow::ColorPattern)
        .and_then(|view| control.find_all(&view).into_iter().next())
    else {
        ctx.expect(false, "pattern-delete-bar-in-view", format!("the delete bar's {label} is missing"));
        return;
    };
    let bottom = element.absolute_position().y + element.size().height;
    ctx.expect(
        bottom <= 640.0 - 12.0,
        "pattern-delete-bar-in-view",
        format!("'{label}' ends at {bottom} px of a 640 px high window"),
    );
}

fn the_delete_question_is_in_view(ctx: &mut Ctx<'_>) {
    if !restart_seeded(ctx, harness_support::seed_color_pattern_presets) {
        return;
    }
    let Some(window) = open_gallery(ctx) else {
        return;
    };
    window
        .window()
        .set_size(slint::LogicalSize::new(960.0, 640.0));
    pump(300);
    window.window().dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(480.0, 320.0),
        delta_x: 0.0,
        delta_y: -2000.0,
    });
    pump(600);
    let model = window.global::<ColorPatternModel>();
    model.invoke_preset_delete("Broken".into());
    pump(300);
    button_is_in_view(ctx, "Delete");
    button_is_in_view(ctx, "Cancel");
    let cancel = Control::element("PatternGallery::question_close");
    let safe_focus = Ctx::secondary_view(SecondaryWindow::ColorPattern).is_some_and(|view| {
        cancel.find_all(&view).iter().any(|element| harness_support::focus_is_in(window.window(), element))
    });
    ctx.expect(
        safe_focus,
        "pattern-delete-bar-keyboard",
        "the delete bar's Cancel does not hold the keyboard",
    );
    keys(&window, "Space");
    pump(300);
    ctx.expect(
        model.get_preset_delete_prompt().is_empty()
            && has_tile(&model, "Broken (unreadable)", "Broken"),
        "pattern-delete-bar-space",
        "Space did not close the question with the preset kept",
    );
    model.invoke_close_gallery();
    model.invoke_cancel();
    pump(300);
    ctx.check_health("the delete question in a small window");
}

fn a_saved_preset_is_deleted_only_after_the_answer(ctx: &mut Ctx<'_>) {
    let Some(window) = open_gallery(ctx) else {
        return;
    };
    if !save_mine(ctx, &window) {
        return;
    }
    let model = window.global::<ColorPatternModel>();
    let kept = |ctx: &mut Ctx<'_>, after: &str| {
        ctx.expect(
            has_tile(&model, "Mine", "Mine"),
            "pattern-preset-kept",
            format!("the preset was gone after {after}"),
        )
    };
    let Some(mine) = button(ctx, "Mine") else {
        return;
    };
    let size = mine.size();
    hover(&window, point(&mine, size.width / 2.0, size.height / 2.0));
    let Some(cross) = button(ctx, "Delete preset Mine") else {
        return;
    };
    press_at(&window, point(&cross, 9.0, 9.0));
    if !kept(ctx, "the cross") {
        return;
    }
    keys(&window, "Escape");
    pump(300);
    if !kept(ctx, "Escape") || !tab_to(ctx, &window, "Mine") {
        return;
    }
    keys(&window, "Delete");
    pump(300);
    if !kept(ctx, "the Delete key") {
        return;
    }
    let Some(delete) = button(ctx, "Delete") else {
        return;
    };
    let size = delete.size();
    press_at(&window, point(&delete, size.width / 2.0, size.height / 2.0));
    ctx.wait_for("the deleted preset is gone", ANSWER_BOUND, || {
        !model.get_preset_busy() && !has_tile(&model, "Mine", "Mine")
    });
    model.invoke_close_gallery();
    model.invoke_cancel();
    pump(300);
    ctx.check_health("a preset is deleted after the answer");
}
