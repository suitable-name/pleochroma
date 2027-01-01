//! The facts of chapters 1 to 5 and 32 to 34, compared with the screen, the messages and the
//! constants of the program.

mod ch01;
mod ch02;
mod ch03;
mod ch04;
mod ch05;
mod other_lanes;

use std::panic::catch_unwind;

use pleochroma_cut_core::{ManufacturabilityWarning, TierId};
use pleochroma_cut_test_support::{
    app_source::source,
    markdown::Page,
};
use pleochroma_rules::SlintTree;

use crate::{
    assert_absent, block_texts, listed_rows, literals_of, rows_for, starts_a_block, value_of,
};

/// The chapters that lead a cutter from the first start to the first solve, and those that
/// take over parts of them.
const FIRST_CHAPTERS: &[&str] = &[
    "01-getting-started",
    "02-catalogue-and-viewing",
    "03-loading-and-tier-list",
    "04-editing-tiers",
    "05-solving",
    "32-how-the-figures-are-measured",
    "33-the-side-panel",
    "34-girdle-size-targets-and-relations",
];

/// The texts between pairs of backquotes.
fn code_marks(text: &str) -> Vec<&str> {
    text.split('`').skip(1).step_by(2).collect()
}

/// The first chapters say what the program does, not what it did.
#[test]
fn the_first_chapters_tell_no_history() {
    assert_absent(
        FIRST_CHAPTERS,
        &[
            "used before",
            "always drew",
            "older version",
            "has no Schedule tab",
            "window today",
            "button now",
            "as before",
            "before picking",
        ],
    );
    for (topic, stated) in [
        (
            "01-getting-started#the-main-window",
            "An installation that already has saved settings but no saved choice starts in \
             Advanced.",
        ),
        (
            "02-catalogue-and-viewing",
            "a saved view without a position centers the stone.",
        ),
        (
            "34-girdle-size-targets-and-relations",
            "Without the tick the ladder is made of ordinary tiers.",
        ),
        (
            "05-solving#how-the-solver-chooses-a-corner",
            "A tier without a picked corner follows the rules 2 to 5 above.",
        ),
    ] {
        let section = Page::topic(topic);
        assert!(section.contains(stated), "{topic}: {stated}");
    }
}

/// The first chapters call the parts of the screen by the names it shows.
///
/// Fails on each old name in any of those chapters, and when the heading of the side panel
/// or of the strategy is renamed.
#[test]
fn the_first_chapters_use_the_names_of_the_screen() {
    assert_absent(
        FIRST_CHAPTERS,
        &[
            "viewport",
            "catalog panel",
            "catalog design",
            "catalog row",
            "solve method",
            "Meets combo",
            "Parameters dock",
            "Edit view",
            "ghost",
            "Simple mode",
            "Render & Output tab",
            "Lighting & Environment tab",
            "Cutting Instructions tab",
            "Cutting Instructions page",
        ],
    );
    let panel = Page::topic("33-the-side-panel");
    assert!(panel.contains("side panel"), "{panel}");
    let strategy = Page::topic("03-loading-and-tier-list#trusting-the-strategy");
    assert!(strategy.contains("strategy"), "{strategy}");
}

/// The pages of the first chapters stand in no list of known breaches.
///
/// Fails when a list names one of them.
#[test]
fn the_first_chapters_have_no_known_breach() {
    let fixture = "docs/manual/README.md\t3\nREADME.md\t2";
    assert_eq!(
        rows_for(fixture, &["docs/manual/README.md"]),
        ["docs/manual/README.md\t3"]
    );
    assert_eq!(rows_for("", &["README.md"]), [] as [&str; 0]);

    let pages: Vec<String> = FIRST_CHAPTERS
        .iter()
        .map(|stem| format!("docs/manual/{stem}.md"))
        .collect();
    let pages: Vec<&str> = pages.iter().map(String::as_str).collect();
    assert_eq!(listed_rows(&pages), [] as [&str; 0]);
}

/// The width of the stone has one name.
#[test]
fn the_first_chapters_call_the_width_of_the_stone_girdle_width() {
    assert_absent(FIRST_CHAPTERS, &["diameter", "**Girdle width**"]);
    let size = Page::topic("34-girdle-size-targets-and-relations#setting-the-girdle-size");
    for stated in [
        "A thickness in millimeters needs the girdle width (below); a percentage does not.",
        "**Girdle Width (mm)** in the Preform tab's Yield group or on the Stone tab",
    ] {
        assert!(size.contains(stated), "{stated}");
    }
    let preform = Page::topic("04-editing-tiers#preform-proportions-and-yield");
    let stated =
        "**Girdle Width (mm)** (the same value as on the Stone tab, so editing either changes \
         both)";
    assert!(preform.contains(stated), "{preform}");
    let drawn = block_texts(
        "ui/components/editor_inspector/preform_tab.slint",
        &["Text"],
        "text",
    );
    assert!(drawn.iter().any(|text| text == "Girdle Width"), "{drawn:?}");
}

