use super::*;
use crate::{
    EditorSession,
    test_support::{brilliant_session, girdle_main_corner, named, tier_with_indices},
};
use pleochroma_cut_core::compute_tier_labels;

mod relations;
mod tail;
mod unchanged;

pub(super) fn tier(name: &str) -> ConstraintTier {
    tier_with_indices(name, -40.0, &[0.0], MeetConstraint::MeetExisting)
}

#[test]
fn other_tier_names_skips_only_the_excluded_row() {
    let mut design = EditorSession::fresh().design;
    design.tiers = vec![tier("P1"), tier("P2/P3"), tier("C1")];
    design.ensure_tier_ids();
    assert_eq!(
        other_tier_names_excluding(&design, 1),
        vec!["P1".to_string(), "C1".to_string()]
    );
    assert_eq!(other_tier_names_excluding(&design, -1).len(), 4);
}

#[test]
fn concave_names_are_reserved_in_the_flat_form() {
    let design = pleochroma_cut_core::Design::concave_fixture();
    let names = other_tier_names_excluding(&design, 0);
    assert!(names.iter().any(|i| i == "Groove"));
    assert!(names.iter().any(|i| i == "Dimple"));
    // The builder tries the edit before offering it to the caller.
    let mut renamed = design.tiers[0].clone();
    renamed.name = "Groove".to_string();
    assert!(matches!(
        tier_save_edit(&design, 0, renamed, None),
        Err(MeetPlanError::Edit(_))
    ));
}

#[test]
fn a_plain_angle_goes_to_the_side_the_name_says() {
    let design = EditorSession::fresh().design;
    let prepared = |angle: &str, name: &str| {
        prepare_tier_form(
            &design,
            TierFormInput {
                index: -1,
                angle,
                constraint_kind: 2,
                constraint_text: "0.7",
                name,
                indices: "0:12:96",
            },
        )
        .unwrap()
        .tier
    };
    let first = prepared("40", "Pavilion Main");
    assert_eq!(first.angle_deg.to_bits(), (-40.0_f64).to_bits());
    assert_eq!(
        first.indices,
        [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0]
    );
    let typed_signed = prepared("-40", "Pavilion Main");
    assert_eq!(typed_signed.angle_deg.to_bits(), (-40.0_f64).to_bits());
    let crown = prepared("40", "Crown Main");
    assert_eq!(crown.angle_deg.to_bits(), 40.0_f64.to_bits());
    let zero = prepared("0", "P9");
    assert!(zero.angle_deg.is_sign_negative());
    assert_eq!(zero.angle_deg.to_bits(), (-0.0_f64).to_bits());
}

#[test]
fn a_new_tier_goes_after_the_selection_or_at_the_end() {
    let mut design = EditorSession::fresh().design;
    design.tiers = vec![tier("P1"), tier("P2"), tier("C1")];
    design.ensure_tier_ids();
    let (at, _) = tier_save_edit(&design, -1, tier("N"), Some(0)).unwrap();
    assert_eq!(at, 1);
    let (at, _) = tier_save_edit(&design, -1, tier("N"), None).unwrap();
    assert_eq!(at, 3);
    let (at, _) = tier_save_edit(&design, -1, tier("N"), Some(9)).unwrap();
    assert_eq!(at, 3);
    let (at, edit) = tier_save_edit(&design, 2, tier("N"), Some(0)).unwrap();
    assert_eq!(at, 2);
    assert!(matches!(edit, Edit::ModifyTier { index: 2, .. }));
}

/// P1 pinned at 0.5, P2 meeting it by a differently-cased name, C1 meeting nothing.
fn session_with_a_dependant() -> EditorSession {
    let mut session = EditorSession::fresh();
    let mut p1 = tier("P1");
    p1.constraint = MeetConstraint::ScaleReference(0.5);
    let mut p2 = tier("P2");
    p2.constraint = named(&["p1"]);
    for (index, t) in [p1, p2, tier("C1")].into_iter().enumerate() {
        session.apply(Edit::AddTier { index, tier: t }).unwrap();
    }
    session
}

