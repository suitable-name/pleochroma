//! Copy positions, naming, identities and depth rules.

use super::*;
use crate::test_support::{brilliant_session, girdle_main_corner, with_target};
use pleochroma::geometry::meet_solver::SolveStrategy;
use pleochroma_cut_core::TierTarget;
use pleochroma_formats::asc::is_asc_safe_tier_name;

#[test]
fn duplicate_inserts_after_the_source_with_a_counted_name() {
    let mut session = session_with_two_tiers();
    let outcome = session.duplicate_tier(0).unwrap().expect("tier 0 exists");
    assert_eq!(outcome.new_index, 1);
    assert_eq!(outcome.source_label, "C1");
    assert_eq!(outcome.duplicate_label, "C1 (2)");
    assert_eq!(session.design.tiers[1].name, "C1 (2)");
    assert!(session.design.tiers[1].imported_meet.is_none());
    assert_eq!(session.design.tiers.len(), 3);
    assert!(session.duplicate_tier(9).unwrap().is_none());
    // One undo step.
    session.undo().unwrap();
    assert_eq!(session.design.tiers.len(), 2);
}

#[test]
fn mirror_appends_the_negated_tier() {
    let mut session = session_with_two_tiers();
    let outcome = session
        .mirror_tier_to_other_block(0, "'")
        .unwrap()
        .expect("tier 0 exists");
    assert_eq!(outcome.new_index, 2);
    assert!(session.design.tiers[2].angle_deg < 0.0);
    assert_eq!(outcome.label, "C1'");
}

#[test]
fn mirroring_twice_never_repeats_a_name() {
    let mut session = session_with_two_tiers();
    let first = session.mirror_tier_to_other_block(0, "'").unwrap().unwrap();
    let second = session.mirror_tier_to_other_block(0, "'").unwrap().unwrap();
    assert_eq!(first.label, "C1'");
    assert_eq!(second.label, "C1'2");
    assert_eq!(session.design.tiers[second.new_index].name, "C1'2");
    // The label clashes case-insensitively with a tier that is only a token of a
    // multi-name too.
    session.design.tiers[0].name = "x/p1'".to_string();
    let third = session.mirror_tier_to_other_block(1, "'").unwrap().unwrap();
    assert_eq!(third.label, "P1'2");
}

#[test]
fn a_mirrored_name_is_whitespace_free_and_an_unnamed_source_gets_a_block_name() {
    let mut session = session_with_two_tiers();
    session.design.tiers[0].name = "Crown Main".to_string();
    let spaced = session
        .mirror_tier_to_other_block(0, " a b")
        .unwrap()
        .unwrap();
    assert_eq!(spaced.label, "Crown_Maina_b");
    assert!(is_asc_safe_tier_name(&spaced.label));

    session.design.tiers[1].name = String::new();
    let unnamed = session.mirror_tier_to_other_block(1, "'").unwrap().unwrap();
    assert_eq!(
        unnamed.label, "C1",
        "the mirror of a pavilion tier is a crown tier"
    );
    assert!(session.design.tiers[unnamed.new_index].angle_deg > 0.0);
}

#[test]
fn generate_appends_a_ladder_in_one_step() {
    let mut session = session_with_two_tiers();
    let series = session
        .generate_step_series("Step", "30", "2", 3, "0", "")
        .unwrap();
    assert_eq!((series.start_index, series.added), (2, 3));
    assert_eq!(session.design.tiers.len(), 5);
    assert_eq!(
        tier_names(&session),
        ["C1", "P1", "Step1", "Step2", "Step3"]
    );
    session.undo().unwrap();
    assert_eq!(session.design.tiers.len(), 2);
    assert!(
        session
            .generate_step_series("Step", "x", "2", 3, "0", "")
            .is_err()
    );
}

#[test]
fn a_second_ladder_with_the_same_prefix_continues_the_numbering() {
    let mut session = session_with_two_tiers();
    session
        .generate_step_series("Step", "30", "2", 2, "0", "")
        .unwrap();
    session
        .generate_step_series("step", "20", "2", 2, "0", "")
        .unwrap();
    assert_eq!(
        tier_names(&session),
        ["C1", "P1", "Step1", "Step2", "step3", "step4"]
    );
}

