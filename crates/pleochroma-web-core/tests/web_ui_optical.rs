//! Pins the browser's Optical Diagnostics: the Diagnostics pill, the panel, the map and
//! rock-layer images over the Render picture, the hover read-out, the controller and the
//! export's diagnostic pass and companion file.
//!
//! The page is wasm32-only, so its Slint files and callbacks are checked as text here; the
//! shared presentation rules (`optical_view`) are tested natively in `pleochroma-editor`. The
//! tests skip when the web app is not next to this crate.

mod common;

use common::{sources, web_app};
use std::fs;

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

/// The body of `fn name` in `source` from its signature to the next top-level item, whitespace
/// folded.
fn function_text(source: &str, name: &str) -> String {
    let needle = format!("fn {name}(");
    let start = source
        .find(&needle)
        .unwrap_or_else(|| panic!("the source has no fn {name}"));
    let rest = &source[start..];
    let end = [
        "\nfn ",
        "\npub(super) fn ",
        "\npub(super) ",
        "\npub fn ",
        "\npub const ",
        "\nconst ",
        "\nstruct ",
        "\nimpl ",
    ]
    .iter()
    .filter_map(|marker| rest[1..].find(marker))
    .min()
    .map_or(rest.len(), |offset| offset + 1);
    folded(&rest[..end])
}

/// The labels and notes of the desktop's Optical Diagnostics panel, as the browser shows them.
const PANEL_LITERALS: [&str; 27] = [
    "Enable Optical Diagnostics",
    "Windowing (/)",
    "Extinction (X)",
    "Brilliance (Dots)",
    "Fire (Dispersion Potential)",
    "Scintillation",
    "Static When Rocked (Hatched)",
    "Viewer's Reflection",
    "Opacity",
    "Reset to 45%",
    "Refresh Diagnostic Map",
    "Diagnostic Map on Neutral Stone",
    "Look at This Design",
    "Looking...",
    "Analytical light paths at this viewing angle.",
    "Rated table up under the grading tray, rocked by up to 6°. Not this view's light.",
    "Shown from above the girdle only.",
    "Takes a few seconds. Rated under the grading tray.",
    "Enable Optical Diagnostics to look at this design.",
    "Legend: cyan / windowing (light that leaves through the pavilion; the render shows the backdrop there); magenta X extinction; green dots returned; gold stipple dispersion potential (color spread, 0.38 to 1.22 degrees).",
    "Scintillation: how much each spot changes over a rock of ±3° in two directions.",
    "Magenta hatching: static when rocked (the same lit or dark state in every pose of the rock).",
    "Cyan fill: viewer's reflection (the stone shows the viewer's own reflection there, table up).",
    "Shares of the picture's samples. The card counts spots of the face along one line of sight, so its figures can differ. Fire is separate from the three classes.",
    "Optical Diagnostics Panel",
    "Scintillation layer",
    "Static when rocked layer",
];

/// The panel's `Viewer's reflection layer` label, kept out of the array for its length.
const VIEWER_LAYER_LABEL: &str = "Viewer's reflection layer";

#[test]
fn the_render_tab_draws_optical_diagnostics() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let panel = source_of(&slint, "ui/components/optical_panel.slint");
    for literal in PANEL_LITERALS {
        assert!(
            panel.contains(&format!("\"{literal}\"")),
            "optical_panel.slint lacks the label {literal:?}"
        );
    }
    assert!(
        panel.contains(&format!("\"{VIEWER_LAYER_LABEL}\"")),
        "optical_panel.slint lacks the label {VIEWER_LAYER_LABEL:?}"
    );
    let render = folded(source_of(&slint, "ui/views/render.slint"));
    assert!(
        render.contains("text: \"Diagnostics\""),
        "the Render tab's toolbar has no Diagnostics pill"
    );
    assert!(
        render.contains("if OpticalModel.panel-open: OpticalPanel {"),
        "render.slint does not place OpticalPanel"
    );
    assert!(
        render.contains("import { OpticalPanel } from \"../components/optical_panel.slint\";"),
        "render.slint does not import OpticalPanel"
    );
    let export = folded(source_of(&slint, "ui/components/export_dialog.slint"));
    assert!(
        export.contains("\"Include Optical Diagnostics (4 Samples/Pixel)\""),
        "the export dialog offers no optical diagnostics"
    );
    let app_slint = source_of(&slint, "ui/app.slint");
    assert!(
        app_slint.contains("import { OpticalModel } from \"models/optical_model.slint\";"),
        "app.slint does not import OpticalModel"
    );
    assert!(
        app_slint.contains("export { OpticalModel }"),
        "OpticalModel is not exported from app.slint"
    );
}

