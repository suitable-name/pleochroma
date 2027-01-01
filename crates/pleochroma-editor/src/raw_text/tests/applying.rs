//! Tests of planning and applying an edited text: what each kind of edit does to the design.

use super::*;
use crate::session::EditorSession;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{Edit, History, TierId};

/// A design whose first three tiers are unnamed (34.5/0.59, 41/0.67 and -41/0.67 on the
/// 96-tooth gear), then a table and a culet.
const UNNAMED: &str = "GemCad 5.0\n\
        g 96 0.0\n\
        y 4 y\n\
        I 1.54\n\
        a 34.5 0.59 0 24 48 72\n\
        a 41 0.67 12 36 60 84\n\
        a -41 0.67 0 24 48 72\n\
        a 0 0.32 n Table\n\
        a -0 -0.88 n Culet\n";

#[test]
fn unchanged_text_plans_nothing() {
    let design = fixture();
    let base = text_of(&design);
    let plan = plan_apply(&design, &base, &base, &[]).expect("plans");
    assert!(plan.is_noop());
    assert_eq!(plan.state, ScheduleState::of(&design));
    assert!(plan.report.changed.is_empty() && plan.report.lost.is_empty());
}

#[test]
fn an_angle_edit_changes_only_that_tier() {
    let design = fixture();
    let base = text_of(&design);
    let edited = base.replace("a 34.5 0.59", "a 35 0.59");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert!(!plan.is_noop());
    assert_eq!(plan.state.tiers[1].angle_deg, 35.0);
    let mut expected = design.tiers.clone();
    expected[1].angle_deg = 35.0;
    assert_eq!(plan.state.tiers, expected);
    assert_eq!(plan.state.tier_ids, design.tier_ids);
    assert!(any_line(&plan.report.changed, "C1"), "{:?}", plan.report);
    assert!(plan.report.lost.is_empty(), "{:?}", plan.report);
}

/// A meet or target can move the mast away from the original file value.
fn edit_mast(base: &str, tier: usize, mast: f64) -> String {
    let mut schedule = parse_text(base)
        .expect("the generated text parses")
        .schedule;
    assert_ne!(schedule.tiers[tier].mast, mast);
    schedule.tiers[tier].mast = mast;
    let edited = schedule_text(schedule).expect("the new depth writes");
    assert_ne!(edited, base);
    edited
}

#[test]
fn a_depth_edit_pins_the_tier_and_keeps_its_instruction_text() {
    let mut design = fixture();
    design.tiers[2].constraint = MeetConstraint::MeetNamed(vec!["C1".to_owned()]);
    let base = text_of(&design);
    let written = parse_text(&base).expect("the generated text parses");
    assert_eq!(written.schedule.tiers[2].notes, "Meet C1");
    let edited = edit_mast(&base, 2, 0.7);
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    let tier = &plan.state.tiers[2];
    assert_eq!(tier.constraint, MeetConstraint::ScaleReference(0.7));
    assert_eq!(tier.original_notes.as_deref(), Some("Meet C1"));
    assert_eq!(
        tier.imported_meet.as_ref(),
        Some(&design.tiers[2].constraint)
    );
    assert!(
        any_line(&plan.report.changed, "Cut depth"),
        "{:?}",
        plan.report
    );
    assert!(
        plan.report
            .lost
            .iter()
            .any(|line| line.contains("followed a meet rule") && line.contains("C2")),
        "{:?}",
        plan.report
    );
    assert_eq!(plan.state.tiers[1], design.tiers[1]);
}

#[test]
fn changing_a_pinned_depth_keeps_the_file_instruction() {
    let design = fixture();
    let base = text_of(&design);
    let written = parse_text(&base).expect("the generated text parses");
    assert_eq!(written.schedule.tiers[2].notes, "Cut to TCP");
    let edited = edit_mast(&base, 2, 0.7);
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    let tier = &plan.state.tiers[2];
    assert_eq!(tier.constraint, MeetConstraint::ScaleReference(0.7));
    assert_eq!(tier.original_notes.as_deref(), Some("Cut to TCP"));
    assert!(plan.report.lost.is_empty(), "{:?}", plan.report);
}

