//! Pins the browser's glossary to the manual's glossary file, to the desktop dialog's
//! words and to the Help menu that opens it.
//!
//! The page is wasm32-only, so its dialog, model and module are checked as text here; the
//! parsing, chapter-reference removal and filtering are tested natively in
//! `pleochroma-editor::help::glossary`. The tests skip when the web app or the manual is not
//! next to this crate.

mod common;

use common::{sources, web_app};
use pleochroma_editor::help::{
    glossary::{filter, lookup_in, parse_glossary, without_chapter_references},
    markdown::parse_chapter,
};
use std::{fs, path::Path};

/// `path` read as text; a missing or unreadable file fails the test with its path.
fn read(path: &Path) -> String {
    fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

/// `text` with every run of whitespace folded to one space.
fn folded(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text of `relative` among the web app's Slint files, which `all` must contain.
fn slint_source<'a>(all: &'a [(String, String)], relative: &str) -> &'a str {
    all.iter().find(|(path, _)| path == relative).map_or_else(
        || panic!("the web app has no {relative}"),
        |(_, text)| text.as_str(),
    )
}

/// The manual's glossary file, as the web page copies it.
fn manual_glossary() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/pleochroma-cut/docs/manual/appendix-a-glossary.md")
}

#[test]
fn the_manual_glossary_parses_for_the_browser() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/pleochroma-cut");
    if !app.join("docs").is_dir() {
        return;
    }
    let path = manual_glossary();
    let source = read(&path);
    let entries = parse_glossary(&parse_chapter(&source));
    assert!(
        entries.len() > 50,
        "the manual glossary has only {} entries",
        entries.len()
    );
    assert_eq!(
        lookup_in(&entries, "Mast").map(|entry| entry.term.as_str()),
        Some("Mast"),
        "\"Mast\" is not found by lookup_in"
    );
    for entry in &entries {
        let text = without_chapter_references(&entry.text);
        assert!(
            !text.contains("Chapter "),
            "{} still cites a chapter: {text}",
            entry.term
        );
    }
}

/// The same kind of manual glossary through the browser's steps (the shared
/// parser, then dropping the manual's chapter citations, then the shared lookup and filter),
/// and the page really takes those steps. Fails when the page reads the file its own way or
/// keeps a citation the browser cannot open.
#[test]
fn the_browser_reads_a_manual_glossary_through_the_shared_rules() {
    let mut entries = parse_glossary(&parse_chapter(
        "# Glossary\n\n**A note on things.** More words follow.\n\n\
         **Anchor** \u{2014} A tier with a stated scale (Chapter 4).\n\n\
         **Detach / Reattach** - The toggle.\n\n\
         **Tier** \u{2014} One row of the cutting instructions.\n\n\
         **Pinned tier** \u{2014} A tier with a fixed depth.\n",
    ));
    for entry in &mut entries {
        entry.strip_chapter_references();
    }
    let names = |query: &str| -> Vec<&str> {
        filter(&entries, query)
            .into_iter()
            .map(|entry| entry.term.as_str())
            .collect()
    };
    assert_eq!(
        names(""),
        ["Anchor", "Detach / Reattach", "Tier", "Pinned tier"]
    );
    assert_eq!(names("tier"), ["Tier", "Pinned tier", "Anchor"]);
    assert_eq!(
        lookup_in(&entries, "reattach").map(|entry| entry.term.as_str()),
        Some("Detach / Reattach")
    );
    assert_eq!(entries[0].plain, "A tier with a stated scale.");

    let Some(app) = web_app() else {
        return;
    };
    let flat = folded(&read(&app.join("src/app/glossary.rs")));
    for step in [
        "let mut entries = parse_glossary(&parse_chapter(&source));",
        "entry.strip_chapter_references();",
        "&glossary::filter(entries, query)",
    ] {
        assert!(flat.contains(step), "app/glossary.rs lacks {step:?}");
    }
}