#[test]
fn the_optical_model_carries_the_panel_state() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let model = source_of(&slint, "ui/models/optical_model.slint");
    assert_contains_all(
        model,
        &[
            "export global OpticalModel",
            "in-out property <bool> enabled: false;",
            "in-out property <bool> panel-open: false;",
            "in-out property <bool> windowing: true;",
            "in-out property <bool> extinction: false;",
            "in-out property <bool> brilliance: false;",
            "in-out property <bool> fire: false;",
            "in-out property <bool> scintillation: false;",
            "in-out property <float> opacity: 0.45;",
            "in-out property <bool> map-mode: false;",
            "in-out property <bool> include-still: false;",
            "in-out property <bool> static-when-rocked: false;",
            "in-out property <bool> viewer-reflection: false;",
            "in property <bool> ready: false;",
            "in property <image> image;",
            "in property <float> aspect: 1.0;",
            "in property <string> status-text: \"Off\";",
            "in property <string> limitations: \"\";",
            "in property <string> summary: \"\";",
            "in property <string> hover-text: \"\";",
            "in property <bool> pattern-sensed: false;",
            "in property <bool> pattern-looking: false;",
            "in property <bool> pattern-from-above: true;",
            "in property <bool> pattern-ready: false;",
            "in property <string> pattern-note: \"\";",
            "in property <image> pattern-image;",
            "callback enabled-on();",
            "callback changed-style();",
            "callback refresh();",
            "callback hover(float, float);",
            "callback look-at-design();",
            "changed enabled => { changed-style(); }",
        ],
        "optical_model.slint",
    );
}

#[test]
fn the_optical_panel_copies_the_desktop_panel_and_its_show_rules() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let panel = folded(source_of(&slint, "ui/components/optical_panel.slint"));
    assert_contains_all(
        &panel,
        &[
            "import { CheckBox, Slider, Button, ScrollView } from \"std-widgets.slint\";",
            "checked <=> OpticalModel.enabled;",
            "if self.checked { OpticalModel.enabled-on(); } else { OpticalModel.changed-style(); }",
            "checked <=> OpticalModel.windowing; toggled => { OpticalModel.changed-style(); }",
            "checked <=> OpticalModel.extinction; toggled => { OpticalModel.changed-style(); }",
            "checked <=> OpticalModel.brilliance; toggled => { OpticalModel.changed-style(); }",
            "checked <=> OpticalModel.fire; toggled => { OpticalModel.changed-style(); }",
            "checked <=> OpticalModel.scintillation; toggled => { OpticalModel.changed-style(); }",
            "checked <=> OpticalModel.static-when-rocked; toggled => { OpticalModel.changed-style(); }",
            "checked <=> OpticalModel.viewer-reflection; toggled => { OpticalModel.changed-style(); }",
            "value <=> OpticalModel.opacity; changed => { OpticalModel.changed-style(); }",
            "OpticalModel.opacity = 0.45; OpticalModel.changed-style();",
            "clicked => { OpticalModel.refresh(); }",
            "checked <=> OpticalModel.map-mode; toggled => { OpticalModel.changed-style(); }",
            "text: OpticalModel.pattern-looking ? \"Looking...\" : \"Look at This Design\";",
            "enabled: OpticalModel.enabled && !OpticalModel.pattern-looking;",
            "clicked => { OpticalModel.look-at-design(); }",
            "if OpticalModel.pattern-sensed : VerticalLayout {",
            "if !OpticalModel.pattern-sensed : HorizontalLayout {",
            "if OpticalModel.pattern-sensed && OpticalModel.pattern-from-above : WrappedNote {",
            "if OpticalModel.pattern-sensed && !OpticalModel.pattern-from-above : WrappedNote {",
            "if !OpticalModel.pattern-sensed : WrappedNote {",
            "text: OpticalModel.pattern-note != \"\" ? OpticalModel.pattern-note : OpticalModel.enabled ? \"Takes a few seconds. Rated under the grading tray.\" : \"Enable Optical Diagnostics to look at this design.\";",
            "if OpticalModel.status-text != \"\": WrappedNote { text: OpticalModel.status-text;",
            "if OpticalModel.scintillation : WrappedNote {",
            "if OpticalModel.static-when-rocked : WrappedNote {",
            "if OpticalModel.viewer-reflection : WrappedNote {",
            "if OpticalModel.summary != \"\": WrappedNote { text: OpticalModel.summary;",
            "if OpticalModel.limitations != \"\": WrappedNote { text: OpticalModel.limitations;",
            "if OpticalModel.hover-text != \"\": Rectangle {",
            "text: OpticalModel.hover-text;",
            "accessible-label: \"Optical diagnostic opacity\";",
        ],
        "optical_panel.slint",
    );
}