#[test]
fn a_blank_prefix_names_the_ladder_by_block() {
    let mut session = session_with_two_tiers();
    session
        .generate_step_series("", "30", "2", 2, "0", "")
        .unwrap();
    assert_eq!(tier_names(&session), ["C1", "P1", "C2", "C3"]);
}

#[test]
fn generate_refuses_a_runaway_count_and_bad_angles_without_touching_the_design() {
    let mut session = session_with_two_tiers();
    for count in [0, 65, i32::MAX] {
        let message = session
            .generate_step_series("Step", "30", "1", count, "0", "")
            .unwrap_err();
        assert!(message.contains("1 to 64"), "{message}");
    }
    // 80, 85, 90, 95: past a right angle.
    let past_ninety = session
        .generate_step_series("Step", "80", "5", 4, "0", "")
        .unwrap_err();
    assert!(past_ninety.contains("Tier 4"), "{past_ninety}");
    // -40, -10, +20: the third rung crosses into the crown block.
    let crossing = session
        .generate_step_series("Step", "-40", "30", 3, "0", "")
        .unwrap_err();
    assert!(crossing.contains("Tier 3"), "{crossing}");
    assert_eq!(session.design.tiers.len(), 2);
    assert_eq!(session.current_generation(), 0, "nothing was applied");
}

/// A depth target is resolved by a fixed point `mast = depth_mm / mm_per_unit(caliper width)`. A
/// mirrored copy cuts the OTHER block at the same depth, so at a depth as small as 1 mm (a mast of
/// 0.19 units) the pavilion facet and its crown twin both cut through the girdle: the caliper
/// width then follows the masts themselves, the fixed point runs to 0 and the stone collapses
/// (`CannotMeasure`). That is the target being unsatisfiable, not the mirror being wrong. The
/// mirror variant therefore asks for a depth (3 mm, a mast of about 0.92) at which both facets
/// clear the girdle and the width stays the girdle's; the duplicate keeps 1 mm, where both copies
/// are on one side and nothing collapses. At 3 mm both depth tiers need a seeded mast: both start
/// unseeded at `0.0`, as two opposite planes through the axis, so the first turn cannot measure;
/// cut-core `settle_turns` (`reseed_unseeded_depth_twins`) reseeds them, and this test covers it.
fn depth_for(mirror: bool) -> f64 {
    if mirror { 3.0 } else { 1.0 }
}

fn check_target_copy(mirror: bool) {
    let depth = depth_for(mirror);
    let mut session = brilliant_session();
    with_target(&mut session, 6, TierTarget::DepthMm(depth));
    session.design.tiers[6].imported_meet = Some(MeetConstraint::MeetExisting);
    let ids = session.design.tier_ids.clone();
    let source = session.design.tiers[6].clone();
    let at = if mirror {
        let copy = session.mirror_tier_to_other_block(6, "'").unwrap().unwrap();
        assert_eq!(copy.new_index, 8);
        copy.new_index
    } else {
        let copy = session.duplicate_tier(6).unwrap().unwrap();
        assert_eq!(copy.new_index, 7);
        assert!(session.design.tiers[7].imported_meet.is_none());
        copy.new_index
    };
    let copy_id = session.design.tier_id_at(at).unwrap();
    assert!(!ids.contains(&copy_id));
    let check = |session: &EditorSession| {
        let design = &session.design;
        assert_eq!(design.tiers.len(), 9);
        assert_eq!(design.tiers[6], source);
        assert_eq!(design.tier_id_at(at), Some(copy_id));
        for (index, id) in ids.iter().enumerate() {
            assert_eq!(
                design.tier_id_at(index + usize::from(index >= at)),
                Some(*id)
            );
        }
        let solved = design.solve().unwrap();
        for index in [6, at] {
            assert_eq!(design.tier_target(index), Some(TierTarget::DepthMm(depth)));
            assert!(!matches!(solved[index].strategy, SolveStrategy::Failed));
            assert!(solved[index].mast.is_finite() && solved[index].mast.abs() > 1e-9);
        }
        if !mirror {
            assert!((solved[6].mast - solved[7].mast).abs() < 1e-9);
        }
    };
    check(&session);
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design.tiers.len(), 8);
    assert_eq!(session.design.tier_ids, ids);
    assert_eq!(
        session.design.tier_target(6),
        Some(TierTarget::DepthMm(depth))
    );
    assert!(!session.design.tier_targets.contains_key(&copy_id));
    assert!(!session.history.can_undo());
    assert!(session.redo().unwrap().is_some());
    check(&session);
}

