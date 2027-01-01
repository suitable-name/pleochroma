//! Names as the lesson and the role inference read them.

use super::{
    KEY, TITLE, design_of, dialog_design, groove, guide_of, plan_of, rbc, rbc_with_a_table_meet,
    rbc_with_groove, step_titled,
    support::{concave_add, follow_through_compare},
    type_recipe,
};
use crate::guide::{
    BuildGuideError, EIGHT_FOLD_INDICES, Perform,
    build_text::{Role, angle_text, infer_roles, teaching_names},
    build_this_design_plan, reference_design,
    tests::tier,
};
use pleochroma::geometry::meet_solver::{MeetConstraint, classify_blocks};

#[test]
fn a_girdle_cut_after_pavilion_tiers_does_not_say_it_goes_first() {
    let target = design_of(&[
        tier("A", 35.0, &EIGHT_FOLD_INDICES),
        tier("1", -41.0, &EIGHT_FOLD_INDICES),
        tier("G", 90.0, &EIGHT_FOLD_INDICES),
        tier("Table", 0.0, &[]),
    ]);
    let guide = guide_of(&target);
    let girdle = step_titled(&guide, "Add G1 (girdle)");
    assert!(!girdle.why.contains("goes first"), "{}", girdle.why);
    assert!(
        girdle.why.contains("after the tiers before it"),
        "{}",
        girdle.why
    );
    // The round brilliant's girdle is the first tier cut, so there it goes first.
    let brilliant = guide_of(&rbc());
    let girdle = step_titled(&brilliant, "Add G1 Girdle (girdle)");
    assert!(girdle.why.contains("goes first"), "{}", girdle.why);
}

#[test]
fn a_pavilion_tier_named_culet_is_not_the_culet() {
    let target = design_of(&[
        tier("Culet facets", -41.0, &EIGHT_FOLD_INDICES),
        tier("table", 12.0, &EIGHT_FOLD_INDICES),
        tier("Pavilion", -43.0, &EIGHT_FOLD_INDICES),
        tier("Culet", -0.0, &[]),
        tier("T", 0.0, &[]),
    ]);
    let blocks = classify_blocks(&target.meet_tier_inputs());
    let names = teaching_names(&target, &blocks);
    let roles = infer_roles(&target.tiers, &names, &blocks);
    assert_eq!(roles[0], Role::Pavilion, "a name does not make the culet");
    assert_eq!(roles[1], Role::Crown, "a name does not make the table");
    assert_eq!(
        roles[3],
        Role::Culet,
        "the angle puts this tier at the culet"
    );
    assert_eq!(
        roles[4],
        Role::Table,
        "the angle puts this tier at the table"
    );
}

/// The pavilion main's slash cannot go into a lesson name. Its usual replacement,
/// P1, is already the name the learner must type for the later groove.
#[test]
fn generated_pavilion_name_leaves_the_groove_its_name_and_code() {
    for name in ["P1", " p1 "] {
        let mut target = rbc_with_groove();
        "Main/A".clone_into(&mut target.tiers[5].name);
        name.clone_into(&mut target.concave_tiers[0].name);
        let plan = plan_of(&target);
        let main = &plan.recipes[1].name;
        assert_eq!(plan.original_positions[1], 5);
        assert_eq!(target.tier_codes().concave[0].code, "P3");
        // P2 labels Lower Girdle and P3 labels the concave step.
        for reserved in ["P1", "P2", "P3"] {
            assert!(!main.eq_ignore_ascii_case(reserved), "{main} is reserved");
        }
        let reference = reference_design(&plan.guide).expect("comparison original");
        assert_eq!(&reference.design.tiers[5].name, main);
        assert_eq!(reference.design.concave_tiers[0].name, name.trim());
        let session = follow_through_compare(&target, &plan);
        assert_eq!(&session.design.tiers[1].name, main);
        assert_eq!(session.design.concave_tiers[0].name, name.trim());
    }
}

#[test]
fn a_literal_slash_in_a_concave_name_leaves_p1_free_but_p1_alone_clashes() {
    let mut target = rbc_with_groove();
    "Main/A".clone_into(&mut target.tiers[5].name);
    "P1/Ring".clone_into(&mut target.concave_tiers[0].name);
    let plan = plan_of(&target);
    assert_eq!(plan.recipes[1].name, "P1");
    let session = follow_through_compare(&target, &plan);
    assert_eq!(session.design.concave_tiers[0].name, "P1/Ring");

    // Reproduce the old lesson at the point where it told the learner to save P1 twice.
    let mut partial = dialog_design(&target);
    for recipe in &plan.recipes[..4] {
        type_recipe(&mut partial, recipe);
    }
    let mut cut = groove();
    "P1".clone_into(&mut cut.name);
    let clash = concave_add(&partial.design, &cut).expect_err("P1 already names the flat main");
    assert!(clash.contains("already named 'P1'"), "{clash}");
}

