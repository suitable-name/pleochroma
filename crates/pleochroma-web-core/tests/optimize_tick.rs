//! Pins the browser Optimize tab's Vary Anchored Tiers tick to the design epoch.
//!
//! The page is wasm32-only, so its tick state is tested natively through
//! `pleochroma_web_core::solve::VaryTick`; this test pins that the page drives it from
//! `WebApp.design_epoch`, so a new or template design resets a touched tick. It skips when the
//! web app is not next to this crate.

mod common;

use common::{sources, web_app};

/// The text of `relative`, which `all` must contain.
fn source_of<'a>(all: &'a [(String, String)], relative: &str) -> &'a str {
    all.iter().find(|(path, _)| path == relative).map_or_else(
        || panic!("the web app has no {relative}"),
        |(_, text)| text.as_str(),
    )
}

#[test]
fn a_new_or_template_design_returns_the_vary_tick_to_the_designs_default() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let push = source_of(&rust, "src/editor/optimize/push.rs");
    assert!(
        push.contains("vary.enter(pcx.app.design_epoch)"),
        "push.rs does not follow the design epoch of the Vary Anchored Tiers tick"
    );
    assert!(
        push.contains("set_vary_anchored(default_vary_anchored(pcx.design))"),
        "an untouched tick does not follow default_vary_anchored(design)"
    );
    assert!(
        !push.contains("pcx.replaced"),
        "a New or lesson-template design marks the session unsaved, so PushCtx::replaced is false"
    );
    assert!(
        push.contains("model.set_vary_touched(false)"),
        "push.rs does not clear the touched flag when the design epoch changes"
    );
    assert!(
        push.contains("rt.vary = VaryTick::default()"),
        "clear does not forget the tick's design epoch"
    );
    let optimize = source_of(&rust, "src/editor/optimize/mod.rs");
    assert!(
        optimize.contains("vary: VaryTick"),
        "the Optimize runtime does not keep the VaryTick"
    );
    assert!(
        optimize.contains("vary.touch()"),
        "toggling the tick does not mark it touched"
    );
}