#[test]
fn typing_a_meet_instruction_records_it_for_adoption() {
    let design = fixture();
    let base = text_of(&design);
    let edited = base.replace("n C2 36 60 84 G Cut to TCP", "n C2 36 60 84 G Meet C1, P1");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    let tier = &plan.state.tiers[2];
    assert_eq!(tier.constraint, MeetConstraint::ScaleReference(0.67));
    assert_eq!(
        tier.imported_meet,
        Some(MeetConstraint::MeetNamed(vec![
            "C1".to_owned(),
            "P1".to_owned()
        ]))
    );
    assert_eq!(tier.original_notes.as_deref(), Some("Meet C1, P1"));
    assert!(
        any_line(&plan.report.changed, "Instruction text"),
        "{:?}",
        plan.report
    );
}

#[test]
fn a_rename_keeps_the_tier_and_its_id() {
    let mut design = fixture();
    design.tier_notes.insert(3, "grind slowly".to_owned());
    let base = text_of(&design);
    let edited = base.replace("n P1", "n Q1");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert_eq!(names(&plan.state), ["Table", "C1", "C2", "Q1", "Culet"]);
    assert_eq!(plan.state.tier_ids, design.tier_ids);
    assert_eq!(
        plan.state.tier_notes.get(&3).map(String::as_str),
        Some("grind slowly")
    );
    assert!(
        any_line(&plan.report.changed, "P1 to Q1"),
        "{:?}",
        plan.report
    );
}

#[test]
fn a_rename_and_an_angle_change_on_one_line_still_continue_the_tier() {
    let design = fixture();
    let base = text_of(&design);
    let edited = base.replace("a -41 0.67 0 n P1", "a -42 0.67 0 n Q1");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert_eq!(
        plan.state.tier_ids, design.tier_ids,
        "same position, same tier"
    );
    assert_eq!(plan.state.tiers[3].angle_deg, -42.0);
    assert_eq!(plan.state.tiers[3].name, "Q1");
}

#[test]
fn removing_a_line_removes_the_tier_and_moves_the_notes_of_the_rest() {
    let mut design = fixture();
    design.tier_notes.insert(2, "check the meet".to_owned());
    design.tier_notes.insert(3, "grind slowly".to_owned());
    design.cheater_offsets_deg.insert(3, 1.0);
    let base = text_of(&design);
    let edited = base.replace("a 41 0.67 12 n C2 36 60 84 G Cut to TCP\n", "");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert_eq!(names(&plan.state), ["Table", "C1", "P1", "Culet"]);
    assert_eq!(
        plan.state.tier_ids,
        vec![
            design.tier_ids[0],
            design.tier_ids[1],
            design.tier_ids[3],
            design.tier_ids[4]
        ]
    );
    assert_eq!(plan.state.tier_notes.len(), 1);
    assert_eq!(
        plan.state.tier_notes.get(&2).map(String::as_str),
        Some("grind slowly")
    );
    assert_eq!(plan.state.cheater_offsets_deg.get(&2), Some(&1.0));
    assert!(any_line(&plan.report.lost, "C2"), "{:?}", plan.report);
    assert!(any_line(&plan.report.lost, "1 note"), "{:?}", plan.report);
}

#[test]
fn a_new_line_adds_a_tier_with_a_fresh_id_pinned_to_its_depth() {
    let design = fixture();
    let base = text_of(&design);
    let edited = base.replace("F Hand cut only", "a 45 0.5 6 n X1\nF Hand cut only");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert_eq!(plan.state.tiers.len(), 6);
    assert_eq!(plan.state.tier_ids[5], TierId(design.next_tier_id));
    assert_eq!(plan.state.next_tier_id, design.next_tier_id + 1);
    let added = &plan.state.tiers[5];
    assert_eq!(added.name, "X1");
    assert_eq!(added.angle_deg, 45.0);
    assert_eq!(added.indices, vec![6.0]);
    assert_eq!(added.constraint, MeetConstraint::ScaleReference(0.5));
    assert_eq!(added.original_notes.as_deref(), Some(""));
    assert!(any_line(&plan.report.changed, "X1"), "{:?}", plan.report);
}

