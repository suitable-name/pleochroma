//! Tests for the tier table's structural edits: duplicate, remove (and its refusal
//! while other tiers still meet the tier by name), move, adopt, mirror, generate steps
//! and the inline angle commit.

use super::*;
use crate::{
    session::tests::saved::{seed_pending_notice, session_state},
    test_support::{imported, named, tier},
    view_model::live_margin::relation_angle_deg,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::PreformSpec;

mod adopt;
mod copies;
mod generated_meets;
mod ladder;
mod mirror_reason;

fn fresh_session() -> EditorSession {
    let spec = crate::loading::parse_new_design_form(
        96,
        PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        "8",
        true,
        0,
    )
    .expect("the default New Design form parses");
    EditorSession::from_spec(spec)
}

fn session_with_two_tiers() -> EditorSession {
    let mut session = fresh_session();
    let mut crown = tier("C1", 41.0, MeetConstraint::ScaleReference(0.5));
    crown.imported_meet = Some(MeetConstraint::MeetExisting);
    session.design.tiers.push(crown);
    session
        .design
        .tiers
        .push(tier("P1", -41.0, MeetConstraint::ScaleReference(0.9)));
    session.design.ensure_tier_ids();
    session
}

/// P1 (pinned), P2 (meets P1), P3 (meets `p1` and P2), C1 (meets nothing), all added
/// through `History` so they carry tier ids.
fn session_with_dependants() -> EditorSession {
    let mut session = fresh_session();
    let tiers = [
        tier("P1", -40.0, MeetConstraint::ScaleReference(0.5)),
        tier("P2", -42.0, named(&["P1"])),
        tier("P3", -44.0, named(&["p1", "P2"])),
        tier("C1", 41.0, MeetConstraint::ScaleReference(0.6)),
    ];
    for (index, t) in tiers.into_iter().enumerate() {
        session.apply(Edit::AddTier { index, tier: t }).unwrap();
    }
    session
}

fn tier_names(session: &EditorSession) -> Vec<&str> {
    session
        .design
        .tiers
        .iter()
        .map(|t| t.name.as_str())
        .collect()
}

#[test]
fn selection_follows_a_removal() {
    assert_eq!(selection_after_remove(Some(2), 2), None);
    assert_eq!(selection_after_remove(Some(3), 2), Some(2));
    assert_eq!(selection_after_remove(Some(1), 2), Some(1));
    assert_eq!(selection_after_remove(None, 2), None);
}

#[test]
fn remove_reports_the_name_and_facet_count() {
    let mut session = session_with_two_tiers();
    let removed = session.remove_tier(1).unwrap();
    assert_eq!(removed.name, "P1");
    assert_eq!(removed.facet_count, 8);
    assert!(session.remove_tier(5).is_err());
}

#[test]
fn removing_a_met_tier_is_refused_and_names_the_dependants() {
    let mut session = session_with_dependants();
    let generation = session.current_generation();
    let err = session.remove_tier(0).unwrap_err();
    let RemoveTierError::HasDependants {
        subject,
        dependants,
        labels,
    } = &err
    else {
        panic!("expected the dependants error, got {err:?}");
    };
    assert_eq!(subject, "P1");
    assert_eq!(*dependants, vec![1, 2]);
    assert_eq!(
        *labels,
        vec!["tier 2 (P2)".to_string(), "tier 3 (P3)".to_string()]
    );
    let message = err.to_string();
    assert!(
        message.contains("P1")
            && message.contains("tier 2 (P2)")
            && message.contains("tier 3 (P3)"),
        "{message}"
    );
    assert_eq!(tier_names(&session), ["P1", "P2", "P3", "C1"]);
    assert_eq!(session.current_generation(), generation, "nothing changed");

    // A tier nobody meets still goes without any flag.
    assert_eq!(session.remove_tier(3).unwrap().name, "C1");
    // The error for a tier that does not exist is the edit's own.
    assert!(matches!(
        session.remove_tier(9).unwrap_err(),
        RemoveTierError::Edit(_)
    ));
}

#[test]
fn removing_a_tier_named_only_in_an_imported_meet_is_refused() {
    let mut session = session_with_two_tiers();
    let pinned = session.design.tiers[1].clone();
    session
        .apply(Edit::ModifyTier {
            index: 1,
            tier: imported(pinned.clone(), named(&["C1"])),
        })
        .unwrap();
    session.multi_selected.insert(0);
    seed_pending_notice(&mut session);
    let before = session_state(&session);
    assert_eq!(session.design.tiers[1].imported_meet, Some(named(&["C1"])));
    assert!(matches!(
        session.remove_tier(0),
        Err(RemoveTierError::HasDependants { dependants, .. }) if dependants == [1]
    ));
    assert_eq!(session_state(&session), before);
    assert!(matches!(
        session.remove_multi_selected(),
        Err(RemoveTierError::HasDependants { dependants, .. }) if dependants == [1]
    ));
    assert_eq!(session_state(&session), before);

    let original = session.design.clone();
    let steps = session.history_position();
    session.remove_tier_with(0, true).unwrap();
    assert_eq!(session.history_position(), steps + 1);
    assert_eq!(
        session.design.tiers,
        [imported(pinned, MeetConstraint::MeetExisting)]
    );
    assert_eq!(session.design.tier_ids, [original.tier_ids[1]]);
    assert!(session.take_relation_notice().is_none());
    let after = session.design.clone();
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, original);
    assert_eq!(session.design.tier_ids, original.tier_ids);
    assert_eq!(session.design.tiers[1].imported_meet, Some(named(&["C1"])));
    session.redo().unwrap().unwrap();
    assert_eq!(session.design, after);
    assert_eq!(session.design.tier_ids, after.tier_ids);
}

