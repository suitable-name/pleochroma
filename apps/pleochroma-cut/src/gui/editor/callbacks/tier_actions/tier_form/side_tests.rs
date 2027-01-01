//! Save receives an unsigned magnitude from the form for a pavilion tier.
//! Exercise the same preparation and planning as the desktop callback.

use super::*;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design, Edit, TierTarget};
use pleochroma_editor::EditorSession;

fn tier(name: &str, angle_deg: f64) -> pleochroma_cut_core::ConstraintTier {
    pleochroma_cut_core::ConstraintTier {
        angle_deg,
        name: name.to_owned(),
        indices: vec![0.0, 24.0],
        constraint: MeetConstraint::ScaleReference(0.65),
        imported_meet: None,
        original_notes: None,
        detached: vec![24.0],
    }
}

/// P1 at -41 (pavilion) and C1 at 34.5 (crown).
fn session() -> EditorSession {
    let mut session = EditorSession::fresh();
    for (index, (name, angle)) in [("P1", -41.0), ("C1", 34.5)].into_iter().enumerate() {
        session
            .apply(Edit::AddTier {
                index,
                tier: tier(name, angle),
            })
            .expect("a tier is added");
    }
    session
}

fn design() -> Design {
    session().design
}

fn prepare(
    design: &Design,
    index: i32,
    name: &str,
    angle: &str,
    indices: &str,
) -> PreparedTierSave {
    prepare_tier_form(
        design,
        TierFormInput {
            index,
            angle,
            constraint_kind: 2,
            constraint_text: "0.65",
            name,
            indices,
        },
    )
    .expect("a valid form")
}

/// What the Tier form's commit does with a saved tier's Angle text.
fn save_at(
    session: &mut EditorSession,
    index: i32,
    name: &str,
    angle: &str,
) -> Result<(), TierSaveError> {
    let saved = prepare(&session.design, index, name, angle, "0, 24");
    let planned = plan_tier_save(
        &session.design,
        index,
        saved.tier,
        saved.relation_text.as_deref(),
        saved.target,
        None,
    )?;
    if let Some((_, edit)) = planned {
        session.try_apply(edit)?;
    }
    Ok(())
}

/// [`session`] with C2 at 30 as its third tier.
fn session_with_c2() -> EditorSession {
    let mut session = session();
    session
        .apply(Edit::AddTier {
            index: 2,
            tier: tier("C2", 30.0),
        })
        .expect("a tier is added");
    session
}

#[test]
fn a_relation_typed_into_a_saved_tier_is_one_undo_step() {
    let mut session = session_with_c2();
    let tiers = session.design.tiers.clone();
    let steps = session.history().len_undo();

    assert_eq!(save_at(&mut session, 2, "C2", "=C1 + 1.5"), Ok(()));
    assert!((session.design.tiers[2].angle_deg - 36.0).abs() < 1e-9);
    assert!(session.is_driven(2));
    assert_eq!(session.history().len_undo(), steps + 1);

    session.undo().expect("the step is undone");
    assert_eq!(session.design.tiers, tiers);
    assert!(!session.is_driven(2));
}

#[test]
fn a_tier_cannot_follow_itself() {
    let mut session = session_with_c2();
    save_at(&mut session, 2, "C2", "=C1 + 1.5").expect("C2 follows C1");
    let tiers = session.design.tiers.clone();
    let steps = session.history().len_undo();
    let relation = session.tier_relation_display(2);

    let error = save_at(&mut session, 2, "C2", "=C2 + 1").expect_err("a loop is refused");
    let (text, field) = tier_save_error_text_and_field(&error);
    assert_eq!(field, "angle");
    assert_ne!(text, "");
    assert_eq!(session.design.tiers, tiers);
    assert_eq!(session.history().len_undo(), steps);
    assert!(session.is_driven(2));
    assert_eq!(session.tier_relation_display(2), relation);
}

