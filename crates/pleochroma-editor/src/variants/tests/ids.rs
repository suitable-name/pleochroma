//! A restored tier already has an identity, including when its content is unchanged.

use super::*;
use pleochroma_cut_core::TierId;

fn concave() -> Design {
    let mut design = Design::concave_fixture();
    design.ensure_tier_ids();
    design.next_tier_id = 80;
    design
}

fn insert_fresh(session: &mut EditorSession, expected: u64) {
    let index = session.design.concave_tiers.len();
    let mut tier = session.design.concave_tiers[0].clone();
    tier.name = "Fresh".to_owned();
    session
        .try_apply_mapped(Edit::AddConcaveTier { index, tier }, None)
        .expect("fresh tier after redo");
    assert_eq!(session.design.concave_tier_ids[index], TierId(expected));
    assert_eq!(session.design.next_tier_id, expected + 1);
    assert!(!session.design.tier_ids.contains(&TierId(expected)));
    assert!(!session.design.concave_tier_ids[..index].contains(&TierId(expected)));
}

#[test]
fn restoring_a_concave_id_raises_the_counter_above_it() {
    let current = concave();
    let mut saved = current.clone();
    saved.concave_tier_ids[0] = TierId(5_000);
    // Neither the flat schedule nor any authored value differs. The stale saved counter
    // must not make the next insert reuse the restored id. The saved text carries each
    // concave tier's identity, so the comparison leaves those lines out and the id is the
    // only thing that differs.
    let authored = |design: &Design| {
        exact_authoring(design)
            .expect("the design saves")
            .lines()
            .filter(|line| !line.trim_start().starts_with("concave_tier_id"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(authored(&current), authored(&saved));
    assert_ne!(
        exact_authoring(&current).expect("current saves"),
        exact_authoring(&saved).expect("variant saves")
    );
    let (_, mut session) = round_trip(&current, &saved, 5_001);
    insert_fresh(&mut session, 5_001);
}

#[test]
fn opening_a_variant_keeps_its_concave_ids_and_burns_none() {
    let current = concave();
    let mut saved = current.clone();
    saved.concave_tiers.pop();
    saved.concave_tier_ids = vec![TierId(41)];
    saved.next_tier_id = 42;
    let (edit, mut session) = round_trip(&current, &saved, 80);
    assert_eq!(
        edit,
        Edit::Batch(vec![
            Edit::RemoveConcaveTier { index: 1 },
            Edit::RemoveConcaveTier { index: 0 },
            Edit::InsertConcaveTier {
                index: 0,
                tier: saved.concave_tiers[0].clone(),
                id: TierId(41),
            },
        ])
    );
    insert_fresh(&mut session, 80);
}

#[test]
fn a_concave_tool_keeps_the_sign_of_a_zero_coordinate() {
    let mut current = concave();
    current.concave_tiers[0].displacement[0] = 0.0;
    let mut saved = current.clone();
    saved.concave_tiers[0].displacement[0] = -0.0;
    let (_, mut session) = round_trip(&current, &saved, 80);
    let x = |design: &Design| design.concave_tiers[0].displacement[0].to_bits();
    assert_eq!(x(&session.design), (-0.0_f64).to_bits());
    assert!(session.undo().expect("undo").is_some());
    assert_eq!(x(&session.design), 0.0_f64.to_bits());
}

#[test]
fn flat_and_concave_ids_can_exchange_places_in_one_replacement() {
    let current = concave();
    let mut saved = current.clone();
    std::mem::swap(&mut saved.tier_ids[0], &mut saved.concave_tier_ids[0]);
    let (edit, _) = round_trip(&current, &saved, 80);
    let Edit::Batch(parts) = edit else {
        panic!("one replacement batch");
    };
    assert!(matches!(
        parts.as_slice(),
        [
            Edit::RemoveConcaveTier { index: 1 },
            Edit::RemoveConcaveTier { index: 0 },
            Edit::ReplaceSchedule(_),
            Edit::InsertConcaveTier { index: 0, .. },
            Edit::InsertConcaveTier { index: 1, .. },
        ]
    ));
}

#[test]
fn a_flat_identity_change_alone_restores_the_saved_counter() {
    let current = concave();
    let mut saved = current.clone();
    saved.tier_ids[0] = TierId(99);
    saved.next_tier_id = 200;
    let (edit, mut session) = round_trip(&current, &saved, 200);
    assert!(matches!(edit, Edit::ReplaceSchedule(_)));
    insert_fresh(&mut session, 200);
}

fn assert_refusal(current: &Design, saved: &Design, expected: &ReplacementRefusal) {
    let session = EditorSession::with_history(current.clone(), History::new());
    let refused = replacement_edit(&session.design, saved).expect_err("unsafe identity");
    assert_eq!(&refused, expected);
    assert_eq!(session.design, *current);
    assert_eq!(session.design.tier_ids, current.tier_ids);
    assert_eq!(session.design.concave_tier_ids, current.concave_tier_ids);
    assert_eq!(session.design.next_tier_id, current.next_tier_id);
    assert_eq!(
        session.history_entries(),
        [] as [pleochroma_cut_core::HistoryEntry; 0]
    );
    assert_eq!(session.current_generation(), 0);
}

#[test]
fn inserting_a_concave_tier_with_a_held_id_is_refused() {
    const COLLISION: ReplacementRefusal = ReplacementRefusal::IdentityShared;
    let current = concave();
    for held in [current.tier_ids[0], current.concave_tier_ids[1]] {
        let mut saved = current.clone();
        saved.concave_tier_ids[0] = held;
        assert_refusal(&current, &saved, &COLLISION);
    }
    let mut saved = current.clone();
    saved.tier_ids[0] = saved.tier_ids[1];
    assert_refusal(&current, &saved, &COLLISION);
}

#[test]
fn missing_and_surplus_identities_are_refused_before_comparing_text() {
    const COUNT: ReplacementRefusal = ReplacementRefusal::IdentityMissing;
    let current = concave();
    for flat in [false, true] {
        let mut saved = current.clone();
        let ids = if flat {
            &mut saved.tier_ids
        } else {
            &mut saved.concave_tier_ids
        };
        ids.pop();
        assert_refusal(&current, &saved, &COUNT);
        let mut saved = current.clone();
        if flat {
            saved.tier_ids.push(TierId(45));
        } else {
            saved.concave_tier_ids.push(TierId(45));
        }
        assert_refusal(&current, &saved, &COUNT);
    }
}

#[test]
fn the_checked_result_must_match_the_saved_id_and_the_planned_counter() {
    let current = concave();
    let mut saved = current.clone();
    saved.ri_range_choice = RiRangeChoice::Estimate;
    let edit = Edit::SetRiRangeChoice {
        choice: RiRangeChoice::Estimate,
    };
    assert!(checked_design(&current, &edit, &saved, 80).is_ok());
    assert_eq!(
        checked_design(&current, &edit, &saved, 81),
        Err(ReplacementRefusal::Inexact)
    );
    saved.concave_tier_ids[0] = TierId(40);
    assert_eq!(
        checked_design(&current, &edit, &saved, 80),
        Err(ReplacementRefusal::Inexact)
    );
}

#[test]
fn an_invalid_concave_index_keeps_the_native_writers_refusal() {
    let current = concave();
    let mut saved = current.clone();
    saved.concave_tiers[0].indices[0] = 96.0;
    let reason = exact_authoring(&saved).expect_err("off the 16-tooth wheel");
    assert!(matches!(reason, ReplacementRefusal::Refused(_)), "{reason:?}");
    assert_refusal(&current, &saved, &reason);
}

#[test]
fn an_exhausted_counter_or_identity_is_refused_without_wrapping() {
    const EXHAUSTED: ReplacementRefusal = ReplacementRefusal::IdentitiesExhausted;
    let current = concave();
    for high in [u64::MAX, u64::MAX - 1] {
        let mut saved = current.clone();
        saved.concave_tier_ids[0] = TierId(high);
        assert_refusal(&current, &saved, &EXHAUSTED);
        let mut saved = current.clone();
        saved.tier_ids[0] = TierId(high);
        assert_refusal(&current, &saved, &EXHAUSTED);
    }
    let mut saved = current.clone();
    saved.next_tier_id = u64::MAX;
    saved.concave_tiers[0].name = "Changed".to_owned();
    assert_refusal(&current, &saved, &EXHAUSTED);
    assert_refusal(&saved, &current, &EXHAUSTED);
}

#[test]
fn the_last_usable_counter_still_allows_one_fresh_insert() {
    let current = concave();
    let mut saved = current.clone();
    saved.concave_tier_ids[1] = TierId(u64::MAX - 2);
    let (_, mut session) = round_trip(&current, &saved, u64::MAX - 1);
    insert_fresh(&mut session, u64::MAX - 1);
}

#[test]
fn a_stale_open_counter_cannot_pass_as_a_safe_no_op() {
    let mut current = concave();
    current.next_tier_id = 0;
    assert_refusal(&current, &current, &ReplacementRefusal::UnsafeCounter);
}
