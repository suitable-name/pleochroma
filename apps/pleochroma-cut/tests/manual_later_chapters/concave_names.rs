//! The names of the concave form, and the girdle width, in the forms and in chapters 15 and 16.

use pleochroma_cut_test_support::markdown::Page;
use pleochroma_editor::{loading::FormField, rough_planner::texts::summary_text};

use crate::block_texts;

/// The labels of the rows of the concave form of the desktop app.
fn desktop_labels() -> Vec<String> {
    block_texts(
        "ui/components/editor_inspector/concave_form_tab.slint",
        &["FormRow"],
        "label",
    )
}

/// The labels of the rows of the concave form of the browser.
fn web_labels() -> Vec<String> {
    block_texts(
        "../pleochroma-web/ui/editor/inspector_concave.slint",
        &["ConcaveRow"],
        "label",
    )
}

#[test]
fn the_concave_form_shows_the_names_its_refusals_use() {
    let desktop = desktop_labels();
    let web = web_labels();
    let drawn = [
        FormField::Name,
        FormField::Angle,
        FormField::Indices,
        FormField::Theta,
        FormField::Diameter,
        FormField::ToolAngle,
    ];
    for label in drawn.map(FormField::concave_label).iter().chain(&["Position"]) {
        assert!(desktop.iter().any(|text| text == label), "{label}: {desktop:?}");
    }
    let positions = [FormField::X, FormField::Y, FormField::Z].map(FormField::concave_label);
    assert_eq!(positions, ["Position X", "Position Y", "Position Z"]);
    let fields = [
        FormField::Name,
        FormField::Angle,
        FormField::Indices,
        FormField::Tool,
        FormField::Theta,
        FormField::X,
        FormField::Diameter,
        FormField::ToolAngle,
    ];
    for label in fields.map(FormField::concave_label) {
        assert!(web.iter().any(|text| text.starts_with(label)), "{label}: {web:?}");
    }
    for text in &web {
        assert!(!text.contains("stone width"), "{text}");
        assert!(!text.starts_with("Theta"), "{text}");
    }
}

#[test]
fn the_note_of_a_concave_tier_has_one_name_in_every_form() {
    let desktop = desktop_labels();
    let web = web_labels();
    assert!(desktop.iter().any(|text| text == "Note"), "{desktop:?}");
    let note = "Note (printed on the facet line of the cutting sheet)";
    assert_eq!(web.iter().filter(|text| *text == note).count(), 1, "{web:?}");
    for text in desktop.iter().chain(&web) {
        assert!(!text.starts_with("Instructions"), "{text}");
    }
}

#[test]
fn the_concave_chapter_defines_its_ratios_by_the_girdle_width() {
    let section = Page::topic("16-concave-tiers#how-a-concave-tier-is-written");
    for said in [
        "a `D/W` of 0.250 on a stone with a girdle width of 10 mm is a 2.5 mm tool",
        "each as a ratio of the girdle width",
        "the tool's diameter over the girdle width",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    assert!(!section.to_lowercase().contains("stone width"), "{section}");
    assert!(!section.contains("Size Data"), "{section}");
}

#[test]
fn the_planner_chapter_quotes_the_sentence_of_an_empty_plan() {
    let sentence = summary_text(0, 1, 0.0, "");
    let fields = block_texts(
        "ui/components/rough_planner/plan_form.slint",
        &["PlanField"],
        "label",
    );
    assert!(fields.iter().any(|label| label == "Min Girdle Width"), "{fields:?}");
    let results = Page::topic("24-planning-results#reading-the-results");
    assert!(results.contains(&sentence), "{sentence}: {results}");
    let planning = Page::topic("24-planning-results#planning");
    assert!(planning.contains("**Min Girdle Width**"), "{planning}");
}
