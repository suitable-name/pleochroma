//! Facts about the Color Pattern code.

use std::{collections::BTreeSet, path::Path};

use pleochroma_cut_test_support::{
    app_source::{source, sources},
    markdown::Page,
};
use pleochroma_editor::color_pattern::text;
use pleochroma_rules::SlintTree;

/// The folder of the window, as the source paths start.
const FOLDER: &str = "src/gui/color_pattern/";

/// Whether the file at `path` (relative to [`FOLDER`]) holds tests or their support.
fn is_test_file(path: &str) -> bool {
    path.split('/').any(|part| {
        matches!(part, "tests" | "tests.rs" | "test_host.rs") || part.ends_with("_tests.rs")
    })
}

/// The module doc's list of files and the folder agree.
#[test]
fn the_module_doc_names_every_file() {
    let in_folder: BTreeSet<String> = sources("src/gui/color_pattern", "rs")
        .iter()
        .filter_map(|file| file.path().strip_prefix(FOLDER))
        .filter(|path| !is_test_file(path) && *path != "mod.rs")
        .map(str::to_owned)
        .collect();
    let module = source("src/gui/color_pattern/mod.rs");
    let doc = module
        .text()
        .lines()
        .filter_map(|line| line.strip_prefix("//!"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut listed: BTreeSet<String> = doc
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|span| Path::new(span).extension().is_some_and(|end| end == "rs"))
        .map(str::to_owned)
        .collect();
    for link in ["store", "follow"] {
        assert!(doc.contains(&format!("[`{link}`]")), "{link}");
        listed.insert(format!("{link}.rs"));
    }
    assert_eq!(listed, in_folder);
}

/// What the tests of the folder check is what happens, not how a line of the app is written.
#[test]
fn no_test_of_the_folder_reads_production_code_as_text() {
    let mut found = Vec::new();
    for file in sources("src/gui/color_pattern", "rs") {
        if !file.path().strip_prefix(FOLDER).is_some_and(is_test_file) {
            continue;
        }
        for call in file.code_and_strings().split("include_str!(").skip(1) {
            let path = call.split('"').nth(1).unwrap_or_default();
            if Path::new(path)
                .extension()
                .is_some_and(|end| end == "rs" || end == "slint")
            {
                found.push(format!("{}: {path}", file.path()));
            }
        }
    }
    assert_eq!(found, Vec::<String>::new());
}

/// The hint of the chroma field names no limit: how vivid a screen gets depends on the hue and
/// the lightness, and the dimmed part of the plane shows it.
#[test]
fn the_chroma_hint_names_no_limit() {
    let sentence = "\"Chroma, how colorful: 0 is gray. The dimmed part of the picture above is \
                    more than a screen can show.\"";
    for path in [
        "ui/components/color_pattern/color_picker.slint",
        "../pleochroma-web/ui/editor/color_pattern/picker.slint",
    ] {
        let tree = SlintTree::new(&source(path));
        let bound = |id: usize, name: &str| {
            tree.bindings(id)
                .into_iter()
                .find(|binding| binding.name == name)
                .map(|binding| binding.value)
        };
        let hint = (0..tree.blocks().len())
            .filter(|&id| tree.blocks()[id].kind == "PatternNumField")
            .find(|&id| bound(id, "label").as_deref() == Some("\"C\""))
            .and_then(|id| bound(id, "hint"))
            .expect("the field C has a hint");
        assert_eq!(hint, sentence, "{path}");
        let digits: String = hint.chars().filter(char::is_ascii_digit).collect();
        assert_eq!(digits, "0", "{path}");
    }
}

/// The status chip is built from the engine's name, not from a typed one.
#[test]
fn the_status_chip_is_built_from_the_engine_name() {
    let panel = source("ui/components/color_pattern/preview_panel.slint").code_and_strings();
    assert!(panel.contains("ColorPatternModel.render_engine + "));
}

/// The window draws its stone from the one solved stone of the window, never solving again.
#[test]
fn no_solve_is_asked_for_inside_the_folder() {
    let found: Vec<String> = sources("src/gui/color_pattern", "rs")
        .iter()
        .filter(|file| file.code().contains("cut_geometry("))
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(found, Vec::<String>::new());
    assert!(
        source("src/gui/color_pattern/preview.rs")
            .text()
            .contains("`SharedStone`")
    );
}

/// Every change of the stone on view goes through the card's refresh, which tells the window.
#[test]
fn the_card_tells_the_pattern_window_once() {
    let code = source("src/gui/editor/stone_pattern.rs")
        .without_test_items(&[])
        .code();
    assert_eq!(code.matches("stone_on_view_moved(").count(), 1);
    let start = code.find("fn present(").expect("the card has `present`");
    let rest = &code[start + "fn present(".len()..];
    let body = &rest[..rest.find("fn ").expect("another function follows")];
    let call = body
        .find("stone_on_view_moved(")
        .expect("`present` tells the window");
    assert!(!body[call..].contains("zoning."), "the call is the last statement");
}

/// The sentences of the window come from the shared crate.
#[test]
fn no_sentence_of_the_shared_crate_is_typed_again() {
    let shared = [
        text::PREVIEW_NOTE,
        text::SOLVING_COLORS,
        text::UNSAVED_CHANGES,
        text::DISCARD_CHANGES,
        text::STONE_NOTE,
        text::PREVIEW_ONLY_NOTE,
        text::SHOWN_ON_PREVIEW,
        text::SAVED_TO_STONE,
    ];
    for name in ["stone.rs", "entry.rs", "save.rs", "session.rs"] {
        let copies: Vec<String> = source(&format!("src/gui/color_pattern/{name}"))
            .without_test_items(&[])
            .literals()
            .into_iter()
            .map(|literal| literal.text)
            .filter(|literal| shared.contains(&literal.as_str()))
            .collect();
        assert_eq!(copies, Vec::<String>::new(), "{name}");
    }
    let page = Page::topic("29-custom-materials-and-color-patterns");
    assert!(page.contains("It is not saved"));
}

/// The manual names the way out when the stone of a pattern is gone.
#[test]
fn the_manual_says_what_happens_when_the_stone_changes() {
    assert!(
        Page::topic("29-custom-materials-and-color-patterns#the-color-pattern-editor")
            .contains("Keep as Preset...")
    );
}

/// The button and the manual both speak of the design on view.
#[test]
fn the_stone_view_is_told_as_the_design_on_view() {
    let panel = source("ui/components/color_pattern/preview_panel.slint");
    assert!(panel.text().contains(
        "The design on view with this pattern, rendered with the Path-Traced renderer."
    ));
    assert!(
        Page::topic("29-custom-materials-and-color-patterns#the-color-pattern-editor")
            .contains("the design selected in the library")
    );
}

/// The section of the material dialog reads the library in one function, one read per row.
#[test]
fn the_library_is_read_once_for_the_section() {
    let file = source("src/gui/color_pattern/present.rs");
    let code = file.code();
    let outside_imports: String = code
        .split_inclusive(';')
        .filter(|statement| !statement.trim_start().starts_with("use "))
        .collect();
    let start = code
        .find("fn read_section(")
        .expect("`present.rs` has `read_section`");
    let length = code[start..]
        .find("\n}")
        .expect("`read_section` has an end");
    let body = &code[start..start + length];
    for form in [
        "Database",
        "load_pattern(",
        "load_material_zoning(",
        "get_custom_material(",
    ] {
        assert_eq!(outside_imports.matches(form).count(), 1, "{form} in the file");
        assert_eq!(body.matches(form).count(), 1, "{form} in `read_section`");
    }
}