#[test]
fn a_duplicate_of_a_depth_target_tier_keeps_its_target_and_its_depth() {
    check_target_copy(false);
}

#[test]
fn a_mirror_of_a_depth_target_tier_keeps_its_target() {
    check_target_copy(true);
}

#[test]
fn a_duplicate_is_free_of_the_relation_and_the_pick_of_its_source() {
    for (picked, driven) in [(true, false), (false, true), (true, true)] {
        for mirror in [false, true] {
            check_independent_copy(picked, driven, mirror);
        }
    }
}

fn check_independent_copy(picked: bool, driven: bool, mirror: bool) {
    let mut session = brilliant_session();
    session.design.tiers[5].name = "P1".to_string();
    let corner = girdle_main_corner(&session);
    if picked {
        assert!(session.pick_meet_corner(6, &corner).unwrap().is_some());
    }
    if driven {
        session.set_tier_relation(6, "P1 + 2").unwrap().unwrap();
    }
    let relation = session.design.tier_relation(6).cloned();
    assert_eq!(relation.is_some(), driven);
    let source_angle = session.design.tiers[6].angle_deg;
    let copy = if mirror {
        session
            .mirror_tier_to_other_block(6, "'")
            .unwrap()
            .unwrap()
            .new_index
    } else {
        session.duplicate_tier(6).unwrap().unwrap().new_index
    };
    let expected = if mirror { -source_angle } else { source_angle };
    assert_eq!(session.design.tiers[copy].angle_deg, expected);
    assert!(session.design.tier_relation(copy).is_none());
    assert_eq!(session.design.tier_meet_pick(copy), None);
    assert_eq!(session.design.tier_relation(6), relation.as_ref());
    assert_eq!(
        session.design.tier_meet_pick(6),
        picked.then_some(&corner.pick)
    );
    session.undo().unwrap();
    assert_eq!(session.design.tiers.len(), 8);
    session.redo().unwrap();
    assert!(session.design.tier_relation(copy).is_none());
    assert_eq!(session.design.tier_meet_pick(copy), None);
    assert_eq!(session.design.tier_relation(6), relation.as_ref());
    assert_eq!(
        session.design.tier_meet_pick(6),
        picked.then_some(&corner.pick)
    );
}

fn check_refusal(
    mut session: EditorSession,
    index: usize,
    expected: &MirrorTierError,
    message: &str,
) {
    session.multi_selected.extend([0, 4, 6]);
    let selected = session.multi_selected.clone();
    let generation = session.current_generation();
    let ids = session.design.tier_ids.clone();
    let tiers = session.design.tiers.clone();
    let targets = session.design.tier_targets.clone();
    let next = session.design.peek_next_tier_id();
    assert!(!session.can_mirror_tier(index));
    let error = session.mirror_tier_to_other_block(index, "'").unwrap_err();
    assert_eq!(error, *expected);
    assert_eq!(error.to_string(), message);
    assert_eq!(session.design.tiers, tiers);
    assert_eq!(session.design.tier_ids, ids);
    assert_eq!(session.design.peek_next_tier_id(), next);
    assert_eq!(session.design.tier_targets, targets);
    assert_eq!(session.current_generation(), generation);
    assert_eq!(session.multi_selected, selected);
    assert!(!session.history.can_undo());
    assert!(!session.history.can_redo());
}

