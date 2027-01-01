//! Regression cases for overlay projection and diagnostics on both passes.

use super::{
    Goal, Guide, GuideOverlay, GuideStep, Perform, StepField, StepOverlay, TextEdit, adapt_traced,
    adapt_with_overlays, all_control_overlays, overlay_for, web_adapt,
};
use crate::guide::{GuideCatalog, GuideCategory, GuideText};

fn sample(step: GuideStep) -> Guide {
    Guide::new("sample", "Sample", "A sample.", GuideCategory::Tiers).step(step)
}

#[test]
fn both_passes_update_marked_lines_fragments_drops_and_goal_without_touching_the_source() {
    let literal = GuideText::literal("old [[name]]");
    let desktop = Guide::new(
        "sample",
        literal.clone(),
        literal.clone(),
        GuideCategory::Tiers,
    )
    .step(
        GuideStep::new(literal, "é [[A]] go [[B]][[C]] go BC [[D]]!")
            .actions(["[[Old]]", "[[Skip]]", "Pick [[One]].", "Skip", "[[Stay]]"])
            .check("See [[One]].")
            .why("[[Old]]")
            .goal(Goal::ViewMode(2), "Wait for [[One]].")
            .perform(Perform::ViewMode(2)),
    );
    let before = format!("{desktop:?}");
    let first = GuideOverlay::new("sample")
        .title("New title")
        .summary("New summary")
        .step(
            StepOverlay::of("old [[name]]")
                .retitle("Middle")
                .sub("go BC", "use [[Été]]")
                .line("Pick [[One]].", "Tap [[Two]].")
                .drop_line("[[Skip]]")
                .goal(Goal::ViewMode(3), "Wait for [[Two]]."),
        )
        .edit(TextEdit::line("See One.", "See [[Two]]."));
    let second = GuideOverlay::new("sample")
        .title("Final title")
        .summary("Final summary")
        .step(
            StepOverlay::of("Middle")
                .retitle("Last")
                .sub("[[Été]]", "[[一]]")
                .line("Tap Two.", "Tap [[Last]].")
                .drop_line("Old"),
        )
        .edit(TextEdit::sub("Two", "[[Last]]"));
    let (middle, issues) = adapt_with_overlays(&desktop, [&first]);
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(middle.problem(), None);
    assert_eq!(middle.steps[0].intro, "é A use Été use Été D!");
    assert_eq!(middle.steps[0].actions, ["Old", "Tap Two.", "Stay"]);
    assert_eq!(
        middle.steps[0].control_names(),
        [
            "A", "Été", "Été", "D", "Old", "Two", "Stay", "Two", "Old", "Two"
        ]
    );

    let (web, issues) = adapt_with_overlays(&desktop, [&first, &second]);
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(format!("{desktop:?}"), before);
    assert_eq!(web.problem(), None);
    assert_eq!(web.title, "Final title");
    assert_eq!(web.summary, "Final summary");
    assert_eq!(web.title_literal_ranges().count(), 0);
    assert_eq!(web.summary_literal_ranges().count(), 0);
    let step = &web.steps[0];
    assert_eq!(step.title, "Last");
    assert_eq!(step.literal_ranges(StepField::Title).count(), 0);
    assert_eq!(step.intro, "é A use 一 use 一 D!");
    assert_eq!(step.actions, ["Tap Last.", "Stay"]);
    assert_eq!(step.check, "See Last.");
    assert_eq!(step.why, "");
    assert_eq!(step.waiting, "Wait for Last.");
    assert_eq!(
        step.control_names(),
        ["A", "一", "一", "D", "Last", "Stay", "Last", "Last"]
    );
    assert_eq!(step.outside_marks(StepField::Intro), "é  use  use  !");
    assert!(matches!(step.goal, Goal::ViewMode(3)));
    assert!(matches!(step.perform, Some(Perform::ViewMode(3))));
}

