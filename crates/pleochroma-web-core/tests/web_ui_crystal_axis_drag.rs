//! Pins the browser's Crystal Axis handle interaction: the `CrystalAxisModel` pointer
//! callbacks, the three views' press/escape routing, the Render view's viewport outline, and
//! the drag glue (`src/views/manip/axis_drag.rs`, `queue.rs`, `drag.rs`, `mod.rs`) that
//! applies the shared `pleochroma_editor::manipulate::crystal_axis` rules as one coalescing
//! undo step.
//!
//! The page is wasm32-only, so its Slint files and Rust glue are checked as text here; the
//! hit test, the grab guard and the one-step undo run natively in `pleochroma-editor`
//! (`manipulate::crystal_axis_tests`, `session::tests::axis_drag`). The tests skip when the
//! web app is not next to this crate.

mod common;

use common::{sources, web_app};
use glam::Vec3;
use pleochroma_editor::{
    crystal_axis::EffectiveAxes,
    manipulate::{
        HANDLE_HIT_RADIUS_PX,
        crystal_axis::{AxisHandle, AxisView, axis_lines, handle_at},
    },
};

/// `text` with every run of whitespace folded to one space.
fn folded(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` with its `//` comments dropped, then folded.
fn code(text: &str) -> String {
    folded(&without_comments(text))
}

/// The text of `relative`, which `all` must contain.
fn source_of<'a>(all: &'a [(String, String)], relative: &str) -> &'a str {
    all.iter().find(|(path, _)| path == relative).map_or_else(
        || panic!("the web app has no {relative}"),
        |(_, text)| text.as_str(),
    )
}

/// Asserts every `wanted` text occurs in `text`.
fn assert_contains_all(text: &str, wanted: &[&str], what: &str) {
    for needle in wanted {
        assert!(text.contains(needle), "{what} lacks {needle:?}");
    }
}

/// `text` with its `//` comments dropped, so a comment naming a widget is not mistaken for one.
fn without_comments(text: &str) -> String {
    text.lines()
        .map(|line| line.split_once("//").map_or(line, |(code, _)| code))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The `CrystalAxisModel` global declares the handle's pointer callbacks and the Diagram
/// view's zoom that scales the grab radius.
#[test]
fn the_axis_model_declares_the_handle_pointer_callbacks() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let model = folded(source_of(&slint, "ui/components/crystal_axis_model.slint"));
    assert_contains_all(
        &model,
        &[
            "in property <float> view-zoom: 1.0;",
            "callback pressed(length, length) -> bool;",
            "callback hover(length, length);",
            "callback hover-left();",
            "callback drag-move(length, length);",
            "callback drag-end();",
            "callback drag-cancel();",
        ],
        "crystal_axis_model.slint",
    );
}

