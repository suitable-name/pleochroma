//! The Paths detail page's Rock Maps section: the browser draws the desktop's two rock maps of
//! the path and of the run's base design (`apps/pleochroma-cut/src/gui/editor/explore/detail.rs`),
//! traced as pattern stacks on the figures Worker at `MAP_SIZE` (the desktop's `MAP_EDGE`, 256)
//! in the high-contrast palette when the theme asks for it.
//!
//! The page is wasm32-only, so its Slint files and Rust callbacks are checked as text here, as
//! `tests/desktop_labels.rs` and `tests/web_theme.rs` do. The checks skip when the web app is
//! not next to this crate.

mod common;

use common::{sources, web_app};
use pleochroma_editor::compare_view::strip::MAP_SIZE;
use std::{
    fs,
    path::{Path, PathBuf},
};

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

/// The desktop app's folder, or `None` when this crate was built without the workspace around
/// it.
fn desktop_app() -> Option<PathBuf> {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/pleochroma-cut");
    app.join("ui").is_dir().then_some(app)
}

/// A rock map is the editor's `MAP_SIZE` (256 px, the desktop detail page's `MAP_EDGE`), and
/// the desktop kernel that fills it takes the high-contrast flag.
#[test]
fn the_rock_map_size_is_the_desktops_edge() {
    assert_eq!(MAP_SIZE, 256);
    let Some(desktop) = desktop_app() else {
        return;
    };
    let detail = fs::read_to_string(desktop.join("src/gui/editor/explore/detail.rs"))
        .expect("the desktop explore detail module");
    assert!(
        folded(&detail).contains("pub(super) const MAP_EDGE: u32 = 256;"),
        "the desktop detail page no longer pins MAP_EDGE at 256"
    );
    // The pictures are painted in the detail cache: both palettes at once, and the page
    // shows the chosen one.
    let cache = fs::read_to_string(desktop.join("src/gui/editor/explore/detail_cache.rs"))
        .expect("the desktop explore detail cache");
    let cache = folded(&cache);
    for expected in [
        "pattern_map_rgba(stack, layer, MAP_EDGE, high_contrast)",
        "normal: pair(false)?,",
        "high_contrast: pair(true)?,",
    ] {
        assert!(
            cache.contains(expected),
            "the desktop detail maps are no longer drawn at MAP_EDGE in both palettes: \
             {expected:?}"
        );
    }
    assert!(
        detail.contains("maps.images(high_contrast)"),
        "the desktop detail page no longer shows the maps in the chosen palette"
    );
}

/// The browser's `PathsModel` carries the desktop model's rock-map properties, and the detail
/// page mounts the shared `PatternMapPair` with them in place of the old placeholder note.
#[test]
fn the_paths_detail_page_draws_the_rock_map_pair() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let model = source_of(&slint, "ui/editor/paths_model.slint");
    for member in [
        "in property <image> map-base-static;",
        "in property <image> map-path-static;",
        "in property <image> map-base-reflection;",
        "in property <image> map-path-reflection;",
        // The name of the base design comes with the run (`push.rs`), as on the desktop.
        "in property <string> map-base-label: \"\";",
        "in property <string> map-path-label: \"\";",
        "in-out property <int> map-layer: 0;",
    ] {
        assert!(model.contains(member), "paths_model.slint lacks {member:?}");
    }
    let detail = source_of(&slint, "ui/editor/path_detail.slint");
    assert!(
        detail.contains("import { PatternMapPair } from \"../components/pattern_map_pair.slint\";"),
        "the detail page does not import PatternMapPair"
    );
    assert!(
        detail.contains("property <length> map_side: root.width < 560px ? 192px : 256px;"),
        "the detail page lacks the desktop's map side"
    );
    let folded_detail = folded(detail);
    for binding in [
        "if PathsModel.detail_maps_open: PatternMapPair {",
        "narrow: root.map_side < 256px;",
        "room: body.width - 14px;",
        "left_static: PathsModel.map_base_static;",
        "right_static: PathsModel.map_path_static;",
        "left_reflection: PathsModel.map_base_reflection;",
        "right_reflection: PathsModel.map_path_reflection;",
        "left_label: PathsModel.map_base_label;",
        "right_label: PathsModel.map_path_label;",
        "layer <=> PathsModel.map_layer;",
    ] {
        assert!(
            folded_detail.contains(binding),
            "path_detail.slint lacks {binding:?}"
        );
    }
    assert!(
        !detail.contains("The rock maps need traced pictures"),
        "the Rock Maps section still shows the placeholder note"
    );
}

/// The glue fills the model's maps from the detail data and asks the figures Worker for both
/// stones' pattern maps: the base design once per run (`JobKey::PathsBaseMap`) and the path
/// once per path (`JobKey::PathsMap`), with maps on; the palette is chosen when an answer lands.
#[test]
fn the_detail_maps_come_from_the_figures_worker() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let push = folded(source_of(&rust, "src/editor/paths/push.rs"));
    for setter in [
        "model.set_map_base_static(",
        "model.set_map_path_static(",
        "model.set_map_base_reflection(",
        "model.set_map_path_reflection(",
        "model.set_map_path_label(",
        "model.set_map_base_label(result.base.map_label.into());",
        "detail::start_maps(ctx, detail_open);",
    ] {
        assert!(push.contains(setter), "push.rs lacks {setter:?}");
    }
    let detail = folded(source_of(&rust, "src/editor/paths/detail.rs"));
    for expected in [
        "SolveRequest::MeasurePattern {",
        "maps: true,",
        "key: JobKey::PathsBaseMap,",
        "key: JobKey::PathsMap(path_id),",
        "design: run.design.as_ref().clone(),",
        "design: path.design.clone(),",
        "crate::figures::submit(",
        "rgba_image(MAP_SIZE, MAP_SIZE, &static_map)",
        "rgba_image(MAP_SIZE, MAP_SIZE, &reflection_map)",
        "ui.global::<PreferencesModel>().get_high_contrast()",
    ] {
        assert!(detail.contains(expected), "detail.rs lacks {expected:?}");
    }
    let core =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/solve/figures.rs"))
            .expect("the web-core figures module");
    assert!(
        core.contains("PaletteMaps::of(&stack)"),
        "the figures Worker does not paint the maps in both palettes"
    );
    // The request is made in `detail.rs`, the two layers are painted in `detail_cache.rs`.
    let desktop = desktop_app().map(|app| {
        ["detail.rs", "detail_cache.rs"]
            .map(|name| {
                let file = app.join("src/gui/editor/explore").join(name);
                fs::read_to_string(&file)
                    .unwrap_or_else(|error| panic!("cannot read {}: {error}", file.display()))
            })
            .concat()
    });
    if let Some(desktop) = desktop {
        for expected in [
            "PatternRequest::rock()",
            "PatternLayer::StaticWhenRocked",
            "PatternLayer::ViewerReflection",
        ] {
            assert!(
                desktop.contains(expected),
                "the desktop detail page no longer traces {expected:?}"
            );
        }
    }
}