#[test]
fn identical_visible_lines_keep_the_original_field_scope_of_line_and_drop() {
    let line = "[[A]][[B]]";
    let step = GuideStep::new("AB", line)
        .actions(["AB", line, "[[Keep]]"])
        .check(line)
        .why(line)
        .goal(Goal::Manual, line);
    let guide = sample(step);
    let first = GuideOverlay::new("sample").edit(TextEdit::line("AB", "[[Changed]]"));
    let second = GuideOverlay::new("sample").edit(TextEdit::drop_line("[[Changed]]"));
    let (middle, issues) = adapt_with_overlays(&guide, [&first]);
    assert!(issues.is_empty(), "{issues:?}");
    let changed = &middle.steps[0];
    assert_eq!(changed.title, "AB");
    assert_eq!(
        changed.control_names(),
        [
            "Changed", "Changed", "Changed", "Keep", "Changed", "Changed", "Changed"
        ]
    );
    let (web, issues) = adapt_with_overlays(&guide, [&first, &second]);
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(web.problem(), None);
    let final_step = &web.steps[0];
    assert_eq!(final_step.actions, ["Keep"]);
    assert_eq!(final_step.check, "");
    assert_eq!(final_step.why, "");
    assert_eq!(final_step.intro, "Changed");
    assert_eq!(final_step.waiting, "Changed");
    assert_eq!(final_step.control_names(), ["Changed", "Keep", "Changed"]);
}

#[test]
fn a_legal_hit_cannot_hide_a_partial_control_or_stale_edits_in_either_pass() {
    let guide = sample(GuideStep::new("One", "é [[Tier]] [[Tiers]] Tier."));
    let first = GuideOverlay::new("sample").step(
        StepOverlay::of("One")
            .sub("Tier", "[[A]]")
            .line("stale", "new"),
    );
    let second = GuideOverlay::new("sample")
        .edit(TextEdit::sub("Tier", "B"))
        .edit(TextEdit::drop_line("absent"))
        .edit(TextEdit::sub("missing", "new"));
    let (web, issues) = adapt_with_overlays(&guide, [&first, &second]);
    assert_eq!(web.steps[0].intro, "é A Tiers A.");
    assert_eq!(web.steps[0].control_names(), ["A", "Tiers", "A"]);
    assert_eq!(
        issues,
        [
            r#"sample / "One" Intro 8..12: fragment "Tier": edit splits a control name"#,
            r#"sample / "One": line "stale" matched nothing"#,
            r#"sample / "One" Intro 5..9: fragment "Tier": edit splits a control name"#,
            r#"sample: dropped line "absent" matched nothing"#,
            r#"sample: fragment "missing" matched nothing"#,
        ]
    );
}

#[test]
fn malformed_edits_are_reported_even_when_absent_or_superseded() {
    let guide = sample(GuideStep::new("One", "OK").actions(["[[OK]]"]));
    let first = GuideOverlay::new("sample")
        .title("[[Bad]]")
        .summary("Bad]]")
        .step(
            StepOverlay::of("One")
                .line("[[oops", "[[]]")
                .sub("never", "bad]]")
                .drop_line("[[OK]][[")
                .retitle("[[Title]]")
                .goal(Goal::ViewMode(2), "[[Wait"),
        );
    let second = GuideOverlay::new("sample")
        .title("Good")
        .summary("Better")
        .edit(TextEdit::sub("[[broken", "x"))
        .edit(TextEdit::line("OK", "[[broken"));
    let (web, issues) = adapt_with_overlays(&guide, [&first, &second]);
    assert_eq!(
        issues,
        [
            "sample title: control names are not allowed in titles or summaries",
            "sample summary: stray closing control mark",
            r#"sample / "One": line "[[oops" find: unclosed control mark"#,
            r#"sample / "One": line "[[oops" replacement: empty control name"#,
            r#"sample / "One": fragment "never" replacement: stray closing control mark"#,
            r#"sample / "One": dropped line "[[OK]][[" find: unclosed control mark"#,
            r#"sample / "One" title: control names are not allowed in titles or summaries"#,
            r#"sample / "One" waiting: unclosed control mark"#,
            r#"sample: fragment "[[broken" find: unclosed control mark"#,
            r#"sample: line "OK" replacement: unclosed control mark"#,
        ]
    );
    assert_eq!(web.problem(), None);
    assert_eq!(web.title, "Good");
    assert_eq!(web.summary, "Better");
    assert_eq!(web.steps[0].title, "One");
    assert_eq!(web.steps[0].actions, ["OK"]);
    assert_eq!(web.steps[0].control_names(), ["OK"]);
    assert!(matches!(web.steps[0].goal, Goal::Manual));
    assert!(web.steps[0].perform.is_none());
}