#[test]
fn one_added_tier_reads_in_the_singular() {
    let design = fixture();
    let base = text_of(&design);
    let edited = base.replace("F Hand cut only", "a 45 0.5 6 n X1\nF Hand cut only");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert!(
        plan.report.changed.contains(&"Added tier: X1.".to_owned()),
        "{:?}",
        plan.report
    );
}

#[test]
fn parser_notes_beyond_five_are_counted_as_notes() {
    let design = fixture();
    let base = text_of(&design);
    let ignored = "b 1 2 3\n".repeat(6);
    let edited = base.replace("F Hand cut only", &format!("{ignored}F Hand cut only"));
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert!(plan.is_noop(), "the ignored lines change nothing");
    assert_eq!(
        plan.report.lost.last().map(String::as_str),
        Some("1 more note about the text is not listed."),
        "{:?}",
        plan.report
    );
}

#[test]
fn a_renamed_unnamed_tier_is_named_by_its_old_place() {
    let design = design_from_asc_text("unnamed.asc", UNNAMED, None)
        .expect("the fixture parses")
        .design;
    let base = text_of(&design);
    let mut lines: Vec<&str> = base.lines().collect();
    let table = lines
        .iter()
        .position(|line| line.ends_with("n Table"))
        .expect("the table line");
    assert!(
        lines[table - 1].starts_with("a -41 "),
        "the third unnamed tier is the last before the table: {lines:?}"
    );
    let named = format!("{} n X", lines[table - 1]);
    lines.remove(table - 1);
    lines.insert(table - 3, named.as_str());
    let edited = lines.join("\n") + "\n";
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert!(
        plan.report
            .changed
            .contains(&"Renamed: tier 3 to X.".to_owned()),
        "{:?}",
        plan.report
    );
}

#[test]
fn moving_a_line_moves_the_tier_with_its_data() {
    let mut design = fixture();
    design.tier_notes.insert(1, "first crown".to_owned());
    let base = text_of(&design);
    let mut lines: Vec<&str> = base.lines().collect();
    lines.swap(6, 7);
    let edited = lines.join("\n") + "\n";
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert_eq!(names(&plan.state), ["Table", "C2", "C1", "P1", "Culet"]);
    assert_eq!(plan.state.tier_ids[1], design.tier_ids[2]);
    assert_eq!(plan.state.tier_ids[2], design.tier_ids[1]);
    assert_eq!(
        plan.state.tier_notes.get(&2).map(String::as_str),
        Some("first crown")
    );
    assert!(any_line(&plan.report.changed, "order"), "{:?}", plan.report);
}

#[test]
fn deleting_one_of_several_unnamed_tiers_removes_that_tier() {
    let mut design = design_from_asc_text("unnamed.asc", UNNAMED, None)
        .expect("the fixture parses")
        .design;
    design.tier_notes.insert(0, "first".to_owned());
    design.tier_notes.insert(1, "second".to_owned());
    design.tier_notes.insert(2, "third".to_owned());
    let base = text_of(&design);
    let ids = design.tier_ids.clone();
    let edited = base.replacen("a 34.5 0.59 0 24 48 72\n", "", 1);
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert_eq!(names(&plan.state), ["", "", "Table", "Culet"]);
    assert_eq!(plan.state.tier_ids, vec![ids[1], ids[2], ids[3], ids[4]]);
    assert_eq!(
        plan.state.tier_notes.get(&0).map(String::as_str),
        Some("second")
    );
    assert_eq!(
        plan.state.tier_notes.get(&1).map(String::as_str),
        Some("third")
    );
    assert_eq!(plan.state.tier_notes.len(), 2);
    assert!(
        any_line(&plan.report.lost, "Removed tier: tier 1."),
        "{:?}",
        plan.report
    );
    assert!(
        !any_line(&plan.report.lost, "tier 2") && !any_line(&plan.report.lost, "tier 3"),
        "{:?}",
        plan.report
    );
    assert!(plan.report.changed.is_empty(), "{:?}", plan.report);
}

