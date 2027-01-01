//! Scenarios: the controls of the Color Pattern window in the wired program: the layer sliders
//! under a real pointer and real keys, and the design the Stone view draws.

use super::{
    Scenario,
    editor::{Card, template_design},
    existing_install,
    pattern_layers::layer_id,
};
use crate::support::{
    Ctx, SecondaryWindow,
    app::{drain_events, pump, wait_until},
    driving,
    effects::Credit,
    library_designs,
};
use pleochroma_cut::{
    ColorPatternModel, ColorPatternWindow, LibraryModel, PreferencesModel, harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::{cell::Cell, rc::Rc, time::Duration};
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "color_pattern_layer_sliders",
            seed: existing_install,
            run: layer_sliders,
        },
        Scenario {
            name: "a_material_pattern_opens_on_the_slice_without_a_design",
            seed: existing_install,
            run: without_a_design,
        },
        Scenario {
            name: "a_closed_pattern_window_keeps_no_picture",
            seed: existing_install,
            run: closed_window_keeps_no_picture,
        },
        Scenario {
            name: "a_render_starts_once_after_the_last_edit",
            seed: existing_install,
            run: render_once_after_the_last_edit,
        },
        Scenario {
            name: "a_new_size_redraws_the_stage_without_a_timer",
            seed: existing_install,
            run: new_size_redraws,
        },
        Scenario {
            name: "a_library_design_lands_in_the_stone_view",
            seed: existing_install,
            run: library_design_lands,
        },
    ]
}

/// The longest an answer of the library may take.
const ANSWER_BOUND: Duration = Duration::from_secs(60);

