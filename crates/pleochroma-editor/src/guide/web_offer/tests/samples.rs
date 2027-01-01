//! The web phrase checks, run against locally built sample lessons.

use crate::guide::{Goal, Guide, GuideCategory, GuideStep, GuideText, web_text_problems};

#[test]
fn web_phrase_checks_ignore_literal_names_in_every_field_without_joining_the_sides() {
    let name = GuideText::literal("é [[side panel]] Library [[");
    let line = GuideText::from("side ").then(name).then("panel.");
    let guide = Guide::new("sample", line.clone(), line.clone(), GuideCategory::Tiers).step(
        GuideStep::new(line.clone(), line.clone())
            .actions([line.clone()])
            .check(line.clone())
            .why(line.clone())
            .goal(Goal::ViewMode(2), line),
    );
    assert_eq!(guide.problem(), None);
    assert_eq!(web_text_problems(&guide, false), [] as [String; 0]);
}

#[test]
fn web_phrase_checks_read_displayed_controls_and_report_real_phrases_beside_literal_data() {
    let name = GuideText::literal("é [[side panel]] Library");
    let line = name.clone().then(" then open the [[side]] panel.");
    let step = GuideStep::new("First", "Go.")
        .actions([line])
        .check("Ready.")
        .goal(Goal::ViewMode(2), name.then(" and the Li[[brary]]."));
    let guide = Guide::new("sample", "Sample", "A sample.", GuideCategory::Tiers).step(step);
    assert_eq!(guide.problem(), None);
    let action = r#"sample: an action names "side panel": "é [[side panel]] Library then open the side panel.""#;
    let waiting = r#"sample: a waiting-for line mentions the library: "é [[side panel]] Library and the Library.""#;
    assert_eq!(web_text_problems(&guide, false), [action, waiting]);
    assert_eq!(web_text_problems(&guide, true), [action]);
}
