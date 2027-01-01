//! What the Solid view draws and what a click on it does, as the source holds it.
//!
//! The main picture's clicks are decided and run in one place, the Cut To position of a
//! replan travels in its request, and the picking comments say how the pointer is mapped.

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{SourceText, flat};

use crate::settle::body;

const DIAGRAM: &str = "src/gui/solid_preview/diagram_wiring.rs";
const SOLID: &str = "src/gui/editor/callbacks/tier_actions/solid_picking.rs";

/// The comments from the line of `item` to the brace that closes its body, as one text.
fn comments_inside(file: &SourceText, item: &str) -> String {
    let code = file.code();
    let start = code.find(item).expect("the function is in the file");
    let first = code[..start].matches('\n').count() + 1;
    let inside = body(file, item).expect("the function has a body");
    let last = first + inside.matches('\n').count();
    let texts: Vec<String> = file
        .comments()
        .into_iter()
        .filter(|comment| (first..=last).contains(&comment.line))
        .map(|comment| comment.text)
        .collect();
    flat(&texts.join(" "))
}

#[test]
fn both_views_ask_the_one_decision() {
    for path in [DIAGRAM, SOLID] {
        let code = source(path).without_test_items(&[]).code();
        assert_eq!(code.matches("click_action(").count(), 1, "{path}");
        assert_eq!(code.matches("run_click(").count(), 1, "{path}");
        assert!(!code.contains("set_selected_tier_index("), "{path}");
    }
    let definitions: usize = production_sources()
        .iter()
        .filter(|file| {
            file.path().starts_with("src/gui/solid_preview/")
                || file.path().starts_with("src/gui/editor/")
        })
        .map(|file| file.code().matches("fn click_action(").count())
        .sum();
    assert_eq!(definitions, 1, "one decision for the main picture");
    for file in sources("src", "rs") {
        let code = file.code();
        for gone in ["click_is_stale", "clicked_tier_row"] {
            assert!(!code.contains(gone), "{gone} in {}", file.path());
        }
    }
}

/// Every landing counts, with or without a diagram, and the shown diagram is one value that is
/// mapped through its own size.
#[test]
fn a_landed_frame_raises_its_serial() {
    let sink = source("src/gui/solid_sink.rs");
    let inside = body(&sink, "fn show_preview_frame(").expect("the landing of a shown frame");
    assert_eq!(inside.matches("set_frame_serial(").count(), 1);
    let at = |needle: &str| inside.find(needle).expect("the call is in the body");
    let depth = |end: usize| {
        inside[..end].chars().fold(0_i32, |depth, c| match c {
            '{' => depth + 1,
            '}' => depth - 1,
            _ => depth,
        })
    };
    assert!(at("show_edges_and_diagram(") < at("set_frame_serial("));
    assert_eq!(
        depth(at("set_frame_serial(")),
        depth(at("swap_pick(")),
        "the serial is raised inside no `if`"
    );
    for file in sources("src", "rs") {
        let (path, code) = (file.path(), file.code());
        assert!(!code.contains("PointerPixel"), "{path}");
        if !path.starts_with("src/gui/solid_preview/") && !path.starts_with("src/gui/solid_sink") {
            continue;
        }
        for field in [
            ".diagram_hover_text",
            "diagram_hover_text:",
            ".diagram_facet_owners",
            "diagram_facet_owners:",
        ] {
            assert!(!code.contains(field), "{field} in {path}");
        }
    }
}

/// A clicked tooth is highlighted by the click itself, never through a mirrored property.
#[test]
fn no_property_mirrors_the_clicked_tooth() {
    for file in sources("ui", "slint") {
        let code = file.code();
        for gone in [
            "diagram_clicked_tooth",
            "tracked_clicked_tooth",
            "EditorModel.highlight_tooth(",
        ] {
            assert!(!code.contains(gone), "{gone} in {}", file.path());
        }
    }
    let mut calls = Vec::new();
    for file in production_sources() {
        let code = file.code();
        for gone in ["diagram_clicked_tooth", "tracked_clicked_tooth"] {
            assert!(!code.contains(gone), "{gone} in {}", file.path());
        }
        if std::path::Path::new(file.path()).extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let shipped = file.without_test_items(&[]).code();
        let count = shipped.matches("invoke_highlight_tooth(").count();
        if count > 0 {
            calls.push((file.path().to_owned(), count));
        }
    }
    calls.sort();
    assert_eq!(
        calls,
        [
            (DIAGRAM.to_owned(), 1),
            ("src/gui/solid_preview/facet_selection/click.rs".to_owned(), 1),
        ]
    );
}

#[test]
fn no_setter_carries_the_cut_beside_the_request() {
    let files = sources("src", "rs");
    let request_path: Vec<&SourceText> = files
        .iter()
        .filter(|file| {
            let path = file.path();
            path == "src/gui/solid_preview/preview_state/controller.rs"
                || path == "src/gui/editor/view/viewport/replan.rs"
                || path == "src/gui/editor/stone_preview.rs"
                || path.starts_with("src/gui/editor/stone_preview/")
        })
        .collect();
    assert!(request_path.len() >= 4, "the files are where they were");
    for file in request_path {
        assert!(!file.code().contains("set_cut_steps"), "{}", file.path());
    }
    for file in &files {
        let mut text = file.code();
        for comment in file.comments() {
            text.push('\n');
            text.push_str(&comment.text);
        }
        for old in [
            "request_redraw_geometry",
            "request_camera_redraw",
            "request_redraw_committed_geometry",
        ] {
            assert!(!text.contains(old), "{old} in {}", file.path());
        }
    }
}