/// Nothing is on view after the start: the window shows the Slice and Stone is off.
fn without_a_design(ctx: &mut Ctx<'_>) {
    let Some(window) = open_window(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    pump(300);
    let (available, view) = (model.get_design_preview_available(), model.get_view());
    ctx.expect(
        !available && view == 1,
        "pattern-no-design",
        format!("Stone available {available}, view {view}"),
    );
    model.invoke_cancel();
    pump(300);
    ctx.check_health("Color Pattern without a design");
}

/// With a real render: a closed window holds neither picture.
fn closed_window_keeps_no_picture(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let Some(window) = open_window(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    if !ctx.wait_for("the stone is drawn", ANSWER_BOUND, || {
        model.get_preview_image().size().width > 0
    }) {
        return;
    }
    let held = window.clone_strong();
    model.invoke_cancel();
    pump(300);
    let hidden = held.global::<ColorPatternModel>();
    let widths = (
        hidden.get_preview_image().size().width,
        hidden.get_inset_image().size().width,
    );
    ctx.expect(
        widths == (0, 0),
        "pattern-closed-pictures",
        format!("the closed window holds pictures of widths {widths:?}"),
    );
    ctx.check_health("a closed Color Pattern window");
}

/// Several edits in a row ask for one render, after the last of them.
fn render_once_after_the_last_edit(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let Some(window) = open_window(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    model.invoke_select_layer(layer_id(&model, 0));
    pump(400);
    let before = harness_support::color_pattern_renders();
    let size = model.get_size_value();
    for step in [1.0_f32, 2.0, 3.0] {
        model.invoke_size_changed(size - step);
        pump(50);
    }
    pump(400);
    let asked = harness_support::color_pattern_renders() - before;
    ctx.expect(
        asked == 1,
        "pattern-render-debounce",
        format!("{asked} renders asked for three edits"),
    );
    model.invoke_cancel();
    pump(200);
    model.invoke_discard_confirmed();
    pump(300);
    ctx.check_health("Color Pattern render debounce");
}

/// A larger window draws the slice at its new aspect; a hidden window is not told anything.
fn new_size_redraws(ctx: &mut Ctx<'_>) {
    let Some(window) = open_window(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    if !ctx.wait_for("the slice is drawn", ANSWER_BOUND, || {
        model.get_preview_image().size().width > 0
    }) {
        return;
    }
    let aspect = || {
        let size = model.get_preview_image().size();
        (size.width, size.height)
    };
    let before = aspect();
    let credit = Credit::callback("ColorPatternModel.stage_resized");
    window
        .window()
        .set_size(slint::LogicalSize::new(1500.0, 800.0));
    pump(300);
    let redrawn = ctx.wait_for("the new size is drawn", ANSWER_BOUND, || aspect() != before);
    credit.judge(redrawn);
    model.invoke_cancel();
    pump(300);
    let calls = Rc::new(Cell::new(0_u32));
    let seen = Rc::clone(&calls);
    model.on_stage_resized(move || seen.set(seen.get() + 1));
    pump(2000);
    ctx.expect(
        calls.get() == 0,
        "pattern-hidden-window-quiet",
        format!("the hidden window was told {} new sizes", calls.get()),
    );
    ctx.check_health("a resized Color Pattern window");
    // The counter took the place of the app's handler: what follows gets a fresh app.
    let _ = ctx.restart("a fresh app after the counted sizes", || Ok(()));
}

/// The design of the selected library row arrives after the window opened. `pressed`: a view
/// chosen while it is still on its way, which then stays. The answer of the library comes over
/// the event loop, so it has not arrived before the loop runs.
fn open_before_the_design_lands(ctx: &mut Ctx<'_>, pressed: Option<i32>) {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let Some(window) = harness_support::color_pattern_window() else {
        ctx.expect(
            false,
            "pattern-library-window",
            "the Color Pattern window did not open",
        );
        return;
    };
    let model = window.global::<ColorPatternModel>();
    let early = (model.get_design_preview_available(), model.get_view());
    ctx.expect(
        early == (false, 1),
        "pattern-library-waits",
        format!("before the design arrived: {early:?}"),
    );
    if let Some(view) = pressed {
        model.invoke_view_changed(view);
    }
    if !ctx.wait_for("the design of the row is taken", ANSWER_BOUND, || {
        model.get_design_preview_available()
    }) {
        return;
    }
    pump(300);
    let view = model.get_view();
    ctx.expect(
        view == pressed.unwrap_or(0),
        "pattern-library-view",
        format!("the window shows view {view}, chosen {pressed:?}"),
    );
    model.invoke_cancel();
    pump(300);
}

/// A library row is selected, and its design is read while the window is already open.
fn library_design_lands(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if !ctx.wait_for("the library is listed", ANSWER_BOUND, || {
        library.get_diagram_list().row_count() > 0
    }) {
        return;
    }
    let Some(row) = library.get_diagram_list().row_data(0) else {
        ctx.expect(false, "listed-row", "the library lists no row");
        return;
    };
    library.invoke_select_diagram(row.id);
    if !ctx.wait_for("the stone of the row is built", ANSWER_BOUND, || {
        library.get_detail_geometry_ready()
    }) {
        return;
    }
    open_before_the_design_lands(ctx, None);
    open_before_the_design_lands(ctx, Some(2));
    ctx.check_health("Color Pattern on a library design");
}

/// The window, once it is open.
fn open_window(ctx: &mut Ctx<'_>) -> Option<ColorPatternWindow> {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let opened = wait_until(Duration::from_secs(10), || {
        harness_support::is_window_open(SecondaryWindow::ColorPattern)
    });
    ctx.expect(
        opened,
        "pattern-controls-window",
        "the Color Pattern window did not open",
    );
    harness_support::color_pattern_window().filter(|_| opened)
}

/// Presses the slider labelled `label` a quarter along, moves it `moves` times a twelfth of its
/// travel to the right and releases. Returns `read` before the press and after each move; `None`
/// when the slider is not there.
fn drag(
    window: &ColorPatternWindow,
    label: &str,
    moves: usize,
    read: impl Fn() -> f32,
) -> Option<Vec<f32>> {
    let slider = Ctx::secondary_view(SecondaryWindow::ColorPattern)?
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Slider))?;
    let (at, size) = (slider.absolute_position(), slider.size());
    // The thumb is 14 px wide, so its center travels the width less 14 px.
    let unit = (size.width - 14.0) / 12.0;
    let mut x = 3.0f32.mul_add(unit, at.x + 7.0);
    let y = at.y + size.height / 2.0;
    let mut seen = vec![read()];
    window.window().dispatch_event(WindowEvent::PointerPressed {
        position: LogicalPosition::new(x, y),
        button: PointerEventButton::Left,
    });
    for _ in 0..moves {
        x += unit;
        window.window().dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(x, y),
        });
        drain_events();
        pump(50);
        seen.push(read());
    }
    window.window().dispatch_event(WindowEvent::PointerReleased {
        position: LogicalPosition::new(x, y),
        button: PointerEventButton::Left,
    });
    drain_events();
    pump(100);
    Some(seen)
}

