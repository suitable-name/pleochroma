//! Tests of the gear line: a changed gear, the refusals and how the gear line is found.

use super::*;
use crate::session::EditorSession;
use pleochroma_cut_core::{Edit, History};

#[test]
fn a_changed_gear_is_taken_as_written_and_said_so() {
    let design = fixture();
    let base = text_of(&design);
    let plan = plan_apply(&design, &base, &base.replace("g 96 0", "g 120 0"), &[]).expect("plans");
    assert_eq!(plan.state.meta.gear_teeth, 120);
    assert!(any_line(&plan.report.changed, "120"), "{:?}", plan.report);
    assert!(any_line(&plan.report.lost, "rescaled"), "{:?}", plan.report);
}

#[test]
fn a_smaller_gear_that_leaves_an_index_off_the_wheel_is_refused_at_its_line() {
    let design = fixture();
    let base = text_of(&design);
    let problem = plan_apply(&design, &base, &base.replace("g 96 0", "g 80 0"), &[])
        .expect_err("84 is off an 80-tooth gear");
    assert_eq!(problem.line, Some(8));
    assert!(problem.message.contains("80-tooth"), "{problem}");
}

/// A design on the 96 gear with a concave tier `Groove` at index 95. The flat tiers stop at 84,
/// so a gear of 90 leaves only the concave tier off the wheel.
fn design_with_a_groove_at_95() -> Design {
    let mut design = fixture();
    let mut tier = groove();
    tier.indices = vec![0.0, 95.0];
    design
        .apply_edit(Edit::AddConcaveTier { index: 0, tier })
        .expect("the groove adds");
    design
}

#[test]
fn a_smaller_gear_that_leaves_a_concave_index_off_the_wheel_is_refused_at_the_gear_line() {
    let design = design_with_a_groove_at_95();
    let base = text_of(&design);
    let problem = plan_apply(&design, &base, &base.replace("g 96 0", "g 90 0"), &[])
        .expect_err("95 is off a 90-tooth gear");
    assert_eq!(problem.line, Some(2), "the line of the g record");
    assert!(problem.message.contains("concave tier Groove"), "{problem}");
    assert!(problem.message.contains("90-tooth"), "{problem}");
    assert!(problem.message.contains("96 teeth"), "{problem}");
    assert!(problem.message.contains("design settings"), "{problem}");
    assert!(
        problem.to_string().starts_with("Line 2: "),
        "shown at the g line: {problem}"
    );
}

#[test]
fn any_other_gear_is_refused_too_while_the_design_has_concave_tiers() {
    let design = design_with_a_groove_at_95();
    let base = text_of(&design);
    // Smaller gears, bigger gears and a double one. None may pass: the concave tiers are not
    // in the text, and a bigger gear would turn them silently (index 24 is 90 degrees on 96
    // teeth and 45 on 192). The concave refusal comes first, so it names the groove even for 95.
    for gear in ["g 95 0", "g 90 0", "g 97 0", "g 120 0", "g 192 0"] {
        let edited = base.replace("g 96 0", gear);
        let Err(problem) = plan_apply(&design, &base, &edited, &[]) else {
            panic!("{gear} changes the gear of a design with a groove and must be refused");
        };
        assert_eq!(problem.line, Some(2), "{gear}: at the g line");
        assert!(
            problem
                .message
                .starts_with("The gear cannot change in the text"),
            "{gear}: {problem}"
        );
        assert!(
            problem.message.contains("the concave tier Groove"),
            "{gear}: {problem}"
        );
        assert!(
            problem.message.contains("design settings"),
            "{gear}: {problem}"
        );
        assert!(
            problem.message.contains("keep 96 teeth"),
            "{gear}: {problem}"
        );
    }
}

#[test]
fn the_refusal_names_the_gear_the_text_asks_for_and_every_concave_tier() {
    let mut design = design_with_a_groove_at_95();
    let mut second = groove();
    second.name = "Dimple".to_owned();
    second.indices = vec![0.0, 48.0];
    design
        .apply_edit(Edit::AddConcaveTier {
            index: 1,
            tier: second,
        })
        .expect("the second tier adds");
    design.concave_tiers[0].name = String::new();
    let base = text_of(&design);
    let problem = plan_apply(&design, &base, &base.replace("g 96 0", "g 192 0"), &[])
        .expect_err("a grown gear is refused");
    assert!(problem.message.contains("192-tooth"), "{problem}");
    assert!(
        problem
            .message
            .contains("the concave tiers number 1, Dimple"),
        "{problem}"
    );
}

#[test]
fn a_gear_that_stays_is_not_refused_whatever_the_concave_tiers_say() {
    let mut design = design_with_a_groove_at_95();
    let base = text_of(&design);
    // The same gear, with another line changed: applies.
    let edited = base.replace("H Test stone", "H Test stone, second cut");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("the gear is unchanged");
    let mut session = EditorSession::with_history(design.clone(), History::new());
    assert!(
        apply_plan(&mut session, plan)
            .expect("the session takes it")
            .is_some()
    );
    // A design already off its wheel (a catalogue file may hold one) is not refused by an
    // unrelated edit.
    design.concave_tiers[0].indices = vec![0.0, 120.0];
    let base = text_of(&design);
    let edited = base.replace("H Test stone", "H Test stone, second cut");
    plan_apply(&design, &base, &edited, &[]).expect("an unrelated edit is not refused");
}

