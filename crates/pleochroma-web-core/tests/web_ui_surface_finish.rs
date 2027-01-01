//! Pins the browser's Faceting Machine preference: its section in the Preferences dialog, its
//! global, its storage and its wiring to the tracer.
//!
//! The page is wasm32-only, so its dialog and callbacks are checked as text here; the stored
//! machine and its place in the effects record are tested natively in
//! `src/settings/tests_machine.rs` and `src/scene/design_effects/tests.rs`. The tests skip when
//! the web app is not next to this crate.
//!
//! Also pins the Tier tab's Surface Finish section: its labels and bindings, the `SurfaceModel`
//! global and its export, the shared surface-finish calls its Rust side makes, and the Show
//! Surface Finish overlay: its switch in both toolbars and the Tier tab, its marks and the
//! places that recompute them.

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

/// The words of the Faceting Machine section, in the desktop dialog's wording.
const SECTION_LITERALS: [&str; 14] = [
    "Faceting Machine",
    "Arm Points at the Lap Center",
    "Mast to the Side",
    "Arm Offset",
    "Lap Radius",
    "Mast Position",
    "Sweep Range",
    "Narrow",
    "Typical",
    "Wide",
    "Custom",
    "Inner Radius",
    "Outer Radius",
    "Reset to the Plain Machine",
];

#[test]
fn the_preferences_draw_the_faceting_machine_section() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let section = source_of(&slint, "ui/components/faceting_machine_section.slint");
    for literal in SECTION_LITERALS {
        assert!(
            section.contains(literal),
            "faceting_machine_section.slint lacks the label {literal:?}"
        );
    }
    let commands: usize = [
        "band-commands",
        "lap-commands",
        "arm-commands",
        "scratch-commands",
    ]
    .iter()
    .map(|commands| {
        section
            .matches(&format!("commands: FacetingMachineModel.{commands};"))
            .count()
    })
    .sum();
    assert_eq!(
        commands, 4,
        "the figure's four paths must bind the command strings"
    );
    let flat = folded(section);
    for callback in [
        "FacetingMachineModel.value-changed()",
        "FacetingMachineModel.sweep-preset-chosen(0)",
        "FacetingMachineModel.sweep-preset-chosen(1)",
        "FacetingMachineModel.sweep-preset-chosen(2)",
        "FacetingMachineModel.sweep-preset-chosen(3)",
        "FacetingMachineModel.reset-requested()",
    ] {
        assert!(
            flat.contains(callback),
            "the section never raises {callback}"
        );
    }
    let dialog = source_of(&slint, "ui/components/preferences_dialog.slint");
    assert!(
        dialog
            .contains("import { FacetingMachineSection } from \"faceting_machine_section.slint\";"),
        "the Preferences dialog does not import FacetingMachineSection"
    );
    let mount = dialog
        .find("FacetingMachineSection { }")
        .expect("the Preferences dialog does not mount FacetingMachineSection");
    let direct = dialog
        .find("SectionHeading { text: \"Direct Manipulation\"; }")
        .expect("the Preferences dialog lacks the Direct Manipulation section");
    assert!(
        direct < mount,
        "the Faceting Machine section comes after Direct Manipulation"
    );
    let model = source_of(&slint, "ui/models/faceting_machine_model.slint");
    for token in [
        "export global FacetingMachineModel",
        "in-out property <float> arm-offset-deg",
        "in-out property <float> lap-radius-mm",
        "in-out property <float> mast-distance-mm",
        "in-out property <float> sweep-inner-mm",
        "in-out property <float> sweep-outer-mm",
        "in-out property <int> sweep-preset",
        "in property <string> angles-text",
        "in property <string> lap-commands",
        "in property <string> band-commands",
        "in property <string> arm-commands",
        "in property <string> scratch-commands",
        "callback value-changed()",
        "callback sweep-preset-chosen(int)",
        "callback reset-requested()",
    ] {
        assert!(
            model.contains(token),
            "faceting_machine_model.slint lacks {token:?}"
        );
    }
    let app_slint = source_of(&slint, "ui/app.slint");
    assert!(
        app_slint.contains(
            "import { FacetingMachineModel } from \"models/faceting_machine_model.slint\";"
        ),
        "app.slint does not import FacetingMachineModel"
    );
    assert!(
        app_slint.contains("export { FacetingMachineModel }"),
        "FacetingMachineModel is not exported from app.slint"
    );
}