#[test]
fn a_material_edit_keeps_paired_and_unmatched_brackets_literal_on_both_sides() {
    for name in ["é [[Open]]", "[[dangling", "stray]]", "the Stone tab shows"] {
        let instruction = GuideText::from("Set [[Material]] to ")
            .then(GuideText::literal(name))
            .then(". It applies at once.");
        let step = GuideStep::new("Intro", "the [[Stone]] tab shows").actions([GuideText::from(
            "é [[Before]] ",
        )
        .then(instruction.clone())
        .then(" ")
        .then(instruction)
        .then(" [[After]]")]);
        let guide = sample(step);
        let before = format!("{guide:?}");
        let first = GuideOverlay::new("sample").edit(TextEdit::Material {
            material: name.to_owned(),
        });
        let second = GuideOverlay::new("sample").edit(TextEdit::sub("click", "tap"));
        let (web, issues) = adapt_with_overlays(&guide, [&first, &second]);
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(format!("{guide:?}"), before);
        assert_eq!(web.problem(), None);
        let step = &web.steps[0];
        let field = StepField::Action(0);
        let line = format!("Set Material to {name}, then tap Apply Material.");
        assert_eq!(step.text(field), format!("é Before {line} {line} After"));
        assert_eq!(step.intro, "the Stone tab shows");
        assert_eq!(
            step.field_control_names(field),
            [
                "Before",
                "Material",
                "Apply Material",
                "Material",
                "Apply Material",
                "After"
            ]
        );
        let literals: Vec<_> = step
            .literal_ranges(field)
            .map(|r| &step.text(field)[r])
            .collect();
        assert_eq!(literals, [name, name]);
    }
}

#[test]
fn a_material_edit_requires_the_literal_in_the_right_place() {
    let step = GuideStep::new(
        "One",
        GuideText::from("Set ")
            .then(GuideText::literal("Material"))
            .then(" to Material. It applies at once."),
    );
    let guide = sample(step);
    let overlay = GuideOverlay::new("sample").edit(TextEdit::Material {
        material: "Material".to_owned(),
    });
    let (web, issues) = adapt_with_overlays(&guide, [&overlay]);
    assert_eq!(
        issues,
        [concat!(
            r#"sample / "One" Intro 0..45: fragment "Set Material to Material. It applies at once.""#,
            ": wrong material literal span"
        )]
    );
    assert_eq!(format!("{web:?}"), format!("{guide:?}"));
}

