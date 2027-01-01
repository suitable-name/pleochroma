//! The display model, the retained controls and literals, and their shared edits.

use crate::guide::{
    Goal, Group, Guide, GuideCategory, GuideStep, GuideText, MANUAL, Perform, Platform, STEPS,
    StartingState, StepField, WORKED_EXAMPLE_ID, goal_from_completion, screen_text,
    steps::AUTHORED_STEPS, worked_example_guide,
};
use StepField::{Action, Check, Intro, Title, Waiting, Why};

fn lesson(step: GuideStep) -> Guide {
    Guide::new(
        "one-step",
        "A guide",
        "Description.",
        GuideCategory::Materials,
    )
    .starting(StartingState::Template(3))
    .step(step)
}

fn labeled_step() -> GuideStep {
    GuideStep::new("Pick a material", "Open [[Stone]].")
        .actions(["Click [[Material]].", "Pick [[一]][[二]][[一]]."])
        .check("the [[RI]] chip")
        .why("Use [[Compare...]] to open the comparison.")
        .goal(Goal::Material("Diamond".into()), "Choose [[Material]]")
        .highlight("design_settings")
        .allow(&[Group::DesignSettings, Group::Advanced])
        .perform(Perform::Material("Diamond".into()))
}

#[test]
fn copies_keep_each_field_its_control_order_and_the_original_step_behavior() {
    let source = lesson(labeled_step());
    assert_eq!(source.problem(), None);
    let guide = source.for_platform(Platform::Desktop);
    assert_eq!(guide.id, "one-step");
    assert_eq!(guide.title, "A guide");
    assert_eq!(guide.summary, "Description.");
    assert_eq!(guide.category, GuideCategory::Materials);
    assert_eq!(guide.starting_state, StartingState::Template(3));
    let step = guide.steps[0].for_screen().for_screen();
    assert_eq!(step.title, "Pick a material");
    assert_eq!(step.intro, "Open Stone.");
    assert_eq!(step.actions, ["Click Material.", "Pick 一二一."]);
    assert_eq!(step.check, "the RI chip");
    assert_eq!(step.why, "Use Compare... to open the comparison.");
    assert_eq!(step.waiting, "Choose Material");
    assert_eq!(
        step.fields().collect::<Vec<_>>(),
        [Intro, Action(0), Action(1), Check, Why, Waiting]
    );
    assert_eq!(
        step.control_names(),
        [
            "Stone",
            "Material",
            "一",
            "二",
            "一",
            "RI",
            "Compare...",
            "Material"
        ]
    );
    assert_eq!(step.field_control_names(Action(1)), ["一", "二", "一"]);
    assert_eq!(step.outside_marks(Action(1)), "Pick .");
    assert_eq!(step.completion_key(7), "goal:7");
    assert_eq!(step.highlight_target, "design_settings");
    assert_eq!(step.allow, [Group::DesignSettings, Group::Advanced]);
    assert!(matches!(&step.goal, Goal::Material(name) if name == "Diamond"));
    assert_eq!(step.perform, Some(Perform::Material("Diamond".into())));
}

#[test]
fn all_body_fields_distinguish_marked_unicode_from_prose_and_reject_malformed_marks() {
    for field in labeled_step().fields() {
        let mut step = labeled_step();
        assert!(step.set_text(field, "é [[Compare...]][[一]][[Compare...]]!"));
        assert_eq!(step.text(field), "é Compare...一Compare...!");
        assert_eq!(
            step.field_control_names(field),
            ["Compare...", "一", "Compare..."]
        );
        assert_eq!(step.outside_marks(field), "é !");
        assert_eq!(lesson(step.clone()).problem(), None);
        assert!(step.set_text(field, "Compare..."));
        assert_eq!(step.outside_marks(field), "Compare...");
        assert_eq!(step.field_control_names(field), [] as [&str; 0]);
        for malformed in [
            "[[open",
            "stray]]",
            "[[]]",
            "[[ \t\u{2003}]]",
            "[[a [[b]] c]]",
            "[[a\nb]]",
            "[[a\rb]]",
            "[[a\u{2028}b]]",
            "[[ok]]]]",
        ] {
            assert!(step.set_text(field, malformed));
            let bad = lesson(step.for_screen());
            let problem = bad.problem().expect("invalid marks");
            assert!(
                problem.contains(&format!("{field:?}")),
                "{malformed}: {problem}"
            );
            assert_eq!(bad.problem_on(Platform::Web), Some(problem));
        }
    }
}