#[test]
fn a_mirror_of_a_table_width_tier_is_refused() {
    for target in [
        TierTarget::TableWidthMm(3.2),
        TierTarget::TableWidthRatio(0.55),
    ] {
        let mut session = brilliant_session();
        with_target(&mut session, 0, target);
        session.design.tiers[0].name = "Table".to_string();
        check_refusal(
            session,
            0,
            &MirrorTierError::TableTarget {
                label: "Table".to_string(),
            },
            "Table sets the table width, which only the crown has. Give it another depth rule before you mirror it.",
        );
    }
}

#[test]
fn mirroring_a_girdle_tier_is_refused() {
    for angle in [90.0, -90.0, 89.999_99, -89.999_99] {
        let mut session = brilliant_session();
        session.design.tiers[4].angle_deg = angle;
        assert!(session.can_mirror_tier(5));
        check_refusal(
            session,
            4,
            &MirrorTierError::NoOtherBlock {
                label: "Girdle".to_string(),
            },
            "Girdle is a girdle tier, so it has no other block to mirror to.",
        );
    }
    let mut session = brilliant_session();
    assert!(!session.can_mirror_tier(8));
    assert_eq!(session.mirror_tier_to_other_block(8, "'"), Ok(None));
    assert_eq!(session.current_generation(), 0);
    session.design.tiers[4].angle_deg = 89.999;
    assert!(session.can_mirror_tier(4));
    assert_eq!(
        session
            .mirror_tier_to_other_block(4, "'")
            .unwrap()
            .unwrap()
            .new_index,
        8
    );
    assert_eq!(session.design.tiers[8].angle_deg, -89.999);
}

#[test]
fn a_mirror_edit_error_keeps_its_cause() {
    use std::error::Error;
    let cause = EditError::at(9, 8);
    let failure = MirrorTierError::from(cause.clone());
    assert_eq!(
        failure.to_string(),
        "Tier 10 is out of range: the design has 8 tiers."
    );
    assert_eq!(
        cause.to_string(),
        "tier index 9 out of range (the design has 8 tier(s))"
    );
    assert_eq!(
        failure.source().unwrap().downcast_ref::<EditError>(),
        Some(&cause)
    );
}

#[test]
fn a_mirror_refusal_names_a_blank_or_legacy_tier_by_its_table_code() {
    for name in [" ", "A"] {
        let mut session = brilliant_session();
        session.design.tiers[4].name = name.to_string();
        check_refusal(
            session,
            4,
            &MirrorTierError::NoOtherBlock {
                label: "G1".to_string(),
            },
            "G1 is a girdle tier, so it has no other block to mirror to.",
        );
    }
}

fn assert_form_accepts_name(design: &Design, at: usize) {
    use crate::{
        loading::{TierFormFields, parse_tier_form},
        tier_save::{other_tier_names_excluding, tier_save_edit},
        view_model::rows::tier_items_stale,
    };

    let row = &design.tiers[at];
    let displayed = &tier_items_stale(design, design.effective_refractive_index())[at];
    let parsed = parse_tier_form(TierFormFields {
        angle: &row.angle_deg.to_string(),
        constraint_kind: displayed.constraint_kind,
        constraint_text: &displayed.constraint_text,
        name: &displayed.name,
        indices: &displayed.indices_full,
        gear_teeth_abs: design.meta.gear_teeth_abs(),
        imported_meet: row.imported_meet.clone(),
        original_notes: row.original_notes.clone(),
        other_tier_names: other_tier_names_excluding(design, displayed.index),
    })
    .unwrap();
    assert_eq!(parsed.name, row.name);
    assert_eq!(
        tier_save_edit(design, displayed.index, parsed, None)
            .unwrap()
            .0,
        at
    );
}

