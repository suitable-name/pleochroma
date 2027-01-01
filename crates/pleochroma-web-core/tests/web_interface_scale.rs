//! Pins the browser's Interface Scale preference: the Appearance section of the Preferences
//! dialog, the model it drives, and the Rust that stores and applies it.
//!
//! The viewport and raster sizing that follow it and the User Guide and README words are
//! pinned here too. The page is wasm32-only, so its dialog and callbacks are checked as text
//! here; the scale arithmetic lives in `pleochroma_web_core::interface_scale` and the stored
//! value in `src/settings/tests_preferences.rs`, both tested natively. The tests skip when the
//! web app is not next to this crate.

mod common;

use common::{sources, web_app};
use pleochroma_editor::preferences::{
    ui_scale_index_for_percent, ui_scale_labels, ui_scale_percent_for_index,
};
use pleochroma_web_core::{interface_scale::slint_scale_factor, settings::WebPreferences};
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

/// The Appearance hint: it names the browser's zoom, the system's display scaling and the
/// immediate effect, and says nothing about a restart.
const HINT: &str = "How large the whole page is drawn. Automatic follows your browser's zoom and your system's display scaling. The choice takes effect at once.";

/// The User Guide and README sentence naming Interface Scale.
const SENTENCE: &str = "Preferences > Interface Scale makes the whole page larger or smaller and takes effect at once; Automatic follows your browser's zoom and your system's display scaling.";

/// Appearance draws the Interface Scale label and a combo bound to the model, with the hint
/// and no restart note; it sits between Interface and Direct Manipulation.
#[test]
fn the_appearance_section_offers_interface_scale_without_a_restart_note() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let dialog = source_of(&slint, "ui/components/preferences_dialog.slint");
    let flat = folded(dialog);
    assert!(
        flat.contains("SectionHeading { text: \"Appearance\"; }"),
        "the dialog has no Appearance section"
    );
    assert!(
        flat.contains("text: \"Interface Scale\";"),
        "the Appearance section has no Interface Scale label"
    );
    assert!(
        flat.contains("model: PreferencesModel.ui-scale-labels;"),
        "the combo does not read the scale labels from the model"
    );
    assert!(
        flat.contains("current-index <=> PreferencesModel.ui-scale-index;"),
        "the combo is not bound to PreferencesModel.ui-scale-index"
    );
    assert!(
        flat.contains("accessible-label: \"Interface Scale\";"),
        "the combo lacks the Interface Scale accessible label"
    );
    assert!(
        flat.contains("PreferencesModel.ui-scale-chosen(PreferencesModel.ui-scale-index);"),
        "the combo does not raise ui-scale-chosen with its index"
    );
    assert!(
        dialog.contains(HINT),
        "the Interface Scale hint is not the expected sentence"
    );
    assert!(
        !dialog.contains("restart"),
        "the browser applies the scale at once and has no restart note"
    );
    let interface = dialog
        .find("SectionHeading { text: \"Interface\"")
        .expect("the Interface section");
    let appearance = dialog
        .find("SectionHeading { text: \"Appearance\"; }")
        .expect("the Appearance heading");
    let scale = dialog
        .find("text: \"Interface Scale\";")
        .expect("the Interface Scale label");
    let direct = dialog
        .find("SectionHeading { text: \"Direct Manipulation\"; }")
        .expect("the Direct Manipulation heading");
    assert!(
        interface < appearance && appearance < scale && scale < direct,
        "Appearance with Interface Scale must sit between Interface and Direct Manipulation"
    );
}

/// `PreferencesModel` carries the scale labels, the chosen index and the callback, and still
/// imports nothing.
#[test]
fn the_preferences_model_carries_the_interface_scale_choices() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let model = source_of(&slint, "ui/models/preferences_model.slint");
    for declaration in [
        "in property <[string]> ui-scale-labels;",
        "in-out property <int> ui-scale-index;",
        "callback ui-scale-chosen(int);",
    ] {
        assert!(
            model.contains(declaration),
            "PreferencesModel lacks {declaration:?}"
        );
    }
    assert!(
        !model
            .lines()
            .any(|line| line.trim_start().starts_with("import")),
        "preferences_model.slint must import nothing"
    );
}

