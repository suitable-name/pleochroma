//! The Convert button and the color picker of the Color Pattern window.

use super::{super::super::pattern_layers::layer_id, checked};
use crate::support::{Ctx, SecondaryWindow, app::pump, driving, effects::Credit};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle, view::{WindowView, geometry::Rect}};
use pleochroma_cut::{
    ColorPatternModel, ColorPatternWindow,
    harness_effects::judges::app_windows::{ZoneColorShown, convert_problem},
    harness_routes::control::Control,
};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model,
    platform::WindowEvent,
    private_unstable_api::re_exports::{ItemRc, TouchArea, WindowInner, builtin_functions},
};

const DEFAULT_SIZE: (f32, f32) = (1120.0, 780.0);
const MINIMUM_SIZE: (f32, f32) = (960.0, 640.0);

fn element_rect(element: &ElementHandle) -> Rect {
    let at = element.absolute_position();
    let size = element.size();
    Rect::new(at.x, at.y, size.width, size.height)
}

fn overlay_view(view: &WindowView, component: &str) -> Option<WindowView> {
    let elements = Control::component(component).find_all(view);
    let [element] = elements.as_slice() else {
        return None;
    };
    Some(WindowView::subtree(component, element.clone(), view.size))
}

/// Native popup positions are local to the popup. Check the entries in window coordinates.
pub(super) fn sweep_add_menu(ctx: &mut Ctx<'_>, pattern: &ColorPatternWindow) -> bool {
    let window = pattern.window();
    let mut passed = true;
    for (width, height) in [DEFAULT_SIZE, MINIMUM_SIZE] {
        window.set_size(LogicalSize::new(width, height));
        pump(50);
        let view = WindowView::of("ColorPatternWindow", pattern);
        let Ok(menu) = view.find_role(AccessibleRole::List, "Add a Layer") else {
            passed &= ctx.expect(false, "pattern-add-menu-shown", "the Add popup has no single menu");
            continue;
        };
        let menu = WindowView::subtree("Add a Layer", menu, view.size);
        ctx.sweep_view(&menu, "Add menu");
        let bounds = Rect::new(0.0, 0.0, view.size.0, view.size.1);
        let buttons = menu.controls();
        passed &= ctx.expect(!buttons.is_empty(), "pattern-add-menu-items", "the Add menu has no controls");
        for button in buttons {
            let item = &button.handle;
            let rect = element_rect(item);
            let translated = driving::center(window, item, view.size).map(|(x, y)| {
                Rect::new(x - rect.w / 2.0, y - rect.h / 2.0, rect.w, rect.h)
            });
            let clear = translated.is_some_and(|item| {
                bounds.contains(&item, 0.0) && ["Slice", "Crystal"].into_iter().all(|label| {
                    view.find_role(AccessibleRole::RadioButton, label).is_ok_and(|tab| {
                        item.intersect(&element_rect(&tab)).is_none()
                    })
                })
            });
            passed &= ctx.expect(clear, "pattern-add-menu-placement", format!("menu item {rect:?} translates to {translated:?} within {bounds:?}"));
        }
    }
    window.set_size(LogicalSize::new(DEFAULT_SIZE.0, DEFAULT_SIZE.1));
    pump(50);
    passed
}

/// The foreground inset icon swaps the large picture in both directions at both sizes.
pub(super) fn press_swap_views(ctx: &mut Ctx<'_>, pattern: &ColorPatternWindow) {
    let model = pattern.global::<ColorPatternModel>();
    let window = pattern.window();
    let original_size = window.size();
    let limit = Duration::from_secs(10);
    for (width, height) in [DEFAULT_SIZE, MINIMUM_SIZE] {
        let size = LogicalSize::new(width, height);
        window.set_size(size);
        let ready = ctx.wait_for("the foreground Slice stage at the requested size", limit, || {
            window.size() == size.to_physical(window.scale_factor()) && swap_stage_shows(&model, 1)
        });
        if ready && press_swap_once(ctx, pattern, 2) {
            press_swap_once(ctx, pattern, 1);
        }
    }
    window.set_size(original_size);
    pump(50);
}