#[test]
fn a_duplicated_multi_name_tier_shares_no_name() {
    let mut session = session_with_two_tiers();
    session.design.tiers[1].name = "P1/P2".into();
    let original = session.design.clone();
    let outcome = session.duplicate_tier(1).unwrap().unwrap();
    assert_eq!(outcome.source_label, "P1/P2");
    assert_eq!(outcome.duplicate_label, "P1 (2)/P2 (2)");
    assert!(!crate::loading::name_collides(
        &session.design.tiers[2].name,
        &[outcome.source_label]
    ));
    for name in ["P1", "P2"] {
        assert_eq!(session.design.tier_position_by_name(name).unwrap(), 1);
    }
    assert_form_accepts_name(&session.design, 1);
    assert_form_accepts_name(&session.design, 2);
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design, original);
    assert_eq!(session.design.tier_ids, original.tier_ids);
    assert!(!session.history.can_undo());
}

#[test]
fn generated_names_skip_concave_tier_names() {
    let mut session = session_with_concave_fixture();
    session.design.tiers = vec![
        // The fixture's gear has 16 teeth: the indices are positions on it.
        crate::test_support::tier_with_indices(
            "",
            37.0,
            &[0.0, 4.0, 8.0, 12.0],
            MeetConstraint::ScaleReference(0.55),
        ),
        crate::test_support::tier_with_indices(
            " Base / c3 / Step3 / ",
            -41.0,
            &[0.0, 4.0, 8.0, 12.0],
            MeetConstraint::ScaleReference(0.6),
        ),
    ];
    // The fixture's longer id list is cut to the two tiers first: the capacity check refuses a
    // design with more flat ids than flat tiers.
    session.design.tier_ids.truncate(session.design.tiers.len());
    session.design.ensure_tier_ids();
    session.design.concave_tiers[0].name = " c2 ".into();
    session.design.concave_tiers[1].name = " Step1 ".into();
    let original = session.design.clone();
    for (prefix, expected) in [("", ["C4", "C5"]), ("Step", ["Step2", "Step4"])] {
        let series = session
            .generate_step_series(prefix, "40", "2", 2, "0 12", "")
            .unwrap();
        assert_eq!(&tier_names(&session)[series.start_index..], &expected);
        for at in series.start_index..session.design.tiers.len() {
            assert_form_accepts_name(&session.design, at);
        }
        session.undo().unwrap().unwrap();
        assert_eq!(session.design, original);
    }
    session.design.concave_tiers[0].name = " bAse (2) ".into();
    session.design.concave_tiers[1].name = " STEp3' ".into();
    let original = session.design.clone();
    let duplicate = session.duplicate_tier(1).unwrap().unwrap();
    assert_eq!(duplicate.duplicate_label, "Base (3)/c3 (3)/Step3 (3)");
    assert_form_accepts_name(&session.design, duplicate.new_index);
    session.undo().unwrap().unwrap();
    let mirror = session.mirror_tier_to_other_block(1, "'").unwrap().unwrap();
    assert_eq!(mirror.label, "Base'2/c3'2/Step3'2");
    assert_form_accepts_name(&session.design, mirror.new_index);
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, original);
}

#[test]
fn blank_and_legacy_duplicates_reserve_the_shown_code() {
    for old in ["", "A"] {
        let mut session = session_with_two_tiers();
        session.design.tiers[0].name = old.into();
        let original = session.design.clone();
        let copy = session.duplicate_tier(0).unwrap().unwrap();
        assert_eq!(copy.source_label, "C1");
        assert_eq!(copy.duplicate_label, "C2");
        assert_form_accepts_name(&session.design, copy.new_index);
        session.undo().unwrap().unwrap();
        assert_eq!(session.design, original);

        let detach = session.toggle_detach(0).unwrap().unwrap();
        assert_eq!(detach.label, "tier 1 (C1)");
        session.undo().unwrap().unwrap();
        assert_eq!(session.remove_tier(0).unwrap().name, "C1");
        session.undo().unwrap().unwrap();
        assert_eq!(session.design, original);

        session.design.tiers[1].name = "Other / c2".into();
        assert_eq!(
            session.duplicate_tier(0).unwrap().unwrap().duplicate_label,
            "C3"
        );
    }
}