/// Fails when the sentence of the panel stands twice, the line at the bottom outlives the
/// switch or a button that does nothing while the diagnostics are off can be pressed.
#[test]
fn the_browsers_diagnostics_panel_says_each_thing_once() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let model = folded(source_of(&slint, "ui/models/optical_model.slint"));
    assert!(
        model.contains("in property <string> limitations: \"\";"),
        "the line starts with a text"
    );
    let panel = folded(source_of(&slint, "ui/components/optical_panel.slint"));
    assert_eq!(
        panel
            .matches("Analytical light paths at this viewing angle.")
            .count(),
        1
    );
    assert_contains_all(
        &panel,
        &[
            "KitButton { text: \"Refresh Diagnostic Map\";",
            "enabled: OpticalModel.enabled; reason: \"Switch on Enable Optical Diagnostics first.\";",
            "KitButton { text: OpticalModel.pattern-looking ? \"Looking...\" : \"Look at This Design\";",
            "enabled: OpticalModel.enabled && !OpticalModel.pattern-looking;",
        ],
        "optical_panel.slint",
    );
    let rust = sources(&app, "src", "rs");
    let inactive = function_text(source_of(&rust, "src/render/optical.rs"), "inactive");
    assert!(
        inactive.contains("hide(model, c, Status::Off, \"\"); set_limitations(model, \"\");"),
        "switching off keeps the last line: {inactive}"
    );
}

