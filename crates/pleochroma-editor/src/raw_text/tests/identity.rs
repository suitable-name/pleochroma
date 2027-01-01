//! Raw text can supply missing flat identities only when the shared counter has room.

use super::{fixture, groove};
use crate::{
    raw_text::{ApplyError, TextBase, TextProblem, apply_plan, plan_apply},
    session::{EditorSession, SessionEditError},
};
use pleochroma_cut_core::{Design, Edit, EditError, History, TierId};

const INVALID_IDS: &str =
    "The design's tier numbering is inconsistent or used up. Cannot assign tier identities safely.";
const NO_ADDITION: &str = "The design's tier numbering is used up, so the text cannot add a tier.";

fn session_with_groove() -> EditorSession {
    let mut session = EditorSession::with_history(fixture(), History::new());
    session
        .apply(Edit::AddConcaveTier {
            index: 0,
            tier: groove(),
        })
        .expect("add a groove and leave an undo step");
    session.mark_saved();
    session.multi_selected.insert(1);
    session.selected_concave = Some(0);
    session.design.next_tier_id = 100;
    session
}

fn missing_one(next: u64) -> EditorSession {
    let mut session = session_with_groove();
    let design = &mut session.design;
    design.tier_ids.pop().expect("remove the culet's identity");
    assert_eq!(design.tier_ids.len() + 1, design.tiers.len());
    design.next_tier_id = next;
    session
}

fn capture(design: &Design) -> Result<TextBase, String> {
    let solved = design.solve().expect("every tier is pinned");
    TextBase::generate(design, &solved, &[])
}

fn angle_edit(base: &TextBase) -> String {
    let edited = base.text().replace("a 34.5 0.59", "a 35 0.59");
    assert_ne!(edited, base.text());
    edited
}

fn unchanged(session: &EditorSession) -> impl Fn(&EditorSession) + use<> {
    let design = session.design.clone();
    let generation = session.current_generation();
    let dirty = session.is_dirty();
    let history = session.history().clone();
    let entries = session.history_entries();
    let selected = session.multi_selected.clone();
    let concave = session.selected_concave;
    move |after| {
        assert_eq!(after.design, design);
        // Design equality ignores identity numbering.
        assert_eq!(after.design.tier_ids, design.tier_ids);
        assert_eq!(after.design.concave_tier_ids, design.concave_tier_ids);
        assert_eq!(after.design.next_tier_id, design.next_tier_id);
        assert_eq!(after.current_generation(), generation);
        assert_eq!(after.is_dirty(), dirty);
        assert_eq!(after.history(), &history);
        assert_eq!(after.history_entries(), entries);
        assert_eq!(after.multi_selected, selected);
        assert_eq!(after.selected_concave, concave);
    }
}

fn refused_edit(design: &Design) -> ApplyError {
    let error = EditError::whole_design(design.tiers.len()).with_detail(INVALID_IDS.to_owned());
    ApplyError::Refused(SessionEditError::Edit(error))
}

fn refuse_invalid_source(corrupt: impl FnOnce(&mut Design)) {
    let mut session = session_with_groove();
    let base = capture(&session.design).expect("a valid base");
    let plan = base
        .plan_apply(&session.design, &angle_edit(&base), &[])
        .expect("a valid angle edit");
    assert!(!plan.is_noop());

    corrupt(&mut session.design);
    let assert_unchanged = unchanged(&session);
    let text = base.text();
    let problem = TextProblem {
        line: None,
        message: INVALID_IDS.to_owned(),
    };
    assert_eq!(
        plan_apply(&session.design, text, text, &[]),
        Err(problem.clone())
    );
    assert_unchanged(&session);
    assert_eq!(capture(&session.design).unwrap_err(), INVALID_IDS);
    assert_unchanged(&session);
    assert_eq!(base.plan_apply(&session.design, text, &[]), Err(problem));
    assert_unchanged(&session);
    let expected = refused_edit(&session.design);
    assert_eq!(apply_plan(&mut session, plan), Err(expected));
    assert_unchanged(&session);
}

#[test]
fn unchanged_text_refuses_a_missing_id_at_exhaustion() {
    refuse_invalid_source(|design| {
        design.tier_ids.pop().expect("remove the culet's identity");
        assert_eq!(design.tier_ids.len() + 1, design.tiers.len());
        design.next_tier_id = u64::MAX;
    });
}

