//! The browser's stone effects live on the Stone tab and in the design; Render Settings holds
//! none of them.
//!
//! The page is wasm32-only, so its panels are checked as text here.

use super::common::{sources, web_app};

/// Render Settings draws none of Frosted Girdle, Inclusion Haze or Edge Rounding, and the
/// render model carries none of their values; the Stone tab draws all three with Reset This
/// Tab.
#[test]
fn render_settings_holds_no_design_effect() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let source_of = |relative: &str| {
        slint
            .iter()
            .find(|(path, _)| path.as_str() == relative)
            .map_or_else(
                || panic!("the web app has no {relative}"),
                |(_, text)| text.clone(),
            )
    };
    let render = source_of("ui/components/render_settings_panel.slint");
    for gone in ["Frosted Girdle", "Inclusion Haze", "Edge Rounding"] {
        assert!(
            !render.contains(gone),
            "render_settings_panel.slint still draws {gone:?}"
        );
    }
    let model = source_of("ui/components/render_model.slint");
    for gone in [
        "frosted-girdle",
        "inclusion-sigma-s",
        "inclusion-position",
        "edge-rounding",
    ] {
        assert!(!model.contains(gone), "RenderModel still carries {gone:?}");
    }
    let stone = source_of("ui/editor/stone_tab.slint");
    for wanted in [
        "Frosted Girdle",
        "Inclusion Haze",
        "Edge Rounding",
        "Reset This Tab",
    ] {
        assert!(stone.contains(wanted), "stone_tab.slint lacks {wanted:?}");
    }
}