#[test]
fn a_removal_refusal_shows_a_dependants_row_and_code() {
    let mut session = session_with_two_tiers();
    session.design.tiers.push(tier("", 36.0, named(&["C1"])));
    session.design.ensure_tier_ids();
    assert_eq!(
        session.remove_tier(0).unwrap_err().to_string(),
        "Cannot remove C1: still named as a meet target by tier 3 (C2). Change those tiers first, \
         or confirm the removal to clear the references."
    );
}

#[test]
fn concave_duplicates_respect_flat_tokens_and_leave_an_unnamed_copy_blank() {
    let mut session = session_with_concave_fixture();
    session.design.tiers[0].name = " X / groove (2) / ".into();
    session.design.concave_tiers[1].name = " GROOVE (3) ".into();
    let original = session.design.clone();
    let copy = session.duplicate_concave_tier(0).unwrap().unwrap();
    assert_eq!(copy.duplicate_label, "Groove (4)");
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, original);
    session.design.concave_tiers[0].name.clear();
    let blank = session.duplicate_concave_tier(0).unwrap().unwrap();
    assert_eq!(blank.source_label, "P3");
    assert_eq!(blank.duplicate_label, "");
    assert_eq!(session.design.concave_tiers[blank.new_index].name, "");
}

fn session_with_named_meets(entries: &[&str]) -> EditorSession {
    let mut session = session_with_two_tiers();
    session.design.tiers.extend([
        tier("Girdle", 90.0, MeetConstraint::ScaleReference(0.95)),
        tier("C2", 35.0, named(entries)),
    ]);
    session.design.tiers[3].detached.push(24.0);
    session.design.ensure_tier_ids();
    session
}

#[test]
fn a_mirror_meets_the_mirror_images_of_its_sources_meets() {
    for has_partner in [true, false] {
        let mut session = session_with_named_meets(&["C1", "Girdle"]);
        if has_partner {
            session.design.tiers[1].indices.reverse();
        } else {
            session.design.tiers.remove(1);
            session.design.tier_ids.remove(1);
        }
        let original = session.design.clone();
        let at = original.tiers.len();
        let source = &original.tiers[at - 1];
        let copy = session
            .mirror_tier_to_other_block(at - 1, "'")
            .unwrap()
            .unwrap();
        let mirrored = &session.design.tiers[at];
        assert_eq!(copy.new_index, at);
        assert_eq!(mirrored.indices, source.indices);
        assert_eq!(mirrored.detached, source.detached);
        assert_eq!(mirrored.angle_deg, -35.0);
        assert_eq!(session.design.tiers[..at], original.tiers);
        if has_partner {
            assert_eq!(mirrored.constraint, named(&["P1", "Girdle"]));
            assert_eq!(mirrored.meet_target_indices(&session.design.tiers), [1, 2]);
            assert_eq!(copy.dropped_meets, [] as [String; 0]);
            assert_eq!(copy.sentence(), "Mirrored as C2'.");
            assert!(!copy.lost_meets());
        } else {
            assert_eq!(mirrored.constraint, named(&["Girdle"]));
            assert_eq!(mirrored.meet_target_indices(&session.design.tiers), [1]);
            assert_eq!(copy.dropped_meets, ["C1"]);
            assert_eq!(
                copy.sentence(),
                "Mirrored as C2'. Dropped unmatched meets (C1). The copy meets Girdle."
            );
            assert!(copy.lost_meets());
        }
        let after = session.design.clone();
        session.undo().unwrap().unwrap();
        assert_eq!(session.design, original);
        assert_eq!(session.design.tier_ids, original.tier_ids);
        assert!(!session.history.can_undo());
        session.redo().unwrap().unwrap();
        assert_eq!(session.design, after);
        assert_eq!(session.design.tier_ids, after.tier_ids);
    }
}