#[test]
fn the_user_guide_and_readme_name_the_faceting_machine_preference() {
    let Some(app) = web_app() else {
        return;
    };
    let sentence = "Preferences > Faceting Machine sets how your machine turns the scratches; it is kept in this browser.";
    let slint = sources(&app, "ui", "slint");
    let guide = source_of(&slint, "ui/components/user_guide_dialog.slint");
    assert!(
        folded(guide).contains(sentence),
        "the User Guide lacks the Faceting Machine sentence"
    );
    let readme = fs::read_to_string(app.join("README.md")).expect("the web README");
    assert!(
        folded(&readme).contains(sentence),
        "the README lacks the Faceting Machine sentence"
    );
}

#[test]
fn the_machine_is_restored_stored_published_and_passed_to_the_tracer() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let startup = source_of(&rust, "src/app/mod.rs");
    assert!(
        startup.contains("web_app.faceting_machine = persist::restore_faceting_machine();"),
        "the app does not restore the Faceting Machine at start-up"
    );
    let persist = source_of(&rust, "src/app/persist.rs");
    assert!(
        persist.contains("pub fn restore_faceting_machine() -> FacetingMachine"),
        "persist.rs has no restore_faceting_machine"
    );
    assert!(
        persist.contains("faceting_machine: app.faceting_machine.into(),"),
        "save_now drops the Faceting Machine from the payload"
    );
    let live_effects = folded(source_of(&rust, "src/render/live/effects.rs"));
    assert!(
        live_effects.contains("app.faceting_machine.into()"),
        "the live effects do not pass the browser's machine to design_effects_spec"
    );
    let live = folded(source_of(&rust, "src/render/live.rs"));
    assert!(
        live.contains("!live.current_effects.same_trace(&effects)"),
        "the live render restarts on a machine-only change without a surface finish"
    );
    let settings_mod = source_of(&rust, "src/editor/settings/mod.rs");
    assert!(
        settings_mod.contains("mod machine;"),
        "editor/settings/mod.rs does not declare the machine module"
    );
    let editor = source_of(&rust, "src/editor/mod.rs");
    assert!(
        editor.contains("settings::machine::wire(ui, ctx);"),
        "editor/mod.rs does not wire the Faceting Machine model"
    );
    let machine = folded(source_of(&rust, "src/editor/settings/machine.rs"));
    for call in [
        "publish(ui, &ctx.state.borrow().faceting_machine)",
        "on_value_changed",
        "on_sweep_preset_chosen",
        "on_reset_requested",
        "on_dialog_open_changed",
        "machine_from_values(",
        "sweep_range_of_preset(",
        "FacetingMachine::DEFAULT",
        "schedule_save(ctx)",
        "design.has_surface()",
        "crate::render::request_sync(ctx)",
        "preset == CUSTOM_PRESET",
        "keep_preset(ctx, preset)",
    ] {
        assert!(
            machine.contains(call),
            "editor/settings/machine.rs lacks {call:?}"
        );
    }
}

/// The labels of the Tier tab's Surface Finish section, in the desktop's wording.
const SURFACE_LITERALS: [&str; 7] = [
    "Surface Finish",
    "Roughness (nm)",
    "Anisotropy",
    "Custom Angle",
    "Angle",
    "No Sweep",
    "Finish of One Facet",
];

/// The section's std-widgets import and its bindings, whitespace folded.
const SURFACE_BINDINGS: [&str; 7] = [
    "import { CheckBox, ComboBox, Slider } from \"std-widgets.slint\";",
    "model: SurfaceModel.grade-names;",
    "accessible-label: \"Surface Finish Grade of This Tier\";",
    "SurfaceModel.grade-chosen(InspectorModel.loaded-tier-index, SurfaceModel.tier-grade)",
    "SurfaceModel.controls-changed(InspectorModel.loaded-tier-index)",
    "SurfaceModel.facet-picked(InspectorModel.loaded-tier-index, SurfaceModel.facet-pick)",
    "SurfaceModel.facet-option-chosen(InspectorModel.loaded-tier-index, SurfaceModel.facet-positions[SurfaceModel.facet-pick], SurfaceModel.facet-option)",
];