#[test]
fn swapping_two_tiers_of_one_name_swaps_their_ids_not_their_angles() {
    const SAME_NAME: &str = "GemCad 5.0\n\
        g 96 0.0\n\
        y 4 y\n\
        I 1.54\n\
        a 0 0.32 n Table\n\
        a 34 0.59 0 24 48 72 n M\n\
        a 41 0.67 12 36 60 84 n M\n\
        a -41 0.67 0 24 48 72 n P1\n";
    let design = design_from_asc_text("same_name.asc", SAME_NAME, None)
        .expect("the fixture parses")
        .design;
    let base = text_of(&design);
    let ids = design.tier_ids.clone();
    let mut lines: Vec<&str> = base.lines().collect();
    let first = lines
        .iter()
        .position(|line| line.contains(" n M "))
        .expect("an M line");
    let second = lines
        .iter()
        .rposition(|line| line.contains(" n M "))
        .expect("a second M line");
    lines.swap(first, second);
    let edited = lines.join("\n") + "\n";
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert_eq!(plan.state.tier_ids, vec![ids[0], ids[2], ids[1], ids[3]]);
    assert_eq!(plan.state.tiers[1].angle_deg, 41.0);
    assert_eq!(plan.state.tiers[2].angle_deg, 34.0);
    assert!(
        !any_line(&plan.report.changed, "Angle changes"),
        "{:?}",
        plan.report
    );
    assert_eq!(
        plan.report.changed,
        ["The order of the tiers changes.".to_owned()]
    );
    assert!(plan.report.lost.is_empty(), "{:?}", plan.report);
}

#[test]
fn an_edited_depth_drops_the_depth_target_of_that_tier() {
    use crate::test_support::{PAVILION_MAIN, brilliant_session};
    use pleochroma_cut_core::TierTarget;

    // Resolving a millimeter target needs both a closed stone and its girdle width.
    let mut design = brilliant_session().design;
    design.girdle_diameter_mm = Some(6.5);
    let id = design.tier_ids[PAVILION_MAIN];
    design.tiers[PAVILION_MAIN].constraint = MeetConstraint::ScaleReference(0.0);
    design.tier_targets.insert(id, TierTarget::DepthMm(3.0));
    let base = text_of(&design);
    let other = base.replace("a 41 0.67", "a 42 0.67");
    assert_ne!(other, base);
    let kept = plan_apply(&design, &base, &other, &[]).expect("plans");
    assert_eq!(kept.state.tier_targets.len(), 1, "another tier changed");
    assert_eq!(
        kept.state.tiers[PAVILION_MAIN].constraint,
        MeetConstraint::ScaleReference(0.0)
    );
    let edited = edit_mast(&base, PAVILION_MAIN, 0.6);
    let dropped = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert_eq!(
        dropped.state.tiers[PAVILION_MAIN].constraint,
        MeetConstraint::ScaleReference(0.6)
    );
    assert!(dropped.state.tier_targets.is_empty());
    assert!(
        any_line(&dropped.report.lost, "depth target"),
        "{:?}",
        dropped.report
    );
}

#[test]
fn a_driven_tiers_angle_in_the_text_is_ignored_and_said_so() {
    let mut design = fixture();
    let relation = design
        .parse_relation("C1 + 6.5")
        .expect("the relation reads");
    let id = design.tier_ids[2];
    design.tier_relations.insert(id, relation);
    let base = text_of(&design);
    let edited = base.replace("a 41 0.67", "a 42 0.67");
    assert_ne!(edited, base);
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert_eq!(plan.state.tiers[2].angle_deg, 41.0);
    assert!(plan.state.tier_relations.contains_key(&id));
    assert!(any_line(&plan.report.lost, "relation"), "{:?}", plan.report);
}