#[test]
fn the_glossary_ships_with_the_page() {
    let Some(app) = web_app() else {
        return;
    };
    let index = read(&app.join("index.html"));
    let link = r#"<link data-trunk rel="copy-file" href="../pleochroma-cut/docs/manual/appendix-a-glossary.md" />"#;
    assert!(
        index.contains(link),
        "index.html does not copy the manual's glossary beside the page"
    );
}

#[test]
fn the_glossary_dialog_uses_the_desktop_words() {
    let Some(app) = web_app() else {
        return;
    };
    let desktop = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/pleochroma-cut/ui/components/glossary_dialog.slint");
    let slint = sources(&app, "ui", "slint");
    let web_dialog = slint_source(&slint, "ui/components/glossary_dialog.slint");
    // The clear button's name is the shared search box's, the empty-search line the help
    // model's.
    let desktop_box = desktop.with_file_name("search_box.slint");
    let desktop_model = desktop.with_file_name("../models/help.slint");
    let desktop_dialog = read(&desktop) + &read(&desktop_box) + &read(&desktop_model);
    assert!(
        read(&desktop).contains("HelpModel.glossary_line()"),
        "the desktop glossary dialog does not show the model's empty-search line"
    );
    for words in [
        "Glossary",
        "Search the Terms",
        "Clear the Search",
        "No term matches",
    ] {
        assert!(
            web_dialog.contains(words),
            "the browser glossary dialog lacks {words:?}"
        );
        assert!(
            desktop_dialog.contains(words),
            "the desktop glossary dialog lacks {words:?}"
        );
    }
}

#[test]
fn the_browser_glossary_dialog_uses_the_browser_wording() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let dialog = slint_source(&slint, "ui/components/glossary_dialog.slint");
    for wanted in [
        "text: \"The words the program uses for cutting and for optics.\";",
        "placeholder-text: \"Search the terms\";",
        "accessible-label: \"Search the Terms\";",
        // The kit's icon button: its `label` is its accessible name.
        "label: \"Clear the Search\";",
        "hint: \"Clear the search and list every term again.\";",
        "text: \"Loading the glossary...\";",
        "text: \"The glossary could not be loaded. Check the connection and open it again.\";",
        "Close the glossary (Esc)",
        "text: \"Close\";",
        "StyledText {",
    ] {
        assert!(
            dialog.contains(wanted),
            "the browser glossary dialog lacks {wanted:?}"
        );
    }
    assert!(
        dialog.contains(r#"text: "No term matches \"" + GlossaryModel.query + "\".";"#),
        "the browser glossary dialog lacks the empty-search line"
    );
}

#[test]
fn the_glossary_is_wired_into_the_app_and_its_dialog() {
    let Some(app) = web_app() else {
        return;
    };
    let module = read(&app.join("src/app/mod.rs"));
    assert!(module.contains("pub mod glossary;"));
    assert!(module.contains("glossary::wire(ui, &ctx);"));
    let slint = sources(&app, "ui", "slint");
    let model = slint_source(&slint, "ui/models/glossary_model.slint");
    for wanted in [
        "export struct GlossaryRow",
        "export global GlossaryModel",
        "in-out property <bool> open: false;",
        "in-out property <string> query: \"\";",
        "in property <[GlossaryRow]> rows: [];",
        "in property <int> total: 0;",
        "in property <int> status: 0;",
        "callback opened();",
        "callback search(string);",
    ] {
        assert!(
            model.contains(wanted),
            "the glossary model lacks {wanted:?}"
        );
    }
    let app_slint = folded(slint_source(&slint, "ui/app.slint"));
    for wanted in [
        "title: \"Glossary\"; activated => { GlossaryModel.open = true; GlossaryModel.opened(); }",
        "export { GlossaryModel, GlossaryRow }",
        "UserGuideModel.open || GlossaryModel.open ||",
        "if GlossaryModel.open: GlossaryDialog { x: 0; y: 0; width: root.width; height: root.height; }",
    ] {
        assert!(app_slint.contains(wanted), "app.slint lacks {wanted:?}");
    }
}