#[test]
fn headings_and_summaries_only_allow_bracket_pairs_in_literal_data() {
    for bad in [
        "[[Control]]",
        "[[open",
        "close]]",
        "[[]]",
        "[[x\ny]]",
        "[[a [[b]] c]]",
    ] {
        let step = GuideStep::new(bad, "Read this.");
        assert!(lesson(step).problem().is_some(), "{bad}");
        for (title, summary) in [(bad, "Summary."), ("Title", bad)] {
            let guide =
                Guide::new("sample", title, summary, GuideCategory::Materials).step(labeled_step());
            assert!(guide.problem().is_some(), "{bad}");
        }
    }
    let raw = "[[Unclosed [[Name]] ]] [[";
    let name = GuideText::literal(raw);
    let mut guide = Guide::new(
        "sample",
        name.clone(),
        name.clone(),
        GuideCategory::Materials,
    )
    .step(GuideStep::new(name.clone(), "Read."));
    assert_eq!(guide.title, raw);
    assert_eq!(guide.summary, raw);
    assert_eq!(guide.steps[0].title, raw);
    assert_eq!(guide.title_literal_ranges().next(), Some(0..raw.len()));
    assert_eq!(guide.summary_literal_ranges().next(), Some(0..raw.len()));
    assert_eq!(
        guide.steps[0].literal_ranges(Title).next(),
        Some(0..raw.len())
    );
    assert_eq!(guide.problem(), None);
    let mut stale = guide.clone();
    stale.title.push('!');
    assert_eq!(stale.title_literal_ranges().count(), 0);
    assert!(stale.problem().is_some());
    guide.set_summary("[[bad]]");
    assert!(guide.problem().is_some());
    guide.set_summary(name);
    guide.set_title("[[bad]]");
    assert!(guide.problem().is_some());
    guide.set_title("Replacement");
    assert!(guide.steps[0].set_text(Title, "[[bad]]"));
    assert!(guide.problem().is_some());
}

#[test]
fn adjacent_data_and_controls_survive_all_body_fields_and_copies_without_reparsing() {
    for data in [
        "[",
        "]",
        "[[",
        "]]",
        "[[Fake]]",
        "[[a [[b]] c]]",
        "é [[x\ny]]",
    ] {
        let line = GuideText::from("a[[X]]")
            .then(GuideText::literal(data))
            .then("[[Y]]b");
        let mut step = labeled_step();
        for field in step.fields() {
            assert!(step.set_text(field, line.clone()));
        }
        let copy = step.for_screen();
        assert_eq!(lesson(copy.clone()).problem(), None);
        for field in copy.fields() {
            assert_eq!(copy.text(field), format!("aX{data}Yb"));
            assert_eq!(copy.field_control_names(field), ["X", "Y"]);
            assert_eq!(copy.outside_marks(field), "ab");
            let literal = copy.literal_ranges(field).next().expect("literal");
            assert_eq!(&copy.text(field)[literal], data);
        }
    }
    let brackets = GuideText::from("[")
        .then(GuideText::literal("[fake]"))
        .then("]")
        .then("[[X]]");
    let step = GuideStep::new("Read", brackets);
    assert_eq!(step.intro, "[[fake]]X");
    assert_eq!(step.control_names(), ["X"]);
    assert_eq!(lesson(step).problem(), None);
}

#[test]
fn direct_edits_cannot_reuse_old_control_ranges_or_syntax_diagnostics() {
    let mut step = labeled_step();
    step.intro = "Open Stone!".into();
    assert_eq!(step.field_control_names(Intro), [] as [&str; 0]);
    assert_eq!(step.outside_marks(Intro), "Open Stone!");
    assert!(step.replace_range(Intro, 0..4, "See").is_err());
    assert!(lesson(step.for_screen()).problem().is_some());
    assert!(step.set_text(Intro, "See [[Stone]]."));
    step.actions[0] = "Click Tiers.".into();
    assert_eq!(step.field_control_names(Action(0)), [] as [&str; 0]);
    assert!(!step.remove_action(0));
    assert!(lesson(step.clone()).problem().is_some());
    step.actions.remove(0);
    assert_eq!(step.field_control_names(Action(0)), [] as [&str; 0]);
    assert!(step.replace_range(Action(0), 0..4, "Read").is_err());
    assert!(!step.remove_action(0));
    assert!(lesson(step.clone()).problem().is_some());
    let mut guide = lesson(step.actions(["New line."]));
    guide.title = "Renamed guide".into();
    guide.steps[0].actions.push("Read this.".into());
    assert_eq!(guide.problem(), None);
    guide.steps[0].actions[0] = "[[Tiers]]".into();
    assert!(guide.problem().is_some());
    assert_eq!(
        guide.steps[0].field_control_names(Action(0)),
        [] as [&str; 0]
    );
    guide.steps[0].actions[0] = "Tiers".into();
    guide.title = "[[bad]]".into();
    assert!(guide.problem().is_some());
}