#[test]
fn applying_a_text_keeps_a_relation_and_ignores_the_angle_typed_for_its_tier() {
    let mut design = fixture();
    let relation = design
        .parse_relation("C1 + 6.5")
        .expect("the relation reads");
    let id = design.tier_ids[2];
    design.tier_relations.insert(id, relation);
    let base = text_of(&design);
    let before = design.clone();
    // The text moves the driver C1 to 35 and also types 50 for C2, which follows C1.
    let edited = base
        .replace("a 34.5 0.59", "a 35 0.59")
        .replace("a 41 0.67", "a 50 0.67");
    assert!(edited.contains("a 50 0.67"));
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    let mut session = EditorSession::with_history(design, History::new());

    let applied = apply_plan(&mut session, plan).expect("the session takes the plan");
    assert!(applied.is_some());
    assert_eq!(session.design.tiers[1].angle_deg, 35.0);
    // C2 followed its driver; the angle in the text did not count.
    assert_eq!(session.design.tiers[2].angle_deg, 41.5);
    assert!(session.is_driven(2));
    assert_eq!(session.history_entries().len(), 1, "one undo step");
    assert!(session.undo().expect("undo works").is_some());
    assert_eq!(session.design, before);
}

#[test]
fn removing_a_tier_a_relation_reads_drops_the_relation() {
    let mut design = fixture();
    let relation = design
        .parse_relation("C1 + 6.5")
        .expect("the relation reads");
    let id = design.tier_ids[2];
    design.tier_relations.insert(id, relation);
    let base = text_of(&design);
    let edited = base.replace("a 34.5 0.59 0 n C1 24 48 72\n", "");
    assert_ne!(edited, base);
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert!(plan.state.tier_relations.is_empty());
    assert!(any_line(&plan.report.lost, "relation"), "{:?}", plan.report);
}

#[test]
fn a_driven_tier_whose_driver_is_removed_takes_the_angle_typed_for_it() {
    let mut design = fixture();
    let relation = design
        .parse_relation("C1 + 6.5")
        .expect("the relation reads");
    let id = design.tier_ids[2];
    design.tier_relations.insert(id, relation);
    let base = text_of(&design);
    let edited = base
        .replace("a 34.5 0.59 0 n C1 24 48 72\n", "")
        .replace("a 41 0.67", "a 42 0.67");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert_eq!(names(&plan.state), ["Table", "C2", "P1", "Culet"]);
    assert_eq!(plan.state.tiers[1].angle_deg, 42.0);
    assert!(plan.state.tier_relations.is_empty());
    assert!(
        any_line(&plan.report.lost, "loses its relation"),
        "{:?}",
        plan.report
    );
    assert!(
        !any_line(&plan.report.lost, "angle in the text is ignored"),
        "{:?}",
        plan.report
    );
}

#[test]
fn a_dormant_relation_survives_an_unrelated_text_edit() {
    let mut design = fixture();
    let relation = design
        .parse_relation("C1 + 6.5")
        .expect("the relation reads");
    let id = design.tier_ids[2];
    design.tier_relations.insert(id, relation);
    design
        .apply_edit(Edit::RemoveTier { index: 1 })
        .expect("C1 is removed");
    let base = text_of(&design);
    let unchanged = plan_apply(&design, &base, &base, &[]).expect("plans");
    assert!(unchanged.is_noop(), "{:?}", unchanged.report);
    assert_eq!(unchanged.state.tier_relations.len(), 1);

    let edited = base.replace("H Test stone", "H Test stone, second cut");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert!(
        plan.state.tier_relations.contains_key(&id),
        "the relation whose read was already gone stays"
    );
    assert!(
        !any_line(&plan.report.lost, "relation"),
        "{:?}",
        plan.report
    );
}