/// The Render, Solid and Diagram views call `CrystalAxisModel.pressed` before their orbit,
/// pan or handle hit test, drive the grabbed drag, clear the hover when the pointer leaves,
/// and cancel the drag on Escape; the window's Escape fallback cancels a held Render-tab
/// handle too, and the Render view draws the `solid_viewport` outline around its picture.
#[test]
fn the_three_views_route_their_pointer_to_the_axis_handles_first() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let solid_raw = source_of(&slint, "ui/views/solid.slint");
    let solid = code(solid_raw);
    assert_contains_all(
        &solid,
        &[
            "property <bool> axis-dragging: false;",
            "if CrystalAxisModel.dragging { root.axis-dragging = false; CrystalAxisModel.drag-cancel(); return accept; }",
            "CrystalAxisModel.hover-left();",
            "if root.axis-dragging { CrystalAxisModel.drag-move(self.mouse-x, self.mouse-y); }",
            "CrystalAxisModel.hover(self.mouse-x, self.mouse-y);",
            "CrystalAxisModel.pressed(self.mouse-x, self.mouse-y)",
            "root.axis-dragging = true;",
            "CrystalAxisModel.drag-end();",
            "if root.axis-dragging || root.handle-dragging || root.slice-dragging { root.swallow-click = true; }",
        ],
        "solid.slint",
    );
    let solid_press = solid
        .find("CrystalAxisModel.pressed(self.mouse-x, self.mouse-y)")
        .expect("solid.slint never calls CrystalAxisModel.pressed");
    let solid_handle = solid
        .find("ManipulateModel.handle-hit-test(self.mouse-x, self.mouse-y)")
        .expect("solid.slint has no facet handle hit test");
    assert!(
        solid_press < solid_handle,
        "solid.slint tests the Crystal Axis handles after the facet handles"
    );
    let diagram_raw = source_of(&slint, "ui/views/diagram.slint");
    let diagram = code(diagram_raw);
    assert_contains_all(
        &diagram,
        &[
            "property <bool> axis-dragging: false;",
            "property <bool> swallow-click: false;",
            "changed zoom => { CrystalAxisModel.view-zoom = root.zoom; }",
            "if CrystalAxisModel.dragging { root.axis-dragging = false; CrystalAxisModel.drag-cancel(); return accept; }",
            "CrystalAxisModel.hover-left();",
            "CrystalAxisModel.drag-move(root.unzoomed-x(self.mouse-x), root.unzoomed-y(self.mouse-y));",
            "CrystalAxisModel.hover(root.unzoomed-x(self.mouse-x), root.unzoomed-y(self.mouse-y));",
            "CrystalAxisModel.pressed(root.unzoomed-x(self.mouse-x), root.unzoomed-y(self.mouse-y))",
            "CrystalAxisModel.drag-end();",
            "if root.drag-distance < 3 && !root.swallow-click {",
        ],
        "diagram.slint",
    );
    let diagram_press = diagram
        .find("CrystalAxisModel.pressed(root.unzoomed-x(self.mouse-x), root.unzoomed-y(self.mouse-y))")
        .expect("diagram.slint never calls CrystalAxisModel.pressed");
    let diagram_pan = diagram
        .find("root.dragging = true;")
        .expect("diagram.slint has no pan start");
    assert!(
        diagram_press < diagram_pan,
        "diagram.slint starts the pan before testing the Crystal Axis handles"
    );
    let render_raw = source_of(&slint, "ui/views/render.slint");
    let render = code(render_raw);
    assert_contains_all(
        &render,
        &[
            "property <bool> axis-dragging: false;",
            "border-width: GuideModel.highlight-target == \"solid_viewport\" ? 2px : 1px;",
            "border-color: GuideModel.highlight-target == \"solid_viewport\" ? Theme.accent-cyan : Theme.border-subtle;",
            "CrystalAxisModel.hover-left();",
            "event.button == PointerEventButton.left && CrystalAxisModel.overlay-visible && CrystalAxisModel.pressed(self.mouse-x, self.mouse-y)",
            "root.axis-dragging = true;",
            "CrystalAxisModel.drag-move(self.mouse-x, self.mouse-y);",
            "CrystalAxisModel.hover(self.mouse-x, self.mouse-y);",
            "if event.kind == PointerEventKind.up { CrystalAxisModel.drag-end(); } else { CrystalAxisModel.drag-cancel(); }",
        ],
        "render.slint",
    );
    let render_press = render
        .find("CrystalAxisModel.pressed(self.mouse-x, self.mouse-y)")
        .expect("render.slint never calls CrystalAxisModel.pressed");
    let render_orbit = render
        .find("RenderModel.camera-moving(true);")
        .expect("render.slint has no orbit start");
    assert!(
        render_press < render_orbit,
        "render.slint starts the orbit before testing the Crystal Axis handles"
    );
    let app_slint = code(source_of(&slint, "ui/app.slint"));
    assert!(
        app_slint.contains(
            "if CrystalAxisModel.dragging { CrystalAxisModel.drag-cancel(); return accept; }"
        ),
        "the window's Escape fallback does not cancel a held Crystal Axis handle"
    );
}

