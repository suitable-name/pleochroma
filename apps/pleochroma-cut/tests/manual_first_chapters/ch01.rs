//! The facts of chapter 1, compared with the screen and the constants.

use pleochroma_cut_test_support::{app_source::source, markdown::Page};
use pleochroma_rules::SlintTree;

use super::menu_items;
use crate::{assert_absent, block_texts};

/// The section on the main window names every entry of the menu bar's File menu, and says that
/// the command bar's has no Save As.
#[test]
fn the_file_menu_of_the_manual_has_every_item() {
    let file = menu_items("File");
    assert!(file.len() >= 10, "{file:?}");
    let section = Page::topic("01-getting-started#the-main-window").replace('\u{2026}', "...");
    for item in &file {
        assert!(
            section.contains(&format!("**{item}**"))
                || section.contains(&format!("**File > {item}**")),
            "{item}"
        );
    }
    let bar = block_texts(
        "ui/components/editor_command_bar/file_menu.slint",
        &["KitMenuItem"],
        "text",
    );
    assert!(bar.iter().any(|text| text == "Load Selected"), "{bar:?}");
    assert!(!bar.iter().any(|text| text == "Save As..."), "{bar:?}");
    assert!(section.contains("it has no **Save As...**"), "{section}");
    assert!(!section.contains("mirrors the editor's"), "{section}");
}

/// Every button of Files & Downloads is named, and the texts of the empty places are quoted as
/// the program writes them.
#[test]
fn the_files_place_is_described_with_every_button_it_draws() {
    let view = "ui/components/attachments_view.slint";
    let buttons = block_texts(view, &["KitButton", "MakeCell"], "text");
    assert_eq!(buttons.len(), 8, "{buttons:?}");
    let section = Page::topic("01-getting-started#the-main-window");
    for button in &buttons {
        assert!(section.contains(&format!("**{button}**")), "{button}");
    }
    let empty = "No files or GemCAD data attached to this design";
    let drawn = block_texts(view, &["Text"], "text");
    assert!(drawn.iter().any(|text| text == empty), "{drawn:?}");
    for quoted in [empty, "No cutting instructions recorded for this design"] {
        assert!(section.contains(&format!("\"{quoted}\"")), "{quoted}");
    }
}

/// The chapter states once where exports go: what asks each time and what asks once.
#[test]
fn the_manual_names_both_rules_for_the_export_folder() {
    let section = Page::topic("01-getting-started#the-design-library-and-where-it-lives");
    for stated in [
        "asks where to save it each time, and the window starts in your exports folder: the \
         folder you chose for pictures",
        "A cutting sheet and a diagram ask each time too; their window starts where your system \
         puts it.",
        "ask for a folder the first time and then keep using it",
    ] {
        assert!(section.contains(stated), "{stated}");
    }
    assert_eq!(section.matches("exports folder").count(), 1, "{section}");
    assert_absent(
        &["01-getting-started"],
        &["every export asks", "anything you do export", "./exports/"],
    );
}

/// Chapters 1 and 33 name the engine row as it is drawn and give its real condition; they and
/// chapter 2 speak of no build.
#[test]
fn the_manual_says_when_the_engines_can_be_chosen() {
    let tree = SlintTree::new(&source(
        "ui/components/parameters_panel/render_output_tab.slint",
    ));
    let rows: Vec<String> = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == "LocalComputePicker")
        .map(|id| tree.condition(id).unwrap_or_default())
        .collect();
    let [condition] = rows.as_slice() else {
        panic!("one row of engines, found {rows:?}");
    };
    for part in ["root.local_in_use", "SettingsModel.gpu_build"] {
        assert!(condition.contains(part), "{condition}");
    }
    let names = block_texts(
        "ui/components/settings_dialog/local_compute_picker.slint",
        &["KitRowName"],
        "text",
    );
    assert_eq!(names, ["Engines"]);

    let condition_words = "when your copy of the program can use a graphics card and this computer \
                           takes part in the live picture";
    let first = Page::topic("01-getting-started#rendering-on-the-graphics-card");
    for stated in ["**Engines**", "**This PC**", condition_words] {
        assert!(first.contains(stated), "{stated}");
    }
    let second = Page::topic("33-the-side-panel");
    for stated in [
        "**Engines** (a screen reader says Local Compute)",
        condition_words,
    ] {
        assert!(second.contains(stated), "{stated}");
    }
    let contents = Page::topic("README");
    assert!(
        contents.contains("and what renders your pictures"),
        "{contents}"
    );
    assert_absent(
        &[
            "01-getting-started",
            "02-catalogue-and-viewing",
            "33-the-side-panel",
        ],
        &["ordinary build", "compiled with", "**Local Compute**"],
    );
    assert_absent(&["README"], &["available on your build"]);
}

/// The section on the settings says itself what to do while saving is paused.
#[test]
fn chapter_one_needs_no_file_outside_the_manual() {
    let banner = block_texts(
        "ui/components/app/settings_recovery_banner.slint",
        &["TipButton"],
        "text",
    );
    let section = Page::topic("01-getting-started#settings-and-where-they-are-stored");
    for button in ["Retry Reading", "Back Up and Enable Saving..."] {
        assert!(banner.iter().any(|text| text == button), "{banner:?}");
        assert!(section.contains(&format!("**{button}**")), "{button}");
    }
    assert!(
        section.contains("with saving paused, and a notice says so"),
        "{section}"
    );
    assert!(!section.contains("settings.md"), "{section}");
}