fn swap_stage_shows(model: &ColorPatternModel<'_>, view: i32) -> bool {
    let caption = model.get_inset_caption();
    let inset_matches = match view {
        1 => caption.as_str() == "Crystal",
        2 => caption.starts_with("Slice "),
        _ => false,
    };
    model.get_view() == view
        && inset_matches
        && !model.get_picker_open()
        && !model.get_gallery_open()
        && !model.get_confirm_discard()
        && model.get_preview_image().size().width > 0
        && model.get_inset_image().size().width > 0
}

fn press_swap_once(ctx: &mut Ctx<'_>, pattern: &ColorPatternWindow, target: i32) -> bool {
    let view = WindowView::of("ColorPatternWindow", pattern);
    let button = Control::named("Swap the views")
        .role(AccessibleRole::Button)
        .inside_component("PatternStage");
    // The full inset shares the icon's label. Only the inset's small foreground button has this
    // hint. Use its own coordinates and credit its own element.
    let icons: Vec<_> = button
        .find_all(&view)
        .into_iter()
        .filter(|item| item.accessible_description().is_some_and(|hint| {
            hint.as_str() == "Show this view large and the other one small."
        }))
        .collect();
    let [icon] = icons.as_slice() else {
        return ctx.expect(
            false,
            "pattern-swap-icon",
            format!("expected one foreground Swap the views icon, found {}", icons.len()),
        );
    };
    let window = pattern.window();
    let Some(at) = driving::center(window, icon, view.size) else {
        return ctx.expect(false, "pattern-swap-icon", "the foreground swap icon is outside the window");
    };
    let credit = Credit::pressed(&view.root, icon).drives("ColorPatternModel.swap_views");
    driving::send_pointer(window, at, None);
    driving::send_pointer(window, at, Some(true));
    let icon_took_press = swap_icon_pressed(window, icon);
    driving::send_pointer(window, at, Some(false));
    let icon_took_press = ctx.expect(
        icon_took_press,
        "pattern-swap-hit",
        "the foreground icon's own touch area did not take the pointer down",
    );
    let model = pattern.global::<ColorPatternModel>();
    let shown = ctx.wait_for(
        if target == 1 { "Crystal swaps to Slice" } else { "Slice swaps to Crystal" },
        Duration::from_secs(10),
        || swap_stage_shows(&model, target),
    );
    let swapped = icon_took_press && shown;
    credit.judge(swapped);
    swapped
}

/// The inset behind the icon swaps too. Read the actual down state before releasing the pointer
/// and require the grab to be inside the icon's own runtime item.
fn swap_icon_pressed(window: &slint::Window, icon: &ElementHandle) -> bool {
    let (Some(kind), Some(id)) = (icon.type_name(), icon.id()) else {
        return false;
    };
    let position = icon.absolute_position();
    let owns = |item: &ItemRc| {
        builtin_functions::item_absolute_position(item.clone()) == position
            && (0..item.element_count().unwrap_or(0)).any(|index| {
                item.element_type_names_and_ids(index)
                    .unwrap_or_default()
                    .iter()
                    .any(|(name, item_id)| *name == kind && *item_id == id)
            })
    };
    let root = ItemRc::new_root(WindowInner::from_pub(window).component());
    pressed_descendant(&root, &owns, false)
}

fn pressed_descendant(item: &ItemRc, owns: &impl Fn(&ItemRc) -> bool, inside: bool) -> bool {
    let inside = inside || owns(item);
    if inside && item.downcast::<TouchArea>().is_some_and(|touch| {
        TouchArea::FIELD_OFFSETS.pressed().apply_pin(touch.as_pin_ref()).get()
    }) {
        return true;
    }
    let mut child = item.first_child();
    while let Some(next) = child {
        if pressed_descendant(&next, owns, inside) {
            return true;
        }
        child = next.next_sibling();
    }
    false
}