/// The three views show the axis handle's hint through the manipulate hint line.
#[test]
fn the_axis_handle_hint_shows_in_all_three_views() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    for (view, toolbar_height) in [
        ("ui/views/render.slint", "24px"),
        ("ui/views/diagram.slint", "toolbar.top-height"),
    ] {
        let text = code(source_of(&slint, view));
        assert_contains_all(
            &text,
            &[
                "import { ManipulateModel } from \"../components/manipulate_model.slint\";",
                "import { ManipulateHintBar } from \"../components/manipulate_hint.slint\";",
                "if ManipulateModel.hint-text != \"\" && !ManipulateModel.slice-mode && !ManipulateModel.pick-mode && !ManipulateModel.provisional-active: ManipulateHintBar {",
            ],
            view,
        );
        assert!(
            text.contains(&format!("toolbar-height: {toolbar_height};")),
            "{view} does not place the manipulate hint line under its toolbar"
        );
    }
    let hint = code(source_of(&slint, "ui/components/manipulate_hint.slint"));
    assert!(
        hint.contains("text: ManipulateModel.hint-text;"),
        "the manipulate hint line does not show ManipulateModel.hint-text"
    );
}

/// The browser's Diagram has no zoom or clamp arithmetic of its own: it calls the UI kit's, and
/// works both pans out before it writes the zoom.
#[test]
fn the_browsers_diagram_uses_the_shared_arithmetic() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let diagram = code(source_of(&slint, "ui/views/diagram.slint"));
    assert_contains_all(
        &diagram,
        &["import { DiagramMath } from \"@pleochroma-kit/shared/diagram_math.slint\";"],
        "diagram.slint",
    );
    assert_eq!(diagram.matches("DiagramMath.unzoomed(").count(), 2);
    let handler = diagram
        .split_once("scroll-event(event) => {")
        .expect("the wheel handler")
        .1;
    let handler = handler
        .split_once("accept")
        .expect("the end of the handler")
        .0;
    let zoomed = "DiagramMath.wheel_zoom(root.zoom, event.delta-y / 1px)";
    assert_eq!(handler.matches(zoomed).count(), 1);
    let written = handler
        .rfind("root.zoom =")
        .expect("the handler writes the zoom");
    assert_eq!(handler.matches("DiagramMath.pan_about(").count(), 2);
    assert_eq!(handler[..written].matches("DiagramMath.pan_about(").count(), 2);
    for resize in ["changed width => {", "changed height => {"] {
        let body = diagram.split_once(resize).expect("a resize handler").1;
        let body = body.split_once(" }").expect("the end of the handler").0;
        assert!(body.contains("DiagramMath.clamp_pan("), "{resize} {body}");
    }
    for own in ["0.003", "min(6.0", "function clamp-pan"] {
        assert!(!diagram.contains(own), "diagram.slint still has {own}");
    }
}