#[test]
fn an_equal_raw_scale_can_still_clear_an_existing_tier_target() {
    let mut session = session();
    let mut plain = session.design.tiers[0].clone();
    plain.constraint = MeetConstraint::ScaleReference(0.0);
    session
        .apply(Edit::ModifyTier {
            index: 0,
            tier: plain.clone(),
        })
        .unwrap();
    let target = TierTarget::DepthMm(0.25);
    session
        .apply(Edit::SetTierTarget {
            index: 0,
            target: Some(target),
        })
        .unwrap();
    assert_eq!(
        plan_tier_save(&session.design, 0, plain.clone(), None, Some(target), None),
        Ok(None)
    );
    let (_, edit) = plan_tier_save(&session.design, 0, plain.clone(), None, None, None)
        .unwrap()
        .expect("the target goes");
    session.try_apply(edit).unwrap();
    assert_eq!(session.design.tiers[0], plain);
    assert_eq!(session.design.tier_target(0), None);
}

#[test]
fn an_untouched_tier_form_makes_no_undo_step() {
    use crate::{SolverState, gui::editor::callbacks::test_window::TestWindow};
    use pleochroma_cut_ui_units::on_ui_thread;

    on_ui_thread(|| {
        let mut driven = EditorSession::fresh();
        for (name, angle) in [("C1", 30.0), ("C2", 32.0), ("P1", -41.0)] {
            let index = driven.design.tiers.len();
            driven
                .apply(Edit::AddTier {
                    index,
                    tier: ConstraintTier {
                        detached: Vec::new(),
                        ..tier(name, angle)
                    },
                })
                .expect("a tier is added");
        }
        driven
            .set_tier_relation(1, "C1 + 2")
            .expect("the relation holds");
        let w = TestWindow::on(driven.design);
        setup_save_tier_callback(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        let model = w.ui.global::<EditorModel>();
        model.set_solve_state(SolverState::Solved);
        model.set_tier_form_error("old".into());
        model.set_tier_form_error_field("angle".into());
        let save = |angle: &str| {
            model.invoke_save_tier(1, angle.into(), 2, "0.65".into(), "C2".into(), "0, 24".into());
        };
        let steps = || w.state.borrow().history().len_undo();

        save("=C1 + 2");
        assert_eq!(steps(), 0);
        assert_eq!(model.get_tier_form_error().as_str(), "");
        assert_eq!(model.get_tier_form_error_field().as_str(), "");
        assert_eq!(model.get_solve_state(), SolverState::Solved);
        assert_eq!(w.planned_generation(), 0);

        save("=C9");
        assert_eq!(steps(), 0);
        assert_ne!(model.get_tier_form_error().as_str(), "");
        assert_eq!(model.get_tier_form_error_field().as_str(), "angle");
        assert_eq!(w.message().1, "error");

        save("=C1 + 4");
        assert_eq!(steps(), 1);
        assert_eq!(model.get_tier_form_error().as_str(), "");
        assert_eq!(model.get_solve_state(), SolverState::Stale);
        assert_eq!(
            w.planned_generation(),
            w.state.borrow().current_generation()
        );
    });
}

#[test]
fn editing_indices_drops_detached_marks_for_removed_teeth_only() {
    let mut design = design();
    design.tiers[0].indices.push(48.0);
    design.tiers[0].detached.push(48.0);
    let edited = prepare(&design, 0, "P1", "39", "0, 48").tier;
    assert_eq!(edited.detached, vec![48.0]);
}

/// Apply Add Tier with a blank name and return the resulting row.
fn save_new_unnamed_tier(session: &mut EditorSession, angle: &str) -> ConstraintTier {
    let saved = prepare(&session.design, -1, "", angle, "0, 24");
    let (at, edit) = plan_tier_save(
        &session.design,
        -1,
        saved.tier,
        saved.relation_text.as_deref(),
        saved.target,
        None,
    )
    .expect("a valid relation")
    .expect("a new tier is a change");
    session.try_apply(edit).expect("the edit applies");
    session.design.tiers[at].clone()
}

#[test]
fn a_saved_pavilion_tier_keeps_its_negative_side_and_its_detached_marks() {
    let design = design();
    let saved = prepare(&design, 0, "P1", "39", "0, 24").tier;
    assert_eq!(saved.angle_deg, -39.0);
    assert_eq!(saved.detached, vec![24.0]);

    // A typed zero is the same side too: minus zero.
    let zero = prepare(&design, 0, "P1", "0", "0, 24").tier;
    assert!(zero.angle_deg == 0.0 && zero.angle_deg.is_sign_negative());
}

#[test]
fn a_saved_crown_tier_stays_on_the_crown_side() {
    let design = design();
    let saved = prepare(&design, 1, "C1", "36", "0, 24").tier;
    assert_eq!(saved.angle_deg, 36.0);
}

#[test]
fn a_new_tier_is_a_pavilion_tier_only_when_its_name_says_so() {
    let design = design();
    let pavilion = prepare(&design, -1, "P7", "40", "0, 24").tier;
    assert_eq!(pavilion.angle_deg, -40.0);
    let crown = prepare(&design, -1, "C7", "40", "0, 24").tier;
    assert_eq!(crown.angle_deg, 40.0);
    // A row that no longer exists changes nothing.
    let stale = prepare(&design, 9, "P7", "40", "0, 24").tier;
    assert_eq!(stale.angle_deg, 40.0);
}

#[test]
fn a_new_unnamed_tier_with_a_relation_to_a_pavilion_tier_is_named_for_its_final_side() {
    let mut session = session();
    // Reads the pavilion tier P1 (41), so it lands on the pavilion side at 39 ...
    let added = save_new_unnamed_tier(&mut session, "=P1 - 2");
    assert!(
        added.angle_deg.is_sign_negative() && (added.angle_deg + 39.0).abs() < 1e-9,
        "{added:?}"
    );
    // ... and its block name says so: the next free pavilion name, not a crown one.
    assert_eq!(added.name, "P2");
    assert!(session.is_driven(2), "the relation is kept");

    // The same text on the crown tier C1 (34.5) gives a crown name.
    let added = save_new_unnamed_tier(&mut session, "=C1 + 1.5");
    assert!(added.angle_deg > 0.0 && (added.angle_deg - 36.0).abs() < 1e-9);
    assert_eq!(added.name, "C2");
}

#[test]
fn a_new_unnamed_tier_without_a_relation_is_named_for_the_side_it_is_typed_on() {
    let mut session = session();
    assert_eq!(save_new_unnamed_tier(&mut session, "38").name, "C2");
    let pavilion = save_new_unnamed_tier(&mut session, "-38");
    assert_eq!(pavilion.name, "P2");
    assert!(pavilion.angle_deg.is_sign_negative());
}

#[test]
fn the_name_of_a_new_tier_always_agrees_with_the_side_the_design_ends_up_with() {
    let mut session = session();
    for text in [
        "=P1 - 2",
        "=C1 + 3",
        "=P1 + 1",
        "=(P1 + C1) / 2",
        "-20",
        "20",
    ] {
        let added = save_new_unnamed_tier(&mut session, text);
        assert_eq!(
            pleochroma_cut_core::design::labelling::name_indicates_pavilion(&added.name),
            added.angle_deg.is_sign_negative(),
            "{text}: {} at {}",
            added.name,
            added.angle_deg
        );
    }
}

#[test]
fn a_name_the_cutter_typed_and_an_existing_tier_are_left_alone() {
    let design = design();
    let typed = prepare(&design, -1, "Keel", "40", "0, 24").tier;
    assert_eq!(typed.name, "Keel");
    // Deliberately blanking an existing tier is not undone by the auto-name.
    let blanked = prepare(&design, 1, "", "36", "0, 24").tier;
    assert_eq!(blanked.name, "");
}
