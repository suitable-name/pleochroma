//! The stone's size: the girdle width has one way into the design, and every edit of the size
//! clears the readings of the rows it can move through the one refresh.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::SourceText;

use crate::settle::body;

const TIER_ACTIONS: &str = "src/gui/editor/callbacks/tier_actions";

/// Why a place that changes the size does not use the one refresh; `None`: it does.
fn breach(body: &str) -> Option<&'static str> {
    if body.contains("refresh_editor_panel_stale(") {
        Some("passes its own set of rows")
    } else if !body.contains("refresh_after_size_edit(") {
        Some("does not use the refresh of a size edit")
    } else {
        None
    }
}

fn body_in(file: &str, item: &str) -> String {
    let read = source(&format!("{TIER_ACTIONS}/{file}"));
    body(&read, item).unwrap_or_else(|| panic!("{file}: no {item}"))
}

#[test]
fn every_size_edit_uses_the_one_refresh() {
    for (file, item) in [
        ("viewport_material.rs", "fn set_stone_width("),
        ("viewport_material.rs", "fn setup_stone_migration_callback("),
        ("materials_symmetry.rs", "fn refresh_after_explicit_edit("),
        ("preform_forms.rs", "fn commit("),
    ] {
        assert_eq!(breach(&body_in(file, item)), None, "{file}: {item}");
    }
    let refresh = body_in("misc.rs", "fn refresh_after_size_edit(");
    assert!(refresh.contains("tiers_moved_by_size()"), "{refresh}");

    for file in &sources("src", "rs") {
        for comment in file.comments() {
            for sentence in [
                concat!("girdle ", "diameter never moves"),
                concat!("Neither a material, a girdle ", "diameter nor a preform"),
            ] {
                assert!(
                    !comment.text.contains(sentence),
                    "{}: {sentence}",
                    file.path()
                );
            }
        }
    }

    let sample = SourceText::new(
        "a.rs",
        "fn a() { refresh_editor_panel_stale(ui, render_ctx, &st, &BTreeSet::new()); }",
    )
    .expect("a Rust sample is read");
    let own = body(&sample, "fn a(").expect("the sample has a body");
    assert_eq!(breach(&own), Some("passes its own set of rows"));
}

#[test]
fn the_girdle_width_has_one_callback() {
    let name = concat!("stone_width_", "changed");
    let names_it = |source: &SourceText| source.code().contains(name);
    for (folder, extension) in [("src", "rs"), ("tests", "rs"), ("ui", "slint")] {
        for file in &sources(folder, extension) {
            assert!(!names_it(file), "{}", file.path());
        }
    }

    let text = format!("callback {name}(float);");
    let sample = SourceText::new("sample.slint", &text).expect("a Slint sample is read");
    assert!(names_it(&sample));
}