#[test]
fn renaming_a_tier_rewrites_the_tiers_meeting_it_in_one_undo_step() {
    let mut session = session_with_a_dependant();
    let mut renamed = session.design.tiers[0].clone();
    renamed.name = "Main".to_string();
    let (at, edit) = tier_save_edit(&session.design, 0, renamed, None).unwrap();
    assert_eq!(at, 0);
    assert!(matches!(&edit, Edit::Batch(steps) if steps.len() == 2));
    session.apply(edit).unwrap();
    assert_eq!(session.design.tiers[0].name, "Main");
    assert_eq!(
        session.design.tiers[1].constraint,
        MeetConstraint::MeetNamed(vec!["Main".to_string()])
    );
    session.undo().unwrap();
    assert_eq!(session.design.tiers[0].name, "P1");
    assert_eq!(
        session.design.tiers[1].constraint,
        MeetConstraint::MeetNamed(vec!["p1".to_string()])
    );
}

#[test]
fn a_save_that_keeps_the_name_stays_a_plain_modify() {
    let session = session_with_a_dependant();
    let mut steeper = session.design.tiers[0].clone();
    steeper.angle_deg = -41.0;
    let (_, edit) = tier_save_edit(&session.design, 0, steeper, None).unwrap();
    assert!(matches!(edit, Edit::ModifyTier { index: 0, .. }));
    // Renaming a tier nobody meets is plain too.
    let mut other = session.design.tiers[2].clone();
    other.name = "Q".to_string();
    let (_, edit) = tier_save_edit(&session.design, 2, other, None).unwrap();
    assert!(matches!(edit, Edit::ModifyTier { index: 2, .. }));
}

#[test]
fn leaving_a_met_tier_unnamed_is_blocked_with_the_dependants_named() {
    let mut session = session_with_a_dependant();
    let message = unnaming_blocked_message(&session.design, 0, "  ").expect("P2 meets P1");
    assert_eq!(
        message,
        "Cannot clear the name 'P1': P2 meets it by name. Change that tier first."
    );
    session.design.tiers[2].constraint = named(&["P1"]);
    assert_eq!(
        unnaming_blocked_message(&session.design, 0, "/").as_deref(),
        Some("Cannot clear the name 'P1': P2, C1 meet it by name. Change those tiers first.")
    );
    assert!(unnaming_blocked_message(&session.design, 0, "Main").is_none());
    assert!(unnaming_blocked_message(&session.design, 1, "").is_none());
    assert!(unnaming_blocked_message(&session.design, -1, "").is_none());
    assert!(unnaming_blocked_message(&session.design, 9, "").is_none());
}

#[test]
fn a_target_wraps_the_edit_in_a_batch_and_a_plain_save_leaves_it_alone() {
    let mut design = EditorSession::fresh().design;
    design.tiers = vec![tier("P1")];
    design.ensure_tier_ids();
    design.girdle_diameter_mm = Some(6.5);
    let (_, plain) = tier_save_edit_with_target(&design, 0, tier("P1"), None, None).unwrap();
    assert!(matches!(plain, Edit::ModifyTier { .. }));
    let (_, with) =
        tier_save_edit_with_target(&design, 0, tier("P1"), Some(TierTarget::DepthMm(2.0)), None)
            .unwrap();
    assert!(matches!(&with, Edit::Batch(edits) if edits.len() == 2));
    design.apply_edit(with).unwrap();
    assert_eq!(
        design.tiers[0].constraint,
        MeetConstraint::ScaleReference(0.0)
    );
    assert_eq!(design.tier_target(0), Some(TierTarget::DepthMm(2.0)));
}

#[test]
fn a_concave_name_clash_names_the_field_in_every_app() {
    let design = pleochroma_cut_core::Design::concave_fixture();
    // A new tier cannot take a concave name, in any case ...
    let clash = concave_name_clash(&design, None, " groove ").expect("Groove exists");
    assert_eq!(clash.field, crate::loading::FormField::Name);
    assert_eq!(
        clash.message,
        "Name: Another tier is already named 'Groove' -- facet names must be unique so the \
         cutting sheet and cutting mode can tell the tiers apart."
    );
    // ... nor a flat one (the fixture's flat tiers are unnamed, so name one).
    let mut named = design.clone();
    named.tiers[1].name = "P1".to_owned();
    assert!(concave_name_clash(&named, None, "p1").is_some());
    // The tier being edited may keep its own name; the other tier's name is taken.
    assert_eq!(concave_name_clash(&design, Some(0), "Groove"), None);
    assert!(concave_name_clash(&design, Some(0), "Dimple").is_some());
    // A free name and a blank one are fine.
    assert_eq!(concave_name_clash(&design, None, "Fresh"), None);
    assert_eq!(concave_name_clash(&design, None, "  "), None);
}

