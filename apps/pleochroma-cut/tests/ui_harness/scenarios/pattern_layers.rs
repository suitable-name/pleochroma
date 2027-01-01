//! Scenarios: the layer list of the Color Pattern window. A name that is still in its field is
//! applied before every action, a layer is named by what it is when it is renamed, moved and
//! dragged, and no menu outlives its window.

use super::{Scenario, existing_install, pattern_presets::opened_window};
use crate::support::{Ctx, ElementHandle, SecondaryWindow, app::pump, driving, effects::Credit};
use pleochroma_cut::{
    ColorPatternModel, ColorPatternWindow, KeyboardModel, PreferencesModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_cut_ui_units::{keys, type_text};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{PointerEventButton, WindowEvent},
    private_unstable_api::re_exports::WindowInner,
};
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "every_action_applies_an_open_rename_first",
            seed: existing_install,
            run: every_action_applies_an_open_rename_first,
        },
        Scenario {
            name: "a_rename_stays_with_its_layer_through_a_reorder_and_an_undo",
            seed: existing_install,
            run: a_rename_stays_with_its_layer,
        },
        Scenario {
            name: "a_drag_moves_the_layer_that_was_grabbed",
            seed: existing_install,
            run: a_drag_moves_the_grabbed_layer,
        },
        Scenario {
            name: "a_callback_for_a_layer_that_is_gone_does_nothing",
            seed: existing_install,
            run: a_callback_for_a_gone_layer,
        },
        Scenario {
            name: "alt_up_moves_the_card_that_has_the_keyboard",
            seed: existing_install,
            run: alt_up_moves_the_focused_card,
        },
        Scenario {
            name: "a_menu_does_not_survive_the_window",
            seed: existing_install,
            run: a_menu_does_not_survive_the_window,
        },
        Scenario {
            name: "the_base_layer_offers_no_shape",
            seed: existing_install,
            run: the_base_layer_offers_no_shape,
        },
        Scenario {
            name: "a_hollow_layer_is_announced_in_simple",
            seed: existing_install,
            run: a_hollow_layer_is_announced_in_simple,
        },
        Scenario {
            name: "the_simple_interface_offers_tilt_and_turn_with_a_custom_axis",
            seed: existing_install,
            run: tilt_and_turn_with_a_custom_axis,
        },
        Scenario {
            name: "a_split_layer_has_a_position_and_no_size",
            seed: existing_install,
            run: a_split_layer_has_a_position,
        },
    ]
}

/// The id of the layer in list row `row`; -1 when the list has no such row.
pub(super) fn layer_id(model: &ColorPatternModel<'_>, row: usize) -> i32 {
    model.get_zone_rows().row_data(row).map_or(-1, |row| row.id)
}

/// The note about shape values the Simple interface hides.
const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";

/// Switches the interface and selects the layer in list row `row` again, so it is presented.
fn interface(ctx: &Ctx<'_>, model: &ColorPatternModel<'_>, simple: bool, row: usize) {
    let preferences = ctx.app.ui().global::<PreferencesModel>();
    preferences.set_simple_mode(simple);
    preferences.invoke_simple_mode_changed(simple);
    pump(300);
    model.invoke_select_layer(layer_id(model, row));
    pump(300);
}

/// The pattern window as it opens.
fn open_window(ctx: &mut Ctx<'_>) -> Option<ColorPatternWindow> {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let window = opened_window(ctx)?;
    pump(500);
    Some(window)
}

/// The first slider of the pattern window labelled `label`.
fn slider(label: &str) -> Option<ElementHandle> {
    Ctx::secondary_view(SecondaryWindow::ColorPattern)?
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Slider))
}

fn shows(label: &str) -> bool {
    Ctx::secondary_view(SecondaryWindow::ColorPattern).is_some_and(|view| view.has(label))
}