#[test]
fn a_design_without_concave_tiers_still_takes_a_bigger_or_smaller_gear() {
    let design = fixture();
    let base = text_of(&design);
    // The indexed tiers stop at 84; the culet's 96 is the writer's placeholder, so 84 is
    // the least gear they fit on.
    for gear in ["g 96 0", "g 95 0", "g 120 0", "g 192 0"] {
        let plan = plan_apply(&design, &base, &base.replace("g 96 0", gear), &[])
            .unwrap_or_else(|problem| panic!("{gear} on a flat design: {problem}"));
        let mut session = EditorSession::with_history(design.clone(), History::new());
        apply_plan(&mut session, plan).expect("the session takes it");
    }
    let problem = plan_apply(&design, &base, &base.replace("g 96 0", "g 80 0"), &[])
        .expect_err("C2's 84 is off an 80-tooth gear");
    assert_eq!(problem.line, Some(8));
    assert!(problem.message.contains("80-tooth"), "{problem}");
}

#[test]
fn a_smaller_gear_does_not_trip_over_the_culets_placeholder_index() {
    let design = fixture();
    let base = text_of(&design);
    let edited = base
        .replace("g 96 0", "g 80 0")
        .replace("a 41 0.67 12 n C2 36 60 84", "a 41 0.67 12 n C2 36 60 72");
    let plan = plan_apply(&design, &base, &edited, &[])
        .expect("the culet's 96 is the writer's placeholder, not an index of the design");
    assert_eq!(plan.state.meta.gear_teeth, 80);
    assert!(
        plan.state.tiers[4].indices.is_empty(),
        "the culet stores no placeholder index"
    );
    let mut session = EditorSession::with_history(design, History::new());
    apply_plan(&mut session, plan).expect("the session takes the plan");
    let written = text_of(&session.design);
    assert!(
        written.contains("a -0 -0.88 80 n Culet"),
        "the culet is written with the new gear: {written}"
    );
}

#[test]
fn an_untouched_name_that_writes_like_a_concave_name_is_not_refused() {
    let mut design = fixture();
    let mut tier = groove();
    tier.name = "My_Groove".to_owned();
    design
        .apply_edit(Edit::AddConcaveTier { index: 0, tier })
        .expect("the groove adds");
    design.tiers[1].name = "My Groove".to_owned();
    let base = text_of(&design);
    assert!(base.contains("n My_Groove"), "{base}");
    let edited = base.replace("H Test stone", "H Test stone, second cut");
    let plan = plan_apply(&design, &base, &edited, &[])
        .expect("a name the text left alone is not checked against the concave tiers");
    assert_eq!(plan.state.tiers[1].name, "My Groove");
    assert_eq!(
        plan.state.meta.headers,
        vec!["Test stone, second cut".to_owned()]
    );
}

#[test]
fn a_concave_tier_without_a_name_is_named_by_its_number() {
    let mut design = design_with_a_groove_at_95();
    design.concave_tiers[0].name = String::new();
    let base = text_of(&design);
    let problem = plan_apply(&design, &base, &base.replace("g 96 0", "g 90 0"), &[])
        .expect_err("95 is off a 90-tooth gear");
    assert!(
        problem.message.contains("concave tier number 1"),
        "{problem}"
    );
}

#[test]
fn the_gear_line_is_found_like_the_reader_finds_it() {
    let parsed = parse_text(FIXTURE).expect("parses");
    assert_eq!(parsed.gear_line, Some(2));
    // A comment is not a gear line, a repeated gear line overrides the earlier one, and a
    // keyword glued to its number still counts.
    let text = "; g 12 0\nGemCad 5.0\ng96 0.0\ny 4 y\nI 1.54\ng 80 0\na 0 0.32 n Table\n";
    let parsed = parse_text(text).expect("parses");
    assert_eq!(parsed.schedule.gear_teeth, 80);
    assert_eq!(parsed.gear_line, Some(6));
    let glued =
        parse_text("GemCad 5.0\ng96 0.0\ny 4 y\nI 1.54\na 0 0.32 n Table\n").expect("parses");
    assert_eq!(glued.gear_line, Some(2));
}

#[test]
fn a_line_that_only_starts_like_a_gear_line_is_not_the_gear_line() {
    // The reader ignores `g2a 24 48` (`g2a` is not a number). A scan that accepted any `g`
    // followed by a digit would cite line 8 instead of line 2.
    let text = "GemCad 5.0\ng 96 0.0\ny 4 y\nI 1.54\nH Test\na 0 0.32 n Table\n\
                a 34.5 0.59 0 24 48 72 n C1\n\
                g2a 24 48\n";
    let parsed = parse_text(text).expect("parses");
    assert_eq!(parsed.schedule.gear_teeth, 96);
    assert_eq!(parsed.gear_line, Some(2));
    // The bare `96 0.0` the reader tolerates in place of a `g` line is the gear line too.
    let bare = parse_text("GemCad 5.0\n96 0.0\ny 4 y\nI 1.54\na 0 0.32 n Table\n").expect("parses");
    assert_eq!(bare.schedule.gear_teeth, 96);
    assert_eq!(bare.gear_line, Some(2));
}

#[test]
fn a_refused_gear_change_cites_the_gear_line_even_with_a_look_alike_line_below() {
    let design = design_with_a_groove_at_95();
    let base = text_of(&design);
    let with_look_alike = format!("{}g2a 24 48\n", base.replace("g 96 0", "g 90 0"));
    let problem = plan_apply(&design, &base, &with_look_alike, &[]).expect_err("refused");
    assert_eq!(problem.line, Some(2), "{problem}");
}
