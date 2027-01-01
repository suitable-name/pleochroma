//! Scenario: the Color Pattern picker never takes the color picked before in place of text that
//! does not read, driven with real pointer and key events.
//!
//! Text is typed key by key into the field that has the focus. The window offers no query for
//! "has focus", so the keyboard route to "Use Color" counts the Tab presses from the hex field
//! (the variant chips, Cancel, the button) and proves itself: the last Return applies.

use super::{Scenario, existing_install, pattern_layers::layer_id};
use crate::support::{
    Ctx, ElementHandle, SecondaryWindow,
    app::{drain_events, pump, wait_until},
    driving,
};
use pleochroma_cut::{
    ColorPatternModel, ColorPatternWindow, harness_routes::control::Control, harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;
use uiprobe::AccessibleRole;

mod wired;

/// The accessible label of the picker's Lightness field.
const LIGHTNESS: &str = "Lightness, 0 (black) to 100 (white).";
/// The accessible label of the picker's Chroma field.
const CHROMA: &str = "Chroma, how colorful: 0 is gray. The dimmed part of the picture above is \
                      more than a screen can show.";
/// The accessible label of the picker's hex field.
const HEX: &str = "Hex color";
/// The label of the button that commits the picked color.
const USE: &str = "Use Color";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "color_pattern_picker_invalid_text",
            seed: existing_install,
            run: invalid_text,
        },
        Scenario {
            name: "a_release_solves_the_picked_color_once",
            seed: existing_install,
            run: one_solve_per_release,
        },
        Scenario {
            name: "color_pattern_picker_survives_the_slice_rail",
            seed: existing_install,
            run: looking_around,
        },
        Scenario {
            name: "a_click_on_the_pickers_padding_stays_in_the_picker",
            seed: existing_install,
            run: padding_stays_in_the_picker,
        },
        Scenario {
            name: "the_slice_rail_moves_while_the_picker_is_open",
            seed: existing_install,
            run: rail_beside_the_picker,
        },
        Scenario {
            name: "the_pickers_result_fits_its_box",
            seed: existing_install,
            run: wired::result_fits_its_box,
        },
        Scenario {
            name: "the_picker_says_once_that_it_works",
            seed: existing_install,
            run: wired::says_once_that_it_works,
        },
        Scenario {
            name: "the_picker_is_worked_through_its_sliders",
            seed: existing_install,
            run: wired::worked_through_its_sliders,
        },
    ]
}

/// The pattern window in its Slice view with the top layer selected.
fn sliced_window(ctx: &mut Ctx<'_>) -> Option<ColorPatternWindow> {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let opened = wait_until(Duration::from_secs(10), || {
        harness_support::is_window_open(SecondaryWindow::ColorPattern)
    });
    let Some(window) = harness_support::color_pattern_window().filter(|_| opened) else {
        ctx.expect(false, "pattern-picker-shield-window", "the window did not open");
        return None;
    };
    let model = window.global::<ColorPatternModel>();
    model.invoke_view_changed(1);
    model.invoke_select_layer(layer_id(&model, 0));
    pump(500);
    Some(window)
}

/// A left drag of 20 px to the right from a point of the pattern window.
fn drag(window: &ColorPatternWindow, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let moved = LogicalPosition::new(x + 20.0, y);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerMoved { position: moved },
        WindowEvent::PointerReleased {
            position: moved,
            button,
        },
    ] {
        window.window().dispatch_event(event);
    }
    drain_events();
    pump(600);
}

/// Left, top, width and height of the element of `role` labelled `label`.
fn frame(label: &str, role: AccessibleRole) -> Option<(f32, f32, f32, f32)> {
    element(label, role).map(|found| {
        let (at, size) = (found.absolute_position(), found.size());
        (at.x, at.y, size.width, size.height)
    })
}

/// Where the handles of the slice stand.
fn handles(model: &ColorPatternModel<'_>) -> Vec<(f32, f32)> {
    model
        .get_handle_points()
        .iter()
        .map(|handle| (handle.x, handle.y))
        .collect()
}

