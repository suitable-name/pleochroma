//! The facts of chapter 2, compared with the screen and the constants.

use pleochroma_cut::gui::help::manual;
use pleochroma_cut_test_support::{app_source, markdown::Page};
use pleochroma_editor::help::markdown::Block;
use pleochroma_rules::SlintTree;
use pleochroma_vault::local::search::SEARCH_RESULT_CAP;

use super::menu_items;
use crate::manual_middle_chapters::advanced_gates;
use crate::{assert_absent, block_texts, starts_a_block, value_of};

/// The text on the design header is a paragraph of its own behind the actions of a card.
#[test]
fn the_header_paragraph_follows_the_card_actions() {
    let chapter = manual::chapters()
        .iter()
        .find(|chapter| chapter.stem == "02-catalogue-and-viewing")
        .expect("chapter 2");
    let index = chapter
        .parsed
        .section_by_slug("selecting-and-inspecting-a-design")
        .expect("the section");
    let blocks: Vec<String> = chapter
        .parsed
        .section_body(index)
        .iter()
        .map(Block::plain_text)
        .collect();
    let actions = blocks
        .iter()
        .position(|block| block.ends_with("Enter or Space selects the card."));
    let starting = |start: &str| blocks.iter().position(|block| block.starts_with(start));
    let places = [
        actions,
        starting("The design header above the picture"),
        starting("Every button of the header"),
        starting("Previews and tilt curves are rendered from"),
    ];
    assert!(places.iter().all(Option::is_some), "{places:?}");
    assert!(places.is_sorted(), "{places:?}");
    assert!(starts_a_block(
        "02-catalogue-and-viewing",
        "The design header above the picture"
    ));
}

/// The section on the design header names every item of the header's menu and no button that is
/// not there.
#[test]
fn the_design_header_of_the_manual_lists_the_items_of_its_menu() {
    let items = block_texts(
        "ui/components/detail_header_actions.slint",
        &["KitMenuItem", "HeaderMenuItem"],
        "text",
    );
    assert!(items.len() >= 6, "{items:?}");
    let section = Page::topic("02-catalogue-and-viewing#selecting-and-inspecting-a-design");
    for item in &items {
        assert!(section.contains(&format!("**{item}**")), "{item}");
    }
    for stated in ["\"Delete Design?\"", "announced as More Actions"] {
        assert!(section.contains(stated), "{stated}");
    }
    for gone in ["\"gcs\"", "trash", "steps button", "Delete? Yes No"] {
        assert!(!section.contains(gone), "{gone}");
    }
}

#[test]
fn the_tutorial_manual_points_to_build_this_design_in_more_actions() {
    const HEADER: &str = "ui/components/detail_header_actions.slint";
    const MENU_ROUTE: &str =
        "- Click **More Actions** in the design header and choose **Build This Design**.";

    assert_absent(&["22-tutorials"], &["steps button", "small staircase"]);
    let tutorial = Page::topic("22-tutorials#building-a-tutorial-from-a-library-design");
    assert!(tutorial.contains(MENU_ROUTE), "{tutorial}");

    for path in ["ui/README.md", "ui/models/build_design.slint"] {
        let docs = app_source::read(path);
        assert!(
            docs.contains("the detail header's More Actions menu"),
            "{path}"
        );
        assert!(!docs.contains("steps button"), "{path}");
    }

    let actions = app_source::source(HEADER);
    let tree = SlintTree::new(&actions);
    let blocks = tree.blocks();
    let control = |kind: &str, property: &str, label: &str| {
        let quoted = format!("\"{label}\"");
        (0..blocks.len())
            .find(|&id| {
                blocks[id].kind == kind
                    && tree
                        .bindings(id)
                        .iter()
                        .any(|binding| binding.name == property && binding.value == quoted)
            })
            .unwrap_or_else(|| panic!("{HEADER}: no {kind} named {label}"))
    };
    let menu = control("HeaderAction", "label", "More Actions");
    let build = control("KitMenuItem", "text", "Build This Design");
    let calls = |parent, handler: &str, call: &str| {
        blocks.iter().enumerate().any(|(id, block)| {
            block.parent == Some(parent)
                && block.handler
                && block.name == handler
                && tree.code(id).contains(call)
        })
    };
    assert!(calls(menu, "clicked", "more_popup.show()"));
    assert!(tree.ancestors(build).into_iter().any(|id| {
        blocks[id].kind == "PopupWindow" && blocks[id].name == "more-popup"
    }));
    assert!(calls(
        build,
        "activated",
        "BuildDesignModel.start_selected()"
    ));
}