/// The standard round brilliant with its lower girdle (tier 6) cut to the corner of the
/// girdle and the pavilion mains.
fn picked_session() -> EditorSession {
    let mut session = brilliant_session();
    let corner = girdle_main_corner(&session);
    session
        .pick_meet_corner(6, &corner)
        .expect("the corner can be picked")
        .expect("the first pick makes an edit");
    session
}

#[test]
fn a_save_that_changes_the_meets_clears_the_pick_in_the_same_undo_step() {
    let mut session = picked_session();
    let named = session.design.tiers[6].constraint.clone();
    let mut changed = session.design.tiers[6].clone();
    changed.constraint = MeetConstraint::MeetNamed(vec!["Girdle".to_string()]);

    let (at, edit) = tier_save_edit(&session.design, 6, changed, None).unwrap();
    assert_eq!(at, 6);
    assert!(
        matches!(
            &edit,
            Edit::Batch(steps)
                if matches!(steps.last(), Some(Edit::SetTierMeetPick { index: 6, pick: None }))
        ),
        "{edit:?}"
    );
    session.apply(edit).unwrap();
    assert!(session.design.tier_meet_pick(6).is_none());
    assert_eq!(
        session.design.tiers[6].constraint,
        MeetConstraint::MeetNamed(vec!["Girdle".to_string()])
    );

    session.undo().unwrap();
    assert!(session.design.tier_meet_pick(6).is_some());
    assert_eq!(session.design.tiers[6].constraint, named);
}

#[test]
fn a_save_that_keeps_the_meets_keeps_the_pick() {
    let mut session = picked_session();
    let mut steeper = session.design.tiers[6].clone();
    steeper.angle_deg += 0.1;
    let (_, edit) = tier_save_edit(&session.design, 6, steeper, None).unwrap();
    assert!(
        matches!(edit, Edit::ModifyTier { index: 6, .. }),
        "{edit:?}"
    );
    session.apply(edit).unwrap();
    assert!(session.design.tier_meet_pick(6).is_some());

    // A tier without a pick saves plain whatever it changes.
    let mut other = session.design.tiers[5].clone();
    other.constraint = pleochroma::geometry::meet_solver::MeetConstraint::MeetExisting;
    let (_, edit) = tier_save_edit(&session.design, 5, other, None).unwrap();
    assert!(
        matches!(edit, Edit::ModifyTier { index: 5, .. }),
        "{edit:?}"
    );
}

#[test]
fn a_concave_save_appends_when_new_and_modifies_in_place_only_when_something_differs() {
    let design = pleochroma_cut_core::Design::concave_fixture();
    let first = design.concave_tiers[0].clone();
    let added = concave_tier_save_edit(&design, None, first.clone());
    assert!(matches!(
        added,
        Some(Edit::AddConcaveTier { index: 2, .. })
    ));
    assert_eq!(added, Some(concave_tier_add_edit(&design, first.clone())));
    assert!(matches!(
        concave_tier_save_edit(&design, Some(1), first.clone()),
        Some(Edit::ModifyConcaveTier { index: 1, .. })
    ));
    assert_eq!(concave_tier_save_edit(&design, Some(0), first.clone()), None);
    let mut wider = first.clone();
    wider.diameter_ratio += 0.01;
    assert!(matches!(
        concave_tier_save_edit(&design, Some(0), wider),
        Some(Edit::ModifyConcaveTier { index: 0, .. })
    ));
    let gone = concave_tier_save_edit(&design, Some(9), first);
    assert!(matches!(
        gone,
        Some(Edit::ModifyConcaveTier { index: 9, .. })
    ));
    let mut session = EditorSession::with_history(design, pleochroma_cut_core::History::new());
    assert!(session.apply(gone.expect("checked above")).is_err());
}