/// Presses, drags and turns the wheel on the popover over the picture of the slice.
fn padding_over_the_picture(ctx: &mut Ctx<'_>, window: &ColorPatternWindow) {
    let model = window.global::<ColorPatternModel>();
    if !ctx.expect(
        open_picker(&model),
        "pattern-picker-shield-open",
        "the picker did not open",
    ) {
        return;
    }
    model.invoke_picker_lch_changed(45.0, 55.0, 20.0);
    pump(500);
    wait_until(Duration::from_secs(60), || !model.get_picker_solving());
    let title = model.get_picker_title();
    let result = model.get_picker_result_text();
    let held = (model.get_selected_row(), handles(&model));
    let popover = frame(&title, AccessibleRole::Groupbox);
    let heading = frame(&title, AccessibleRole::Text);
    let answer = frame(&result, AccessibleRole::Text);
    let Some(((popover, heading), answer)) = popover.zip(heading).zip(answer) else {
        ctx.expect(false, "pattern-picker-shield-parts", "no popover, title or result");
        return;
    };
    let (left, top, _, height) = popover;
    let padding = (left + 5.0, top + height / 2.0);
    let middle = |(x, y, width, height): (f32, f32, f32, f32)| (x + width / 2.0, y + height / 2.0);
    for (x, y) in [padding, middle(heading), middle(answer)] {
        drag(window, x, y);
    }
    window
        .window()
        .dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(padding.0, padding.1),
            delta_x: 0.0,
            delta_y: -60.0,
        });
    drain_events();
    pump(300);
    let seen = (model.get_selected_row(), handles(&model));
    ctx.expect(
        model.get_picker_open()
            && (model.get_picker_c() - 55.0).abs() < 1e-4
            && seen == held
            && !model.get_can_undo(),
        "pattern-picker-shield-picture",
        format!(
            "picker open {}, chroma {}, history {}, before {held:?}, after {seen:?}",
            model.get_picker_open(),
            model.get_picker_c(),
            model.get_can_undo(),
        ),
    );
    model.invoke_picker_cancelled();
    pump(300);
}

/// Opens the picker low, in a small window, and drags on its empty parts over the toolbar.
fn padding_over_the_toolbar(ctx: &mut Ctx<'_>, window: &ColorPatternWindow) {
    let model = window.global::<ColorPatternModel>();
    window
        .window()
        .set_size(slint::LogicalSize::new(960.0, 640.0));
    pump(500);
    // A click on the tile itself, so the popover opens level with it.
    let tile = model.get_color_tiles().row_data(0).map(|tile| tile.caption);
    let clicked = tile.is_some_and(|caption| {
        click(window, &format!("{caption} color"), AccessibleRole::Button)
    });
    pump(500);
    let popover = frame(&model.get_picker_title(), AccessibleRole::Groupbox);
    let Some((left, top, _, height)) = popover.filter(|_| clicked) else {
        ctx.expect(false, "pattern-picker-shield-low", "the tile opened no picker");
        return;
    };
    let bottom = top + height;
    if !ctx.expect(
        bottom >= 575.0,
        "pattern-picker-shield-low",
        format!("the popover ends at {bottom}, above the toolbar"),
    ) {
        return;
    }
    let held = (model.get_softness(), model.get_scales_with_stone());
    for label in ["Pattern Size", "Edge softness"] {
        let below = Ctx::secondary_view(SecondaryWindow::ColorPattern)
            .and_then(|view| view.by_label(label).into_iter().next());
        let Some(below) = below else {
            ctx.expect(false, "pattern-picker-shield-toolbar", format!("no {label:?}"));
            continue;
        };
        // At the height of the control, not under it, and left of the picker's own buttons: there
        // only the floor of the popover lies over the toolbar.
        let (at, size) = (below.absolute_position(), below.size());
        let x = (at.x + size.width / 2.0).clamp(left + 5.0, left + 120.0);
        let y = (at.y + size.height / 2.0).clamp(top, bottom - 1.0);
        drag(window, x, y);
    }
    let seen = (model.get_softness(), model.get_scales_with_stone());
    ctx.expect(
        model.get_picker_open() && seen == held && !model.get_can_undo(),
        "pattern-picker-shield-toolbar",
        format!(
            "picker open {}, softness and size mode before {held:?}, after {seen:?}",
            model.get_picker_open()
        ),
    );
    model.invoke_picker_cancelled();
    pump(300);
}

