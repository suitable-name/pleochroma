//! The names in the comments of the tilt modules.

use super::joined_comments;
use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{SourceText, doc_block};

/// Names and sentences that describe nothing in the tilt modules.
const WRONG: [&str; 7] = [
    concat!("frames::render", "_frames`"),
    concat!("MainWindow::request_tilt", "_profile_axes"),
    concat!("MainWindow::cached", "_curve_material"),
    concat!("cache_is", "_stale"),
    concat!("load_diagram", "_detail"),
    concat!("Not cancellable: the sweep has ", "no cancel probe"),
    concat!("reports no ", "completion fraction"),
];

/// The entries of [`WRONG`] that the comments of `file` hold.
fn wrong_in(file: &SourceText) -> Vec<(String, &'static str)> {
    let comments = joined_comments(file);
    WRONG
        .iter()
        .filter(|name| comments.contains(*name))
        .map(|&name| (file.path().to_owned(), name))
        .collect()
}

/// The layout helper of the overlay tests is no name of the shipped app.
#[test]
fn the_test_helper_of_the_layout_is_named_in_tests_only() {
    const HELPER: &str = concat!("select_overlay", "_layout");
    let mut found = Vec::new();
    for file in production_sources() {
        if file.code().contains(HELPER) || joined_comments(&file).contains(HELPER) {
            found.push(file.path().to_owned());
        }
    }
    for file in sources("ui", "slint") {
        if joined_comments(&file).contains(HELPER) {
            found.push(file.path().to_owned());
        }
    }
    assert_eq!(found, [] as [String; 0]);

    for (path, item) in [
        (
            "src/gui/tilt/video_export/overlay.rs",
            "pub enum OverlayLayout",
        ),
        ("src/gui/tilt/video_export/metrics.rs", "pub fn count("),
    ] {
        let doc = doc_block(source(path).text(), item).expect("the item has a doc");
        assert!(doc.contains("plan_overlay"), "{path}: {doc}");
    }
}

#[test]
fn the_names_in_the_docs_of_the_tilt_modules_exist() {
    let commented = concat!("/// See `frames::render", "_frames`.\nfn a() {}");
    let sample = SourceText::new("sample.rs", commented).expect("a Rust sample");
    assert_eq!(wrong_in(&sample).len(), 1);
    let right = SourceText::new(
        "sample.rs",
        "/// See `frames::render_frames_tapped`.\nfn a() {}",
    )
    .expect("a Rust sample");
    assert_eq!(wrong_in(&right), [] as [(String, &str); 0]);

    let found: Vec<_> = sources("src/gui/tilt", "rs")
        .iter()
        .flat_map(wrong_in)
        .collect();
    assert_eq!(found, [] as [(String, &str); 0]);

    for file in [
        "src/gui/tilt/video_export/render.rs",
        "src/gui/tilt/video_export/params.rs",
    ] {
        let comments = joined_comments(&source(file));
        assert!(comments.contains("render_frames_tapped"), "{file}");
    }
}
