use pleochroma_cut_test_support::{
    app_source::{source, sources},
    markdown::Page,
};

#[test]
fn the_settings_page_quotes_the_note_of_the_tilt_views() {
    let note = source("src/gui/tilt/tilt_hover_preview.rs")
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .find(|text| text.starts_with("Tilt views do not show the tray"))
        .expect("the sentence on the tray reflection");
    let page = Page::open("docs/settings.md");
    assert_eq!(page.flat().matches(&note).count(), 1);
    assert!(!page.flat().contains("Tilt views don't"));
}

#[test]
fn the_settings_page_describes_the_quality_alias_and_ignored_remote_sample_key() {
    let settings = Page::open("docs/settings.md");
    let page = settings.flat();
    for sentence in [
        "The old value `\"High / Quality\"` reads as High.",
        "`remote_render_samples` key is ignored and stays in the file on save.",
    ] {
        assert!(page.contains(sentence), "{sentence}");
    }
    for wrong in ["retired four-tier", "dropped on the next save"] {
        assert!(!page.contains(wrong), "{wrong}");
    }
}

/// The text of the "Settings File" section of the settings page.
fn settings_file_section() -> String {
    Page::open("docs/settings.md").section("Settings File")
}

#[test]
fn the_manual_and_the_settings_page_describe_the_fallback() {
    let section = settings_file_section();
    for sentence in [
        "A camera rig with such a value is not offered.",
        "`settings.toml.corrupt-",
    ] {
        assert!(section.contains(sentence), "{sentence}");
    }
}

#[test]
fn the_settings_page_says_what_happens_to_a_deleted_file() {
    let section = settings_file_section();
    let sentence = "If the file is deleted while the app runs, the next save writes it again.";
    assert!(section.contains(sentence), "{sentence}");
}

#[test]
fn the_settings_page_says_how_two_windows_save() {
    let section = settings_file_section();
    for sentence in [
        "When two windows change the same setting, the later save wins",
        "the other window asks for another name",
        "this window takes that one over and asks you to save again",
    ] {
        assert!(section.contains(sentence), "{sentence}");
    }
    assert!(!section.contains("A conflict names the fields"), "{section}");
}

#[test]
fn the_settings_page_names_the_rule_for_empty_values() {
    let section = settings_file_section();
    for sentence in [
        "(no variable names an absolute folder)",
        "An empty or relative value counts as not set.",
    ] {
        assert!(section.contains(sentence), "{sentence}");
    }
}

#[test]
fn the_settings_page_says_that_a_link_stays() {
    let section = settings_file_section();
    let sentence = "the file it points to is updated and the link stays.";
    assert!(section.contains(sentence), "{sentence}");
}

#[test]
fn the_settings_page_says_what_an_empty_file_is() {
    let page = Page::open("docs/settings.md");
    for sentence in [
        "A file that is empty counts as damaged.",
        "A file without a `[settings]` table is read like one with an empty table.",
    ] {
        assert!(page.flat().contains(sentence), "{sentence}");
    }
}

#[test]
fn the_settings_page_says_that_a_notice_names_them() {
    let page = Page::open("docs/settings.md");
    assert!(page.flat().contains("a notice at the start names them"));
}

#[test]
fn the_docs_say_what_closing_the_note_does() {
    let page = Page::open("docs/settings.md");
    let sentence = "Closing that note stores the adjusted values; until then the file keeps its \
                    own text. A value that could not be read is not written over by that.";
    assert!(page.flat().contains(sentence), "{sentence}");
    // The text of the note belongs to the banner's model, not to the window.
    for file in sources("ui", "slint").into_iter().chain(sources("src", "rs")) {
        assert!(!file.code().contains("settings_corrections"));
    }
}

#[test]
fn the_settings_page_describes_a_legacy_file_that_cannot_be_read() {
    let section = settings_file_section();
    let sentence =
        "a file that cannot be read, or a failed copy, is logged, and the app starts with its defaults";
    assert!(section.contains(sentence), "{sentence}");
}