/// Nothing the pointer does on the popover reaches the picture or the toolbar behind it.
fn padding_stays_in_the_picker(ctx: &mut Ctx<'_>) {
    let Some(window) = sliced_window(ctx) else {
        return;
    };
    padding_over_the_picture(ctx, &window);
    padding_over_the_toolbar(ctx, &window);
    let model = window.global::<ColorPatternModel>();
    model.invoke_cancel();
    pump(200);
    model.invoke_discard_confirmed();
    pump(300);
    ctx.check_health("presses on the Color Pattern picker");
}

/// The slice rail stays usable beside the open picker, also for a screen reader.
fn rail_beside_the_picker(ctx: &mut Ctx<'_>) {
    let Some(window) = sliced_window(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    if !ctx.expect(
        open_picker(&model),
        "pattern-picker-rail-open",
        "the picker did not open",
    ) {
        return;
    }
    let before = model.get_slice_pos();
    let rail = element("Slice position in percent", AccessibleRole::Slider);
    let usable = rail.is_some_and(|rail| {
        let enabled = rail.accessible_enabled() != Some(false);
        rail.invoke_accessible_increment_action();
        enabled
    });
    pump(500);
    ctx.expect(
        usable
            && model.get_picker_open()
            && (model.get_slice_pos() - before - 0.01).abs() < 1e-3,
        "pattern-picker-rail-moves",
        format!(
            "rail usable {usable}, picker open {}, slice {before} -> {}",
            model.get_picker_open(),
            model.get_slice_pos()
        ),
    );
    model.invoke_picker_cancelled();
    model.invoke_cancel();
    pump(200);
    model.invoke_discard_confirmed();
    pump(300);
    ctx.check_health("the slice rail beside the Color Pattern picker");
}

/// A release on the plane asks the real solver once, also while it is still working.
fn one_solve_per_release(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let Some(window) = harness_support::color_pattern_window() else {
        ctx.expect(false, "pattern-picker-release-window", "the window did not open");
        return;
    };
    let model = window.global::<ColorPatternModel>();
    model.invoke_select_layer(layer_id(&model, 0));
    pump(500);
    if !ctx.expect(
        open_picker(&model),
        "pattern-picker-release-open",
        "the picker did not open",
    ) {
        return;
    }
    let hold = harness_support::COLOR_SOLVES.block();
    model.invoke_picker_plane_pointer(0.4, 0.5, 0);
    model.invoke_picker_plane_pointer(0.6, 0.5, 2);
    pump(400);
    let reached = wait_until(Duration::from_secs(10), || hold.waiting() == 1);
    ctx.expect(
        reached,
        "pattern-picker-release-once",
        format!("{} solves wait at the solver", hold.waiting()),
    );
    hold.release();
    let solved = wait_until(Duration::from_secs(60), || {
        !model.get_picker_solving()
            && model.get_picker_result_text().starts_with("In the stone at")
    });
    ctx.expect(
        solved,
        "pattern-picker-release-solved",
        format!("the picker says {:?}", model.get_picker_result_text()),
    );
    model.invoke_picker_cancelled();
    model.invoke_cancel();
    pump(200);
    model.invoke_discard_confirmed();
    pump(300);
    ctx.check_health("a release on the color plane");
}

/// Moving the slice and changing the view keep the picker, and its color is then used.
fn looking_around(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let opened = wait_until(Duration::from_secs(10), || {
        harness_support::is_window_open(SecondaryWindow::ColorPattern)
    });
    let Some(window) = harness_support::color_pattern_window().filter(|_| opened) else {
        ctx.expect(false, "pattern-picker-look-window", "the window did not open");
        return;
    };
    let model = window.global::<ColorPatternModel>();
    model.invoke_select_layer(layer_id(&model, 0));
    pump(500);
    let before = model.get_zone_rows().row_data(0).map(|row| row.swatch);
    if !ctx.expect(
        open_picker(&model),
        "pattern-picker-look-open",
        "the picker did not open",
    ) {
        return;
    }
    model.invoke_picker_lch_changed(45.0, 55.0, 20.0);
    pump(500);
    model.invoke_slice_changed(0.3);
    model.invoke_view_changed(2);
    pump(300);
    if !ctx.expect(
        model.get_picker_open(),
        "pattern-picker-look-kept",
        "looking around closed the picker",
    ) {
        return;
    }
    model.invoke_picker_applied();
    pump(500);
    let swatch = model.get_zone_rows().row_data(0).map(|row| row.swatch);
    ctx.expect(
        !model.get_picker_open() && model.get_can_undo() && swatch != before,
        "pattern-picker-look-applied",
        "Use Color after looking around did not apply the color",
    );
    model.invoke_cancel();
    pump(200);
    model.invoke_discard_confirmed();
    pump(300);
    ctx.check_health("Color Pattern picker while looking around");
}

/// The last element of `role` labelled `label` in the pattern window, looked up afresh. The
/// picker is drawn over the window, so its "Cancel" comes after the footer's.
fn element(label: &str, role: AccessibleRole) -> Option<ElementHandle> {
    Ctx::secondary_view(SecondaryWindow::ColorPattern)?
        .by_label(label)
        .into_iter()
        .rfind(|e| e.accessible_role() == Some(role))
}

/// The picker's text field labelled `label`.
const fn picker_field(label: &str) -> Control<'_> {
    Control::named(label)
        .in_window(SecondaryWindow::ColorPattern)
        .inside_component("PatternPicker")
}