#[test]
fn a_cascading_removal_clears_the_references_in_one_undo_step() {
    let mut session = session_with_dependants();
    let removed = session.remove_tier_with(0, true).unwrap();
    assert_eq!(removed.name, "P1");
    assert_eq!(tier_names(&session), ["P2", "P3", "C1"]);
    // P2 lost its only name; P3 keeps the one that still exists.
    assert_eq!(
        session.design.tiers[0].constraint,
        MeetConstraint::MeetExisting
    );
    assert_eq!(session.design.tiers[1].constraint, named(&["P2"]));

    assert!(session.undo().unwrap().is_some());
    assert_eq!(tier_names(&session), ["P1", "P2", "P3", "C1"]);
    assert_eq!(session.design.tiers[1].constraint, named(&["P1"]));
    assert_eq!(session.design.tiers[2].constraint, named(&["p1", "P2"]));
}

#[test]
fn a_multi_delete_is_refused_while_an_unselected_tier_meets_a_selected_one() {
    let mut session = session_with_dependants();
    session.multi_selected.extend([0, 1]);
    seed_pending_notice(&mut session);
    let before = session_state(&session);
    let err = session.remove_multi_selected().unwrap_err();
    assert_eq!(session_state(&session), before);
    let RemoveTierError::HasDependants { dependants, .. } = &err else {
        panic!("expected the dependants error, got {err:?}");
    };
    assert_eq!(*dependants, vec![2], "only P3 sits outside the selection");
    assert_eq!(tier_names(&session), ["P1", "P2", "P3", "C1"]);
    assert_eq!(session.multi_selected, BTreeSet::from([0, 1]));

    // Selecting the dependant too leaves nobody pointing at a removed name.
    session.multi_selected.insert(2);
    assert_eq!(session.remove_multi_selected().unwrap().unwrap().count, 3);
    assert_eq!(tier_names(&session), ["C1"]);
    assert!(session.multi_selected.is_empty());
}

#[test]
fn a_cascading_multi_delete_clears_the_outside_references() {
    let mut session = session_with_dependants();
    session.multi_selected.extend([0, 1]);
    let removed = session.remove_multi_selected_with(true).unwrap().unwrap();
    assert_eq!(removed.count, 2);
    assert_eq!(tier_names(&session), ["P3", "C1"]);
    assert_eq!(
        session.design.tiers[0].constraint,
        MeetConstraint::MeetExisting
    );
}