/// Every value differs from the one before it.
fn each_differs(values: &[f32]) -> bool {
    values
        .windows(2)
        .all(|pair| (pair[0] - pair[1]).abs() > f32::EPSILON)
}

/// One press and release of the Right arrow.
fn right_arrow(window: &ColorPatternWindow) {
    driving::stroke_for(window.window(), Key::RightArrow, 50);
}

/// Switches the interface and shows the window in it.
fn set_simple(ctx: &Ctx<'_>, model: &ColorPatternModel<'_>, simple: bool) {
    let preferences = ctx.app.ui().global::<PreferencesModel>();
    preferences.set_simple_mode(simple);
    preferences.invoke_simple_mode_changed(simple);
    pump(300);
    // The window reads the mode when it is presented: select the top layer again.
    model.invoke_select_layer(layer_id(model, 0));
    pump(300);
}

/// A real drag over several steps on both layer sliders, Undo and the arrow keys.
fn layer_sliders(ctx: &mut Ctx<'_>) {
    let Some(window) = open_window(ctx) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    let Some(slab) = model
        .get_shape_options()
        .iter()
        .position(|name| name == "Slab")
        .and_then(|at| i32::try_from(at).ok())
    else {
        ctx.expect(false, "pattern-controls-shapes", "no Slab in the shape list");
        return;
    };
    model.invoke_add_zone(slab);
    pump(300);

    set_simple(ctx, &model, true);
    let credit = Credit::callback("ColorPatternModel.size_changed");
    let sizes = drag(&window, "Thickness", 3, || model.get_size_value());
    let seen = sizes.as_deref().is_some_and(each_differs);
    ctx.expect(
        seen,
        "pattern-controls-size-drag",
        format!("the Thickness slider did not follow the drag: {sizes:?}"),
    );
    credit.judge(seen);

    set_simple(ctx, &model, false);
    let held = model.get_param_rows();
    let Some(first) = held.row_data(0) else {
        ctx.expect(false, "pattern-controls-rows", "no parameter row");
        return;
    };
    let value = || model.get_param_rows().row_data(0).map_or(0.0, |row| row.value);
    let credit = Credit::callback("ColorPatternModel.param_changed");
    let values = drag(&window, "Lower Edge", 5, value);
    let same_list = model.get_param_rows() == held;
    let seen = values.as_deref().is_some_and(each_differs) && same_list;
    ctx.expect(
        seen,
        "pattern-controls-param-drag",
        format!("the parameter slider did not follow the drag: {values:?}, same list {same_list}"),
    );
    credit.judge(seen);

    model.invoke_undo();
    pump(200);
    let undone = value();
    let row = model.get_param_rows().row_data(0);
    let wanted = row.map(|row| format!("{} {}", row.text, row.unit));
    let shown = Ctx::secondary_view(SecondaryWindow::ColorPattern).and_then(|view| {
        view.by_label("Lower Edge")
            .into_iter()
            .find(|e| e.accessible_role() == Some(AccessibleRole::Slider))
            .and_then(|e| e.accessible_value())
            .map(|value| value.to_string())
    });
    ctx.expect(
        (undone - first.value).abs() < 1e-3 && shown == wanted,
        "pattern-controls-undo",
        format!("after Undo the row reads {undone}, the slider {shown:?}, wanted {wanted:?}"),
    );
    let mut before = undone;
    for _ in 0..2 {
        right_arrow(&window);
        let after = value();
        ctx.expect(
            (after - before - first.step).abs() < 1e-3,
            "pattern-controls-arrow",
            format!("an arrow press moved the value {before} -> {after}"),
        );
        before = after;
    }

    model.invoke_cancel();
    pump(200);
    model.invoke_discard_confirmed();
    pump(300);
    ctx.check_health("Color Pattern layer sliders");
}