#[test]
fn the_ui_readme_covers_the_cutting_table_callbacks() {
    let readme = app_source::read("ui/README.md");
    let row = readme
        .lines()
        .find(|line| line.starts_with("| `CuttingTableModel` |"))
        .expect("CuttingTableModel has its own row");

    let model = app_source::source("ui/models/cutting_table.slint");
    let tree = SlintTree::new(&model);
    let global = tree
        .blocks()
        .iter()
        .position(|block| block.global && block.component.as_deref() == Some("CuttingTableModel"))
        .expect("the cutting table global");
    let callbacks = tree.callbacks(global);
    let empty: [pleochroma_rules::SlintCallback; 0] = [];
    assert_ne!(callbacks, empty);
    for callback in callbacks {
        let rust_name = callback.name.replace('-', "_");
        assert!(
            row.contains(&format!("`{rust_name}`")),
            "{rust_name}: {row}"
        );
    }
    for module in ["gui::library::detail::row_cursor", "gui::library::clipboard"] {
        assert!(row.contains(&format!("`{module}`")), "{module}: {row}");
    }
}

/// The button of the tilt chart has one name, and the manual says "Advanced interface" exactly
/// where the program draws a control only there.
#[test]
fn the_tilt_chart_has_one_name_in_the_manual() {
    let bar = block_texts(
        "ui/components/editor_command_bar/analysis_groups.slint",
        &["BarButton"],
        "text",
    );
    let picture = block_texts(
        "ui/components/gem_viewport/toolbar_actions.slint",
        &["ToolToggle"],
        "text",
    );
    for texts in [&bar, &picture] {
        assert!(texts.iter().any(|text| text == "Tilt Chart"), "{texts:?}");
    }
    assert!(bar.iter().any(|text| text == "Tilt Batch..."), "{bar:?}");

    let gates = advanced_gates(
        "ui/components/gem_viewport/view_menus.slint",
        "Tilt Video...",
    );
    assert_eq!(gates, [false]);

    let chapter = Page::topic("02-catalogue-and-viewing").replace('\u{2026}', "...");
    for stated in [
        "**Tilt Video...**, **Cutting Sheet (PDF)...**",
        "**Tilt Chart** (Advanced interface)",
    ] {
        assert!(chapter.contains(stated), "{stated}");
    }
    let reading = Page::topic("32-how-the-figures-are-measured#reading-the-tilt-chart");
    assert!(
        reading.contains("to open the **Tilt Performance** dialog"),
        "{reading}"
    );
    let toolbar = Page::topic("03-loading-and-tier-list#the-editors-toolbar");
    assert!(
        toolbar.contains("**Tilt Batch...** and **Tilt Chart** (both Advanced interface)"),
        "{toolbar}"
    );
    assert_absent(
        &["02-catalogue-and-viewing", "03-loading-and-tier-list"],
        &[
            "**Tilt Curve**",
            "Tilt Curve button",
            "Tilt Curve opens",
            "Tilt Performance Curve Analysis",
        ],
    );
}

/// The chapter says what the two counts of the library are and gives the program's cap.
#[test]
fn the_counts_of_the_library_are_explained_as_the_program_makes_them() {
    let cap = format!(
        "{},{:03}",
        SEARCH_RESULT_CAP / 1000,
        SEARCH_RESULT_CAP % 1000
    );
    assert_eq!(cap, "1,000");
    let section = Page::topic("02-catalogue-and-viewing#searching-and-filtering");
    for stated in [
        format!("shows at most {cap} designs"),
        format!("when more than {cap} match"),
        "\"Library (\u{2039}N\u{203a} of \u{2039}M\u{203a})\"".to_owned(),
        "\u{2039}N\u{203a} of \u{2039}M\u{203a} matching designs shown".to_owned(),
    ] {
        assert!(section.contains(&stated), "{stated}");
    }
    for gone in ["exist in total", "N of M designs match"] {
        assert!(!section.contains(gone), "{gone}");
    }
    let header = block_texts("ui/components/diagram_list.slint", &["Text"], "text");
    assert!(header.iter().any(|text| text == "Library ("), "{header:?}");
}