#[test]
fn text_refuses_surplus_ids_and_a_missing_concave_id() {
    // All ids are unique and below 100. Only the list lengths are wrong.
    refuse_invalid_source(|design| design.tier_ids.push(TierId(99)));
    refuse_invalid_source(|design| design.concave_tier_ids.push(TierId(99)));
    refuse_invalid_source(|design| design.concave_tier_ids.clear());
}

#[test]
fn text_refuses_duplicate_ids_and_stale_counters_across_both_lists() {
    refuse_invalid_source(|design| design.tier_ids[1] = design.tier_ids[0]);
    refuse_invalid_source(|design| design.concave_tier_ids[0] = design.tier_ids[0]);
    refuse_invalid_source(|design| design.tier_ids[0] = TierId(100));
    refuse_invalid_source(|design| design.concave_tier_ids[0] = TierId(101));
}

#[test]
fn apply_rechecks_capacity_after_planning_with_one_free_id() {
    let mut session = missing_one(u64::MAX - 1);
    let base = capture(&session.design).expect("one id is available");
    let plan = base
        .plan_apply(&session.design, &angle_edit(&base), &[])
        .expect("the angle edit uses only the missing id");
    assert!(!plan.is_noop());
    assert_eq!(plan.state.tier_ids[4], TierId(u64::MAX - 1));

    session.design.next_tier_id = u64::MAX;
    let assert_unchanged = unchanged(&session);
    let expected = refused_edit(&session.design);
    assert_eq!(apply_plan(&mut session, plan), Err(expected));
    assert_unchanged(&session);
}

#[test]
fn the_last_id_fills_the_gap_and_an_angle_edit_commits_once() {
    let mut session = missing_one(u64::MAX - 1);
    let assert_unchanged = unchanged(&session);
    let mut expected = session.design.clone();
    expected.tier_ids.push(TierId(u64::MAX - 1));
    expected.next_tier_id = u64::MAX;
    expected.tiers[1].angle_deg = 35.0;
    let generation = session.current_generation();
    let undo = session.history().len_undo();

    let base = capture(&session.design).expect("one id is available");
    let edited = angle_edit(&base);
    let plan = base.plan_apply(&session.design, &edited, &[]).unwrap();
    let legacy = plan_apply(&session.design, base.text(), &edited, &[]).unwrap();
    for prepared in [&plan, &legacy] {
        assert!(!prepared.is_noop());
        assert_eq!(prepared.state.tier_ids, expected.tier_ids);
        assert_eq!(prepared.state.next_tier_id, u64::MAX);
    }
    assert_unchanged(&session);
    apply_plan(&mut session, plan)
        .expect("the last id is usable")
        .expect("C1 changes");
    assert_eq!(session.design, expected);
    assert_eq!(session.design.tier_ids, expected.tier_ids);
    assert_eq!(session.design.concave_tier_ids, expected.concave_tier_ids);
    assert_eq!(session.design.next_tier_id, u64::MAX);
    assert_eq!(session.current_generation(), generation + 1);
    assert_eq!(session.history().len_undo(), undo + 1);
    assert!(session.is_dirty());
}

#[test]
fn filling_the_gap_and_adding_a_tier_need_two_ids() {
    let session = missing_one(u64::MAX - 1);
    let assert_unchanged = unchanged(&session);
    let base = capture(&session.design).expect("one id fills the gap");
    let text = base.text();
    let edited = text.replace("F Hand cut only", "a 45 0.5 6 n X1\nF Hand cut only");
    assert_ne!(edited, text);
    let problem = TextProblem {
        line: None,
        message: NO_ADDITION.to_owned(),
    };
    assert_eq!(
        plan_apply(&session.design, text, &edited, &[]),
        Err(problem.clone())
    );
    assert_unchanged(&session);
    assert_eq!(base.plan_apply(&session.design, &edited, &[]), Err(problem));
    assert_unchanged(&session);

    let mut control = missing_one(u64::MAX - 2);
    let plan = plan_apply(&control.design, text, &edited, &[]).expect("two ids suffice");
    apply_plan(&mut control, plan)
        .expect("the new tier fits")
        .expect("X1 is added");
    assert_eq!(control.design.tiers[5].name, "X1");
    assert_eq!(
        control.design.tier_ids[4..],
        [TierId(u64::MAX - 2), TierId(u64::MAX - 1)]
    );
    assert_eq!(control.design.next_tier_id, u64::MAX);
}