#[test]
fn the_render_tab_shows_the_diagnostics_pill_panel_and_overlay() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let render = folded(source_of(&slint, "ui/views/render.slint"));
    assert_contains_all(
        &render,
        &[
            "ViewPill { text: \"Diagnostics\"; hint: \"Show or hide the optical diagnostics: windowing, extinction, brilliance, fire and scintillation drawn over the stone.\"; active: OpticalModel.panel-open; clicked => { OpticalModel.panel-open = !OpticalModel.panel-open; if OpticalModel.panel-open { RenderModel.panel-open = false; } } }",
            "clicked => { RenderModel.panel-open = !RenderModel.panel-open; if RenderModel.panel-open { OpticalModel.panel-open = false; } }",
            "if OpticalModel.panel-open: OpticalPanel {",
            "if OpticalModel.ready: Image { source: OpticalModel.image; width: 100%; height: 100%; image-fit: contain; }",
            "if OpticalModel.pattern-ready: Image { source: OpticalModel.pattern-image; width: 100%; height: 100%; image-fit: contain; }",
            "RenderModel.camera-moving(true);",
            "else if (event.kind == PointerEventKind.up || event.kind == PointerEventKind.cancel) { RenderModel.camera-moving(false); }",
            "OpticalModel.hover(",
            "let aspect = Math.max(0.000001, OpticalModel.aspect);",
            "let shown-width = Math.min(view-width, view-height * aspect);",
            "let left = (view-width - shown-width) / 2.0;",
            "let top = (view-height - shown-height) / 2.0;",
        ],
        "render.slint",
    );
    // The diagnostics pill sits before Settings, and the panel opens beside the settings panel.
    let diagnostics = render
        .find("text: \"Diagnostics\"")
        .expect("the Diagnostics pill");
    let settings = render
        .find("text: \"Settings\"")
        .expect("the Settings pill");
    assert!(diagnostics < settings, "Diagnostics comes after Settings");
    let panel = render
        .find("if OpticalModel.panel-open: OpticalPanel {")
        .expect("the OpticalPanel mount");
    let settings_panel = render
        .find("if RenderModel.panel-open: RenderSettingsPanel {")
        .expect("the RenderSettingsPanel mount");
    assert!(
        settings_panel < panel,
        "OpticalPanel is placed like RenderSettingsPanel, after it"
    );
    let model = source_of(&slint, "ui/components/render_model.slint");
    assert!(
        model.contains("callback camera-moving(bool);"),
        "RenderModel has no camera-moving callback for the orbit handler"
    );
}

#[test]
fn the_optical_controller_follows_the_desktop_tick_rules() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let optical = source_of(&rust, "src/render/optical.rs");
    let folded_optical = folded(optical);
    assert_contains_all(
        &folded_optical,
        &[
            "pub(super) fn displayed(ctx: &Ctx, generation: u64, width: u32, height: u32)",
            "pub(super) fn scene_changed(ctx: &Ctx)",
            "pub(super) fn camera_moving(ctx: &Ctx, moving: bool)",
            "pub(super) fn on_optical(ctx: &Ctx, serial: u64, result: Result<OpticalImage, String>)",
            "pub(super) fn on_pattern(ctx: &Ctx, serial: u64, result: Result<PatternResult, String>)",
            "lease::holder().is_some()",
            "Status::Suspended",
            "Status::Off",
            "Status::Updating",
            "Status::Draft",
            "Status::Ready",
            "Status::Unavailable",
            "optical_refusal(",
            "PASSES.get(pass).copied()",
            "pass_extent(ready.displayed.width, edge, longest)",
            "request_optical( serial, camera, [width, height], samples, (channels.fire, channels.scintillation), )",
            "optical_rgba_with_extent(map, c.style, [stamp.width, stamp.height])",
            "summary_text(map, c.style.scintillation)",
            "status::pass_detail(map)",
            "optical_limitations( &material, spec.hdr_id.is_some(), spec.lighting.preset(), !spec.material.physics_color.is_empty(), )",
            "record_displayed(&mut c.displayed, stamp)",
            "may_publish( req.serial, done.serial, requested, c.displayed, ready.generation, true, )",
            "let camera = [ready.view[0], ready.view[1], ready.view[2], 0.0, 0.0, 0.0];",
            "tools: Vec<ToolPrimitive>,",
            "tools: &'a [ToolPrimitive],",
            "let tools = live::current_tools();",
            "!same_optical_input(&req.spec, &req.tools, ready.spec, ready.tools)",
            "req.tools = ready.tools.to_vec();",
            "tools: ready.tools.to_vec(),",
            "if moving && model.get_enabled() { reset_optical(&mut c); hide(&model, &mut c, Status::Updating, status::CAMERA_MOVING); }",
            "OPTICAL_DIAGNOSTICS_ENABLED",
            "raise(&c, OPTICAL_DIAGNOSTICS_ENABLED);",
            "model.on_enabled_on(",
            "model.on_changed_style(",
            "model.on_refresh(",
            "model.on_hover(",
            "model.on_look_at_design(",
            "on_camera_moving(",
            "super::still_run::wants_optical(serial)",
            "super::still_run::on_optical(ctx, serial, result)",
            "hide(model, c, Status::Updating, status::WAITING_FOR_FRAME)",
        ],
        "render/optical.rs",
    );
    assert!(
        optical.contains("mod layers;"),
        "optical.rs does not declare its rock-layer module"
    );
    let layers = folded(source_of(&rust, "src/render/optical/layers.rs"));
    assert_contains_all(
        &layers,
        &[
            "render.request_pattern_stack(serial)",
            "patterns::draw_map(ready.planes,",
            "Camera::new(ready.view[0], ready.view[1], ready.view[2], DEFAULT_FOV_DEG)",
            "camera.origin.y >= 0.0",
            "model.set_pattern_sensed(sensed);",
            "model.set_pattern_looking(looking);",
            "model.set_pattern_from_above(from_above);",
            "model.set_pattern_note(note.into());",
            "model.set_static_when_rocked(false);",
            "model.set_viewer_reflection(false);",
            "tools: Vec<ToolPrimitive>,",
            "tools: tools.to_vec(),",
            "StoneKey::of(ready.spec, ready.tools)",
        ],
        "render/optical/layers.rs",
    );
    let render_mod = folded(source_of(&rust, "src/render/mod.rs"));
    assert!(
        render_mod.contains("mod optical;"),
        "render/mod.rs lacks mod optical"
    );
    assert!(
        render_mod.contains("optical::wire(ui, ctx);"),
        "render::wire does not wire the OpticalModel callbacks"
    );
}

