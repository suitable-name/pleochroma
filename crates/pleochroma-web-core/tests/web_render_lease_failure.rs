//! A failed render scene ends the render-lease holder's job: the pool reports a Worker's
//! `SceneError`, a lost chunk or a failed Worker through its error callback, and the page's
//! `on_error` hands a failed Worker or a stopped scene to the lease (`lease::route_failure`),
//! so a still or export borrower ends and gives the pool back instead of leaving the live
//! render paused on a holder that never hears of its scene.
//!
//! The page and the render pool are wasm32-only, so the wiring is checked as text here (as
//! `tests/web_theme.rs` checks other page callbacks). The checks skip when the web app is not
//! next to this crate.

mod common;

use common::{sources, web_app};
use std::{fs, path::Path};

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

/// The text of `fn on_error` in `source`, through its closing brace at column zero.
fn on_error_body(source: &str) -> String {
    let start = source
        .find("\nfn on_error(")
        .expect("live.rs has no fn on_error");
    let rest = &source[start + 1..];
    let end = rest
        .find("}\n\n///")
        .or_else(|| rest.find("}\n\nfn"))
        .map_or(rest.len(), |at| at + 2);
    rest[..end].to_owned()
}

/// The render pool says when the current scene stopped, and the page's `on_error` routes the
/// lease holder's failure for either a failed Worker or a stopped scene.
#[test]
fn a_failed_render_scene_ends_the_lease_holders_job() {
    let pool =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/host/render_pool.rs"))
            .expect("the web-core render pool");
    assert!(
        folded(&pool)
            .contains("pub fn scene_failed(&self) -> bool { self.inner.borrow().scene_failed }"),
        "RenderPool must report a stopped scene (`scene_failed`)"
    );
    let events =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/host/render_events.rs"))
            .expect("the web-core render events");
    let scene_error = folded(&events);
    assert!(
        scene_error.contains(
            "FromWorker::SceneError { scene_id, message } => { if scene_id == self.scene_id { \
             self.scene_failed = true; deferred.errors.push(message); } }"
        ),
        "a Worker's SceneError no longer marks the scene failed and reaches the error callback"
    );

    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let live = source_of(&rust, "src/render/live.rs");
    let on_error = folded(&on_error_body(live));
    assert!(
        on_error.contains("render.scene_failed()"),
        "live::on_error does not read the pool's stopped-scene state"
    );
    assert!(
        on_error.contains("if workers_failed || scene_failed { lease::route_failure(ctx); }"),
        "live::on_error only routes failed Workers, not a stopped scene, to the lease holder"
    );
}