#[test]
fn names_in_use_lists_flat_concave_and_shown_names() {
    let mut design = Design::concave_fixture();
    design.tiers[0].name = "P1/P2".to_owned();
    design.tiers[1].name.clear();
    design.tiers[1].angle_deg = 35.0;
    design.concave_tiers[0].name = " X ".to_owned();
    design.concave_tiers[1].name = "   ".to_owned();
    let code = compute_tier_labels(&design.tiers)[1].code.clone();

    let names = names_in_use(&design);
    assert_eq!(names, other_tier_names_excluding(&design, -1));
    for name in ["P1", "P2", code.as_str(), "X"] {
        assert!(
            names.iter().any(|token| token == name),
            "{name} in {names:?}"
        );
    }
    assert!(names.iter().all(|name| !name.trim().is_empty()));
    assert!(!other_tier_names_excluding(&design, 1).contains(&code));
    assert_eq!(design.concave_tiers[0].name, " X ");
}

#[test]
fn leaving_a_tier_named_in_an_imported_meet_unnamed_is_blocked() {
    let mut session = session_with_a_dependant();
    session.design.girdle_diameter_mm = Some(6.5);
    session.design.tiers[1].name.clear();
    session.design.tiers[1].constraint = MeetConstraint::ScaleReference(0.7);
    session.design.tiers[1].imported_meet = Some(named(&["p1-C1"]));
    let before = session.design.clone();
    let generation = session.current_generation();
    for blank in ["", "  ", "/", "  / /  "] {
        let mut removed = session.design.tiers[0].clone();
        removed.name = blank.to_owned();
        let refusal = MeetPlanError::Unnamed {
            index: 0,
            dependant: 1,
        };
        assert_eq!(
            tier_save_edit(&session.design, 0, removed.clone(), None).unwrap_err(),
            refusal
        );
        assert_eq!(
            tier_save_edit_with_target(
                &session.design,
                0,
                removed,
                Some(TierTarget::DepthMm(1.0)),
                None,
            )
            .unwrap_err(),
            refusal
        );
        assert_eq!(
            unnaming_blocked_message(&session.design, 0, blank).as_deref(),
            Some("Cannot clear the name 'P1': P2 meets it by name. Change that tier first.")
        );
    }
    assert_eq!(session.design, before);
    assert_eq!(session.design.tier_ids, before.tier_ids);
    assert_eq!(session.current_generation(), generation);
    assert!(!session.history().can_redo());
}

#[test]
fn neither_save_can_capture_an_unrelated_meet_with_a_new_name() {
    let mut session = session_with_a_dependant();
    session.design.girdle_diameter_mm = Some(6.5);
    session.design.tiers[1].imported_meet = Some(named(&["P1-Future"]));
    let before = session.design.clone();
    let generation = session.current_generation();
    for index in [-1, 2] {
        let refusal = MeetPlanError::Binding {
            index: 1,
            token: "P1-Future".into(),
        };
        assert_eq!(
            tier_save_edit(&session.design, index, tier("Future"), Some(0)).unwrap_err(),
            refusal
        );
        assert_eq!(
            tier_save_edit_with_target(
                &session.design,
                index,
                tier("Future"),
                Some(TierTarget::DepthMm(1.0)),
                Some(0),
            )
            .unwrap_err(),
            refusal
        );
    }
    assert_eq!(session.design, before);
    assert_eq!(session.design.tier_ids, before.tier_ids);
    assert_eq!(session.current_generation(), generation);
}