/// The stored scale fills the model at start-up, and a pick stores the percentage, saves,
/// applies the viewport scale and raises the tutorial event.
#[test]
fn the_interface_scale_choice_is_restored_at_start_up_and_applied_on_every_pick() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let wire = folded(source_of(&rust, "src/editor/preferences.rs"));
    for token in [
        "model.set_ui_scale_labels(",
        "ui_scale_labels()",
        "model.set_ui_scale_index(ui_scale_index_for_percent(preferences.ui_scale_percent));",
        "model.on_ui_scale_chosen(move |index: i32| {",
        "let percent = ui_scale_percent_for_index(index);",
        "preferences .set_ui_scale_percent(percent)",
        "persist::schedule_save(&c);",
        "crate::render::viewport::apply_viewport(&ui, percent);",
        "guide::raise(&c, UI_SCALE_CHANGED);",
    ] {
        assert!(
            wire.contains(token),
            "editor/preferences.rs lacks {token:?}"
        );
    }
    let handler = wire
        .split_once("model.on_ui_scale_chosen")
        .map(|(_, rest)| rest)
        .expect("the Interface Scale handler");
    let save = handler
        .find("persist::schedule_save(&c);")
        .expect("the pick is saved");
    let apply = handler
        .find("apply_viewport(&ui, percent);")
        .expect("the pick is applied");
    let raise = handler
        .find("guide::raise(&c, UI_SCALE_CHANGED);")
        .expect("the pick raises UI_SCALE_CHANGED");
    assert!(
        save < apply && apply < raise,
        "a picked scale must be saved, applied to the viewport, then raised"
    );
}

/// The browser's combo is Automatic then 75, 90, 100, 110, 125, 150, 175
/// and 200 % in that order; 125 % is entry 5, 200 % entry 8, and 133 %, entry -1 and entry 9
/// are Automatic. A pick is stored and scales the live window by the device ratio times the
/// percentage. Fails when an entry moves, a choice is added or dropped, or an unknown value
/// is kept.
#[test]
fn the_browser_scale_entries_store_and_scale_exactly_the_offered_percentages() {
    assert_eq!(
        ui_scale_labels(),
        [
            "Automatic",
            "75 %",
            "90 %",
            "100 %",
            "110 %",
            "125 %",
            "150 %",
            "175 %",
            "200 %"
        ]
    );
    // Entry, percentage, window scale factor on a 2x device.
    for (index, percent, factor) in [
        (0, 0, 2.0_f32),
        (1, 75, 1.5),
        (2, 90, 1.8),
        (3, 100, 2.0),
        (4, 110, 2.2),
        (5, 125, 2.5),
        (6, 150, 3.0),
        (7, 175, 3.5),
        (8, 200, 4.0),
        (-1, 0, 2.0),
        (9, 0, 2.0),
    ] {
        let mut preferences = WebPreferences::default();
        preferences.set_ui_scale_percent(150);
        preferences.set_ui_scale_percent(ui_scale_percent_for_index(index));
        assert_eq!(preferences.ui_scale_percent, percent, "entry {index}");
        let shown = slint_scale_factor(2.0, preferences.ui_scale_percent);
        assert!((shown - factor).abs() < 1.0e-6, "entry {index}: {shown}");
    }
    assert_eq!(ui_scale_index_for_percent(125), 5);
    assert_eq!(ui_scale_index_for_percent(200), 8);
    assert_eq!(ui_scale_index_for_percent(133), 0);
}