#[test]
fn header_and_footnote_lines_are_taken_when_they_change() {
    let design = fixture();
    let base = text_of(&design);
    let edited = base
        .replace("H Test stone", "H Test stone, second cut")
        .replace("F Hand cut only", "F Hand cut only\nF Polish last");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert_eq!(
        plan.state.meta.headers,
        vec!["Test stone, second cut".to_owned()]
    );
    assert_eq!(
        plan.state.meta.footnotes,
        vec!["Hand cut only".to_owned(), "Polish last".to_owned()]
    );
}

#[test]
fn the_refractive_index_line_changes_the_stored_value() {
    let design = fixture();
    let base = text_of(&design);
    let plan = plan_apply(&design, &base, &base.replace("I 1.54", "I 1.62"), &[]).expect("plans");
    assert_eq!(plan.state.meta.refractive_index, 1.62);
    assert!(plan.report.lost.is_empty(), "no material decides it");
}

#[test]
fn an_angle_outside_the_range_is_refused_at_its_line() {
    let design = fixture();
    let base = text_of(&design);
    let problem = plan_apply(&design, &base, &base.replace("a 41 0.67", "a 95 0.67"), &[])
        .expect_err("95 degrees is out of range");
    assert_eq!(problem.line, Some(8));
    assert!(problem.message.contains("-90 to 90"), "{problem}");
}

#[test]
fn a_parse_error_in_the_edited_text_comes_back_with_its_line() {
    let design = fixture();
    let base = text_of(&design);
    let problem = plan_apply(
        &design,
        &base,
        &base.replace("a 34.5 0.59", "a x 0.59"),
        &[],
    )
    .expect_err("x is not an angle");
    assert_eq!(problem.line, Some(7));
}

#[test]
fn a_base_text_from_another_design_is_refused() {
    let design = fixture();
    let base = text_of(&design);
    let edited = base.replace("a 41 0.67 12 n C2 36 60 84 G Cut to TCP\n", "");
    let problem = plan_apply(&design, &edited, &edited, &[]).expect_err("base is stale");
    assert_eq!(problem.line, None);
    assert!(problem.message.contains("Revert"), "{problem}");
}

#[test]
fn lines_the_reader_ignores_are_listed() {
    let design = fixture();
    let base = text_of(&design);
    let edited = base.replace("F Hand cut only", "b 1 2 3\nF Hand cut only");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert!(plan.is_noop(), "an ignored line changes nothing");
    assert!(any_line(&plan.report.lost, "gnored"), "{:?}", plan.report);
}

#[test]
fn a_concave_tier_keeps_its_footnotes_out_of_the_users_and_its_name_to_itself() {
    let mut design = fixture();
    design
        .apply_edit(Edit::AddConcaveTier {
            index: 0,
            tier: groove(),
        })
        .expect("the groove adds");
    let base = text_of(&design);
    assert!(base.contains("Groove"), "{base}");

    let unchanged = plan_apply(&design, &base, &base, &[]).expect("plans");
    assert!(
        unchanged.is_noop(),
        "the generated footnotes are not the user's"
    );

    let edited = base.replace("F Hand cut only", "F Hand cut only!");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    assert_eq!(plan.state.meta.footnotes, vec!["Hand cut only!".to_owned()]);

    let clash = plan_apply(&design, &base, &base.replace("n C1", "n Groove"), &[])
        .expect_err("Groove is a concave tier");
    assert_eq!(clash.line, Some(7));
    assert!(clash.message.contains("concave"), "{clash}");
}