#[test]
fn a_rename_keeps_automatic_names_dormant_meets_targets_and_dependent_picks_together() {
    use crate::test_support::with_target;

    let mut session = brilliant_session();
    session.design.tiers[5].name = "P1".into();
    let corner = girdle_main_corner(&session);
    assert!(session.pick_meet_corner(6, &corner).unwrap().is_some());
    // Row 2 needs both a name for the saved meet and a rewrite for its own imported one.
    session.design.tiers[2].name.clear();
    session.design.tiers[2].imported_meet = Some(named(&["P1-Girdle"]));
    with_target(&mut session, 2, TierTarget::DepthMm(1.0));
    let code = compute_tier_labels(&session.design.tiers)[2].code.clone();
    assert_eq!(tier_shown_as(&session.design, &code), Some(2));
    let before = session.design.clone();
    let mut changed = before.tiers[5].clone();
    changed.name = "Main".into();
    changed.constraint = named(&[&code]);
    changed.angle_deg -= 0.125;

    let (at, edit) =
        tier_save_edit_with_target(&session.design, 5, changed.clone(), None, None).unwrap();
    assert_eq!(at, 5);
    session.apply(edit).unwrap();
    let after = session.design.clone();
    assert_eq!(after.tiers[5], changed);
    assert_eq!(after.tiers[5].meet_target_indices(&after.tiers), [2]);
    assert_eq!(after.tiers[2].name, code);
    assert_eq!(after.tiers[2].imported_meet, Some(named(&["Main-Girdle"])));
    assert_eq!(after.tier_target(2), Some(TierTarget::DepthMm(1.0)));
    assert_eq!(after.tiers[6].constraint, named(&["Girdle", "Main"]));
    assert_eq!(after.tier_meet_pick(6), Some(&corner.pick));
    assert_eq!(after.tiers[7], before.tiers[7]);
    assert_eq!(after.tier_ids, before.tier_ids);

    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design, before);
    assert_eq!(session.design.tier_meet_pick(6), Some(&corner.pick));
    assert_eq!(
        session.design.tier_target(2),
        Some(TierTarget::DepthMm(1.0))
    );
    assert!(session.redo().unwrap().is_some());
    assert_eq!(session.design, after);
    assert_eq!(session.design.tier_meet_pick(6), Some(&corner.pick));
    assert_eq!(
        session.design.tier_target(2),
        Some(TierTarget::DepthMm(1.0))
    );
}

#[test]
fn a_target_save_applies_clears_and_undoes_in_one_step() {
    let mut session = brilliant_session();
    session.design.girdle_diameter_mm = Some(6.5);
    let original = session.design.clone();
    let depth = TierTarget::DepthMm(1.0);
    let mut pinned = original.tiers[6].clone();
    pinned.constraint = MeetConstraint::ScaleReference(0.0);
    let (at, edit) =
        tier_save_edit_with_target(&session.design, 6, pinned, Some(depth), None).unwrap();
    assert_eq!(at, 6);
    session.apply(edit).unwrap();
    assert_eq!(session.design.tier_target(6), Some(depth));
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design, original);
    assert_eq!(session.design.tier_target(6), None);
    assert!(session.redo().unwrap().is_some());
    assert_eq!(session.design.tier_target(6), Some(depth));

    let mut plain = session.design.tiers[6].clone();
    plain.constraint = MeetConstraint::MeetExisting;
    let (_, edit) = tier_save_edit_with_target(&session.design, 6, plain, None, None).unwrap();
    session.apply(edit).unwrap();
    assert_eq!(session.design.tier_target(6), None);
    assert_eq!(
        session.design.tiers[6].constraint,
        MeetConstraint::MeetExisting
    );
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design.tier_target(6), Some(depth));
    assert!(session.redo().unwrap().is_some());
    assert_eq!(session.design.tier_target(6), None);

    let before = session.design.clone();
    let added = tier_with_indices(
        "Kite",
        27.0,
        &[0.5, 12.25],
        MeetConstraint::ScaleReference(0.0),
    );
    let (at, edit) =
        tier_save_edit_with_target(&session.design, -1, added, Some(depth), Some(2)).unwrap();
    assert_eq!(at, 3);
    session.apply(edit).unwrap();
    let added_id = session.design.tier_ids[3];
    assert!(!before.tier_ids.contains(&added_id));
    assert_eq!(session.design.tiers[3].indices, [0.5, 12.25]);
    assert_eq!(session.design.tier_target(3), Some(depth));
    assert_eq!(session.design.tier_ids[4], before.tier_ids[3]);
    assert_eq!(session.design.tier_target(4), None);
    assert_eq!(session.design.tier_targets.len(), 1);
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design.tiers, before.tiers);
    assert_eq!(session.design.tier_ids, before.tier_ids);
    assert_eq!(session.design.tier_targets, before.tier_targets);
    assert!(session.redo().unwrap().is_some());
    assert_eq!(session.design.tier_id_at(3), Some(added_id));
    assert_eq!(session.design.tier_target(3), Some(depth));
}