/// The viewport sets Slint's scale factor, reads the CSS viewport and sizes the window in
/// physical pixels, checking the factor with a tolerance and re-applying 50 ms after each
/// browser resize.
#[test]
fn the_viewport_applies_the_scale_in_physical_pixels_and_on_every_resize() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let viewport = folded(source_of(&rust, "src/render/viewport.rs"));
    for token in [
        "pub fn apply_viewport(app: &AppWindow, percent: u16)",
        "page::device_pixel_ratio()",
        "interface_scale::slint_scale_factor(device_ratio, percent)",
        "(app.window().scale_factor() - wanted).abs() > 1e-3",
        "WindowEvent::ScaleFactorChanged",
        "interface_scale::physical_viewport(page::size(), device_ratio)",
        "slint::PhysicalSize::new(width, height)",
        "const RESIZE_RECHECK_DELAY: Duration = Duration::from_millis(50);",
        "ui_scale_percent_for_index(app.global::<PreferencesModel>().get_ui_scale_index())",
        "pub fn track_browser_viewport(app: &AppWindow)",
    ] {
        assert!(viewport.contains(token), "viewport.rs lacks {token:?}");
    }
    let browser = folded(source_of(&rust, "src/platform/browser/page.rs"));
    for token in [
        "pub fn size() -> (f64, f64)",
        "e.client_width()",
        "win.inner_width()",
        "win.device_pixel_ratio()",
    ] {
        assert!(
            browser.contains(token),
            "platform/browser/page.rs lacks {token:?}"
        );
    }
    let source = source_of(&rust, "src/render/viewport.rs");
    assert!(
        !source.contains("viewport_logical_size"),
        "the old logical viewport helper is still named"
    );
    assert!(
        !source.contains("LogicalSize"),
        "the window must be sized with a PhysicalSize, never a LogicalSize"
    );
    assert!(
        !source.contains("MAX_DEVICE_PIXEL_RATIO"),
        "MAX_DEVICE_PIXEL_RATIO moved to pleochroma_web_core::interface_scale"
    );
    let track = viewport
        .split_once("pub fn track_browser_viewport")
        .map(|(_, rest)| rest)
        .expect("track_browser_viewport");
    assert_eq!(
        track.matches("apply_viewport(").count(),
        3,
        "track_browser_viewport applies the viewport at start, on resize and 50 ms after it"
    );
    assert!(
        track.contains("RESIZE_RECHECK_DELAY"),
        "the late application after a resize is not scheduled"
    );
}

/// Both the Render tab and the Solid/Diagram views scale their rasters through the shared
/// raster ratio, never the raw Slint scale factor.
#[test]
fn the_raster_sizing_of_both_tabs_uses_the_raster_ratio() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let refresh = folded(source_of(&rust, "src/views/refresh.rs"));
    assert!(
        refresh.contains("interface_scale::raster_ratio(ui.window().scale_factor(), ui_ratio)"),
        "refresh.rs does not compute the raster ratio from the Slint scale factor and interface ratio"
    );
    assert!(
        refresh.contains("f32::from(percent) / 100.0"),
        "refresh.rs does not turn the stored percentage into the interface ratio"
    );
    assert!(
        refresh.contains("max_device_pixel_ratio: interface_scale::MAX_DEVICE_PIXEL_RATIO"),
        "refresh.rs does not use the moved device-pixel-ratio cap"
    );
    let callbacks = folded(source_of(&rust, "src/app/callbacks.rs"));
    assert!(
        callbacks.contains("interface_scale::raster_ratio(ui.window().scale_factor(), ui_ratio)"),
        "app/callbacks.rs does not compute the raster ratio"
    );
    assert!(
        callbacks.contains("f32::from(percent) / 100.0"),
        "app/callbacks.rs does not turn the stored percentage into the interface ratio"
    );
    assert!(
        callbacks
            .contains("viewport::clamp_render_dims(logical_width, logical_height, raster_ratio)"),
        "app/callbacks.rs does not pass the raster ratio to clamp_render_dims"
    );
}

/// The User Guide's Preferences sentence and the README name Interface Scale and say it
/// takes effect at once.
#[test]
fn the_user_guide_and_readme_name_interface_scale() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let guide = source_of(&slint, "ui/components/user_guide_dialog.slint");
    assert!(
        folded(guide).contains(SENTENCE),
        "the User Guide lacks the Interface Scale sentence"
    );
    let readme = fs::read_to_string(app.join("README.md")).expect("the web README");
    assert!(
        folded(&readme).contains(SENTENCE),
        "the README lacks the Interface Scale sentence"
    );
}