fn sweep_picker(ctx: &mut Ctx<'_>, pattern: &ColorPatternWindow) {
    let model = pattern.global::<ColorPatternModel>();
    let window = pattern.window();
    for (width, height) in [DEFAULT_SIZE, MINIMUM_SIZE] {
        window.set_size(LogicalSize::new(width, height));
        pump(50);
        let view = WindowView::of("ColorPatternWindow", pattern);
        let Some(picker) = overlay_view(&view, "PatternPicker") else {
            ctx.expect(false, "pattern-picker-shown", "the window has no single color picker");
            continue;
        };
        ctx.sweep_view(&picker, "color picker");
        let picker_rect = element_rect(&picker.root);
        let bounds = Rect::new(0.0, 0.0, view.size.0, view.size.1);
        ctx.expect(bounds.contains(&picker_rect, 0.0), "pattern-picker-placed", format!("{picker_rect:?} lies outside {bounds:?}"));
        check_picker_shield(ctx, window, &view, &picker, &model);

    }
    window.set_size(LogicalSize::new(DEFAULT_SIZE.0, DEFAULT_SIZE.1));
    pump(50);
}

fn check_picker_shield(
    ctx: &mut Ctx<'_>,
    window: &slint::Window,
    view: &WindowView,
    picker: &WindowView,
    model: &ColorPatternModel<'_>,
) {
    let before = (model.get_slice_pos().to_bits(), model.get_view());
    for (role, label) in [
        (AccessibleRole::Slider, "Slice position in percent"),
        (AccessibleRole::Button, "Swap the views"),
    ] {
        let overlap = view.find_role(role, label).ok().and_then(|under| {
            element_rect(&picker.root).intersect(&element_rect(&under))
        });
        let Some(overlap) = overlap else {
            ctx.expect(false, "pattern-picker-shields", format!("the picker must cover part of {label}"));
            continue;
        };
        // Choose a point far from the right-aligned footer buttons.
        let at = (overlap.x + overlap.w / 8.0, overlap.center().1);
        driving::send_pointer(window, at, None);
        driving::send_pointer(window, at, Some(true));
        driving::send_pointer(window, at, Some(false));
        window.dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(at.0, at.1),
            delta_x: 0.0,
            delta_y: -120.0,
        });
        pump(50);
        ctx.expect(
            model.get_picker_open() && (model.get_slice_pos().to_bits(), model.get_view()) == before,
            "pattern-picker-shields",
            format!("a pointer or wheel event at {at:?} reached {label} under the picker"),
        );
    }
}

fn picker_slider_credit(ctx: &mut Ctx<'_>, pattern: &ColorPatternWindow) {
    let model = pattern.global::<ColorPatternModel>();
    model.invoke_picker_lch_changed(45.0, 40.0, 20.0);
    pump(200);
    let view = WindowView::of("ColorPatternWindow", pattern);
    let lch = || [model.get_picker_l(), model.get_picker_c(), model.get_picker_h()];
    let steps = [
        ("Lightness", [47.0, 40.0, 20.0]),
        ("Chroma", [47.0, 42.0, 20.0]),
        ("Hue in Degrees", [47.0, 42.0, 25.0]),
    ];
    for (label, expected) in steps {
        let slider = Control::named(label).role(AccessibleRole::Slider).inside_component("PatternPicker");
        let elements = slider.find_all(&view);
        let [element] = elements.as_slice() else {
            ctx.expect(false, "pattern-picker-slider", format!("the picker has no single {label} slider"));
            continue;
        };
        let credit = Credit::touched(&view.root, element);
        element.invoke_accessible_increment_action();
        pump(100);
        let actual = lch();
        credit.judge(ctx.expect(
            actual.into_iter().zip(expected).all(|(shown, wanted)| (shown - wanted).abs() < 1e-3),
            "pattern-picker-slider",
            format!("{label} left L, C and H at {actual:?} after increment, expected {expected:?}"),
        ));
    }
}