#[test]
fn a_target_replaces_its_pick_and_ignores_a_stale_meets_list_in_one_step() {
    let mut session = picked_session();
    session.design.girdle_diameter_mm = Some(6.5);
    session.design.tiers[2].name.clear();
    let code = compute_tier_labels(&session.design.tiers)[2].code.clone();
    assert_eq!(tier_shown_as(&session.design, &code), Some(2));
    let before = session.design.clone();
    assert!(before.tier_meet_pick(6).is_some());
    let depth = TierTarget::DepthMm(1.0);

    // Exercise both an unchanged picked meet and a stale entry that would name row 2.
    for raw in [before.tiers[6].constraint.clone(), named(&[&code])] {
        let mut tier = before.tiers[6].clone();
        tier.constraint = raw;
        let (_, edit) =
            tier_save_edit_with_target(&session.design, 6, tier, Some(depth), None).unwrap();
        session.apply(edit).unwrap();
        let after = session.design.clone();
        assert_eq!(after.tier_target(6), Some(depth));
        assert_eq!(after.tier_meet_pick(6), None);
        assert_eq!(
            after.tiers[6].constraint,
            MeetConstraint::ScaleReference(0.0)
        );
        assert_eq!(after.tiers[2], before.tiers[2]);
        assert!(session.undo().unwrap().is_some());
        assert_eq!(session.design, before);
        assert_eq!(session.design.tier_meet_pick(6), before.tier_meet_pick(6));
        assert_eq!(session.design.tier_target(6), None);
        assert!(session.redo().unwrap().is_some());
        assert_eq!(session.design, after);
        assert!(session.undo().unwrap().is_some());
    }
}

#[test]
fn a_plain_save_preserves_the_target_until_the_rule_changes_or_it_is_explicitly_cleared() {
    use crate::test_support::with_target;

    let mut session = brilliant_session();
    let depth = TierTarget::DepthMm(1.0);
    with_target(&mut session, 6, depth);
    let mut renamed = session.design.tiers[6].clone();
    renamed.name = "Lower".into();
    let (_, edit) = tier_save_edit(&session.design, 6, renamed.clone(), None).unwrap();
    session.apply(edit).unwrap();
    assert_eq!(session.design.tiers[6], renamed);
    assert_eq!(session.design.tier_target(6), Some(depth));
    let before = session.design.clone();

    let mut changed = renamed.clone();
    changed.constraint = named(&["Girdle"]);
    let (_, edit) = tier_save_edit(&session.design, 6, changed.clone(), None).unwrap();
    session.apply(edit).unwrap();
    assert_eq!(session.design.tier_target(6), None);
    assert_eq!(session.design.tiers[6], changed);
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design, before);
    assert_eq!(session.design.tier_target(6), Some(depth));
    assert!(session.redo().unwrap().is_some());
    assert_eq!(session.design.tier_target(6), None);
    assert_eq!(session.design.tiers[6], changed);
    assert!(session.undo().unwrap().is_some());

    let (_, edit) =
        tier_save_edit_with_target(&session.design, 6, renamed.clone(), None, None).unwrap();
    session.apply(edit).unwrap();
    assert_eq!(session.design.tier_target(6), None);
    assert_eq!(session.design.tiers[6], renamed);
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design, before);
    assert_eq!(session.design.tier_target(6), Some(depth));
    assert!(session.redo().unwrap().is_some());
    assert_eq!(session.design.tier_target(6), None);
    assert_eq!(session.design.tiers[6], renamed);
}