#[test]
fn the_printed_concave_fields_match_perform_and_the_saved_tier() {
    let mut target = rbc_with_groove();
    let cut = &mut target.concave_tiers[0];
    "  Groove ".clone_into(&mut cut.name);
    " Light pass  ".clone_into(&mut cut.instructions);
    cut.indices[1] = 12.123_456_789;
    let plan = plan_of(&target);
    let step = step_titled(&plan.guide, "Add P3 Groove (concave tier 1)");
    assert_eq!(step.actions[1], "Name: Groove");
    assert_eq!(step.actions[3], "Indices: 0, 12.123456789");
    assert_eq!(step.actions[4], "Note: Light pass");
    let Some(Perform::AddConcaveTier(tier)) = &step.perform else {
        panic!("expected a concave add");
    };
    assert_eq!(tier.name, "Groove");
    assert_eq!(tier.instructions, "Light pass");
    assert_eq!(tier.indices, target.concave_tiers[0].indices);
    let session = follow_through_compare(&target, &plan);
    assert_eq!(&session.design.concave_tiers[0], tier.as_ref());
}

#[test]
fn a_concave_tier_without_a_note_has_no_line_for_it() {
    for note in ["", "   "] {
        let mut target = rbc_with_groove();
        note.clone_into(&mut target.concave_tiers[0].instructions);
        let plan = plan_of(&target);
        let step = step_titled(&plan.guide, "Add P3 Groove (concave tier 1)");
        assert!(step.actions[3].starts_with("Indices: "), "{}", step.actions[3]);
        assert!(step.actions[4].starts_with("Tool: "), "{}", step.actions[4]);
        assert!(
            !step.actions.iter().any(|action| action.starts_with("Note")),
            "{:?}",
            step.actions
        );
    }
}

#[test]
fn a_named_meet_uses_the_replacement_even_when_the_groove_is_saved_first() {
    let mut target = rbc_with_a_table_meet();
    "Star/A".clone_into(&mut target.tiers[1].name);
    let mut cut = groove();
    "c1".clone_into(&mut cut.name);
    target.concave_tiers.push(cut);
    let plan = plan_of(&target);
    let star = &plan.recipes[4].name;
    assert!(!star.eq_ignore_ascii_case("C1"));
    assert_eq!(plan.recipes[7].constraint_kind, 1);
    assert_eq!(
        plan.recipes[7].constraint_text,
        format!("{star}, Crown Main")
    );
    let session = follow_through_compare(&target, &plan);
    assert_eq!(
        session.design.tiers[7].constraint,
        MeetConstraint::MeetNamed(vec![star.clone(), "Crown Main".to_owned()])
    );
}

#[test]
fn a_second_concave_name_is_checked_against_the_first_after_trimming() {
    let mut target = rbc_with_groove();
    // The crown groove is stored first but added after the pavilion groove.
    let mut crown = groove();
    crown.angle_deg = 35.0;
    "Crown Groove".clone_into(&mut crown.name);
    target.concave_tiers.insert(0, crown);
    let session = follow_through_compare(&target, &plan_of(&target));
    assert_eq!(session.design.concave_tiers[0].name, "Groove");
    assert_eq!(session.design.concave_tiers[1].name, "Crown Groove");

    " gRoOvE ".clone_into(&mut target.concave_tiers[0].name);
    let error = build_this_design_plan(&target, None, TITLE, KEY).expect_err("duplicate name");
    let BuildGuideError::CannotTeach(reason) = error else {
        panic!("expected a form error, got {error}");
    };
    assert!(reason.contains("already named 'Groove'"), "{reason}");
}

#[test]
fn a_renamed_foundation_does_not_advance_the_grooves_pavilion_number() {
    let mut target = rbc_with_groove();
    "Foundation/A".clone_into(&mut target.tiers[5].name);
    "pf1".clone_into(&mut target.concave_tiers[0].name);
    let plan = plan_of(&target);
    let session = follow_through_compare(&target, &plan);
    let codes = session.design.tier_codes();
    assert_eq!(codes.flat[1].code, "PF1");
    assert_eq!(codes.flat[2].code, "P1");
    assert_eq!(codes.concave[0].code, "P2");
    assert_eq!(session.design.concave_tiers[0].name, "pf1");
}

#[test]
fn a_rounded_girdle_reserves_the_groove_code_on_both_sides_of_the_threshold() {
    let mut target = rbc_with_groove();
    target.tiers[4].angle_deg = -89.999_944;
    "p3".clone_into(&mut target.tiers[5].name);
    "P4".clone_into(&mut target.tiers[6].name);
    assert_eq!(target.tier_codes().concave[0].code, "P3");
    let blocks = classify_blocks(&target.meet_tier_inputs());
    let names = teaching_names(&target, &blocks);
    target.tiers[4].angle_deg = angle_text(target.tiers[4].angle_deg)
        .parse()
        .expect("angle");
    assert_eq!(target.tier_codes().concave[0].code, "P4");
    for code in ["P3", "P4"] {
        assert!(
            !names.iter().any(|name| name.eq_ignore_ascii_case(code)),
            "{code} labels the groove"
        );
    }
}