/// The drag glue: the hit test reads the overlay's placed lines with `handle_at` and
/// `HANDLE_HIT_RADIUS_PX`, the grab passes `handle_grab_allowed`, the move applies
/// `AxisDrag::effects_at` results as one coalesced `SetRenderEffects` on a 16 ms queue,
/// release raises `CRYSTAL_AXIS_DRAGGED` and shows the overlay for the session, Escape
/// shares `undo_gesture` and raises `CRYSTAL_AXIS_DRAG_CANCELLED`, and hover shows the
/// shared handle hints.
#[test]
fn the_axis_drag_glue_uses_the_shared_rules_and_one_coalescing_key() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let drag = code(source_of(&rust, "src/views/manip/axis_drag.rs"));
    assert_contains_all(
        &drag,
        &[
            "let lines = views.axis_lines.as_ref()?;",
            "let radius = zoomed_hit_radius(handle_hit_radius(scale), view_zoom(ui));",
            "handle_at(lines, (x, y), radius)",
            "let allows = ui.global::<GuideModel>().invoke_allows_design_settings();",
            "if !handle_grab_allowed(allows, linked) {",
            "let locked = ui.global::<GuideModel>().get_locked_hint();",
            "set_hint(ui, locked.as_str());",
            "let Some(drag) = begin( handle, &design_state.session.design.render_effects, &material, &frame.view, frame.length, (pick.0, pick.1), coalesce_now(), ) else {",
            "drag::end_coalesce_run(ctx);",
            "let effects = drag.effects_at(&material, &frame.view, frame.length, (pick.0, pick.1))?;",
            "let Some(edit) = effects_edit(&session.design, effects) else {",
            ".apply_coalescing(edit, AXIS_DRAG_COALESCE_KEY, drag.gesture_now)",
            "finish_no_tier(ctx); axis_overlay::refresh(ctx);",
            "queue::post_axis(ctx, (x, y));",
            "raise(ctx, CRYSTAL_AXIS_DRAGGED);",
            "axis_overlay::show_for_session(ctx);",
            "drag::undo_gesture(ctx, anchor, generation);",
            "raise(ctx, CRYSTAL_AXIS_DRAG_CANCELLED);",
            "AXIS_HANDLE_HINT",
            "SECOND_HANDLE_HINT",
            "model.set_dragging(true);",
            "model.set_hovered(handle_index(handle));",
            "model.set_dragging(false);",
            "model.set_hovered(-1);",
            "model.on_pressed(",
            "model.on_hover(",
            "model.on_hover_left(",
            "model.on_drag_move(",
            "model.on_drag_end(",
            "model.on_drag_cancel(",
        ],
        "views/manip/axis_drag.rs",
    );
    let queue = code(source_of(&rust, "src/views/manip/queue.rs"));
    assert_contains_all(
        &queue,
        &[
            "static AXIS_POINT: RefCell<Option<(f32, f32)>> = const { RefCell::new(None) };",
            "pub(super) fn post_axis(ctx: &Ctx, point: (f32, f32)) {",
            "DRAIN.with(|timer| timer.start(TimerMode::Repeated, DRAIN_INTERVAL, move || tick(&ctx)));",
            "if let Some(point) = point { axis_drag::apply_point(ctx, point); }",
        ],
        "views/manip/queue.rs",
    );
    let manip = code(source_of(&rust, "src/views/manip/mod.rs"));
    assert_contains_all(
        &manip,
        &[
            "mod axis_drag;",
            "axis_drag::wire(ui, ctx);",
            "axis_drag: Option<AxisDrag>,",
            "axis_drag_generation: Option<u64>,",
        ],
        "views/manip/mod.rs",
    );
    let drag_rs = code(source_of(&rust, "src/views/manip/drag.rs"));
    assert_contains_all(
        &drag_rs,
        &[
            "pub(super) fn undo_gesture(ctx: &Ctx, anchor: GestureAnchor, applied_generation: Option<u64>) {",
            "undo_gesture(ctx, drag.anchor, drag.progress.applied_generation);",
        ],
        "views/manip/drag.rs",
    );
}

/// The browser's handle hit test reads the overlay's last placed lines (`AxisLines`, in the
/// view's logical coordinates) with the shared `handle_at` and `HANDLE_HIT_RADIUS_PX`: a
/// pointer on a handle's tip grabs it, one a radius and a half away misses, and the Second
/// Axis handle answers only while it is shown.
#[test]
fn the_placed_axis_lines_hit_their_tips_with_the_shared_radius() {
    let view = AxisView::Profile {
        center: (200.0, 150.0),
        scale: 40.0,
        offset: (0.0, 0.0),
    };
    let biaxial = EffectiveAxes {
        gamma: Vec3::Y,
        alpha: Some(Vec3::X),
        optic_half_angle: None,
    };
    let lines = axis_lines(&view, 1.0, &biaxial, &[], 1.0).expect("the axes place in the profile");
    let tip = lines.axis.tip;
    assert_eq!(
        handle_at(&lines, tip, HANDLE_HIT_RADIUS_PX),
        Some(AxisHandle::Axis)
    );
    let off = (HANDLE_HIT_RADIUS_PX.mul_add(1.5, tip.0), tip.1);
    assert_eq!(handle_at(&lines, off, HANDLE_HIT_RADIUS_PX), None);
    let second = lines
        .second
        .expect("a biaxial stone shows its Second Axis")
        .tip;
    assert_eq!(
        handle_at(&lines, second, HANDLE_HIT_RADIUS_PX),
        Some(AxisHandle::Second)
    );
    // A uniaxial stone has no Second Axis handle.
    let uniaxial = EffectiveAxes {
        alpha: None,
        ..biaxial
    };
    let only_axis = axis_lines(&view, 1.0, &uniaxial, &[], 1.0).expect("the axis places");
    assert_eq!(handle_at(&only_axis, second, HANDLE_HIT_RADIUS_PX), None);
}