#[test]
fn a_multi_delete_is_one_undo_step() {
    let mut session = session_with_dependants();
    session.multi_selected.extend([0, 1, 2]);
    session.mark_saved();
    seed_pending_notice(&mut session);
    let original = session.design.clone();
    let steps = session.history_position();
    let generation = session.current_generation();
    let removed = session.remove_multi_selected().unwrap().unwrap();
    assert_eq!(removed.count, 3);
    assert_eq!(removed.notice, None);
    assert_eq!(removed.sentence(), "Removed 3 tiers.");
    assert_eq!(removed.change.tier_count_before, 4);
    assert_eq!(removed.change.tier_count_after, 1);
    assert_eq!(removed.change.generation, generation + 1);
    assert_eq!(session.current_generation(), generation + 1);
    assert_eq!(session.history_position(), steps + 1);
    assert!(session.multi_selected.is_empty());
    assert!(session.take_relation_notice().is_none());
    assert!(session.is_dirty());
    assert_eq!(tier_names(&session), ["C1"]);
    assert_eq!(session.design.tier_ids, [original.tier_ids[3]]);

    session.undo().unwrap().unwrap();
    assert_eq!(session.history_position(), steps);
    assert!(!session.is_dirty());
    assert_eq!(session.design, original);
    assert_eq!(session.design.tier_ids, original.tier_ids);
    assert_eq!(session.design.tiers[2].constraint, named(&["p1", "P2"]));

    // The next undo is the fixture's last addition, C1.
    session.undo().unwrap().unwrap();
    assert_eq!(tier_names(&session), ["P1", "P2", "P3"]);
    session.redo().unwrap().unwrap();
    assert_eq!(session.design, original);
    assert_eq!(session.design.tier_ids, original.tier_ids);
    session.redo().unwrap().unwrap();
    assert_eq!(tier_names(&session), ["C1"]);
    assert_eq!(session.design.tier_ids, [original.tier_ids[3]]);
    assert!(session.is_dirty());
}

#[test]
fn a_failed_multi_delete_changes_nothing() {
    for cascade in [false, true] {
        let mut session = session_with_dependants();
        session.mark_saved();
        seed_pending_notice(&mut session);
        let empty = session_state(&session);
        assert_eq!(session.remove_multi_selected_with(cascade), Ok(None));
        assert_eq!(session_state(&session), empty);
        for selection in [vec![9], vec![0, 9], vec![3, 9]] {
            session.multi_selected = selection.into_iter().collect();
            let before = session_state(&session);
            let error = session.remove_multi_selected_with(cascade).unwrap_err();
            let expected = SessionEditError::Edit(EditError::at(9, 4));
            assert_eq!(error, RemoveTierError::Edit(expected.clone()));
            assert_eq!(
                std::error::Error::source(&error)
                    .and_then(|e| e.downcast_ref::<SessionEditError>()),
                Some(&expected)
            );
            assert_eq!(session_state(&session), before);
        }
        assert!(session.take_relation_notice().is_some());
    }
}

#[test]
fn the_multi_delete_sentence_counts_and_carries_the_notice() {
    let mut session = session_with_two_tiers();
    session.multi_selected.insert(1);
    let removed = session.remove_multi_selected().unwrap().unwrap();
    assert_eq!(removed.count, 1);
    assert_eq!(removed.notice, None);
    assert_eq!(removed.sentence(), "Removed 1 tier.");

    seed_pending_notice(&mut session);
    let notice = session.take_relation_notice().unwrap();
    let expected = format!("Removed 1 tier. {notice}");
    let with_notice = RemovedTiers {
        notice: Some(notice),
        ..removed
    };
    assert_eq!(with_notice.sentence(), expected);
}

