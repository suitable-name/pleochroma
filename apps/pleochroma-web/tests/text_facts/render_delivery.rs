//! Notices and ownership at each browser render delivery boundary.

use std::path::Path;
use super::super::files_of;

const LIVE_RENDER: &str = include_str!("../../src/render/live.rs");
const STILL_RUN: &str = include_str!("../../src/render/still_run.rs");
const COMPARE_FRAMES: &str = include_str!("../../src/editor/compare/frames.rs");
const PATTERN_STAGE: &str = include_str!("../../src/editor/color_pattern/stage.rs");
const STAGE_VIEW: &str = include_str!("../../ui/editor/color_pattern/stage.slint");

/// No file of the page sets a scene on
/// the render pool past `deliver_noting`, so no Ray-Traced picture goes without its sentence
/// and no scene is written without the pool's ownership, which the delivery asks for. The one
/// call is the delivery target in `render/live_ray.rs`. A test cannot run a path that is not
/// written yet, so this reads the text.
///
/// Fails when a file sets a scene on the pool itself.
#[test]
fn only_the_delivery_target_sets_a_scene_on_the_render_pool() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    files_of(&root, "rs", &mut files);
    assert!(files.len() > 20, "the walk found {} files", files.len());

    let mut calls = Vec::new();
    for file in &files {
        let source = std::fs::read_to_string(file).expect("a source file reads");
        let count = [
            ".set_scene(",
            ".set_scene_with_tools(",
            ".set_scene_with_engine(",
            ".set_scene_with_effects(",
        ]
        .iter()
        .map(|call| source.matches(call).count())
        .sum::<usize>();
        if count > 0 {
            let name = file.strip_prefix(&root).expect("a file under src");
            calls.push((name.to_string_lossy().replace('\\', "/"), count));
        }
    }
    assert_eq!(calls, [("render/live_ray.rs".to_owned(), 1)]);
}

/// The four views that trace deliver through `live_ray`, and the compare view and the
/// Color Pattern stage keep the sentence where they show it.
///
/// Fails when a view loses its delivery, the line that keeps its sentence or the line that
/// drops a sentence about an earlier view.
#[test]
fn every_tracing_view_delivers_with_its_ray_traced_sentence() {
    for (file, source, needle) in [
        ("live", LIVE_RENDER, "live_ray::deliver(ctx, render, spec,"),
        // Export PNG and the still queue.
        ("still", STILL_RUN, "live_ray::deliver("),
        (
            "compare",
            COMPARE_FRAMES,
            "live_ray::deliver_noting(render, note,",
        ),
        (
            "compare",
            COMPARE_FRAMES,
            "s.ray_notices.set(side, sentence)",
        ),
        ("compare", COMPARE_FRAMES, "s.ray_notices.clear();"),
        (
            "stage",
            PATTERN_STAGE,
            "live_ray::deliver_noting(render, note,",
        ),
        (
            "stage",
            PATTERN_STAGE,
            "open.messages.noted(sentence.map(str::to_owned))",
        ),
        ("stage", PATTERN_STAGE, "open.messages.failed(note);"),
        (
            "stage",
            PATTERN_STAGE,
            ".failed(\"The preview could not be drawn.\".to_owned());",
        ),
        ("stage", PATTERN_STAGE, "open.messages.drawn();"),
        (
            "stage",
            PATTERN_STAGE,
            "set_render_notice(open.messages.shown(stone_shown)",
        ),
        (
            "stage",
            PATTERN_STAGE,
            "set_render_engine(open.engine.label()",
        ),
        (
            "stage view",
            STAGE_VIEW,
            "text: ColorPatternModel.render_notice;",
        ),
        (
            "stage view",
            STAGE_VIEW,
            "ColorPatternModel.render_engine + \" \\u{b7} refining\"",
        ),
    ] {
        assert!(source.contains(needle), "{file} lost {needle}");
    }
    assert!(
        !STAGE_VIEW.contains("Path-Traced \\u{b7} refining"),
        "the status chip names a fixed engine"
    );
}