/// A left click in the middle of the element of `role` labelled `label`.
fn click(window: &ColorPatternWindow, label: &str, role: AccessibleRole) -> bool {
    let Some(target) = element(label, role) else {
        return false;
    };
    let at = target.absolute_position();
    let size = target.size();
    let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        },
        WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        },
    ] {
        window.window().dispatch_event(event);
    }
    drain_events();
    pump(150);
    true
}

/// Replaces the text of the picker's field `label` by typing `text`; a field that is not there
/// or does not keep it is a finding.
fn enter_text(ctx: &mut Ctx<'_>, label: &str, text: &str) -> bool {
    match driving::type_into(ctx.app, picker_field(label), text) {
        Ok(credit) => {
            credit.verified();
            pump(150);
            true
        }
        Err(why) => ctx.expect(false, "pattern-picker-invalid-field", why),
    }
}

/// The picker is open and nothing reached the pattern or its history.
fn refused(
    ctx: &mut Ctx<'_>,
    model: &ColorPatternModel<'_>,
    before: Option<slint::Color>,
    route: &str,
) {
    let swatch = model.get_zone_rows().row_data(0).map(|row| row.swatch);
    ctx.expect(
        model.get_picker_open() && !model.get_can_undo() && swatch == before,
        "pattern-picker-invalid-refused",
        format!(
            "{route}: picker open {}, history {}, layer changed {}",
            model.get_picker_open(),
            model.get_can_undo(),
            swatch != before,
        ),
    );
}

/// The field keeps `typed`, the picker says why and "Use Color" is off.
fn shown_as_invalid(
    ctx: &mut Ctx<'_>,
    model: &ColorPatternModel<'_>,
    label: &str,
    typed: &str,
    moment: &str,
) {
    let shown = driving::field_text(ctx.app, picker_field(label));
    let enabled = element(USE, AccessibleRole::Button).and_then(|e| e.accessible_enabled());
    ctx.expect(
        shown.as_deref() == Some(typed)
            && !model.get_picker_problem().is_empty()
            && enabled == Some(false),
        "pattern-picker-invalid-shown",
        format!(
            "{moment}: field {shown:?} (typed {typed:?}), problem {:?}, Use Color enabled \
             {enabled:?}",
            model.get_picker_problem()
        ),
    );
}

/// Opens the picker on the first tile of the top layer.
fn open_picker(model: &ColorPatternModel<'_>) -> bool {
    let Some(slot) = model.get_color_tiles().row_data(0).map(|tile| tile.slot) else {
        return false;
    };
    model.invoke_open_picker(slot);
    pump(500);
    model.get_picker_open()
}

