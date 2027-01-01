//! Pins the browser's Crystal Axis overlay: the `CrystalAxisModel` global and its line struct,
//! the drawing component, the toolbar pills of the three views and the HUD's Axis and
//! Doubling figures.
//!
//! The page is wasm32-only, so its Slint files and Rust glue are checked as text here; the
//! stored toggle and the axes the picture traces are tested natively in `src/settings/tests.rs`
//! and `src/settings/tests_axis.rs`. The tests skip when the web app is not next to this crate.

mod common;

use common::{sources, web_app};

/// `text` with every run of whitespace folded to one space.
fn folded(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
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

/// The desktop's Crystal Axis tooltip (the Show group's hint).
const HINT: &str = "Show the stone's crystal axis over it, with a handle to turn it. A biaxial stone also shows its Second Axis. It switches on by itself the first time you set the axis.";

/// The tooltip of the Render tab's pill while the picture does not follow the design.
const UNLINKED_TIP: &str =
    "The picture uses the Render Settings' own material: switch Linked to Design on.";

/// The pill's click handler: the switch flips and reports its new value.
const PILL_CLICK: &str = "CrystalAxisModel.show-axis = !CrystalAxisModel.show-axis; CrystalAxisModel.show-axis-toggled(CrystalAxisModel.show-axis);";

/// The `CrystalAxisModel` global, its line struct and their export from `app.slint`.
#[test]
fn the_axis_overlay_model_is_exported_with_its_lines() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let model = source_of(&slint, "ui/components/crystal_axis_model.slint");
    assert_contains_all(
        &folded(model),
        &[
            "export struct AxisLine { x0: length, y0: length, x1: length, y1: length, }",
            "export global CrystalAxisModel {",
            "in-out property <bool> show-axis: false;",
            "in property <bool> available: false;",
            "in property <bool> render-linked: true;",
            "in property <bool> overlay-visible: false;",
            "in property <bool> biaxial: false;",
            "in property <AxisLine> axis-line;",
            "in property <bool> second-visible: false;",
            "in property <AxisLine> second-line;",
            "in property <[AxisLine]> third-lines: [];",
            "in property <[AxisLine]> optic-lines: [];",
            "in property <[AxisLine]> silk-lines: [];",
            "in property <int> hovered: -1;",
            "in-out property <bool> dragging: false;",
            "callback show-axis-toggled(bool);",
        ],
        "crystal_axis_model.slint",
    );
    let app_slint = source_of(&slint, "ui/app.slint");
    assert_contains_all(
        app_slint,
        &[
            "import { AxisLine, CrystalAxisModel } from \"components/crystal_axis_model.slint\";",
            "export { CrystalAxisModel, AxisLine }",
        ],
        "app.slint",
    );
}

/// The overlay component draws the desktop's colors, stroke widths, letters and labels, and
/// takes no pointer events.
#[test]
fn the_overlay_draws_the_desktop_axis_lines_markers_and_labels() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let overlay = source_of(&slint, "ui/components/crystal_axis_overlay.slint");
    assert_contains_all(
        &folded(overlay),
        &[
            "export component CrystalAxisOverlay inherits Rectangle",
            "in property <float> zoom: 1.0;",
            "in property <length> pan-x: 0px;",
            "in property <length> pan-y: 0px;",
            "property <color> axis-color: Theme.accent-purple;",
            "property <color> second-color: Theme.accent-emerald;",
            "property <color> third-color: Theme.accent-cyan;",
            "property <color> optic-color: Theme.text-primary;",
            "property <bool> biaxial: CrystalAxisModel.biaxial;",
            "stroke: root.axis-color.transparentize(0.15);",
            "stroke: root.second-color.transparentize(0.15);",
            "stroke: Theme.accent-amber.transparentize(0.1);",
            "stroke-width: 2px * ManipulateModel.handle-scale;",
            "stroke-width: 1.5px * ManipulateModel.handle-scale;",
            "letter: root.biaxial ? \"Z (γ)\" : \"c-axis\";",
            "letter: \"X (α)\";",
            "text: \"Y (β)\";",
            "text: \"Optic axis\";",
            "property <length> marker-size: (root.active ? 18px : 14px) * ManipulateModel.handle-scale;",
            "border-color: Theme.bg-darkest;",
            "component AxisMarker inherits Rectangle",
            "component AxisLabel inherits Text",
            "dashed: true;",
        ],
        "crystal_axis_overlay.slint",
    );
    let code = without_comments(overlay);
    for widget in ["TouchArea", "FocusScope"] {
        assert!(
            !code.contains(widget),
            "the overlay takes no pointer events, but has {widget}"
        );
    }
}