/// The chapter names every entry of the Library menu, and says what its submenu lacks.
#[test]
fn the_library_menu_of_the_manual_has_every_item() {
    let library = menu_items("Library");
    let selected = menu_items("Selected Design");
    let chapter = Page::topic("02-catalogue-and-viewing").replace('\u{2026}', "...");
    assert!(library.len() >= 6, "{library:?}");
    for item in &library {
        assert!(
            chapter.contains(&format!("**{item}**"))
                || chapter.contains(&format!("**Library > {item}**")),
            "{item}"
        );
    }
    assert_eq!(selected.len(), 6, "{selected:?}");
    assert!(
        !selected.iter().any(|item| item.starts_with("Add Tag")),
        "{selected:?}"
    );
    assert!(chapter.contains(
        "The menu **Library > Selected Design** has them too, except **Add Tag...**, and works \
         from the keyboard."
    ));
    assert!(!chapter.contains("**Library** menu (Advanced interface only)"));
}

/// The numbered list on the filter panel follows the panel from top to bottom.
#[test]
fn the_filter_panel_is_listed_in_the_order_of_the_screen() {
    const NAMES: [&str; 6] = [
        "Show Ignored Designs",
        "My Designs Only",
        "Tags",
        "Tilt Performance",
        "Reset Filters",
        "Regenerate for Filtered Set",
    ];
    let drawn = block_texts(
        "ui/components/filter_panel.slint",
        &["ToggleRow", "Text", "TipButton"],
        "text",
    );
    let on_screen: Vec<usize> = NAMES
        .iter()
        .map(|name| drawn.iter().position(|text| text == name).expect(name))
        .collect();
    assert!(on_screen.is_sorted(), "{on_screen:?}");
    let section = Page::topic("02-catalogue-and-viewing#advanced-filters-panel");
    let in_text: Vec<usize> = NAMES
        .iter()
        .map(|name| section.find(&format!("**{name}**")).expect(name))
        .collect();
    assert!(in_text.is_sorted(), "{in_text:?}");
}

/// The fixed parts around each placeholder are the program's own, and what is only spoken or
/// only the pattern of a name is not quoted.
#[test]
fn the_texts_with_a_placeholder_are_the_programs_own() {
    let badge = block_texts("ui/components/material_chip.slint", &["Text"], "text");
    for part in ["Previewing ", ": not the design's material"] {
        assert!(badge.iter().any(|text| text == part), "{badge:?}");
    }
    let question = block_texts(
        "ui/components/parameters_panel/parameters_panel.slint",
        &["Text"],
        "text",
    );
    for part in ["Reset ", "?"] {
        assert!(question.iter().any(|text| text == part), "{question:?}");
    }
    let line = value_of(
        "ui/components/library_tiers_view.slint",
        "LibraryTiersView",
        "line-text",
    );
    for part in [
        "This library design is shown view-only: ",
        " has unsaved changes.",
        "This library design is shown view-only while ",
        " runs.",
    ] {
        assert!(line.contains(&format!("\"{part}\"")), "{line}");
    }
    let chips = block_texts(
        "ui/components/parameters_panel/stone_tab/library_card.slint",
        &["StoneChip"],
        "text",
    );
    assert!(chips.iter().any(|text| text == "View only"), "{chips:?}");

    let viewing = Page::topic("02-catalogue-and-viewing");
    for stated in [
        "Previewing \u{2039}material\u{203a}: not the design's material",
        "with the name of the rig and the date (for example *Light",
    ] {
        assert!(viewing.contains(stated), "{stated}");
    }
    let panel = Page::topic("33-the-side-panel");
    for stated in ["Reset \u{2039}tab\u{203a}?", "marked **View only**"] {
        assert!(panel.contains(stated), "{stated}");
    }
    let loading = Page::topic("03-loading-and-tier-list");
    for stated in [
        "This library design is shown view-only: \u{2039}name\u{203a} has unsaved changes.",
        "This library design is shown view-only while \u{2039}action\u{203a} runs.",
    ] {
        assert!(loading.contains(stated), "{stated}");
    }
    assert_absent(
        &["02-catalogue-and-viewing"],
        &[
            "Library design: shown as",
            "\u{2039}rig\u{203a}",
            "<material>",
        ],
    );
}