/// The window opens on a one-color zone: Convert gives it two colors, as one undo step.
pub(super) fn pattern_convert(ctx: &mut Ctx<'_>, window: &ColorPatternWindow) {
    let model = window.global::<ColorPatternModel>();
    model.invoke_select_layer(layer_id(&model, 0));
    pump(200);
    let shown = || ZoneColorShown {
        notice: model.get_legacy_notice(),
        tiles: model.get_color_tiles().row_count(),
        can_undo: model.get_can_undo(),
    };
    let problem = convert_problem(false, shown());
    if !ctx.expect(
        problem.is_none(),
        "pattern-legacy-shown",
        problem.unwrap_or_default(),
    ) {
        return;
    }
    let convert = Control::named("Convert").in_window(SecondaryWindow::ColorPattern);
    let credit = match driving::press(ctx.app, convert) {
        Ok(credit) => credit.drives("ColorPatternModel.convert_legacy"),
        Err(why) => {
            ctx.expect(false, "pattern-legacy-converted", why);
            return;
        }
    };
    pump(300);
    let problem = convert_problem(true, shown());
    let held = problem.is_none();
    ctx.expect(held, "pattern-legacy-converted", problem.unwrap_or_default());
    credit.judge(held);
    model.invoke_undo();
    pump(200);
    let problem = convert_problem(false, shown());
    checked(
        ctx,
        &["undo"],
        problem.is_none(),
        "pattern-legacy-undone",
        problem.unwrap_or_default(),
    );
    model.invoke_redo();
    pump(200);
    let problem = convert_problem(true, shown());
    checked(
        ctx,
        &["redo"],
        problem.is_none(),
        "pattern-legacy-redone",
        problem.unwrap_or_default(),
    );
    model.invoke_undo();
    pump(200);
}

/// Opens the picker on `slot` and drives one cancelled round: L, C and H, plane and hue-strip
/// drags, a hex value, a variant chip and Cancel without a change. Returns the layer's swatch
/// before the round (same after).
fn pattern_picker_cancel_round(
    ctx: &mut Ctx<'_>,
    window: &ColorPatternWindow,
    slot: i32,
) -> Option<slint::Color> {
    let model = window.global::<ColorPatternModel>();
    let swatch_of_row0 = || model.get_zone_rows().row_data(0).map(|row| row.swatch);
    let swatch_before = swatch_of_row0();
    model.invoke_open_picker(slot);
    pump(500);
    checked(
        ctx,
        &["open_picker"],
        model.get_picker_open() && !model.get_picker_title().is_empty(),
        "pattern-picker-opens",
        "open_picker did not open the picker with a title",
    );
    sweep_picker(ctx, window);
    picker_slider_credit(ctx, window);
    model.invoke_picker_lch_changed(60.0, 40.0, 200.0);
    pump(300);
    checked(
        ctx,
        &["picker_lch_changed"],
        (model.get_picker_l() - 60.0).abs() < 1.0,
        "pattern-picker-lightness",
        format!(
            "picker_lch_changed left the lightness at {}",
            model.get_picker_l()
        ),
    );
    for phase in 0..3 {
        model.invoke_picker_plane_pointer(0.3, 0.3, phase);
    }
    pump(300);
    checked(
        ctx,
        &["picker_plane_pointer"],
        (model.get_picker_l() - 70.0).abs() < 1.0,
        "pattern-picker-plane",
        format!("a drag on the plane left the lightness at {}", model.get_picker_l()),
    );
    for phase in 0..3 {
        model.invoke_picker_hue_pointer(0.5, phase);
    }
    pump(300);
    checked(
        ctx,
        &["picker_hue_pointer"],
        (model.get_picker_h() - 180.0).abs() < 1.0,
        "pattern-picker-hue",
        format!("a drag on the hue strip left the hue at {}", model.get_picker_h()),
    );
    ctx.expect(
        model.get_picker_open(),
        "pattern-picker-drags",
        "a drag on the picker's plane or hue strip closed it",
    );
    model.invoke_picker_field_edited(3, "#3366aa".into());
    model.invoke_picker_field_committed(3);
    pump(300);
    checked(
        ctx,
        &["picker_field_edited", "picker_field_committed"],
        model.get_picker_hex() == "#3366aa",
        "pattern-picker-hex",
        format!(
            "a committed hex value left the hex field at {}",
            model.get_picker_hex()
        ),
    );
    ctx.expect(
        model.get_picker_variants().row_count() > 0,
        "pattern-picker-variants",
        "the color picker offered no variant chip",
    );
    model.invoke_picker_variant_picked(0);
    pump(300);
    checked(
        ctx,
        &["picker_variant_picked"],
        model.get_picker_hex() != "#3366aa",
        "pattern-picker-variant",
        "a variant chip left the picked color as it was",
    );
    cancel_picker(ctx, window, slot, swatch_before);
    swatch_before
}

