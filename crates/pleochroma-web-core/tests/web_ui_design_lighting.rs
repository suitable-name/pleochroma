//! Pins the browser's "Lighting This Design Opens With" group in Render Settings.
//!
//! The page is wasm32-only, so its Slint files are checked as text here; the lighting
//! conversions and the backdrop mapping are tested natively in `src/design_lighting.rs`.
//! The test skips when the web app is not next to this crate.

mod common;

use common::{sources, web_app};

/// The text of `relative`, which `all` must contain.
fn source_of<'a>(all: &'a [(String, String)], relative: &str) -> &'a str {
    all.iter().find(|(path, _)| path == relative).map_or_else(
        || panic!("the web app has no {relative}"),
        |(_, text)| text.as_str(),
    )
}

/// The Render Settings panel draws the design-lighting group with the desktop's label, status
/// lines and buttons after the HDR rows, and `app.slint` exports its model.
#[test]
fn render_settings_draw_the_design_lighting_group() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let panel = source_of(&slint, "ui/components/render_settings_panel.slint");
    for literal in [
        "Lighting This Design Opens With",
        "Use This Lighting for This Design",
        "Forget for This Design",
    ] {
        assert!(
            panel.contains(&format!("\"{literal}\"")),
            "render_settings_panel.slint lacks {literal:?}"
        );
    }
    for status in [
        "Open or create a design to save lighting for it.",
        "Nothing saved. This design uses your normal lighting.",
    ] {
        assert!(
            panel.contains(status),
            "render_settings_panel.slint lacks the status {status:?}"
        );
    }
    let label = panel
        .find("Lighting This Design Opens With")
        .expect("the group's label");
    let load_hdr = panel.find("Load Another HDR Map...").expect("the HDR button");
    let quality = panel
        .find("text: \"QUALITY\"")
        .expect("the QUALITY caption");
    assert!(
        load_hdr < label && label < quality,
        "the design-lighting group sits after the HDR rows, before QUALITY"
    );
    let app_slint = source_of(&slint, "ui/app.slint");
    assert!(
        app_slint.contains(
            "import { DesignLightingModel } from \"models/design_lighting_model.slint\";"
        ),
        "app.slint does not import DesignLightingModel"
    );
    assert!(
        app_slint.contains("export { DesignLightingModel }"),
        "DesignLightingModel is not exported from app.slint"
    );
}