/// Malformed and empty text through blur, the pointer, Enter and the callback; then Cancel.
fn refusal_rounds(
    ctx: &mut Ctx<'_>,
    window: &ColorPatternWindow,
    model: &ColorPatternModel<'_>,
    before: Option<slint::Color>,
) {
    let cases = [
        (LIGHTNESS, "junk", CHROMA),
        (LIGHTNESS, "", CHROMA),
        (HEX, "#zz", LIGHTNESS),
        (HEX, "##fff", LIGHTNESS),
        (HEX, "+f+f+f", LIGHTNESS),
        (HEX, "ff+1aa", LIGHTNESS),
        (HEX, "#f\u{e9}f", LIGHTNESS),
        (HEX, "#1234", LIGHTNESS),
    ];
    for (label, typed, other) in cases {
        model.invoke_picker_lch_changed(45.0, 55.0, 20.0);
        pump(500);
        if !enter_text(ctx, label, typed) {
            return;
        }
        shown_as_invalid(ctx, model, label, typed, "typed");
        // The focus moves on: the text is not put back.
        click(window, other, AccessibleRole::TextInput);
        shown_as_invalid(ctx, model, label, typed, "after focus loss");
        click(window, USE, AccessibleRole::Button);
        refused(ctx, model, before, "a click on Use Color");
        click(window, label, AccessibleRole::TextInput);
        driving::stroke_for(window.window(), Key::Return, 60);
        shown_as_invalid(ctx, model, label, typed, "after Enter");
        refused(ctx, model, before, "Enter in the field");
        model.invoke_picker_applied();
        pump(300);
        refused(ctx, model, before, "the apply callback");
        // Cancel drops the typed text; the next picker shows the tile's color and works.
        let cancelled = click(window, "Cancel", AccessibleRole::Button);
        ctx.expect(
            cancelled && !model.get_picker_open() && !model.get_can_undo(),
            "pattern-picker-invalid-cancel",
            "Cancel did not close the picker without a history entry",
        );
        if !ctx.expect(
            open_picker(model) && model.get_picker_problem().is_empty(),
            "pattern-picker-invalid-reopen",
            "the reopened picker did not come up without a problem",
        ) {
            return;
        }
    }
}

/// A corrected value typed without Enter, then one click: one undo step with exactly it.
fn correct_and_apply(
    ctx: &mut Ctx<'_>,
    window: &ColorPatternWindow,
    model: &ColorPatternModel<'_>,
    before: Option<slint::Color>,
) {
    model.invoke_picker_lch_changed(45.0, 55.0, 20.0);
    pump(500);
    if !enter_text(ctx, LIGHTNESS, "7x") {
        return;
    }
    shown_as_invalid(ctx, model, LIGHTNESS, "7x", "before the correction");
    if !enter_text(ctx, LIGHTNESS, "70") {
        return;
    }
    ctx.expect(
        model.get_picker_problem().is_empty(),
        "pattern-picker-corrected",
        format!(
            "the corrected field still blocks: {:?}",
            model.get_picker_problem()
        ),
    );
    click(window, USE, AccessibleRole::Button);
    pump(400);
    ctx.expect(
        !model.get_picker_open() && model.get_can_undo(),
        "pattern-picker-applied-once",
        "Use Color with a corrected value did not apply",
    );
    if !ctx.expect(
        open_picker(model),
        "pattern-picker-reopen",
        "the picker did not reopen on the applied tile",
    ) {
        return;
    }
    let ray = (
        model.get_picker_l(),
        model.get_picker_c(),
        model.get_picker_h(),
    );
    ctx.expect(
        (ray.0 - 70.0).abs() < 1e-4 && (ray.1 - 55.0).abs() < 1e-4 && (ray.2 - 20.0).abs() < 1e-4,
        "pattern-picker-saved-ray",
        format!("the saved ray is {ray:?}, typed and picked (70, 55, 20)"),
    );
    model.invoke_picker_cancelled();
    pump(200);
    model.invoke_undo();
    pump(400);
    let swatch = model.get_zone_rows().row_data(0).map(|row| row.swatch);
    ctx.expect(
        !model.get_can_undo() && swatch == before,
        "pattern-picker-one-undo",
        "one undo did not take the whole apply back",
    );
}