#[test]
fn the_picking_comments_say_how_the_pointer_is_mapped() {
    let file = source(SOLID);
    let hover = "fn setup_solid_facet_hover_callback(";
    let comments = [
        comments_inside(&file, hover),
        comments_inside(&file, "fn setup_solid_facet_click_callback("),
    ];
    for text in &comments {
        assert!(!text.contains("scale_factor"), "{text}");
        assert!(!text.contains("multiplied"), "{text}");
    }
    assert!(
        comments
            .iter()
            .any(|text| text.contains("mapped through the size of the frame on screen")),
        "{comments:?}"
    );
    let shipped = file.without_test_items(&["ui-harness"]);
    let inside = body(&shipped, hover).expect("the hover handler");
    assert!(
        !inside.contains("scale_factor()"),
        "the scale factor is read for the harness probe only"
    );
}

/// Every redraw of the Solid view says whose picture it is, and the library and the job view never
/// call theirs the design's.
#[test]
fn no_place_draws_a_library_or_job_stone_as_the_design() {
    let mut callers = Vec::new();
    for file in production_sources() {
        let path = file.path();
        let code = file.code();
        let claims_the_picture =
            path.starts_with("src/gui/library/") || path.starts_with("src/gui/render_jobs/");
        assert!(
            !(claims_the_picture && code.contains("PictureSubject::Design")),
            "{path}: a library or job picture is named the design's"
        );
        if !code.contains(".request_redraw(") {
            continue;
        }
        callers.push(path.to_owned());
        assert!(
            code.contains("design_redraw(") || code.contains("PictureSubject::"),
            "{path}: a redraw that does not name its subject"
        );
    }
    // Named, so a rule that no longer finds them says so.
    callers.sort();
    assert_eq!(
        callers,
        [
            "src/gui/editor/auto_solve/apply.rs",
            "src/gui/editor/stone_preview.rs",
            "src/gui/render/camera_lighting.rs",
        ],
        "the files that ask for a redraw"
    );
}

/// One guard for panics, `background::guarded`, in the preview's workers as everywhere.
#[test]
fn the_preview_has_no_panic_guard_of_its_own() {
    for file in production_sources() {
        assert!(
            !file.code().contains("survive_panic"),
            "{}",
            file.path()
        );
    }
}

/// The doc comments of `file`, one text for each run of doc lines.
fn doc_blocks(file: &SourceText) -> Vec<String> {
    let mut blocks: Vec<String> = Vec::new();
    let mut last = None;
    for comment in file.comments().into_iter().filter(|comment| comment.doc) {
        match blocks.last_mut() {
            Some(block) if last == Some(comment.line - 1) => {
                block.push(' ');
                block.push_str(&comment.text);
            }
            _ => blocks.push(comment.text),
        }
        last = Some(comment.line);
    }
    blocks
}

/// The doc comment right above the line of `file` that starts with `item`, as one text.
fn doc_above(file: &SourceText, item: &str) -> String {
    let code = file.code();
    let at = code
        .lines()
        .position(|line| line.trim_start().starts_with(item))
        .expect("the item is in the file");
    let comments = file.comments();
    let mut texts = Vec::new();
    let mut line = at;
    while let Some(comment) = comments
        .iter()
        .find(|comment| comment.doc && comment.line == line)
    {
        texts.push(comment.text.clone());
        line -= 1;
    }
    texts.reverse();
    flat(&texts.join(" "))
}

#[test]
fn the_corrected_docs_name_what_exists() {
    let preview = "src/gui/solid_preview";
    for file in sources("src", "rs") {
        if !file.path().starts_with(preview) {
            continue;
        }
        let comments: Vec<String> = file
            .comments()
            .into_iter()
            .map(|comment| comment.text)
            .collect();
        let text = flat(&comments.join(" "));
        for wrong in [
            "repeats the last masts",
            "non-`editor` build",
            concat!("resolve_planned", "_state"),
            "mesh the planner built",
            "one edit behind",
            "own LOGICAL size",
            "logical size in points",
        ] {
            assert!(!text.contains(wrong), "{wrong} in {}", file.path());
        }
    }
    let render = source(&format!("{preview}/preview_state/render.rs"));
    assert!(!doc_above(&render, "pub(super) fn submit(").contains("# Panics"));
    for path in ["controller.rs", "request.rs"] {
        let file = source(&format!("{preview}/preview_state/{path}"));
        assert!(doc_above(&file, "pub size:").contains("in physical pixels"), "{path}");
        assert!(doc_above(&file, "pub view_mode:").contains("(0 to 5)"), "{path}");
    }
    let selection = source(&format!("{preview}/facet_selection.rs"));
    for block in doc_blocks(&selection) {
        assert_eq!(
            block.matches('(').count(),
            block.matches(')').count(),
            "{block}"
        );
    }
}

/// A job's view takes the picture, and gives it back, also where the view mode stays the same.
#[test]
fn a_job_view_asks_for_its_picture() {
    let load = source("src/gui/render_jobs/view/load.rs").code();
    assert!(load.contains("session::redraw_picture(ui)"));
    let session = source("src/gui/render_jobs/view/session.rs").code();
    assert!(session.contains("redraw_picture(ui);"));
    assert!(session.contains("invoke_view_mode_changed("));
}
