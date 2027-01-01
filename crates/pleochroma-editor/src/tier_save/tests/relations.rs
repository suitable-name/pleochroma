//! Tests of the Tier form's save with tier relations: a relation typed with `=` becomes one
//! undo step, mistakes are refused at the angle field and followers are found through chains.

use crate::{
    EditorSession,
    loading::{TierFormFields, parse_tier_form_with_relation, tier_form_error_field},
    session::SessionEditError,
    tier_save::{
        TierFormInput, TierSaveError, is_relation_text, plan_tier_save, prepare_tier_form,
        relation_placeholder_angle_deg,
        tier_save_error_text_and_field as save_error_text_and_field, with_followers,
    },
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Edit};
use std::collections::BTreeSet;

fn tier(name: &str, angle_deg: f64) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_owned(),
        indices: vec![0.0, 24.0],
        constraint: MeetConstraint::ScaleReference(0.65),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// P1 at -41 and P2 at -39 (pavilion), C1 at 34.5 (crown), none following anything.
fn session() -> EditorSession {
    let mut session = EditorSession::fresh();
    for (index, (name, angle)) in [("P1", -41.0), ("P2", -39.0), ("C1", 34.5)]
        .into_iter()
        .enumerate()
    {
        session
            .apply(Edit::AddTier {
                index,
                tier: tier(name, angle),
            })
            .expect("a tier is added");
    }
    session
}

/// The form fields for a tier called `name` with the angle text `angle`.
fn fields<'a>(angle: &'a str, name: &'a str) -> TierFormFields<'a> {
    TierFormFields {
        angle,
        constraint_kind: 2,
        constraint_text: "0.65",
        name,
        indices: "0, 24",
        gear_teeth_abs: 96,
        imported_meet: None,
        original_notes: None,
        other_tier_names: Vec::new(),
    }
}

/// What saving the form for tier `index` does to `session`, the way the Save callback
/// maps it: parse (with the stand-in angle), plan, apply.
fn save(
    session: &mut EditorSession,
    index: i32,
    angle: &str,
    name: &str,
) -> Result<(usize, Edit), TierSaveError> {
    let prepared = prepare_tier_form(
        &session.design,
        TierFormInput {
            index,
            angle,
            constraint_kind: 2,
            constraint_text: "0.65",
            name,
            indices: "0, 24",
        },
    )
    .expect("a valid form");
    let (at, edit) = plan_tier_save(
        &session.design,
        index,
        prepared.tier,
        prepared.relation_text.as_deref(),
        prepared.target,
        None,
    )?
    .expect("the form changes the tier");
    session.try_apply(edit.clone())?;
    Ok((at, edit))
}

#[test]
fn a_plain_number_and_arithmetic_set_the_angle_and_only_an_equals_sign_makes_a_relation() {
    assert!(is_relation_text("  =P1-2"));
    assert!(!is_relation_text("41.5+0.3"));
    let mut session = session();
    let placeholder = -39.0;
    let (_, relation) =
        parse_tier_form_with_relation(fields("41.5+0.3", "P2"), placeholder).unwrap();
    assert_eq!(relation, None, "arithmetic is just a number");
    let (tier, relation) =
        parse_tier_form_with_relation(fields("=C1-4", "P2"), placeholder).unwrap();
    assert_eq!(relation.as_deref(), Some("C1-4"));
    assert_eq!(tier.angle_deg.to_bits(), placeholder.to_bits());

    // Arithmetic on a free tier: a plain ModifyTier, no relation anywhere.
    let (at, edit) = save(&mut session, 1, "-38.5+0.5", "P2").unwrap();
    assert_eq!(at, 1);
    assert!(
        matches!(edit, Edit::ModifyTier { index: 1, .. }),
        "{edit:?}"
    );
    assert!(session.design.tier_relations.is_empty());
    assert!((session.design.tiers[1].angle_deg - -38.0).abs() < 1e-12);
}

#[test]
fn typing_a_relation_on_a_free_tier_is_one_lone_undoable_relation_edit() {
    let mut session = session();
    let (at, edit) = save(&mut session, 1, "=P1 - 2", "P2").unwrap();
    assert_eq!(at, 1);
    assert!(
        matches!(
            edit,
            Edit::SetTierRelation {
                index: 1,
                relation: Some(_)
            }
        ),
        "{edit:?}"
    );
    assert!(session.is_driven(1));
    assert_eq!(session.tier_relation_display(1).as_deref(), Some("P1 - 2"));
    // P1 is 41 in magnitude, so P2 follows at 39 on its own (pavilion) side.
    assert!((session.design.tiers[1].angle_deg - -39.0).abs() < 1e-9);
    session.undo().unwrap();
    assert!(!session.is_driven(1));
}

#[test]
fn a_relation_with_other_changes_is_one_batch_and_one_undo_step() {
    let mut session = session();
    // Rename P2 to P2b and make it follow P1 in the same save.
    let (_, edit) = save(&mut session, 1, "=P1 - 3", "P2b").unwrap();
    assert!(matches!(&edit, Edit::Batch(steps) if matches!(
        steps.last(),
        Some(Edit::SetTierRelation { index: 1, .. })
    )));
    assert_eq!(session.design.tiers[1].name, "P2b");
    assert!((session.design.tiers[1].angle_deg - -38.0).abs() < 1e-9);
    session.undo().unwrap();
    assert_eq!(session.design.tiers[1].name, "P2");
    assert!(!session.is_driven(1));
    assert!((session.design.tiers[1].angle_deg - -39.0).abs() < 1e-9);
}