/// The import and the mount of `SurfaceFinishSection` in the Tier form, whitespace folded.
const TIER_SURFACE_MOUNT: [&str; 2] = [
    "import { SurfaceFinishSection } from \"inspector_surface.slint\";",
    "if root.has-loaded && GuideModel.shows-advanced(): SurfaceFinishSection {",
];

/// The edit half of `SurfaceModel`, as `surface_model.slint` declares it.
const SURFACE_MODEL_TOKENS: [&str; 20] = [
    "export global SurfaceModel",
    "in property <[string]> grade-names",
    "in property <[string]> facet-option-names",
    "in-out property <int> tier-grade",
    "in-out property <float> custom-rq",
    "in-out property <float> custom-aniso",
    "in-out property <bool> use-angle",
    "in-out property <float> angle-deg",
    "in-out property <bool> no-sweep",
    "in property <bool> is-custom",
    "in property <bool> directional",
    "in property <string> summary",
    "in property <[string]> facet-labels",
    "in property <[float]> facet-positions",
    "in-out property <int> facet-pick",
    "in-out property <int> facet-option",
    "callback grade-chosen(int, int);",
    "callback controls-changed(int);",
    "callback facet-picked(int, int);",
    "callback facet-option-chosen(int, float, int);",
];

/// The global's import and export in `app.slint`.
const APP_SURFACE_EXPORT: [&str; 2] = [
    "import { SurfaceModel } from \"editor/surface_model.slint\";",
    "export { SurfaceModel }",
];

/// The shared surface-finish calls the section's Rust side makes, whitespace folded.
const SURFACE_RUST_CALLS: [&str; 9] = [
    "surface_section(design, selected, model.get_facet_pick())",
    "surface_edit(&design_state.session.design, index, surface)",
    "design_state.session.apply(edit)",
    "finish_no_tier(ctx)",
    "tier_with_shown_facet_option(design, index, position, option)",
    "finish_with_grade(&old, grade)",
    "finish_from_controls(&old, &controls)",
    "grade_labels()",
    "facet_option_names()",
];

/// Asserts every `wanted` text occurs in `text`.
fn assert_contains_all(text: &str, wanted: &[&str], what: &str) {
    for needle in wanted {
        assert!(text.contains(needle), "{what} lacks {needle:?}");
    }
}

/// Asserts that the folded body of `fn name` in `source` contains `call`.
fn assert_function_contains(source: &str, name: &str, call: &str) {
    let start = source
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("the source has no fn {name}"));
    let rest = &source[start..];
    let end = rest.find(" fn ").unwrap_or(rest.len());
    assert!(rest[..end].contains(call), "fn {name} does not call {call}");
}

#[test]
fn the_tier_tab_draws_the_surface_finish_section() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let section = source_of(&slint, "ui/editor/inspector_surface.slint");
    for literal in SURFACE_LITERALS {
        assert!(
            section.contains(&format!("\"{literal}\"")),
            "inspector_surface.slint lacks the label {literal:?}"
        );
    }
    assert_contains_all(
        &folded(section),
        &SURFACE_BINDINGS,
        "inspector_surface.slint",
    );
    assert_contains_all(
        &folded(source_of(&slint, "ui/editor/inspector_tier.slint")),
        &TIER_SURFACE_MOUNT,
        "inspector_tier.slint",
    );
    assert_contains_all(
        source_of(&slint, "ui/editor/surface_model.slint"),
        &SURFACE_MODEL_TOKENS,
        "surface_model.slint",
    );
    assert_contains_all(
        source_of(&slint, "ui/app.slint"),
        &APP_SURFACE_EXPORT,
        "app.slint",
    );
    let rust = sources(&app, "src", "rs");
    let surface = folded(source_of(&rust, "src/editor/inspector/surface.rs"));
    assert_contains_all(&surface, &SURFACE_RUST_CALLS, "surface.rs");
    assert_function_contains(&surface, "facet_option_chosen", "republish(ctx)");
    assert_function_contains(&surface, "facet_option_chosen", "refusal.to_string()");
    assert!(
        !surface.contains("INVALID_FACET_FINISH"),
        "surface.rs keeps a sentence of its own"
    );
    let form = folded(source_of(&rust, "src/editor/inspector/form.rs"));
    assert_function_contains(
        &form,
        "push",
        "surface::publish(pcx.ui, pcx.design, loaded);",
    );
    let inspector = folded(source_of(&rust, "src/editor/inspector/mod.rs"));
    assert!(
        inspector.contains("surface::wire(ui, ctx);"),
        "inspector/mod.rs does not wire the Surface Finish callbacks"
    );
}