/// The reader finds no Rust type, source path, settings key or authoring comment in the text.
#[test]
fn the_first_chapters_show_no_source_code_words() {
    assert_absent(
        FIRST_CHAPTERS,
        &["TierId", "import_preview_choice", "<!--"],
    );
    for &stem in FIRST_CHAPTERS {
        let chapter = Page::topic(stem);
        for mark in code_marks(&chapter) {
            let source = mark
                .strip_suffix("rs")
                .is_some_and(|name| name.ends_with('.'));
            assert!(!source, "{stem}: {mark}");
            assert!(!mark.contains("::"), "{stem}: {mark}");
        }
    }
    let first = Page::topic("01-getting-started");
    let marks = code_marks(&first);
    assert!(marks.contains(&"PLEOCHROMA_LIBRARY"), "{marks:?}");

    assert_eq!(code_marks("a `x.rs` b `c::d`"), ["x.rs", "c::d"]);
    assert_eq!(code_marks("none"), [] as [&str; 0]);

    let import = Page::topic("02-catalogue-and-viewing");
    let stated = "to use the same answer after every later import without being asked.";
    assert!(import.contains(stated), "{stated}");
}

/// The titles of the entries directly in the menu `menu` of the menu bar, without the key in
/// brackets.
fn menu_items(menu: &str) -> Vec<String> {
    let tree = SlintTree::new(&source("ui/app.slint"));
    let title_of = |id: usize| -> Option<String> {
        let binding = tree
            .bindings(id)
            .into_iter()
            .find(|binding| binding.name == "title")?;
        let title = literals_of(&binding.value).into_iter().next()?;
        let bare = title
            .strip_suffix(')')
            .and_then(|text| text.rsplit_once(" ("))
            .map(|(name, _)| name.to_owned());
        Some(bare.unwrap_or(title))
    };
    let blocks = tree.blocks();
    let parent = (0..blocks.len())
        .find(|&id| blocks[id].kind == "Menu" && title_of(id).as_deref() == Some(menu))
        .unwrap_or_else(|| panic!("the menu bar has no menu {menu:?}"));
    (0..blocks.len())
        .filter(|&id| {
            blocks[id].parent == Some(parent)
                && matches!(blocks[id].kind.as_str(), "Menu" | "MenuItem")
        })
        .filter_map(title_of)
        .collect()
}

/// The reader of a menu gives the entries of one menu, without their keys and without the
/// entries of a submenu.
#[test]
fn the_reader_of_a_menu_gives_its_own_entries() {
    let file = menu_items("File");
    for entry in ["Save", "Export as Gem Cut Studio (.gcs)...", "Open Recent"] {
        assert!(file.iter().any(|found| found == entry), "{entry}: {file:?}");
    }
    assert!(file.iter().all(|found| !found.is_empty()), "{file:?}");
    let library = menu_items("Library");
    assert!(
        library.iter().any(|found| found == "Selected Design"),
        "{library:?}"
    );
    assert!(
        !library.iter().any(|found| found == "Generate Previews"),
        "{library:?}"
    );
    assert!(catch_unwind(|| menu_items("No Such Menu")).is_err());
}

/// The reader of one binding finds it by the component or the element that holds it, and never
/// picks one of several.
#[test]
fn the_reader_of_one_binding_wants_exactly_one() {
    let bar = "ui/components/editor_command_bar/edit_groups.slint";
    assert!(value_of(bar, "SolveState", "check-text").contains(" check"));
    let spacing = value_of("ui/components/editor_command_bar.slint", "trail", "spacing");
    assert_eq!(spacing, "root.gap");
    assert!(catch_unwind(|| value_of(bar, "SolveState", "no-such-binding")).is_err());
    assert!(catch_unwind(|| value_of(bar, "NoSuchBlock", "word")).is_err());
    let many = catch_unwind(|| {
        value_of(
            "ui/components/editor_tier_table/tier_table_row.slint",
            "",
            "text",
        )
    });
    assert!(many.is_err());
}

/// The table of warnings quotes the program's sentence about a later tier.
#[test]
fn chapter_five_quotes_the_warning_about_a_later_tier() {
    let warning = ManufacturabilityWarning::OutOfOrderMeet {
        tier_index: 1,
        tier_id: TierId(1),
        tier_name: "P1".to_string(),
        target_tier_index: 3,
        target_tier_name: "C1".to_string(),
    };
    let quoted = warning
        .to_string()
        .replace("2 (P1)", "N (name)")
        .replace("4 (C1)", "M (target name)");
    let chapter = Page::topic("05-solving");
    assert!(chapter.contains(&format!("`{quoted}`")), "{quoted}");
}

/// A block start counts when exactly one block begins with it: a text inside a block, or one that
/// several blocks begin with, does not.
#[test]
fn a_glued_paragraph_starts_no_block() {
    assert!(starts_a_block("05-solving", "Click Solve (or press F5)"));
    assert!(!starts_a_block("05-solving", "or press F5"));
    assert!(!starts_a_block("05-solving", ""));
}

/// The helpers read what their docs say, and a wrong path of a test cannot pass.
#[test]
fn the_readers_of_the_manual_tests_can_fail() {
    assert_eq!(
        literals_of("a ? \"One\u{2026}\" : \"Two\""),
        ["One...", "Two"]
    );
    let no_element = catch_unwind(|| {
        block_texts(
            "ui/components/detail_header_actions.slint",
            &["NoSuchElement"],
            "text",
        )
    });
    assert!(no_element.is_err());
    assert!(catch_unwind(|| assert_absent(&["05-solving"], &["Solve"])).is_err());
    assert_absent(&["05-solving"], &["no such phrase"]);
    assert_absent(&[], &["Solve"]);
}