#[test]
fn a_new_tier_typed_as_a_relation_is_added_driven_on_the_side_of_the_tier_it_reads() {
    let mut session = session();
    let (at, edit) = save(&mut session, -1, "= C1 + 1.5", "").unwrap();
    assert_eq!(at, 3);
    assert!(
        matches!(&edit, Edit::Batch(steps) if matches!(steps[0], Edit::AddTier { .. })),
        "{edit:?}"
    );
    assert!(session.is_driven(3));
    assert!((session.design.tiers[3].angle_deg - 36.0).abs() < 1e-9);
    // The same text on a pavilion tier lands on the pavilion side.
    save(&mut session, -1, "=P1 - 2", "").unwrap();
    let added = session.design.tiers.len() - 1;
    assert!(session.design.tiers[added].angle_deg < 0.0);
    // The stand-in leans on the name when the relation cannot be read yet.
    assert!(
        relation_placeholder_angle_deg(&session.design, -1, "=Q9", "P7") < 0.0,
        "a pavilion name"
    );
    assert!(relation_placeholder_angle_deg(&session.design, -1, "=Q9", "C7") > 0.0);
}

#[test]
fn saving_a_driven_tier_with_its_relation_unchanged_keeps_following() {
    let mut session = session();
    save(&mut session, 1, "=P1 - 2", "P2").unwrap();
    // Rename it, leaving the relation text as the form shows it.
    let (_, edit) = save(&mut session, 1, "=P1 - 2", "P2c").unwrap();
    assert!(
        matches!(edit, Edit::ModifyTier { index: 1, .. }),
        "{edit:?}"
    );
    assert!(session.is_driven(1));
    assert_eq!(session.design.tiers[1].name, "P2c");
    // Editing the relation replaces it.
    save(&mut session, 1, "=P1 - 5", "P2c").unwrap();
    assert!((session.design.tiers[1].angle_deg - -36.0).abs() < 1e-9);
}

#[test]
fn a_plain_angle_on_a_driven_tier_is_refused_in_words_at_the_angle_field() {
    let mut session = session();
    save(&mut session, 1, "=P1 - 2", "P2").unwrap();
    let error = save(&mut session, 1, "38", "P2").unwrap_err();
    assert!(
        matches!(error, TierSaveError::Session(SessionEditError::Driven(_))),
        "{error:?}"
    );
    let (text, field) = save_error_text_and_field(&error);
    assert_eq!(
        text,
        "This angle follows a relation (P2 = P1 - 2). Edit the relation or remove it."
    );
    assert_eq!(field, "angle");
    // Nothing changed.
    assert!((session.design.tiers[1].angle_deg - -39.0).abs() < 1e-9);
    // Typing the angle it already has is not an edit, so the rest of the form saves.
    save(&mut session, 1, "39", "P2z").unwrap();
    assert_eq!(session.design.tiers[1].name, "P2z");
}

#[test]
fn relation_mistakes_are_refused_at_the_angle_field_in_plain_words() {
    let mut session = session();
    save(&mut session, 1, "=P1 - 2", "P2").unwrap();
    // A loop: P1 would read P2 while P2 reads P1.
    let (text, field) =
        save_error_text_and_field(&save(&mut session, 0, "=P2 + 2", "P1").unwrap_err());
    assert_eq!(field, "angle");
    assert!(text.contains("loop"), "{text}");
    // A tier that does not exist.
    let (text, field) =
        save_error_text_and_field(&save(&mut session, 2, "=Q9 - 1", "C1").unwrap_err());
    assert_eq!(field, "angle");
    assert!(text.contains("Q9"), "{text}");
    // A result that is not a facet angle.
    let (text, field) =
        save_error_text_and_field(&save(&mut session, 2, "=P1 + 60", "C1").unwrap_err());
    assert_eq!(field, "angle");
    assert!(text.contains("greater than 0"), "{text}");
    // None of it changed the design.
    assert!(!session.is_driven(0) && !session.is_driven(2));
}

#[test]
fn a_wrong_edit_that_is_no_relation_problem_is_classified_by_its_wording() {
    let error = TierSaveError::Session(SessionEditError::Edit(
        pleochroma_cut_core::EditError::at(9, 3),
    ));
    let (text, field) = save_error_text_and_field(&error);
    assert_eq!(field, tier_form_error_field(&text));
}

#[test]
fn followers_are_found_through_chains_and_not_upwards() {
    let mut session = session();
    session.set_tier_relation(1, "=P1 - 2").unwrap();
    // A third pavilion tier follows P2, which follows P1.
    session
        .apply(Edit::AddTier {
            index: 3,
            tier: tier("P3", -30.0),
        })
        .unwrap();
    session.set_tier_relation(3, "=P2 - 4").unwrap();
    let design = &session.design;
    assert_eq!(
        with_followers(design, [0]),
        BTreeSet::from([0, 1, 3]),
        "P1 moves P2 and, through it, P3"
    );
    assert_eq!(with_followers(design, [1]), BTreeSet::from([1, 3]));
    assert_eq!(with_followers(design, [3]), BTreeSet::from([3]));
    assert_eq!(with_followers(design, [2]), BTreeSet::from([2]));
    let plain = EditorSession::fresh().design;
    assert_eq!(with_followers(&plain, [4, 2]), BTreeSet::from([2, 4]));
}

#[test]
fn a_table_culet_or_girdle_tier_cannot_be_given_a_relation_by_the_form() {
    let mut session = session();
    session
        .apply(Edit::AddTier {
            index: 3,
            tier: tier("Table", 0.0),
        })
        .unwrap();
    let error = save(&mut session, 3, "=C1 - 4", "Table").unwrap_err();
    let (text, field) = save_error_text_and_field(&error);
    assert_eq!(field, "angle");
    assert!(text.contains("cannot follow a relation"), "{text}");
}