/// The Render, Solid and Diagram views mount the overlay over their picture; the Diagram view
/// passes its zoom and pan, and the Solid view mounts it beside the facet handles.
#[test]
fn the_three_views_mount_the_crystal_axis_overlay() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let render = folded(source_of(&slint, "ui/views/render.slint"));
    let solid = folded(source_of(&slint, "ui/views/solid.slint"));
    let diagram = folded(source_of(&slint, "ui/views/diagram.slint"));
    assert_contains_all(
        &render,
        &[
            "if CrystalAxisModel.overlay-visible: CrystalAxisOverlay { }",
            "import { CrystalAxisOverlay } from \"../components/crystal_axis_overlay.slint\";",
        ],
        "render.slint",
    );
    assert_contains_all(
        &solid,
        &[
            "if CrystalAxisModel.overlay-visible: CrystalAxisOverlay { }",
            "import { CrystalAxisOverlay } from \"../components/crystal_axis_overlay.slint\";",
        ],
        "solid.slint",
    );
    let axis_at = solid
        .find("if CrystalAxisModel.overlay-visible: CrystalAxisOverlay")
        .expect("solid.slint does not mount CrystalAxisOverlay");
    let handles_at = solid
        .find("if ManipulateModel.handles-visible: ManipulateOverlay")
        .expect("solid.slint does not mount ManipulateOverlay");
    assert!(
        axis_at < handles_at,
        "the Crystal Axis overlay sits over the stone, under the facet handles"
    );
    assert_contains_all(
        &diagram,
        &[
            "if CrystalAxisModel.overlay-visible: CrystalAxisOverlay { zoom: root.zoom; pan-x: root.pan-x; pan-y: root.pan-y; }",
            "import { CrystalAxisOverlay } from \"../components/crystal_axis_overlay.slint\";",
        ],
        "diagram.slint",
    );
}

/// The Render toolbar's pill (before Settings, disabled while unlinked), the Solid toolbar's
/// pill (after Snap) and the Diagram toolbar's pill: visible for an anisotropic material,
/// active from the switch, the desktop hint, the lesson highlight and the toggle click. The
/// Render toolbar's width that the progress text clears includes the new pill.
#[test]
fn the_toolbars_carry_the_crystal_axis_pill() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let render_text = source_of(&slint, "ui/views/render.slint");
    let render = folded(render_text);
    assert_contains_all(
        &render,
        &[
            "text: \"Crystal Axis\";",
            HINT,
            UNLINKED_TIP,
            "hint: !CrystalAxisModel.render-linked ?",
            "visible: CrystalAxisModel.available;",
            "enabled: CrystalAxisModel.render-linked;",
            "active: CrystalAxisModel.show-axis;",
            "highlighted: GuideModel.highlight-target == \"crystal_axis_toggle\";",
            PILL_CLICK,
            "root.width < progress.preferred-width + 16px + 8px + 355px + 8px ? 38px : 8px;",
        ],
        "render.slint",
    );
    let axis_at = render_text
        .find("text: \"Crystal Axis\"")
        .expect("the Render toolbar has no Crystal Axis pill");
    let settings_at = render_text
        .find("text: \"Settings\"")
        .expect("the Render toolbar has no Settings pill");
    assert!(
        axis_at < settings_at,
        "the Render toolbar's Crystal Axis pill comes before Settings"
    );
    let solid_text = source_of(&slint, "ui/components/solid_toolbar.slint");
    let solid = folded(solid_text);
    assert_contains_all(
        &solid,
        &[
            "text: \"Crystal Axis\";",
            HINT,
            "visible: CrystalAxisModel.available;",
            "active: CrystalAxisModel.show-axis;",
            "highlighted: GuideModel.highlight-target == \"crystal_axis_toggle\";",
            PILL_CLICK,
            "import { CrystalAxisModel } from \"crystal_axis_model.slint\";",
        ],
        "solid_toolbar.slint",
    );
    let snap = solid_text
        .find("text: \"Snap\"")
        .expect("the Solid toolbar has no Snap pill");
    let axis_at = solid_text
        .find("text: \"Crystal Axis\"")
        .expect("the Solid toolbar has no Crystal Axis pill");
    let slice = solid_text
        .find("text: \"Slice\"")
        .expect("the Solid toolbar has no Slice pill");
    assert!(
        snap < axis_at && axis_at < slice,
        "the Solid toolbar's Crystal Axis pill follows Snap and precedes Slice"
    );
    let diagram = folded(source_of(&slint, "ui/components/diagram_toolbar.slint"));
    assert_contains_all(
        &diagram,
        &[
            "text: \"Crystal Axis\";",
            HINT,
            "visible: CrystalAxisModel.available;",
            "active: CrystalAxisModel.show-axis;",
            "highlighted: GuideModel.highlight-target == \"crystal_axis_toggle\";",
            PILL_CLICK,
            "import { CrystalAxisModel } from \"crystal_axis_model.slint\";",
        ],
        "diagram_toolbar.slint",
    );
}