#[test]
fn a_cascade_rewrites_both_meets_against_the_entire_selection() {
    let mut session = fresh_session();
    let pinned = |name| tier(name, -40.0, MeetConstraint::ScaleReference(0.5));
    let tiers = [
        pinned("A"),
        pinned("B"),
        pinned("C"),
        pinned("A-B"),
        imported(tier("X", 40.0, named(&["A-B-C", "A-B"])), named(&["A-B-C"])),
    ];
    for (index, tier) in tiers.into_iter().enumerate() {
        session.apply(Edit::AddTier { index, tier }).unwrap();
    }
    session.multi_selected.insert(2);
    seed_pending_notice(&mut session);
    let before = session_state(&session);
    // Removing only C would turn the shortened compound into the unrelated tier A-B.
    let plan = MeetPlanError::Binding {
        index: 4,
        token: "A-B".to_string(),
    };
    for multiple in [false, true] {
        let error = if multiple {
            session.remove_multi_selected_with(true).unwrap_err()
        } else {
            session.remove_tier_with(2, true).unwrap_err()
        };
        assert_eq!(error, RemoveTierError::Plan(plan.clone()));
        assert_eq!(
            std::error::Error::source(&error).and_then(|e| e.downcast_ref::<MeetPlanError>()),
            Some(&plan)
        );
        assert_eq!(session_state(&session), before);
    }

    session.multi_selected.insert(0);
    let original = session.design.clone();
    let steps = session.history_position();
    let removed = session.remove_multi_selected_with(true).unwrap().unwrap();
    assert_eq!(removed.count, 2);
    assert_eq!(removed.notice, None);
    assert_eq!(session.history_position(), steps + 1);
    assert_eq!(tier_names(&session), ["B", "A-B", "X"]);
    assert_eq!(session.design.tiers[2].constraint, named(&["B", "A-B"]));
    assert_eq!(session.design.tiers[2].imported_meet, Some(named(&["B"])));
    let after = session.design.clone();
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, original);
    assert_eq!(session.design.tier_ids, original.tier_ids);
    assert_eq!(
        session.design.tiers[4].imported_meet,
        Some(named(&["A-B-C"]))
    );
    session.redo().unwrap().unwrap();
    assert_eq!(session.design, after);
    assert_eq!(session.design.tier_ids, after.tier_ids);
    assert_eq!(session.design.tiers[2].imported_meet, Some(named(&["B"])));
}

#[test]
fn move_stops_at_the_ends() {
    let mut session = session_with_two_tiers();
    assert!(session.move_tier(0, -1).unwrap().is_none());
    assert!(session.move_tier(1, 1).unwrap().is_none());
    let moved = session.move_tier(0, 1).unwrap().expect("can move down");
    assert_eq!(moved.target, 1);
    assert_eq!(session.design.tiers[1].name, "C1");
}

#[test]
fn inline_angle_text_is_a_no_op_when_bit_identical() {
    let mut session = session_with_two_tiers();
    let before = session.current_generation();
    assert_eq!(
        session.set_tier_angle_from_text(0, "41").unwrap(),
        InlineAngle::NoChange
    );
    assert_eq!(session.current_generation(), before);
    assert!(matches!(
        session.set_tier_angle_from_text(0, "42.5").unwrap(),
        InlineAngle::Applied(_)
    ));
    assert_eq!(
        session.design.tiers[0].angle_deg.to_bits(),
        42.5_f64.to_bits()
    );
    assert_eq!(
        session.set_tier_angle_from_text(9, "1").unwrap(),
        InlineAngle::Missing
    );
    assert!(session.set_tier_angle_from_text(0, "abc").is_err());
}

/// The table prints a magnitude, so the inline cell commits one: a pavilion tier typed
/// `38.5` is `-38.5`, however the number is written.
#[test]
fn inline_angle_text_on_a_pavilion_tier_keeps_its_side() {
    let mut session = session_with_two_tiers();
    // C1 is 41 (crown) and P1 is -41 (pavilion).
    for (text, expected) in [
        ("38.5", -38.5),
        ("38.5 + 0.5", -39.0),
        ("-40", -40.0),
        ("C1 - 3", -38.0),
    ] {
        assert!(
            matches!(
                session.set_tier_angle_from_text(1, text).unwrap(),
                InlineAngle::Applied(_)
            ),
            "{text}"
        );
        assert_eq!(session.design.tiers[1].angle_deg, expected, "{text}");
    }
    assert_eq!(
        session.design.tiers[0].angle_deg, 41.0,
        "the crown is untouched"
    );
    // Undo gives the pavilion angle back, still negative.
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design.tiers[1].angle_deg, -40.0);
}

