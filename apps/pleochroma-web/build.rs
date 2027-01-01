//! Compiles the Slint UI (`ui/app.slint` and everything it imports) into the module
//! `src/lib.rs`'s `slint::include_modules!()` pulls in. The kit `Theme` is imported from the
//! shared library `@pleochroma-kit`, registered from `pleochroma_ui_kit::library_paths()`.
//!
//! Runs on the host for every build, `wasm32-unknown-unknown` included, and is not
//! `wasm32`-guarded, so a native `cargo check -p pleochroma-web` still compiles the
//! UI (and reports `.slint` errors) even though only the feature `ui-harness` uses the result
//! natively. With that feature the UI is compiled with debug info, which the page tests need
//! to find elements; other builds leave it out.
//!
//! The page is dark only, so the style is fixed to `fluent-dark` like the desktop app's: without
//! it the standard widgets and the menu bar follow the visitor's system, and under a light one
//! the menu's dark text stands on the dark page.
fn main() {
    let ui_harness = std::env::var_os("CARGO_FEATURE_UI_HARNESS").is_some();
    slint_build::compile_with_config(
        "ui/app.slint",
        slint_build::CompilerConfiguration::new()
            .with_style("fluent-dark".to_string())
            .with_library_paths(pleochroma_ui_kit::library_paths())
            .with_debug_info(ui_harness),
    )
    .unwrap();
}