#[test]
fn the_user_guide_and_readme_name_the_surface_finish_section() {
    let Some(app) = web_app() else {
        return;
    };
    let sentence = "The Tier tab's Surface Finish section (Advanced) sets a polish or ground finish for each tier and for single facets.";
    let slint = sources(&app, "ui", "slint");
    let guide = source_of(&slint, "ui/components/user_guide_dialog.slint");
    assert!(
        folded(guide).contains(sentence),
        "the User Guide lacks the Surface Finish sentence"
    );
    let readme = fs::read_to_string(app.join("README.md")).expect("the web README");
    assert!(
        folded(&readme).contains(sentence),
        "the README lacks the Surface Finish sentence"
    );
}

/// Reloading the form outside the inspector push (Discard Draft, Add Anchor's fallback load)
/// republishes the Surface Finish section: the poll's fingerprint does not see a changed loaded
/// tier, so the section would keep showing the old tier while the callbacks address the new one.
#[test]
fn the_surface_section_republishes_after_a_draft_or_anchor_load() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let form = folded(source_of(&rust, "src/editor/inspector/form.rs"));
    assert_function_contains(&form, "load_and_publish", "apply_load(pcx, model, idx);");
    assert_function_contains(
        &form,
        "load_and_publish",
        "surface::publish(pcx.ui, pcx.design, loaded);",
    );
    assert_function_contains(&form, "discard_draft", "load_and_publish(pcx, &model, idx)");
    assert_function_contains(&form, "open_anchor", "load_and_publish(pcx, &model, index)");
}

/// The switch of the Show Surface Finish overlay: the Surface Finish pill in the Solid
/// toolbar's `ToolRow`, the same pill in the Render tab's top-right toolbar, the Show Surface
/// Finish `CheckBox` in the Tier tab's section, and the overlay drawn over the stone on both
/// tabs.
#[test]
fn both_toolbars_and_the_tier_tab_switch_the_surface_finish_overlay() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let toolbar = folded(source_of(&slint, "ui/components/solid_toolbar.slint"));
    assert!(
        toolbar.contains("text: \"Surface Finish\""),
        "the Solid toolbar has no Surface Finish pill"
    );
    assert!(
        toolbar.contains("active: SurfaceModel.show-overlay;"),
        "the Solid toolbar's Surface Finish pill does not read the overlay switch"
    );
    assert!(
        toolbar.contains(
            "SurfaceModel.show-overlay = !SurfaceModel.show-overlay; SurfaceModel.overlay-changed();"
        ),
        "the Solid toolbar's Surface Finish pill does not toggle the overlay"
    );
    let render = folded(source_of(&slint, "ui/views/render.slint"));
    assert!(
        render.contains("text: \"Surface Finish\""),
        "the Render tab's toolbar has no Surface Finish pill"
    );
    assert!(
        render.contains("active: SurfaceModel.show-overlay;"),
        "the Render tab's Surface Finish pill does not read the overlay switch"
    );
    assert!(
        render.contains(
            "SurfaceModel.show-overlay = !SurfaceModel.show-overlay; SurfaceModel.overlay-changed();"
        ),
        "the Render tab's Surface Finish pill does not toggle the overlay"
    );
    let section = folded(source_of(&slint, "ui/editor/inspector_surface.slint"));
    assert!(
        section.contains("text: \"Show Surface Finish\";"),
        "the Tier tab's Surface Finish section has no Show Surface Finish CheckBox"
    );
    assert!(
        section.contains("checked <=> SurfaceModel.show-overlay;"),
        "the Show Surface Finish CheckBox is not bound to the overlay switch"
    );
    assert!(
        section.contains("toggled => { SurfaceModel.overlay-changed(); }"),
        "the Show Surface Finish CheckBox does not recompute the marks"
    );
    for (name, text) in [
        (
            "ui/views/solid.slint",
            source_of(&slint, "ui/views/solid.slint"),
        ),
        (
            "ui/views/render.slint",
            source_of(&slint, "ui/views/render.slint"),
        ),
    ] {
        assert!(
            folded(text).contains("if SurfaceModel.overlay-visible: SurfaceFinishOverlay { }"),
            "{name} does not show SurfaceFinishOverlay while the marks are visible"
        );
    }
}