#[test]
fn edits_keep_utf8_boundaries_control_positions_and_literal_values() {
    let line = GuideText::from("é [[Tiers]] and Tiers ")
        .then(GuideText::literal("[[石]]"))
        .then(" [[Solve]]");
    let mut step = GuideStep::new("Edit", line).actions(["[[One]]", "[[Two]]"]);
    assert_eq!(step.control_ranges(Intro).next(), Some(3..8));
    let original = step.intro.clone();
    for invalid in [0..1, 4..6, 4..4, 3..7, 0..usize::MAX] {
        assert!(step.replace_range(Intro, invalid, "bad").is_err());
        assert_eq!(step.intro, original);
    }
    let data = step.literal_ranges(Intro).next().expect("literal");
    assert!(step.has_literal(Intro, data.clone()));
    assert!(
        step.replace_range(Intro, data.start..data.start + 1, "")
            .is_err()
    );
    assert!(step.replace_range(Intro, data.clone(), "fake").is_err());
    assert!(
        step.replace_range(Intro, data, GuideText::literal("other"))
            .is_err()
    );
    step.replace_range(Intro, 3..8, "[[一]][[二]]")
        .expect("whole control");
    assert_eq!(step.intro, "é 一二 and Tiers [[石]] Solve");
    assert_eq!(step.field_control_names(Intro), ["一", "二", "Solve"]);
    let end = step.literal_ranges(Intro).next().expect("literal").end;
    let new = GuideText::from("[[Name]] ").then(GuideText::literal("[[石]]"));
    step.replace_range(Intro, 0..end, new)
        .expect("same literal data");
    assert_eq!(step.intro, "Name [[石]] Solve");
    assert_eq!(step.outside_marks(Intro), "  ");
    assert!(step.remove_action(0));
    assert_eq!(step.control_names(), ["Name", "Solve", "Two"]);
    assert_eq!(lesson(step).problem(), None);
}

#[test]
fn joined_prose_cannot_hide_malformed_marks_next_to_valid_controls() {
    for line in [
        GuideText::from("[[OK]] [").then("[bad]").then("]"),
        GuideText::from("[[OK]] ]").then("]"),
    ] {
        assert!(lesson(GuideStep::new("Read", line)).problem().is_some());
    }
    let mut step = GuideStep::new("Read", "[[OK]] [ [bad]");
    step.replace_range(Intro, 4..5, "").expect("whole space");
    assert_eq!(step.intro, "OK [[bad]");
    assert!(lesson(step).problem().is_some());
}

#[test]
fn public_worked_example_keeps_plain_lines_keys_order_and_nontext_fields() {
    let guide = worked_example_guide();
    assert_eq!(guide.id, WORKED_EXAMPLE_ID);
    assert_eq!(guide.problem(), None);
    assert_eq!(guide.steps.len(), 10);
    assert_eq!(STEPS.len(), guide.steps.len());
    assert_eq!(AUTHORED_STEPS.len(), STEPS.len());
    assert_eq!(
        STEPS.iter().map(|step| step.completion).collect::<Vec<_>>(),
        [
            "new_design_created",
            "tier_named:G1",
            "tier_named:P1",
            "tier_named:C1",
            "tier_named:T",
            "material:Diamond",
            "solved_closed",
            MANUAL,
            "yield_applied",
            MANUAL,
        ]
    );
    for ((source, public), step) in AUTHORED_STEPS.iter().zip(STEPS).zip(&guide.steps) {
        assert_eq!(public.title, source.title);
        assert_eq!(step.title, public.title);
        assert_eq!(public.actions.len(), source.actions.len());
        assert_eq!(step.actions.len(), public.actions.len());
        for (written, shown, actual) in [
            (source.intro, public.intro, step.intro.as_str()),
            (source.check, public.check, step.check.as_str()),
            (source.why, public.why, step.why.as_str()),
            (source.waiting, public.waiting, step.waiting.as_str()),
        ]
        .into_iter()
        .chain(
            source
                .actions
                .iter()
                .zip(public.actions)
                .zip(&step.actions)
                .map(|((&written, &shown), actual)| (written, shown, actual.as_str())),
        ) {
            assert_eq!(screen_text(written), shown);
            assert_eq!(actual, shown);
            assert!(!shown.contains("[[") && !shown.contains("]]"));
        }
        assert_eq!(source.highlight_target, public.highlight_target);
        assert_eq!(step.highlight_target, public.highlight_target);
        assert_eq!(source.allow, public.allow);
        assert_eq!(step.allow, public.allow);
        assert_eq!(source.completion, public.completion);
        let goal = goal_from_completion(public.completion).expect("known goal");
        assert_eq!(format!("{:?}", step.goal), format!("{goal:?}"));
        assert_eq!(step.perform, None);
    }
}