#[test]
fn a_mirror_needs_one_exact_partner_and_a_usable_name() {
    for trouble in [
        "indices",
        "angle",
        "partners",
        "blank",
        "source",
        "destination",
    ] {
        let mut session = session_with_named_meets(&["C1"]);
        let tiers = &mut session.design.tiers;
        match trouble {
            "indices" => tiers[1].indices[0] = 0.000_001,
            "angle" => tiers[1].angle_deg = (-41.0_f64).next_up(),
            "partners" => tiers.push(tier("Other", -41.0, MeetConstraint::MeetExisting)),
            "blank" => tiers[1].name = " / ".into(),
            "source" => tiers[2].name = "Other / C1".into(),
            "destination" => tiers[2].name = "P1".into(),
            _ => unreachable!(),
        }
        session.design.ensure_tier_ids();
        let copy = session.mirror_tier_to_other_block(3, "'").unwrap().unwrap();
        assert_eq!(copy.dropped_meets, ["C1"], "{trouble}");
        assert_eq!(
            session.design.tiers[copy.new_index].constraint,
            MeetConstraint::MeetExisting
        );
        assert_eq!(
            copy.sentence(),
            "Mirrored as C2'. Dropped unmatched meets (C1). The copy meets the nearest existing vertex."
        );
    }
}

#[test]
fn a_mirror_preserves_the_order_of_usable_parts_and_reports_missing_parts() {
    let mut session = session_with_named_meets(&["Girdle-Main-Z9", "C1", "Girdle", "Z9"]);
    session.design.tiers[0].name = "C1/Main".into();
    session.design.tiers[1].name = "Taken/P1".into();
    session.design.tiers[2].name = "Girdle/Taken".into();
    let copy = session.mirror_tier_to_other_block(3, "'").unwrap().unwrap();
    assert_eq!(copy.kept_meets, ["Girdle", "P1"]);
    assert_eq!(copy.dropped_meets, ["Z9"]);
    assert_eq!(session.design.tiers[4].constraint, named(&["Girdle", "P1"]));
    assert_eq!(
        copy.sentence(),
        "Mirrored as C2'. Dropped unmatched meets (Z9). The copy meets Girdle, P1."
    );
}

#[test]
fn a_mirror_of_a_literal_hyphenated_name_uses_the_stored_padded_partner() {
    let mut session = session_with_named_meets(&[" Main-Cut / c1 "]);
    session.design.tiers[0].name = " C1 / Main-Cut / ".into();
    session.design.tiers[1].name = " Pavilion Main / / ".into();
    let before = session.design.clone();
    let copy = session.mirror_tier_to_other_block(3, "'").unwrap().unwrap();
    assert_eq!(copy.dropped_meets, [] as [String; 0]);
    assert_eq!(copy.kept_meets.len(), 1);
    assert_eq!(copy.kept_meets[0].trim(), "Pavilion Main");
    assert_eq!(
        session.design.tiers[4].meet_target_indices(&session.design.tiers),
        [1]
    );
    assert_eq!(session.design.tiers[..4], before.tiers);
}

#[test]
fn a_mirror_distinguishes_table_and_culet_by_the_sign_bit() {
    let mut session = session_with_named_meets(&["Table"]);
    session.design.tiers[0] = tier("Table", 0.0, MeetConstraint::ScaleReference(0.5));
    session.design.tiers[1] = tier("Culet", -0.0, MeetConstraint::ScaleReference(0.5));
    session
        .design
        .tiers
        .push(tier("Same", 0.0, MeetConstraint::ScaleReference(0.6)));
    session.design.ensure_tier_ids();
    let copy = session.mirror_tier_to_other_block(3, "'").unwrap().unwrap();
    assert_eq!(copy.kept_meets, ["Culet"]);
    assert_eq!(
        session.design.tiers[copy.new_index].meet_target_indices(&session.design.tiers),
        [1]
    );
}