/// The overlay's mark struct, properties and callback in `SurfaceModel`, its export as a Rust
/// type, and the drawing component: a tinted dot and a scratch tick, with no input handling.
#[test]
fn the_overlay_model_and_component_draw_a_tint_dot_and_a_tick() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let model = source_of(&slint, "ui/editor/surface_model.slint");
    assert_contains_all(
        model,
        &[
            "export struct SurfaceTick",
            "cx: length",
            "cy: length",
            "x0: length",
            "y0: length",
            "x1: length",
            "y1: length",
            "tint: color",
            "in-out property <bool> show-overlay: false;",
            "in property <bool> overlay-visible: false;",
            "in property <[SurfaceTick]> ticks: [];",
            "callback overlay-changed();",
        ],
        "surface_model.slint",
    );
    let app_slint = source_of(&slint, "ui/app.slint");
    for needle in [
        "import { SurfaceTick } from \"editor/surface_model.slint\";",
        "export { SurfaceTick }",
    ] {
        assert!(app_slint.contains(needle), "app.slint lacks {needle:?}");
    }
    let overlay = source_of(&slint, "ui/components/surface_finish_overlay.slint");
    assert_contains_all(
        &folded(overlay),
        &[
            "export component SurfaceFinishOverlay inherits Rectangle",
            "if tick.x0 != tick.x1 || tick.y0 != tick.y1: Path {",
            "stroke: tick.tint;",
            "MoveTo {",
            "LineTo {",
            "width: 8px * ManipulateModel.handle-scale;",
            "height: 8px * ManipulateModel.handle-scale;",
            "background: tick.tint.transparentize(0.25);",
            "border-color: Theme.bg-darkest;",
        ],
        "surface_finish_overlay.slint",
    );
    for input in ["TouchArea", "FocusScope"] {
        assert!(
            !overlay.contains(input),
            "the overlay must take no input events, but has {input}"
        );
    }
}