/// The HUD's model carries the Axis text and the Doubling flag from the render settings; the
/// wide layout shows Axis after Extinction and Doubling while `doubling-shown`, and the
/// compact layout puts both on a fourth row. Doubling no longer depends on being above 0.
#[test]
fn the_hud_shows_axis_and_doubling_for_an_anisotropic_stone() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let model = folded(source_of(&slint, "ui/components/metrics_model.slint"));
    assert_contains_all(
        &model,
        &[
            "in property <string> axis-text: \"\";",
            "in property <float> doubling-arcmin: 0;",
            "in property <bool> doubling-shown: false;",
        ],
        "metrics_model.slint",
    );
    let hud_text = source_of(&slint, "ui/components/metrics_hud.slint");
    let hud = folded(hud_text);
    assert_contains_all(
        &hud,
        &[
            "if !root.compact && MetricsModel.axis-text != \"\": Stat { label: \"Axis:\"; value: MetricsModel.axis-text; tint: Theme.accent-purple; }",
            "if !root.compact && MetricsModel.doubling-shown: Stat { label: \"Doubling:\"; value: Math.round(MetricsModel.doubling-arcmin * 10.0) / 10.0 + \" arcmin\"; tint: Theme.text-secondary; }",
            "if MetricsModel.has-metrics && root.compact && (MetricsModel.axis-text != \"\" || MetricsModel.doubling-shown): HorizontalLayout {",
            "if MetricsModel.axis-text != \"\": Stat { label: \"Axis:\"; value: MetricsModel.axis-text; tint: Theme.accent-purple; }",
            "if MetricsModel.doubling-shown: Stat { label: \"Doubling:\"; value: Math.round(MetricsModel.doubling-arcmin * 10.0) / 10.0 + \" arcmin\"; tint: Theme.text-secondary; }",
        ],
        "metrics_hud.slint",
    );
    assert!(
        !hud.contains("doubling-arcmin > 0.0"),
        "Doubling still shows only while its value is above 0"
    );
    assert_eq!(
        hud.matches("label: \"Doubling:\";").count(),
        2,
        "the wide layout and the compact fourth row each show Doubling once"
    );
    assert_eq!(
        hud.matches("label: \"Axis:\";").count(),
        2,
        "the wide layout and the compact fourth row each show Axis once"
    );
    let wide_extinction = hud
        .find("label: \"Extinction:\";")
        .expect("the wide layout has no Extinction stat");
    let wide_axis = hud
        .find("label: \"Axis:\";")
        .expect("the wide layout has no Axis stat");
    assert!(
        wide_extinction < wide_axis,
        "the wide layout shows Axis after Extinction"
    );
}