fn the_base_layer_offers_no_shape(ctx: &mut Ctx<'_>) {
    let Some(window) = open_window(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    let base = model.get_zone_rows().row_count().saturating_sub(1);
    interface(ctx, &model, false, base);
    for shape in ["Half Space", "Slab", "Cylinder", "Prism", "Sector"] {
        let choice = Ctx::secondary_view(SecondaryWindow::ColorPattern).and_then(|view| {
            view.by_label(shape)
                .into_iter()
                .find(|e| e.accessible_role() == Some(AccessibleRole::RadioButton))
        });
        let enabled = choice.and_then(|e| e.accessible_enabled());
        ctx.expect(
            enabled == Some(false),
            "pattern-base-shape",
            format!("{shape} on the base: enabled {enabled:?}"),
        );
    }
    ctx.check_health("the shape choices of the base layer");
}

fn a_hollow_layer_is_announced_in_simple(ctx: &mut Ctx<'_>) {
    let Some(window) = open_window(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    interface(ctx, &model, false, 0);
    // A cylinder, with its inner radius (the first row) at 10 %.
    model.invoke_add_zone(2);
    pump(300);
    model.invoke_param_changed(0, 10.0);
    pump(300);
    interface(ctx, &model, true, 0);
    ctx.expect(
        shows(NOTE),
        "pattern-hidden-note",
        "a hollow layer shows no note in Simple",
    );
    let base = model.get_zone_rows().row_count().saturating_sub(1);
    model.invoke_select_layer(layer_id(&model, base));
    pump(300);
    ctx.expect(
        !shows(NOTE),
        "pattern-hidden-note-goes",
        "the note stays for another layer",
    );
    ctx.check_health("the note about hidden shape values");
}

fn tilt_and_turn_with_a_custom_axis(ctx: &mut Ctx<'_>) {
    let Some(window) = open_window(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    interface(ctx, &model, true, 0);
    model.invoke_axis_changed(3);
    pump(300);
    let before = (model.get_tilt_deg(), model.get_subtitle());
    let Some(tilt) = slider("Axis tilt") else {
        ctx.expect(false, "pattern-custom-axis", "no Axis tilt slider in Simple");
        return;
    };
    tilt.invoke_accessible_increment_action();
    pump(300);
    let after = (model.get_tilt_deg(), model.get_subtitle());
    ctx.expect(
        (after.0 - before.0).abs() > 0.5 && after.1 != before.1,
        "pattern-custom-axis-moves",
        format!("tilt and subtitle: {before:?} -> {after:?}"),
    );
    ctx.check_health("tilt and turn in the Simple interface");
}

/// Picks the template `label` from the gallery and selects its top layer.
fn pick_template(ctx: &mut Ctx<'_>, model: &ColorPatternModel<'_>, label: &str) -> bool {
    model.invoke_open_gallery();
    pump(300);
    let at = model
        .get_template_tiles()
        .iter()
        .position(|tile| tile.label.as_str() == label)
        .and_then(|at| i32::try_from(at).ok());
    let Some(at) = at else {
        ctx.expect(false, "pattern-template", format!("no template {label}"));
        return false;
    };
    model.invoke_template_picked(at);
    pump(300);
    model.invoke_select_layer(layer_id(model, 0));
    pump(300);
    true
}

fn a_split_layer_has_a_position(ctx: &mut Ctx<'_>) {
    let Some(window) = open_window(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    interface(ctx, &model, true, 0);
    for (template, name) in [("Split", "Position"), ("Sectors", "Angle")] {
        if !pick_template(ctx, &model, template) {
            return;
        }
        ctx.expect(
            slider(name).is_some() && slider("Size").is_none(),
            "pattern-simple-slider-name",
            format!("{template}: no slider {name}, or one called Size"),
        );
    }
    ctx.check_health("the names of the Simple slider");
}

/// The names of the layers above the base, top layer first.
fn names(window: &ColorPatternWindow) -> Vec<String> {
    window
        .global::<ColorPatternModel>()
        .get_zone_rows()
        .iter()
        .filter(|row| !row.is_base)
        .map(|row| row.name.to_string())
        .collect()
}

/// The pattern window with the layers A, B and C, top first, A selected.
fn three_layers(ctx: &mut Ctx<'_>) -> Option<ColorPatternWindow> {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let window = opened_window(ctx)?;
    pump(500);
    let model = window.global::<ColorPatternModel>();
    model.invoke_add_zone(1);
    model.invoke_add_zone(1);
    pump(300);
    for (row, name) in ["A", "B", "C"].into_iter().enumerate() {
        model.invoke_start_rename(layer_id(&model, row));
        model.set_rename_text(name.into());
        model.invoke_commit_rename();
        pump(100);
    }
    model.invoke_select_layer(layer_id(&model, 0));
    pump(300);
    let made = names(&window);
    ctx.expect(
        made == ["A", "B", "C"],
        "pattern-three-layers",
        format!("the layers read {made:?}"),
    );
    Some(window)
}

/// Where the first element labelled `label` stands in the pattern window: its corner and size.
fn place(label: &str) -> Option<(f32, f32, f32, f32)> {
    let view = Ctx::secondary_view(SecondaryWindow::ColorPattern)?;
    let element = view.by_label(label).into_iter().next()?;
    let (at, size) = (element.absolute_position(), element.size());
    Some((at.x, at.y, size.width, size.height))
}

/// Drags the grip of the layer `name` down by `distance` logical pixels with the pointer.
fn drag_down(ctx: &mut Ctx<'_>, window: &ColorPatternWindow, name: &str, distance: f32) {
    // The grip is at the left of the card's head and has no name of its own.
    let card = window
        .global::<ColorPatternModel>()
        .get_zone_rows()
        .iter()
        .find(|row| row.name.as_str() == name)
        .map_or_default(|row| format!("{}: {}", row.title, row.name));
    let Some((x, y, _, _)) = place(&card) else {
        ctx.expect(false, "pattern-grip", format!("no card for {name}"));
        return;
    };
    let from = LogicalPosition::new(x + 14.0, y + 26.0);
    let to = LogicalPosition::new(from.x, from.y + distance);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position: from },
        WindowEvent::PointerPressed {
            position: from,
            button,
        },
        WindowEvent::PointerMoved { position: to },
        WindowEvent::PointerReleased {
            position: to,
            button,
        },
    ] {
        window.window().dispatch_event(event);
        pump(50);
    }
    pump(300);
}

fn a_rename_stays_with_its_layer(ctx: &mut Ctx<'_>) {
    let Some(window) = three_layers(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    model.invoke_start_rename(layer_id(&model, 1));
    pump(300);
    type_text(&window, "Rim");
    pump(100);
    drag_down(ctx, &window, "A", 60.0);
    let seen = names(&window);
    ctx.expect(
        seen == ["Rim", "A", "C"],
        "pattern-rename-reorder",
        format!("after the reorder the layers read {seen:?}"),
    );

    model.invoke_add_zone(1);
    pump(300);
    let id_of_c = model
        .get_zone_rows()
        .iter()
        .find(|row| row.name.as_str() == "C")
        .map_or(-1, |row| row.id);
    model.invoke_start_rename(id_of_c);
    pump(300);
    type_text(&window, "Core");
    pump(100);
    press(ctx, "Undo", || {
        !names(&window).iter().any(|name| name == "Core")
    });
    let seen = names(&window);
    ctx.expect(
        !seen.iter().any(|name| name == "Core"),
        "pattern-rename-undo-other",
        format!("after Undo the layers read {seen:?}"),
    );
    ctx.check_health("a rename through a reorder and an undo");
}

fn a_drag_moves_the_grabbed_layer(ctx: &mut Ctx<'_>) {
    let Some(window) = three_layers(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    drag_down(ctx, &window, "A", 60.0);
    let seen = names(&window);
    ctx.expect(
        seen == ["B", "A", "C"] && model.get_drag_id() == -1,
        "pattern-drag-layer",
        format!("after the drag the layers read {seen:?}"),
    );
    model.invoke_undo();
    pump(300);
    let seen = names(&window);
    ctx.expect(
        seen == ["A", "B", "C"],
        "pattern-drag-one-step",
        format!("one Undo after the drag reads {seen:?}"),
    );
    ctx.check_health("a layer drag");
}

fn a_callback_for_a_gone_layer(ctx: &mut Ctx<'_>) {
    let Some(window) = three_layers(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    let dead = layer_id(&model, 0);
    model.invoke_delete_layer(dead);
    pump(300);
    let held = (names(&window), model.get_selected_row());
    model.invoke_select_layer(dead);
    model.invoke_duplicate_layer(dead);
    model.invoke_delete_layer(dead);
    model.invoke_move_layer(dead, 1);
    model.invoke_reorder_layer(dead, 0);
    model.invoke_toggle_layer(dead);
    pump(300);
    ctx.expect(
        (names(&window), model.get_selected_row()) == held && !model.get_can_redo(),
        "pattern-gone-layer",
        "a callback for a deleted layer changed the list",
    );
    model.invoke_undo();
    pump(300);
    let seen = names(&window);
    ctx.expect(
        seen == ["A", "B", "C"],
        "pattern-gone-layer-history",
        format!("one Undo after them reads {seen:?}"),
    );
    ctx.check_health("callbacks for a deleted layer");
}

fn focused_layer(window: &ColorPatternWindow, id: i32) -> bool {
    let model = window.global::<ColorPatternModel>();
    let Some(row) = model.get_zone_rows().iter().find(|row| row.id == id) else {
        return false;
    };
    let label = format!("{}: {}", row.title, row.name);
    Ctx::secondary_view(SecondaryWindow::ColorPattern).is_some_and(|view| {
        Control::named(&label).role(AccessibleRole::RadioButton)
            .find_all(&view).iter().any(|card| harness_support::focus_is_in(window.window(), card))
    })
}

fn alt_up_moves_the_focused_card(ctx: &mut Ctx<'_>) {
    let Some(window) = three_layers(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    let top = layer_id(&model, 0);
    let moving = layer_id(&model, 2);
    let title = model
        .get_zone_rows()
        .row_data(2)
        .map_or_default(|row| format!("{}: {}", row.title, row.name));
    let Some((x, y, _, _)) = place(&title) else {
        ctx.expect(false, "pattern-card", format!("no card {title}"));
        return;
    };
    // The left padding of the card takes the keyboard.
    let position = LogicalPosition::new(x + 3.0, y + 20.0);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        window.window().dispatch_event(event);
    }
    pump(300);
    model.invoke_select_layer(top);
    pump(300);
    if !ctx.expect(
        moving != top && layer_id(&model, 0) == top && model.get_selected_row() == 0
            && focused_layer(&window, moving),
        "pattern-card-anchor",
        "the keyboard and the selection did not start on different cards",
    ) {
        return;
    }
    for (wanted, slot) in [(["A", "C", "B"], 1), (["C", "A", "B"], 0)] {
        keys(&window, "Alt+Up");
        pump(300);
        let seen = names(&window);
        ctx.expect(
            seen == wanted
                && model.get_selected_row() == i32::try_from(slot).unwrap_or(-1)
                && layer_id(&model, slot) == moving
                && focused_layer(&window, moving),
            "pattern-alt-up-card",
            format!("Alt+Up shows {seen:?}, selected row {}, wanted {wanted:?}", model.get_selected_row()),
        );
    }
    keys(&window, "Alt+Up");
    pump(300);
    model.invoke_undo();
    pump(300);
    let seen = names(&window);
    ctx.expect(
        seen == ["A", "C", "B"],
        "pattern-alt-up-top",
        format!("Alt+Up at the top made an undo step: {seen:?}"),
    );
    model.invoke_redo();
    pump(300);
    // Moving a layer selects it. Select A independently, then take focus off all the cards.
    model.invoke_select_layer(top);
    window.global::<KeyboardModel>().invoke_call_home();
    pump(200);
    if !ctx.expect(
        names(&window) == ["C", "A", "B"]
            && model.get_selected_row() == 1 && layer_id(&model, 1) == top
            && !focused_layer(&window, top) && !focused_layer(&window, moving),
        "pattern-window-anchor",
        "the window did not take focus with A independently selected",
    ) {
        return;
    }
    keys(&window, "Alt+Down");
    pump(300);
    let seen = names(&window);
    ctx.expect(
        seen == ["C", "B", "A"] && model.get_selected_row() == 2 && layer_id(&model, 2) == top,
        "pattern-alt-down-window",
        format!("Alt+Down on the window reads {seen:?}"),
    );
    ctx.check_health("Alt+Up and Alt+Down on a layer card");
}

fn a_menu_does_not_survive_the_window(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let Some(window) = opened_window(ctx) else {
        return;
    };
    pump(500);
    let popups = || WindowInner::from_pub(window.window()).active_popups().len();
    for opened in ["Layer menu", "Add", "rename"] {
        let model = window.global::<ColorPatternModel>();
        if opened == "rename" {
            model.invoke_start_rename(layer_id(&model, 0));
            pump(300);
        } else {
            press(ctx, opened, || popups() > 0);
            ctx.expect(
                popups() > 0,
                "pattern-menu-open",
                format!("'{opened}' opened no menu"),
            );
        }
        window.window().dispatch_event(WindowEvent::CloseRequested);
        pump(300);
        harness_support::open_color_pattern_window(&ui);
        if opened_window(ctx).is_none() {
            return;
        }
        pump(500);
        let entry = Ctx::secondary_view(SecondaryWindow::ColorPattern)
            .is_some_and(|view| view.has("Duplicate"));
        ctx.expect(
            popups() == 0 && !entry && model.get_rename_id() == -1,
            "pattern-menu-closes-with-window",
            format!("'{opened}' was still open in the next session"),
        );
    }
    ctx.check_health("menus of a closed Color Pattern window");
}

/// The name of the top layer.
fn top_name(window: &ColorPatternWindow) -> String {
    window
        .global::<ColorPatternModel>()
        .get_zone_rows()
        .row_data(0)
        .map_or_default(|row| row.name.to_string())
}

/// Types a draft through the name field of the top layer.
fn type_name(ctx: &mut Ctx<'_>, window: &ColorPatternWindow, name: &str) -> bool {
    let model = window.global::<ColorPatternModel>();
    let id = layer_id(&model, 0);
    model.invoke_start_rename(id);
    pump(300);
    let field = Ctx::secondary_view(SecondaryWindow::ColorPattern)
        .and_then(|view| view.find_role(AccessibleRole::TextInput, "Layer Name").ok());
    if !ctx.expect(
        id >= 0 && model.get_rename_id() == id
            && field.is_some_and(|field| harness_support::focus_is_in(window.window(), &field)),
        "pattern-rename-field",
        "the top layer's name field did not take focus",
    ) {
        return false;
    }
    keys(window, "Ctrl+A");
    if name.is_empty() {
        keys(window, "Backspace");
    } else {
        type_text(window, name);
    }
    pump(100);
    ctx.expect(model.get_rename_text() == name, "pattern-draft-text", "the field did not take the draft")
}

fn toolbar_enabled(name: &str) -> Option<bool> {
    let view = Ctx::secondary_view(SecondaryWindow::ColorPattern)?;
    view.find_role(AccessibleRole::Button, name).ok()?.accessible_enabled()
}

fn draft_undo_and_redo(ctx: &mut Ctx<'_>, window: &ColorPatternWindow, old: &str) -> bool {
    let model = window.global::<ColorPatternModel>();
    for draft in ["", &format!(" {old} ")] {
        if !type_name(ctx, window, draft) {
            return false;
        }
        ctx.expect(
            !model.get_rename_would_change() && toolbar_enabled("Undo") == Some(false),
            "pattern-rename-no-step",
            format!("a blank or unchanged draft {draft:?} offered Undo"),
        );
        keys(window, "Escape");
        pump(150);
    }
    if !type_name(ctx, window, "Rim") {
        return false;
    }
    ctx.expect(
        model.get_rename_would_change() && toolbar_enabled("Undo") == Some(true),
        "pattern-rename-enables-undo",
        "a changed draft must enable Undo before it is committed",
    );
    model.set_rename_would_change(false);
    if !ctx.expect(
        !model.get_rename_would_change() && model.get_rename_text() == "Rim",
        "pattern-rename-draft-reset",
        "the pending Rim draft must still be present after resetting its change flag",
    ) {
        return false;
    }
    let credit = Credit::callback("ColorPatternModel.rename_draft_changed");
    model.invoke_rename_draft_changed();
    credit.judge(ctx.expect(
        model.get_rename_would_change() && model.get_rename_text() == "Rim",
        "pattern-rename-draft-recomputed",
        "the rename callback did not recognize the actual typed change",
    ));

    press(ctx, "Undo", || {
        top_name(window) == old && !model.get_rename_would_change() && model.get_can_redo()
    });
    if !ctx.expect(
        top_name(window) == old && model.get_rename_id() == -1 && model.get_can_redo(),
        "pattern-rename-undo",
        "Undo did not take back the name that was applied first",
    ) || !type_name(ctx, window, "New Draft") {
        return false;
    }
    ctx.expect(
        model.get_rename_would_change() && toolbar_enabled("Redo") == Some(false),
        "pattern-rename-redo-pending",
        "Redo is offered even though applying the new draft would replace its history",
    );
    keys(window, "Escape");
    pump(150);
    press(ctx, "Redo", || top_name(window) == "Rim");
    if !ctx.expect(
        top_name(window) == "Rim" && !model.get_rename_would_change(),
        "pattern-rename-redo",
        "Redo did not restore the typed name after Escape cleared the new draft",
    ) {
        return false;
    }
    press(ctx, "Undo", || top_name(window) == old);
    true
}

/// Presses the button `label` of the pattern window and judges the press by `seen`.
fn press(ctx: &mut Ctx<'_>, label: &str, seen: impl FnOnce() -> bool) {
    let control = Control::named(label).in_window(SecondaryWindow::ColorPattern);
    let pressed = driving::press(ctx.app, control);
    pump(500);
    let unpressed = pressed.map(|credit| credit.judge(seen())).err();
    ctx.expect(
        unpressed.is_none(),
        "pattern-rename-button",
        format!("the button '{label}' is not showing: {unpressed:?}"),
    );
}

fn every_action_applies_an_open_rename_first(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let Some(window) = opened_window(ctx) else {
        return;
    };
    pump(500);
    let model = window.global::<ColorPatternModel>();
    let old = top_name(&window);

    if !type_name(ctx, &window, "Rim") {
        return;
    }
    keys(&window, "Escape");
    pump(300);
    ctx.expect(
        top_name(&window) == old && !model.get_can_undo(),
        "pattern-rename-escape",
        "Escape kept the typed name or made an undo step",
    );

    if !draft_undo_and_redo(ctx, &window, &old) || !type_name(ctx, &window, "Rim") {
        return;
    }
    model.invoke_add_zone(1);
    pump(300);
    ctx.expect(
        model
            .get_zone_rows()
            .iter()
            .any(|row| row.name.as_str() == "Rim"),
        "pattern-rename-add",
        "adding a layer lost the typed name",
    );
    model.invoke_undo();
    model.invoke_undo();
    pump(300);

    if !type_name(ctx, &window, "Rim") {
        return;
    }
    press(ctx, "Cancel", || model.get_confirm_discard());
    ctx.expect(
        model.get_confirm_discard(),
        "pattern-rename-cancel",
        "Cancel with a typed name did not ask before discarding",
    );
    model.invoke_discard_confirmed();
    pump(300);
    ctx.check_health("an open layer name before every action");
}