#[test]
fn an_unnamed_girdle_keeps_its_live_and_imported_synonyms_until_its_angle_changes() {
    let mut session = session_with_a_dependant();
    session.design.tiers[0] =
        tier_with_indices("", 90.0, &[0.0], MeetConstraint::ScaleReference(1.0));
    session.design.tiers[1].constraint = named(&["G1"]);
    session.design.tiers[2].imported_meet = Some(named(&["G1"]));
    let before = session.design.clone();
    assert_eq!(tiers_naming(&before, 0), [1, 2]);
    assert!(unnaming_blocked_message(&before, 0, "").is_none());
    assert!(tier_save_edit(&before, 0, before.tiers[0].clone(), None).is_ok());

    for blank in ["", "  ", " / / "] {
        assert!(unnaming_blocked_message(&session.design, 0, blank).is_none());
        let mut adjusted = before.tiers[0].clone();
        adjusted.name = blank.into();
        adjusted.constraint = MeetConstraint::ScaleReference(0.9);
        let (_, edit) =
            tier_save_edit_with_target(&session.design, 0, adjusted.clone(), None, None).unwrap();
        session.apply(edit).unwrap();
        assert_eq!(session.design.tiers[0], adjusted);
        assert_eq!(session.design.tiers[1..], before.tiers[1..]);
        assert_eq!(tiers_naming(&session.design, 0), [1, 2]);
        assert!(session.undo().unwrap().is_some());
        assert_eq!(session.design, before);

        adjusted.angle_deg = 40.0;
        assert_eq!(
            tier_save_edit(&session.design, 0, adjusted, None).unwrap_err(),
            MeetPlanError::Binding {
                index: 1,
                token: "G1".into()
            }
        );
        assert_eq!(session.design, before);
    }
}

#[test]
fn a_plain_rename_does_not_read_a_target_tiers_dormant_meets_as_form_input() {
    use crate::test_support::with_target;

    let mut session = brilliant_session();
    let depth = TierTarget::DepthMm(1.0);
    with_target(&mut session, 6, depth);
    session.design.tiers[1].name = "A".into();
    session.design.tiers[2].name.clear();
    let codes = compute_tier_labels(&session.design.tiers);
    let raw = named(&[&codes[1].code, &codes[2].code]);
    assert_ne!(meets_as_stored(&session.design, raw.clone()), raw);
    assert_eq!(tier_shown_as(&session.design, &codes[2].code), Some(2));
    session.design.tiers[6].constraint = raw;
    let before = session.design.clone();
    let mut renamed = before.tiers[6].clone();
    renamed.name = "Lower".into();
    let (_, edit) = tier_save_edit(&session.design, 6, renamed.clone(), None).unwrap();
    assert!(matches!(edit, Edit::ModifyTier { index: 6, .. }));
    session.apply(edit).unwrap();
    assert_eq!(session.design.tiers[6], renamed);
    assert_eq!(session.design.tier_target(6), Some(depth));
    assert_eq!(session.design.tiers[2], before.tiers[2]);
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design, before);
    assert!(session.redo().unwrap().is_some());
    assert_eq!(session.design.tiers[6], renamed);
    assert_eq!(session.design.tier_target(6), Some(depth));
    assert_eq!(session.design.tiers[2], before.tiers[2]);
}

#[test]
fn a_concave_name_cannot_mask_a_displayed_flat_code() {
    for old in [" ", "A"] {
        let mut design = Design::concave_fixture();
        design.tiers = vec![tier_with_indices(
            old,
            35.0,
            &[0.0],
            MeetConstraint::ScaleReference(0.5),
        )];
        design.ensure_tier_ids();
        design.concave_tiers[0].name = " Groove ".to_owned();
        design.concave_tiers[1].name = " DiMple/Arc ".to_owned();
        let original = design.clone();
        assert_eq!(shown_tier_name(&design, 0), "C1");
        for current in [None, Some(0)] {
            for (typed, held) in [(" c1 ", "C1"), (" dimple/arc ", "DiMple/Arc")] {
                let clash = concave_name_clash(&design, current, typed).unwrap();
                assert_eq!(
                    clash.message,
                    format!(
                        "Name: Another tier is already named '{held}' -- facet names must be \
                         unique so the cutting sheet and cutting mode can tell the tiers apart."
                    )
                );
                assert_eq!(clash.field, crate::loading::FormField::Name);
            }
            for free in ["Arc", "Fresh", "  "] {
                assert_eq!(concave_name_clash(&design, current, free), None);
            }
        }
        assert_eq!(concave_name_clash(&design, Some(0), " groove "), None);
        assert!(concave_name_clash(&design, None, " groove ").is_some());
        assert_eq!(design, original);
    }
}