/// Zero has no side in its digits, so it keeps the side of the tier it is typed on. Only an
/// explicit leading sign (`-0`, `+0`) asks for the other side.
#[test]
fn inline_zero_keeps_the_side_of_the_tier_it_is_typed_on() {
    let mut session = session_with_two_tiers();
    session.set_tier_angle_from_text(1, "0").unwrap();
    let pavilion = session.design.tiers[1].angle_deg;
    assert!(pavilion == 0.0 && pavilion.is_sign_negative(), "{pavilion}");

    // Arithmetic that works out to zero is not a sign.
    session.set_tier_angle_from_text(0, "10 - 10").unwrap();
    let crown = session.design.tiers[0].angle_deg;
    assert!(crown == 0.0 && !crown.is_sign_negative(), "{crown}");

    // A typed minus sign is: the crown tier crosses to the culet side...
    session.set_tier_angle_from_text(0, "-0").unwrap();
    let culet = session.design.tiers[0].angle_deg;
    assert!(culet == 0.0 && culet.is_sign_negative(), "{culet}");
    // ...and a typed plus sign takes a pavilion tier across to the crown side.
    session.set_tier_angle_from_text(1, "+0").unwrap();
    let table = session.design.tiers[1].angle_deg;
    assert!(table == 0.0 && !table.is_sign_negative(), "{table}");
}

#[test]
fn inline_angle_text_with_a_negative_result_is_refused_on_either_block() {
    let mut session = session_with_two_tiers();
    seed_pending_notice(&mut session);
    let before = session_state(&session);
    for (index, text) in [
        (0, "-41"),
        (0, "-40.5"),
        (0, "C1 - 50"),
        (1, "C1 - 50"),
        (1, "-P1"),
        (1, "-40.5 + 0"),
    ] {
        assert_eq!(
            session.set_tier_angle_from_text(index, text).unwrap_err(),
            "Angle must be more than 0: the cell takes the angle without its sign. \
             Type -0 or +0 to move the tier to the other block.",
            "{index} {text}"
        );
        assert_eq!(session_state(&session), before);
    }
    assert_eq!(session.design.tiers[0].angle_deg, 41.0);
    assert_eq!(session.design.tiers[1].angle_deg, -41.0);
    for (index, text, expected) in [
        (0, "P1 - 2", 39.0),
        (1, " -40.5 ", -40.5),
        (1, "-4.1e1", -41.0),
    ] {
        assert!(matches!(
            session.set_tier_angle_from_text(index, text),
            Ok(InlineAngle::Applied(_))
        ));
        assert_eq!(session.design.tiers[index].angle_deg, expected, "{text}");
    }
}

#[test]
fn only_signed_zero_literals_change_the_inline_block() {
    let mut session = session_with_two_tiers();
    for (index, text, expected) in [
        (0, "-(41 - 41)", 0.0_f64),
        (1, "+41 - 41", -0.0),
        (0, "-1e-500", 0.0),
        (1, "+1e-500", -0.0),
        (0, " -0.00 ", -0.0),
        (1, "+0.0e2", 0.0),
    ] {
        session.set_tier_angle_from_text(index, text).unwrap();
        assert_eq!(
            session.design.tiers[index].angle_deg.to_bits(),
            expected.to_bits(),
            "{text}"
        );
    }
    assert_eq!(session.history().len_undo(), 4);
}