/// A hex text with a second "#" blocks; its correction applies once and one undo takes it
/// back.
fn correct_hex_and_apply(
    ctx: &mut Ctx<'_>,
    window: &ColorPatternWindow,
    model: &ColorPatternModel<'_>,
    before: Option<slint::Color>,
) {
    if !open_picker(model) {
        ctx.expect(false, "pattern-picker-hex-open", "no picker");
        return;
    }
    if !enter_text(ctx, HEX, "##fa0") {
        return;
    }
    shown_as_invalid(ctx, model, HEX, "##fa0", "before the correction");
    if !enter_text(ctx, HEX, "#fa0") {
        return;
    }
    click(window, USE, AccessibleRole::Button);
    pump(400);
    ctx.expect(
        !model.get_picker_open() && model.get_can_undo(),
        "pattern-picker-hex-applied",
        "Use Color with a corrected hex text did not apply",
    );
    if !ctx.expect(
        open_picker(model),
        "pattern-picker-hex-reopen",
        "the picker did not reopen on the applied tile",
    ) {
        return;
    }
    let hex = model.get_picker_hex();
    ctx.expect(
        hex == "#ffaa00",
        "pattern-picker-hex-saved",
        format!("the tile holds {hex:?}, typed #fa0"),
    );
    model.invoke_picker_cancelled();
    pump(200);
    model.invoke_undo();
    pump(400);
    let swatch = model.get_zone_rows().row_data(0).map(|row| row.swatch);
    ctx.expect(
        !model.get_can_undo() && swatch == before,
        "pattern-picker-hex-one-undo",
        "one undo did not take the whole apply back",
    );
}

/// "Use Color" holds the focus while a field turns invalid: Return and Space do nothing, and
/// Return applies once the value is corrected, which also proves where the focus was.
fn keyboard_route(
    ctx: &mut Ctx<'_>,
    window: &ColorPatternWindow,
    model: &ColorPatternModel<'_>,
    before: Option<slint::Color>,
) {
    if !open_picker(model) {
        ctx.expect(false, "pattern-picker-keyboard-open", "no picker");
        return;
    }
    model.invoke_picker_lch_changed(30.0, 40.0, 200.0);
    pump(500);
    click(window, HEX, AccessibleRole::TextInput);
    for _ in 0..model.get_picker_variants().row_count() + 2 {
        driving::stroke_for(window.window(), Key::Tab, 60);
    }
    for typed in ["##fff", "+f+f+f", "ff+1aa"] {
        model.invoke_picker_field_edited(3, typed.into());
        pump(200);
        driving::stroke_for(window.window(), Key::Return, 60);
        refused(ctx, model, before, "Return with a malformed hex text");
        driving::stroke_for(window.window(), " ", 60);
        refused(ctx, model, before, "Space with a malformed hex text");
    }
    model.invoke_picker_field_edited(3, "#fa0".into());
    model.invoke_picker_field_edited(0, "junk".into());
    pump(200);
    driving::stroke_for(window.window(), Key::Return, 60);
    refused(ctx, model, before, "Return on the focused button");
    driving::stroke_for(window.window(), " ", 60);
    refused(ctx, model, before, "Space on the focused button");
    model.invoke_picker_field_edited(0, "70".into());
    pump(200);
    driving::stroke_for(window.window(), Key::Return, 60);
    pump(400);
    ctx.expect(
        !model.get_picker_open() && model.get_can_undo(),
        "pattern-picker-keyboard-applies",
        "Return on Use Color did not apply the corrected color",
    );
}

/// Fails when a field puts the old number back on blur (the text read back
/// differs and "Use Color" then applies), when "Use Color" or its callback take the color picked
/// before, when the disabled button still takes keys, or when a valid typed value needs Enter.
fn invalid_text(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let opened = wait_until(Duration::from_secs(10), || {
        harness_support::is_window_open(SecondaryWindow::ColorPattern)
    });
    ctx.expect(
        opened,
        "pattern-picker-window",
        "the Color Pattern window did not open",
    );
    let Some(window) = harness_support::color_pattern_window().filter(|_| opened) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    model.invoke_select_layer(layer_id(&model, 0));
    pump(500);
    let before = model.get_zone_rows().row_data(0).map(|row| row.swatch);
    if !ctx.expect(
        open_picker(&model) && !model.get_can_undo(),
        "pattern-picker-start",
        "the picker did not open on an unchanged pattern",
    ) {
        return;
    }
    refusal_rounds(ctx, &window, &model, before);
    correct_and_apply(ctx, &window, &model, before);
    correct_hex_and_apply(ctx, &window, &model, before);
    keyboard_route(ctx, &window, &model, before);
    model.invoke_cancel();
    pump(200);
    model.invoke_discard_confirmed();
    pump(300);
    ctx.check_health("Color Pattern picker with invalid text");
}