/// Three tiers: `C1` at 30 degrees, `C2` following `C1 + 2` (32), and `P1` at -41.
fn driven_session() -> EditorSession {
    let mut session = EditorSession::fresh();
    let constraint = MeetConstraint::ScaleReference(0.65);
    for (name, angle) in [("C1", 30.0), ("C2", 32.0), ("P1", -41.0)] {
        let tier = tier_with_indices(name, angle, &[0.0, 24.0], constraint.clone());
        let index = session.design.tiers.len();
        session.apply(Edit::AddTier { index, tier }).unwrap();
    }
    session.set_tier_relation(1, "C1 + 2").unwrap().unwrap();
    session
}

/// Saves the Tier form of `C2` with `angle` as its Angle field text, the way the browser's
/// form does: parse (with the stand-in angle), read the tier as stored, plan, apply.
fn save_angle_form(
    session: &mut EditorSession,
    index: i32,
    angle: &str,
) -> Result<Option<(usize, Edit)>, TierSaveError> {
    let design = &session.design;
    let placeholder = relation_placeholder_angle_deg(design, index, angle, "C2");
    let fields = crate::loading::TierFormFields {
        angle,
        constraint_kind: 2,
        constraint_text: "0.65",
        name: "C2",
        indices: "0, 24",
        gear_teeth_abs: design.meta.gear_teeth_abs(),
        imported_meet: None,
        original_notes: None,
        other_tier_names: other_tier_names_excluding(design, index),
    };
    let (tier, relation) =
        crate::loading::parse_tier_form_with_relation(fields, placeholder).expect("a valid form");
    let tier = as_stored(design, index, tier);
    let planned = plan_tier_save(design, index, tier, relation.as_deref(), None, None)?;
    if let Some((_, edit)) = &planned {
        session
            .try_apply(edit.clone())
            .map_err(TierSaveError::from)?;
    }
    Ok(planned)
}

#[test]
fn a_driven_tiers_untouched_form_save_keeps_it_driven() {
    let mut session = driven_session();
    let before = session.design.clone();
    let angle = format!("={}", before.relation_text(1).expect("C2 follows C1"));
    assert_eq!(angle, "=C1 + 2");
    let steps = session.history().len_undo();
    assert_eq!(save_angle_form(&mut session, 1, &angle), Ok(None));
    assert_eq!(session.history().len_undo(), steps);
    assert_eq!(session.design.tier_relation(1), before.tier_relation(1));
    assert_eq!(session.design.relation_text(1).as_deref(), Some("C1 + 2"));
    assert_eq!(session.design.tiers[1].angle_deg, 32.0);
    assert_eq!(session.design.tiers[0], before.tiers[0]);
    assert_eq!(session.design.tiers[2], before.tiers[2]);
}

#[test]
fn changing_only_a_tiers_relation_is_one_undo_step() {
    let mut session = driven_session();
    let before = session.design.clone();
    let (at, edit) = save_angle_form(&mut session, 1, "=C1 + 4")
        .expect("the changed relation saves")
        .expect("a new relation is a change");
    assert_eq!(at, 1);
    assert!(
        matches!(
            &edit,
            Edit::SetTierRelation {
                index: 1,
                relation: Some(_)
            }
        ),
        "{edit:?}"
    );
    assert_eq!(session.design.tiers[1].angle_deg, 34.0);
    assert_eq!(session.design.relation_text(1).as_deref(), Some("C1 + 4"));
    session.undo().unwrap().expect("one undo step");
    assert_eq!(session.design, before);
    session.redo().unwrap();
    assert_eq!(session.design.tiers[1].angle_deg, 34.0);
    assert_eq!(session.design.relation_text(1).as_deref(), Some("C1 + 4"));
    // Moving C1 moves its follower C2; the follower alone moves nothing else.
    let moved = std::collections::BTreeSet::from([0, 1]);
    assert_eq!(with_followers(&session.design, [0]), moved);
    assert_eq!(
        with_followers(&session.design, [1]),
        std::collections::BTreeSet::from([1])
    );
    assert_eq!(
        with_followers(&session.design, [2]),
        std::collections::BTreeSet::from([2])
    );
}
