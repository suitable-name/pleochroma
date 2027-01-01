//! Chapters 11 to 14 use the names the screen draws, one word for the library, and describe
//! the program as it is now.

use pleochroma_cut_test_support::{
    app_source::{source, sources},
    markdown::Page,
};
use pleochroma_rules::flat;

use super::{COMPARE, PICTURE, SAVING, TROUBLE};
use crate::assert_absent;

/// The three commands that ask first have the names of the File menu.
#[test]
fn the_unsaved_changes_section_names_the_menu_items() {
    let section = Page::topic("11-saving-and-file-formats#unsaved-changes");
    let menu = source("ui/components/editor_command_bar/file_menu.slint").literals();
    for name in ["New Design...", "Load Selected", "Open..."] {
        assert!(menu.iter().any(|literal| literal.text == name), "{name}");
        assert!(section.contains(&format!("**{name}**")), "{name}: {section}");
    }
    assert!(
        section.contains("ask first while there are unsaved changes"),
        "{section}"
    );
    assert_absent(&[SAVING, TROUBLE, PICTURE, COMPARE], &["**New**", "**Open**"]);
    let opening = Page::topic("11-saving-and-file-formats#opening-a-design");
    assert!(opening.contains("**File > Open...**"), "{opening}");
}

/// No text "New" stands in the Tier form, and no comment speaks of such a button.
#[test]
fn the_tier_form_has_no_button_that_clears_it() {
    let literals: Vec<String> = sources("ui/components/editor_inspector", "slint")
        .iter()
        .flat_map(pleochroma_rules::SourceText::literals)
        .map(|literal| literal.text)
        .collect();
    assert!(literals.iter().all(|text| text != "New"), "{literals:?}");
    assert!(literals.iter().any(|text| text == "New Tier"), "{literals:?}");
    for path in [
        "ui/components/editor_command_bar/file_menu.slint",
        "ui/components/editor_inspector.slint",
    ] {
        // Joined, so that a name over two comment lines is found.
        let lines: Vec<String> = source(path)
            .comments()
            .into_iter()
            .map(|comment| comment.text)
            .collect();
        let said = flat(&lines.join(" "));
        assert!(!said.contains("\"New\" button"), "{path}: {said}");
    }
}

/// One word for one thing.
#[test]
fn chapters_eleven_to_fourteen_say_library() {
    for stem in [SAVING, TROUBLE, PICTURE, COMPARE] {
        let count = Page::topic(stem).to_lowercase().matches("catalog").count();
        assert_eq!(count, 0, "{stem}");
    }
}

/// The two messages about the library stand in the section as the program writes them.
#[test]
fn the_section_on_save_quotes_the_messages_about_the_library() {
    let section = Page::topic("11-saving-and-file-formats#what-save-does-to-your-library");
    let texts = source("src/gui/editor/native_io/save_finish.rs").literals();
    let starting = |start: &str| {
        texts
            .iter()
            .map(|literal| literal.text.as_str())
            .find(|text| text.starts_with(start))
            .unwrap_or_else(|| panic!("a message starts with {start:?}"))
    };
    let gone = starting("This design was no longer in the library");
    let failed = starting("The file is saved, but the library was not updated: ");
    let (lead, _) = failed.split_once('{').expect("the message holds the reason");
    for said in [
        format!("\"{gone}\""),
        format!("\"{lead}\u{2039}reason\u{203a}.\""),
        "**Export Edited .asc...** writes a file and never touches your library.".to_owned(),
        "has its entry updated".to_owned(),
        "already holds another design under the same file name".to_owned(),
        "The file is written first".to_owned(),
        "What a Save Update Deletes".to_owned(),
    ] {
        assert!(section.contains(&said), "{said}: {section}");
    }
    let remote = Page::topic(
        "11-saving-and-file-formats#what-a-design-loaded-from-a-remote-library-does-on-first-save",
    );
    assert!(remote.contains("is never changed"), "{remote}");
}

/// The status line of the picture says library.
#[test]
fn a_running_library_batch_is_named_so_on_the_picture() {
    let literals = source("ui/components/solid_viewport/toolbar.slint").literals();
    let paused: Vec<&str> = literals
        .iter()
        .map(|literal| literal.text.as_str())
        .filter(|text| text.starts_with("Live render paused"))
        .collect();
    assert_eq!(
        paused,
        ["Live render paused -- a library batch is running in the background."]
    );
    for literal in &literals {
        assert!(!literal.text.contains("catalog"), "{}", literal.text);
    }
}

/// Each passage about a feature of a special build stands under its heading in the developer
/// page, and left the chapters.
#[test]
fn the_special_builds_document_holds_what_chapters_eleven_and_fourteen_said() {
    let page = Page::open("docs/special-builds.md");
    let adaptive = page.section("Adaptive Sampling");
    assert!(
        adaptive.contains("Every frame decides for itself where to stop"),
        "{adaptive}"
    );
    for gone in ["for now", "this computer only"] {
        assert!(!adaptive.contains(gone), "{gone}: {adaptive}");
    }
    let cache = page.section("Path Cache");
    for said in [
        "**Keep Path Cache for This Video**",
        "`render_cache`",
        "50 GB",
        "**Clear Path Cache**",
    ] {
        assert!(cache.contains(said), "{said}: {cache}");
    }
    let settings =
        Page::topic("14-retarget-snapshot-compare-tilt-curves#exporting-a-tilt-performance-video");
    for said in ["samples, bounces, color space", "**Keep PNG Frames After Muxing**"] {
        assert!(settings.contains(said), "{said}: {settings}");
    }
    assert!(!settings.contains("Target Noise"), "{settings}");
    assert_absent(&[TROUBLE], &["path cache"]);
}

/// The facts of the file format left the manual, and what a cutter needs of them stayed.
#[test]
fn chapter_eleven_states_no_file_version_table_or_key() {
    assert_absent(
        &[SAVING],
        &[
            "version 3 file",
            "File Version",
            "Schema",
            "TOML",
            "[meta]",
            "[render_effects",
            "[[tiers",
            "[material.custom",
            "girdle_diameter_mm",
            "meet_pick",
            "angle_relation",
            "girdle size",
            "stone width",
        ],
    );
    let chapter = Page::topic(SAVING);
    let carries =
        Page::topic("11-saving-and-file-formats#what-a-psdd-file-carries-besides-the-design");
    for said in [
        "Of the stone effects only frosted tiers and facets reach a `.gcs` file, not the \
         **Frosted Girdle** switch; an `.asc` carries none of them.",
        "the girdle width",
    ] {
        assert!(carries.contains(said), "{said}: {carries}");
    }
    for said in [
        "the three picked facets stay in the `.psdd` file",
        "refused with a message; export an `.asc` there",
    ] {
        assert!(chapter.contains(said), "{said}");
    }
    assert!(!Page::topic("04-editing-tiers").contains("describes the file version"));
}

/// No older build, no former behavior, no job format.
#[test]
fn the_chapters_tell_what_the_program_does_now() {
    assert_absent(
        &[SAVING, TROUBLE, PICTURE, COMPARE],
        &[
            "older build",
            "older version",
            "as before",
            "app-wide values",
            "this build or a newer one",
            "layout change of the sheet",
            "format 3",
            "format 4",
            "for now",
        ],
    );
    let trouble = Page::topic(TROUBLE);
    for said in [
        "**Material effects and the girdle width belong to the design.**",
        "the design has no girdle width",
    ] {
        assert!(trouble.contains(said), "{said}");
    }
}