#[test]
fn ordinary_edits_skip_literal_matches_without_hiding_authored_occurrences() {
    let literal = GuideText::literal("AA");
    let step = GuideStep::new("One", GuideText::literal("A").then("AA"))
        .actions([literal.clone(), GuideText::from("AA"), literal.clone()])
        .check(literal.clone())
        .why("AA")
        .goal(Goal::ViewMode(2), literal);
    let guide = sample(step);
    let overlay = GuideOverlay::new("sample")
        .edit(TextEdit::drop_line("AA"))
        .edit(TextEdit::line("AA", "bad"))
        .edit(TextEdit::sub("AA", "[[B]]"));
    let (web, issues) = adapt_with_overlays(&guide, [&overlay]);
    assert_eq!(issues, [r#"sample: line "AA" matched nothing"#]);
    assert_eq!(web.problem(), None);
    let step = &web.steps[0];
    assert_eq!(step.intro, "AB");
    assert_eq!(step.actions, ["AA", "AA"]);
    assert_eq!(step.check, "AA");
    assert_eq!(step.why, "");
    assert_eq!(step.waiting, "AA");
    assert_eq!(step.control_names(), ["B"]);
}

/// Two steps with the same words, so a check that loses the step or the field confuses them.
fn two_steps() -> Guide {
    Guide::new("sample", "Sample", "A sample.", GuideCategory::Tiers)
        .step(
            GuideStep::new("One", "Open the menu.")
                .actions(["Skip me.", "Open the menu."])
                .check("Read the tier list."),
        )
        .step(GuideStep::new("Two", "Read the tier list.").actions(["Open the menu."]))
}

/// Fails when the check compares marked strings (the written `[[tier]] list` does not
/// hold `tier list`), looks at one pass only, or loses the written text when an earlier
/// action is dropped.
#[test]
fn an_edit_that_matches_written_text_is_a_dependence_across_passes() {
    let first = GuideOverlay::new("sample").step(
        StepOverlay::of("One")
            .sub("menu", "[[tier]] list")
            .drop_line("Skip me."),
    );
    let second = GuideOverlay::new("sample").edit(TextEdit::sub("tier list", "tier table"));
    let (web, problems, dependencies) = adapt_traced(&two_steps(), [&first, &second]);
    assert_eq!(problems, [] as [String; 0]);
    assert_eq!(web.steps[0].actions, ["Open the tier table."]);
    // The check of step One and both texts of step Two held `tier list` from the start.
    assert_eq!(
        dependencies,
        [
            r#"sample / "One" Intro: fragment "tier list": matched text an earlier edit wrote"#,
            r#"sample / "One" Action(0): fragment "tier list": matched text an earlier edit wrote"#,
        ]
    );
}

/// Fails when edits of unrelated steps, fields or ineligible scopes count as
/// dependent, or when a deletion that joins two halves of a match does not.
#[test]
fn unrelated_text_is_no_dependence_and_a_joined_seam_is_one() {
    // Step Two writes what a later edit of step One looks for, and the intro of step One
    // gets a line that only an action may drop.
    let first = GuideOverlay::new("sample")
        .step(StepOverlay::of("Two").sub("menu", "[[tier]] list"))
        .step(StepOverlay::of("One").line("Open the menu.", "Skip me."));
    let second = GuideOverlay::new("sample").step(StepOverlay::of("One").drop_line("Skip me."));
    let (_, _, dependencies) = adapt_traced(&two_steps(), [&first]);
    assert_eq!(dependencies, [] as [String; 0]);
    // The action that was written to `Skip me.` is eligible; the intro is not.
    let (web, _, dependencies) = adapt_traced(&two_steps(), [&first, &second]);
    assert_eq!(web.steps[0].intro, "Skip me.");
    assert_eq!(
        dependencies,
        [
            r#"sample / "One" Action(1): dropped line "Skip me.": matched text an earlier edit wrote"#
        ]
    );

    // Independent edits give the same text in either order, without a dependence.
    let open = TextEdit::sub("Open", "Show");
    let read = TextEdit::sub("Read", "See");
    let mut texts = Vec::new();
    for edits in [[open.clone(), read.clone()], [read, open]] {
        let overlay = GuideOverlay::new("sample").edits(edits);
        let (web, _, dependencies) = adapt_traced(&two_steps(), [&overlay]);
        assert_eq!(dependencies, [] as [String; 0]);
        texts.push(format!("{web:?}"));
    }
    assert_eq!(texts[0], texts[1]);

    // Removing the middle word makes `the menu` out of two halves.
    let seam = GuideOverlay::new("sample")
        .edit(TextEdit::sub("big ", ""))
        .edit(TextEdit::sub("the menu", "it"));
    let guide = sample(GuideStep::new("One", "Open the big menu."));
    let (web, _, dependencies) = adapt_traced(&guide, [&seam]);
    assert_eq!(web.steps[0].intro, "Open it.");
    assert_eq!(
        dependencies,
        [r#"sample / "One" Intro: fragment "the menu": matched text an earlier edit wrote"#]
    );
}

#[test]
fn control_overlays_match_even_for_lessons_without_a_first_overlay() {
    let catalogue = GuideCatalog::new();
    let mut second_only = false;
    for overlay in all_control_overlays() {
        second_only |= overlay_for(&overlay.guide).is_none();
        let guide = catalogue.get(&overlay.guide).expect("known lesson");
        let (web, issues) = web_adapt(guide);
        assert!(issues.is_empty(), "{}: {issues:?}", overlay.guide);
        assert_eq!(web.problem_on(crate::guide::Platform::Web), None);
    }
    assert!(
        second_only,
        "the pass without a first overlay was not exercised"
    );
}