#[test]
fn the_inline_cell_copies_another_tiers_angle_by_name() {
    let mut session = session_with_two_tiers();
    session.design.tiers[1].angle_deg = -37.0;
    let original = session.design.clone();
    assert!(matches!(
        session.set_tier_angle_from_text(1, "C1"),
        Ok(InlineAngle::Applied(_))
    ));
    assert_eq!(session.design.tiers[1].angle_deg, -41.0);
    assert!(!session.is_driven(1));
    assert_eq!(session.history().len_undo(), 1);
    let before = session_state(&session);
    assert_eq!(
        session.set_tier_angle_from_text(1, "C1"),
        Ok(InlineAngle::NoChange)
    );
    assert_eq!(
        session.set_tier_angle_from_text(1, "Q9").unwrap_err(),
        "Angle 'Q9' cannot be calculated: there is no tier called 'Q9'."
    );
    assert_eq!(session_state(&session), before);
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, original);
    assert_eq!(session.design.tier_ids, original.tier_ids);
    assert_eq!(session.history().len_undo(), 0);
}

#[test]
fn inline_text_naming_a_shared_name_says_it_is_ambiguous() {
    let mut session = session_with_two_tiers();
    session.design.tiers[0].name = "C1/P1".into();
    session
        .design
        .tiers
        .push(tier("C2", 30.0, MeetConstraint::MeetExisting));
    session.design.ensure_tier_ids();
    let before = session_state(&session);
    for (text, reason) in [
        (
            "P1 - 2",
            "more than one tier is called 'P1' -- rename one of them first",
        ),
        (
            "P1",
            "more than one tier is called 'P1' -- rename one of them first",
        ),
        ("Q9 - 2", "there is no tier called 'Q9'"),
    ] {
        assert_eq!(
            session.set_tier_angle_from_text(2, text).unwrap_err(),
            format!("Angle '{text}' cannot be calculated: {reason}.")
        );
        assert_eq!(session_state(&session), before);
    }
}

fn session_with_padded_aliases() -> EditorSession {
    let mut session = session_with_two_tiers();
    session.design.tiers[0].name = "C1 / MAIN / Shared".into();
    session.design.tiers[1].name = " /  / ".into();
    session.design.tiers.push(tier(
        " C2 / Main / / M1 / Main Cut / Shared / ",
        35.0,
        MeetConstraint::ScaleReference(0.7),
    ));
    session
        .design
        .tiers
        .push(tier("C3", 30.0, MeetConstraint::MeetExisting));
    session.design.ensure_tier_ids();
    session
}

#[test]
fn padded_aliases_drive_the_same_tier_in_copies_previews_and_relations() {
    for name in ["Main", "M1", "m1", "[Main Cut]", "[main cut]"] {
        let mut session = session_with_padded_aliases();
        let original = session.design.clone();
        let driver = original.tier_ids[2];
        let follower = original.tier_ids[3];
        let relation = format!("={name} - 2");
        assert_eq!(relation_angle_deg(&session.design, &relation), Some(33.0));
        assert!(matches!(
            session.set_tier_angle_from_text(3, name),
            Ok(InlineAngle::Applied(_))
        ));
        assert_eq!(session.design.tiers[3].angle_deg, 35.0, "{name}");
        assert!(!session.is_driven(3));
        assert!(session.set_tier_relation(3, &relation).unwrap().is_some());
        assert_eq!(session.design.tiers[3].angle_deg, 33.0);
        assert_eq!(
            session.design.tier_relations[&follower].references(),
            BTreeSet::from([driver])
        );
        assert_eq!(session.design.tiers[..3], original.tiers[..3]);
        assert_eq!(session.design.tier_ids, original.tier_ids);

        // A row move changes the position of the driver, never its identity.
        session.move_tier(2, -1).unwrap().unwrap();
        assert_eq!(session.drivers_of(3), [1]);
        assert_eq!(session.design.tier_ids[1], driver);
        session.set_tier_angle_from_text(1, "39.5").unwrap();
        assert_eq!(session.design.tiers[1].name, original.tiers[2].name);
        assert_eq!(session.design.tiers[3].angle_deg, 37.5);
        assert_eq!(relation_angle_deg(&session.design, &relation), Some(37.5));
        assert_eq!(session.history().len_undo(), 4);

        session.undo().unwrap().unwrap();
        assert_eq!(session.design.tiers[1], original.tiers[2]);
        assert_eq!(session.design.tiers[3].angle_deg, 33.0);
        session.undo().unwrap().unwrap();
        assert_eq!(session.drivers_of(3), [2]);
        session.undo().unwrap().unwrap();
        assert!(!session.is_driven(3));
        assert_eq!(session.design.tiers[3].angle_deg, 35.0);
        session.undo().unwrap().unwrap();
        assert_eq!(session.design, original);
        assert_eq!(session.design.tier_ids, original.tier_ids);
    }
}