#[test]
fn a_mirror_preserves_plain_rules_and_ignores_meets_overridden_by_a_target() {
    for rule in [
        MeetConstraint::MeetExisting,
        MeetConstraint::ScaleReference(0.7),
    ] {
        let mut session = session_with_two_tiers();
        session.design.tiers[0].constraint = rule.clone();
        let copy = session.mirror_tier_to_other_block(0, "'").unwrap().unwrap();
        assert_eq!(session.design.tiers[2].constraint, rule);
        assert!(copy.kept_meets.is_empty() && copy.dropped_meets.is_empty());
        assert!(!copy.lost_meets());
    }
    let mut session = session_with_named_meets(&["Missing"]);
    with_target(&mut session, 3, TierTarget::DepthMm(1.0));
    session.design.tiers[3].constraint = named(&["Missing"]);
    let copy = session.mirror_tier_to_other_block(3, "'").unwrap().unwrap();
    assert_eq!(
        session.design.tier_target(4),
        Some(TierTarget::DepthMm(1.0))
    );
    assert!(copy.kept_meets.is_empty() && copy.dropped_meets.is_empty());
    assert_eq!(copy.sentence(), "Mirrored as C2'.");
    assert!(!copy.lost_meets());
}

#[test]
fn a_duplicate_reserves_existing_codes_before_and_after_insertion() {
    let mut session = session_with_two_tiers();
    session.design.tiers[0].name.clear();
    session.design.tiers[1] = tier("", 34.0, MeetConstraint::ScaleReference(0.7));
    let before = session.design.clone();
    assert_eq!(shown_tier_name(&before, 0), "C1");
    assert_eq!(shown_tier_name(&before, 1), "C2");
    let copy = session.duplicate_tier(0).unwrap().unwrap();
    assert_eq!(copy.duplicate_label, "C4");
    assert_eq!(shown_tier_name(&session.design, 2), "C3");
    assert_form_accepts_name(&session.design, copy.new_index);
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, before);
}

#[test]
fn a_slash_in_a_concave_label_stays_literal_in_copies_and_flat_forms() {
    let mut session = session_with_concave_fixture();
    session.design.concave_tiers[0].name = " Groove/Arc ".into();
    session.design.concave_tiers[1].name = " arc (2) ".into();
    let before = session.design.clone();
    let copy = session.duplicate_concave_tier(0).unwrap().unwrap();
    assert_eq!(copy.duplicate_label, "Groove/Arc (2)");
    assert_eq!(session.design.concave_tiers[0].name, " Groove/Arc ");
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, before);

    session.design.concave_tiers[0].name = "Groove/Arc (2)".into();
    session.design.concave_tiers[1].name = " groove/ARC (3) ".into();
    let copy = session.duplicate_concave_tier(0).unwrap().unwrap();
    assert_eq!(copy.duplicate_label, "Groove/Arc (4)");
    session.undo().unwrap().unwrap();

    session.design.concave_tiers[0].name = " Groove/Arc1 ".into();
    session.design.concave_tiers[1].name = " Groove/Arc2 ".into();
    let reserved = crate::tier_save::names_in_use(&session.design);
    assert!(reserved.iter().any(|name| name == "Groove/Arc1"));
    let series = session
        .generate_step_series("Arc", "40", "2", 2, "0 12", "")
        .unwrap();
    assert_eq!(
        &tier_names(&session)[series.start_index..],
        &["Arc1", "Arc2"]
    );
    assert_form_accepts_name(&session.design, series.start_index);
    assert_form_accepts_name(&session.design, series.start_index + 1);
}

#[test]
fn a_mirrored_name_cannot_steal_a_shared_girdle_alias() {
    let mut session = session_with_named_meets(&["G1"]);
    session.design.tiers[2].name = "Rim".into();
    session.design.tiers[3].name = "G".into();
    assert_eq!(
        session.design.tiers[3].meet_target_indices(&session.design.tiers),
        [2]
    );
    let copy = session.mirror_tier_to_other_block(3, "1").unwrap().unwrap();
    assert_eq!(copy.label, "G12");
    assert_eq!(copy.kept_meets, ["G1"]);
    for at in [3, copy.new_index] {
        assert_eq!(
            session.design.tiers[at].meet_target_indices(&session.design.tiers),
            [2]
        );
    }
}