#[test]
fn the_omitted_line_counts_what_the_text_cannot_carry() {
    let mut design = fixture();
    assert!(omitted_line(&design).contains("preform"));
    assert!(!omitted_line(&design).contains("note"));
    design.tier_notes.insert(1, "a note".to_owned());
    design.cheater_offsets_deg.insert(2, 1.5);
    design
        .apply_edit(Edit::AddConcaveTier {
            index: 0,
            tier: groove(),
        })
        .expect("the groove adds");
    let line = omitted_line(&design);
    assert!(line.contains("1 tier note"), "{line}");
    assert!(line.contains("1 cheater offset"), "{line}");
    assert!(line.contains("1 concave tier"), "{line}");
}

#[test]
fn applying_a_plan_is_one_undo_step() {
    let design = fixture();
    let before = design.clone();
    let base = text_of(&design);
    let edited = base
        .replace("a 34.5 0.59", "a 35 0.59")
        .replace("n P1", "n Q1");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("plans");
    let mut session = EditorSession::with_history(design, History::new());
    let change = apply_plan(&mut session, plan)
        .expect("the session accepts it")
        .expect("it changed something");
    assert!(!change.tier_count_changed());
    assert_eq!(session.design.tiers[1].angle_deg, 35.0);
    assert_eq!(session.design.tiers[3].name, "Q1");
    let entries = session.history_entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].label, "Edit instructions as text");
    assert!(session.undo().expect("undoes").is_some());
    assert_eq!(session.design, before);
    assert!(
        session.undo().expect("nothing more").is_none(),
        "one step only"
    );
}

#[test]
fn a_plan_made_for_an_older_design_is_refused() {
    let design = fixture();
    let base = text_of(&design);
    let angle = plan_apply(
        &design,
        &base,
        &base.replace("a 34.5 0.59", "a 35 0.59"),
        &[],
    )
    .expect("plans");
    let rename = plan_apply(&design, &base, &base.replace("n P1", "n Q1"), &[]).expect("plans");
    let mut session = EditorSession::with_history(design, History::new());
    apply_plan(&mut session, angle)
        .expect("the session takes the first plan")
        .expect("the angle changes");
    assert_eq!(
        apply_plan(&mut session, rename),
        Err(ApplyError::DesignMoved)
    );
    assert_eq!(
        ApplyError::DesignMoved.to_string(),
        "The design changed since this text was written. Use Revert to write it again."
    );
    assert_eq!(
        session.design.tiers[3].name, "P1",
        "the refused plan changes nothing"
    );
    assert_eq!(session.design.tiers[1].angle_deg, 35.0);
    assert_eq!(session.history_entries().len(), 1, "one undo step");
}

#[test]
fn applying_a_noop_plan_does_nothing() {
    let design = fixture();
    let base = text_of(&design);
    let plan = plan_apply(&design, &base, &base, &[]).expect("plans");
    let mut session = EditorSession::with_history(design, History::new());
    assert_eq!(apply_plan(&mut session, plan).expect("fine"), None);
    assert!(!session.is_dirty());
}

#[test]
fn adding_a_tier_when_the_tier_numbering_is_used_up_is_refused() {
    let mut design = fixture();
    design.next_tier_id = u64::MAX - 1;
    let base = text_of(&design);
    let edited = base.replace("F Hand cut only", "a 45 0.5 6 n X1\nF Hand cut only");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("the last free id is usable");
    assert_eq!(plan.state.tier_ids[5], TierId(u64::MAX - 1));
    assert_eq!(plan.state.next_tier_id, u64::MAX);
    let two = base.replace(
        "F Hand cut only",
        "a 45 0.5 6 n X1\na 46 0.5 6 n X2\nF Hand cut only",
    );
    let short =
        plan_apply(&design, &base, &two, &[]).expect_err("one id short for two added tiers");
    assert!(short.message.contains("tier numbering"), "{short}");

    design.next_tier_id = u64::MAX;
    let base = text_of(&design);
    let edited = base.replace("F Hand cut only", "a 45 0.5 6 n X1\nF Hand cut only");
    let problem = plan_apply(&design, &base, &edited, &[])
        .expect_err("no tier number is left for an added tier");
    assert_eq!(problem.line, None);
    assert!(problem.message.contains("tier numbering"), "{problem}");
}