/// The Rust side: the overlay module declared and wired, the marks taken only from a solid
/// frame of the current design, hidden on the Diagram tab and while the Cut slider shows part
/// of the design, placed with the solid frame's camera or the shared render camera, and
/// refreshed after every trigger. The switch is not stored in the settings payload.
#[test]
fn the_overlay_follows_the_tabs_the_cut_slider_and_every_input() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let overlay = folded(source_of(&rust, "src/views/surface_overlay.rs"));
    assert_contains_all(
        &overlay,
        &[
            "pub fn refresh(ui: &AppWindow, ctx: &Ctx)",
            "pub fn frame_landed(ui: &AppWindow, app: &WebApp, views: &mut ViewsState)",
            "ui.global::<SurfaceModel>().on_overlay_changed(",
            "if !model.get_show_overlay() {",
            "if tab == DIAGRAM_TAB || ui.global::<SolidModel>().get_tier_cutoff() != CUTOFF_ALL {",
            "let generation = app.design.as_ref()?.session.current_generation();",
            "if views.frame_generation != views.cache_generation || views.cache_generation != generation {",
            "surface_facets(design, masts, &geometry.facet_centroids)?",
            "if geometry.visible_tiers.is_some() || geometry.diagram.is_some() {",
            "TICK_HALF_LENGTH * f64_to_f32(views.radius())",
            "surface_marks(&facets, &app.faceting_machine, camera.origin, half_length)",
            "place_marks(&found, &camera, size)",
            "if views.surface_marks.as_ref() == Some(&found) {",
            "views.surface_marks = Some(found);",
            "fit.to_view(mark.centre.0, mark.centre.1)",
            "let camera = camera_for_pose(geometry.camera)?;",
            "contain_fit( app.render_view_size.0, app.render_view_size.1, frame.0, frame.1, )?",
            "SurfaceTick { cx, cy, x0, y0, x1, y1, tint: Color::from_rgb_u8(red, green, blue), }",
        ],
        "views/surface_overlay.rs",
    );
    let views_mod = folded(source_of(&rust, "src/views/mod.rs"));
    assert!(views_mod.contains("pub mod surface_overlay;"));
    assert!(views_mod.contains("surface_overlay::wire(ui, ctx);"));
    let state = folded(source_of(&rust, "src/views/state.rs"));
    assert!(state.contains("pub surface_marks: Option<(ContainFit, Vec<PlacedMark>)>,"));
    assert!(state.contains("self.surface_marks = None;"));
    let refresh = folded(source_of(&rust, "src/views/refresh.rs"));
    assert!(
        refresh.contains("super::surface_overlay::refresh(&ui, ctx);"),
        "the Render tab's refresh does not recompute the Show Surface Finish marks"
    );
    assert_eq!(
        refresh
            .matches("super::surface_overlay::frame_landed(ui, app, views);")
            .count(),
        3,
        "every path a solid frame can land on must redraw the Show Surface Finish marks"
    );
    let callbacks = folded(source_of(&rust, "src/app/callbacks.rs"));
    assert_function_contains(
        &callbacks,
        "wire_settings",
        "crate::views::surface_overlay::refresh(&ui, &c);",
    );
    assert_function_contains(
        &callbacks,
        "wire_viewport",
        "c.state.borrow_mut().render_view_size = (logical_width, logical_height);",
    );
    assert_function_contains(
        &callbacks,
        "wire_viewport",
        "crate::views::surface_overlay::refresh(&ui, &c);",
    );
    assert_function_contains(
        &callbacks,
        "wire_viewport",
        "crate::views::surface_overlay::refresh(&ui, &settle);",
    );
    let surface = folded(source_of(&rust, "src/editor/inspector/surface.rs"));
    assert_function_contains(
        &surface,
        "apply",
        "crate::views::surface_overlay::refresh(&ui, ctx);",
    );
    let machine = folded(source_of(&rust, "src/editor/settings/machine.rs"));
    assert_function_contains(
        &machine,
        "set",
        "crate::views::surface_overlay::refresh(&ui, ctx);",
    );
    for saved in ["src/app/persist.rs", "src/app/settings.rs"] {
        let text = source_of(&rust, saved);
        assert!(
            !text.contains("show_overlay") && !text.contains("show-overlay"),
            "{saved} saves the overlay switch, which is a view aid only"
        );
    }
}

/// The User Guide and the README name the Surface Finish toggle above the picture.
#[test]
fn the_guide_and_readme_name_the_surface_finish_marks() {
    let Some(app) = web_app() else {
        return;
    };
    let sentence =
        "Surface Finish above the picture shows each finished facet and its scratch direction.";
    let slint = sources(&app, "ui", "slint");
    let guide = source_of(&slint, "ui/components/user_guide_dialog.slint");
    assert!(
        folded(guide).contains(sentence),
        "the User Guide lacks the Surface Finish overlay sentence"
    );
    let readme = fs::read_to_string(app.join("README.md")).expect("the web README");
    assert!(
        folded(&readme).contains(sentence),
        "the README lacks the Surface Finish overlay sentence"
    );
}