#[test]
fn unusable_aliases_give_no_preview_and_leave_the_session_untouched() {
    let mut session = session_with_padded_aliases();
    seed_pending_notice(&mut session);
    let before = session_state(&session);
    for (name, reason) in [
        (
            "Shared",
            "more than one tier is called 'Shared' -- rename one of them first",
        ),
        (
            "main",
            "more than one tier is called 'main' -- rename one of them first",
        ),
        ("Missing", "there is no tier called 'Missing'"),
    ] {
        let relation = format!("={name} - 2");
        assert_eq!(relation_angle_deg(&session.design, &relation), None);
        assert_eq!(
            session.set_tier_angle_from_text(3, name).unwrap_err(),
            format!("Angle '{name}' cannot be calculated: {reason}.")
        );
        let error = session.set_tier_relation(3, &relation).unwrap_err();
        assert!(error.to_string().contains(reason), "{error}");
        assert_eq!(session_state(&session), before);
    }
    assert_eq!(relation_angle_deg(&session.design, "=[/]"), None);
    assert!(session.set_tier_angle_from_text(3, "[/]").is_err());
    assert!(session.set_tier_angle_from_text(3, "=[/]").is_err());
    assert_eq!(session_state(&session), before);
}

fn session_with_concave_fixture() -> EditorSession {
    let design = pleochroma_cut_core::Design::concave_fixture();
    EditorSession::with_history(design, pleochroma_cut_core::History::default())
}

#[test]
fn concave_duplicate_remove_and_move_edit_only_the_concave_list() {
    let mut session = session_with_concave_fixture();
    let flat_before = session.design.tiers.clone();

    let outcome = session
        .duplicate_concave_tier(0)
        .unwrap()
        .expect("tier 0 exists");
    assert_eq!(outcome.new_index, 1);
    let copy_name = outcome.duplicate_label.clone();
    assert!(outcome.change.concave_count_changed());
    assert!(!outcome.change.tier_count_changed());
    assert_eq!(session.design.concave_tiers.len(), 3);
    assert_ne!(
        session.design.concave_tiers[1].name, session.design.concave_tiers[0].name,
        "the copy gets its own name"
    );

    let moved = session.move_concave_tier(1, 1).unwrap().expect("not last");
    assert_eq!(moved.target, 2);
    assert!(session.move_concave_tier(2, 1).unwrap().is_none());
    assert!(session.move_concave_tier(0, -1).unwrap().is_none());

    let removed = session.remove_concave_tier(2).unwrap().expect("exists");
    assert_eq!(removed.name, copy_name, "the moved copy is last");
    assert_eq!(removed.facet_count, 8);
    assert!(session.remove_concave_tier(9).unwrap().is_none());
    assert_eq!(session.design.tiers, flat_before);

    // Every step is one undo step.
    for _ in 0..3 {
        session.undo().unwrap();
    }
    assert_eq!(session.design.concave_tiers.len(), 2);
}

#[test]
fn the_concave_selection_follows_its_tier_and_clears_when_it_is_removed() {
    let mut session = session_with_concave_fixture();
    session.selected_concave = Some(1);
    session.duplicate_concave_tier(0).unwrap();
    assert_eq!(session.selected_concave, Some(2), "pushed down by the copy");
    session.move_concave_tier(2, -1).unwrap();
    assert_eq!(session.selected_concave, Some(1));
    session.remove_concave_tier(1).unwrap();
    assert_eq!(session.selected_concave, None);
}