/// The page's Rust glue for the switch: the overlay module declared and wired, seeded from the
/// settings and recomputed on the toggle (storing the switch and raising `CRYSTAL_AXIS_SHOWN`
/// only when the line turns on), on the session switch-on without saving; the Render view is
/// gated on Linked to Design and the placed lines follow the active view's picture.
#[test]
fn the_axis_overlay_glue_follows_the_views_the_switch_and_the_link() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let overlay_text = source_of(&rust, "src/views/axis_overlay.rs");
    let overlay = folded(overlay_text);
    assert_contains_all(
        &overlay,
        &[
            "pub fn wire(ui: &AppWindow, ctx: &Ctx) { let show = ctx.state.borrow().settings.axis.show_crystal_axis;",
            "model.set_show_axis(show);",
            "pub fn show_for_session(ctx: &Ctx) {",
            "if !model.get_show_axis() { model.set_show_axis(true); } refresh(ctx); }",
            "pub fn refresh(ctx: &Ctx) {",
            "pub fn frame_landed(ui: &AppWindow, app: &WebApp, views: &mut ViewsState) {",
            "axis_lines(&view, length, axes, &silk, 1.0)",
            "if !app.settings.link_material { return None; }",
            "traced_length( Some(LENGTH_FRACTION * f64_to_f32(views.radius())), camera.distance, )",
            "let (view, length) = view_of(geometry)?;",
            "contain_fit( views.view_size.0, views.view_size.1, geometry.size.0, geometry.size.1, )?",
            "fn view_in_logical(view: AxisView, fit: ContainFit) -> AxisView",
            "AxisView::Camera { camera, size, .. } => AxisView::Camera { camera, size: ScreenSize::new(size.width * fit.scale, size.height * fit.scale), offset: (fit.offset_x, fit.offset_y), }",
            "views.axis_lines = Some(lines);",
        ],
        "views/axis_overlay.rs",
    );
    assert_contains_all(
        &overlay,
        &[
            "ctx.state.borrow_mut().settings.axis.show_crystal_axis = show; schedule_save(ctx); if show { raise(ctx, CRYSTAL_AXIS_SHOWN); } refresh(ctx);",
        ],
        "views/axis_overlay.rs toggle",
    );
    let show_start = overlay_text
        .find("pub fn show_for_session")
        .expect("axis_overlay.rs has no show_for_session");
    let refresh_start = overlay_text
        .find("pub fn refresh(")
        .expect("axis_overlay.rs has no refresh");
    let show_body = folded(&overlay_text[show_start..refresh_start]);
    assert!(
        !show_body.contains("schedule_save") && !show_body.contains("CRYSTAL_AXIS_SHOWN"),
        "show_for_session turns the overlay on for the session without saving or raising"
    );
}

/// The page's Rust glue stays in step with the shown frames, the views' poll, the camera, the
/// tab, the render size, a Render Settings edit and the link switch, keeps the last lines in the
/// views state, and feeds the HUD's Axis and Doubling figures from `settings::axis`.
#[test]
fn the_axis_overlay_refreshes_with_frames_camera_tabs_and_edits() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let views_mod = folded(source_of(&rust, "src/views/mod.rs"));
    assert_contains_all(
        &views_mod,
        &["pub mod axis_overlay;", "axis_overlay::wire(ui, ctx);"],
        "views/mod.rs",
    );
    let state = folded(source_of(&rust, "src/views/state.rs"));
    assert_contains_all(
        &state,
        &[
            "pub axis_lines: Option<AxisLines>,",
            "self.axis_lines = None;",
        ],
        "views/state.rs",
    );
    let refresh = folded(source_of(&rust, "src/views/refresh.rs"));
    assert_eq!(
        refresh
            .matches("super::axis_overlay::refresh(ctx);")
            .count(),
        1,
        "the views' poll refreshes the Crystal Axis overlay"
    );
    assert_eq!(
        refresh
            .matches("super::axis_overlay::frame_landed(ui, app, views);")
            .count(),
        3,
        "every path a frame can land on refreshes the Crystal Axis overlay"
    );
    let callbacks = folded(source_of(&rust, "src/app/callbacks.rs"));
    assert_eq!(
        callbacks
            .matches("crate::views::axis_overlay::refresh(")
            .count(),
        3,
        "the tab switch, the camera change and the render size change refresh the overlay"
    );
    let panel = folded(source_of(&rust, "src/render/panel.rs"));
    assert!(
        panel.contains("crate::views::axis_overlay::refresh(ctx);"),
        "a Render Settings edit does not refresh the Crystal Axis overlay"
    );
    let hud = folded(source_of(&rust, "src/metrics/hud.rs"));
    assert_contains_all(
        &hud,
        &[
            "push_axis(ctx); let params = MetricsJob::from_scene(spec, tools);",
            "push_axis(ctx); set_pending(ctx, true);",
            "axis::shown_axes(&app.settings, design, &app.custom_materials)",
            "model.set_axis_text(axis::axis_angle_text(axes.as_ref()).into());",
            "model.set_doubling_shown(axis::doubling_shown( &app.settings, design, &app.custom_materials, ));",
            "model.set_axis_text(slint::SharedString::new());",
            "model.set_doubling_shown(false);",
        ],
        "metrics/hud.rs",
    );
    let state = folded(source_of(&rust, "src/app/state.rs"));
    assert!(
        state.contains("pub show_silk_directions: bool,"),
        "the app does not hold the Show Silk Directions session switch"
    );
}