fn cancel_picker(
    ctx: &mut Ctx<'_>,
    window: &ColorPatternWindow,
    slot: i32,
    swatch_before: Option<slint::Color>,
) {
    let model = window.global::<ColorPatternModel>();
    for (kind, named) in [("PatternButton", "footer"), ("PatternIconButton", "header")] {
        let control = Control::named("Cancel")
            .kind(kind)
            .inside_component("PatternPicker")
            .in_window(SecondaryWindow::ColorPattern);
        let credit = match driving::pointer_press(ctx.app, control) {
            Ok(credit) => credit.drives("ColorPatternModel.picker_cancelled"),
            Err(why) => {
                ctx.expect(false, "pattern-picker-cancels", format!("{named}: {why}"));
                return;
            }
        };
        pump(200);
        let swatch = model.get_zone_rows().row_data(0).map(|row| row.swatch);
        let cancelled = ctx.expect(
            !model.get_picker_open() && swatch == swatch_before,
            "pattern-picker-cancels",
            format!("the {named} Cancel did not close the picker with the original swatch"),
        );
        credit.judge(cancelled);
        if !cancelled {
            return;
        }
        if named == "footer" {
            model.invoke_open_picker(slot);
            pump(200);
        }
    }
}

/// The color picker popover: it opens on a tile of the selected layer, takes the L, C and H
/// fields, plane and hue-strip drags, a hex value and a variant chip, cancels without a change,
/// and applies as one undo step.
pub(super) fn pattern_picker(ctx: &mut Ctx<'_>, window: &ColorPatternWindow) {
    let model = window.global::<ColorPatternModel>();
    model.invoke_select_layer(layer_id(&model, 0));
    pump(200);
    let swatch_of_row0 = || model.get_zone_rows().row_data(0).map(|row| row.swatch);
    let Some(slot) = model.get_color_tiles().row_data(0).map(|tile| tile.slot) else {
        ctx.expect(
            false,
            "pattern-tiles",
            "the selected layer offered no color tile",
        );
        return;
    };
    let Some(swatch_before) = pattern_picker_cancel_round(ctx, window, slot) else {
        return;
    };
    // Open again, change the color and apply once the solve is through.
    model.invoke_open_picker(slot);
    pump(500);
    model.invoke_picker_lch_changed(45.0, 55.0, 20.0);
    if !ctx.wait_for("the chosen color is solved in the stone", Duration::from_secs(60), || {
        !model.get_picker_solving() && model.get_picker_result_text().starts_with("In the stone at")
    }) {
        return;
    }
    let apply = Control::named("Use Color")
        .inside_component("PatternPicker")
        .in_window(SecondaryWindow::ColorPattern);
    let credit = match driving::pointer_press(ctx.app, apply) {
        Ok(credit) => credit.drives("ColorPatternModel.picker_applied"),
        Err(why) => {
            ctx.expect(false, "pattern-picker-applies", why);
            return;
        }
    };
    pump(400);
    // An undo step of an earlier edit would satisfy `can_undo` alone, so the layer's own swatch
    // must have changed, and one undo must bring the old one back.
    let swatch_after = swatch_of_row0();
    credit.judge(ctx.expect(
        !model.get_picker_open() && model.get_can_undo() && swatch_after != Some(swatch_before),
        "pattern-picker-applies",
        "Use Color did not close the picker with a changed layer color and an undo step",
    ));
    model.invoke_undo();
    pump(300);
    checked(
        ctx,
        &["undo"],
        swatch_of_row0() == Some(swatch_before),
        "pattern-picker-apply-undo",
        "one undo did not restore the layer's color from before picker_applied",
    );
    model.invoke_redo();
    pump(300);
    checked(
        ctx,
        &["redo"],
        swatch_of_row0() == swatch_after,
        "pattern-picker-apply-redo",
        "one redo did not bring the applied color back",
    );
}