#[test]
fn the_live_render_reports_frames_and_callbacks_to_the_optical_controller() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let live = source_of(&rust, "src/render/live.rs");
    let request_sync = function_text(live, "request_sync");
    assert!(
        request_sync.contains("super::optical::scene_changed(ctx);"),
        "live::request_sync does not tick the diagnostics controller"
    );
    let ensure_pool = function_text(live, "ensure_pool");
    assert_contains_all(
        &ensure_pool,
        &[
            "render.on_optical(move |serial, result| super::optical::on_optical(&c, serial, result));",
            "render.on_pattern_stack(move |serial, result| { super::optical::on_pattern(&c, serial, result); });",
        ],
        "live::ensure_pool",
    );
    assert_eq!(
        folded(live)
            .matches("frame_shown(ctx, scene_id, width, height);")
            .count(),
        2,
        "both frame sites (the live tone map and the denoised picture) must report the shown frame"
    );
    assert!(
        folded(live).contains("super::optical::displayed(ctx, scene_id, width, height);"),
        "a shown frame is not reported to the diagnostics controller"
    );
    assert!(
        folded(live).contains("pub(super) fn current_scene() -> Option<SceneSpec>"),
        "live.rs does not hand the optical controller its current scene"
    );
    assert!(
        folded(live).contains("pub(super) fn current_tools() -> Vec<ToolPrimitive>"),
        "live.rs does not hand the optical controller its concave tools"
    );
}

#[test]
fn the_user_guide_and_readme_name_the_optical_diagnostics() {
    let Some(app) = web_app() else {
        return;
    };
    let sentence = "Diagnostics above the Render picture draws Optical Diagnostics over the Path-Traced picture.";
    let slint = sources(&app, "ui", "slint");
    let guide = source_of(&slint, "ui/components/user_guide_dialog.slint");
    assert!(
        folded(guide).contains(sentence),
        "the User Guide lacks the Optical Diagnostics sentence"
    );
    let readme = fs::read_to_string(app.join("README.md")).expect("the web README");
    assert!(
        folded(&readme).contains(sentence),
        "the README lacks the Optical Diagnostics sentence"
    );
}
