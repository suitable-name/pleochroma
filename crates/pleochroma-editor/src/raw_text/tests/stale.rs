//! Stale text and stale plans must leave the live editor session intact.

use super::{fixture, groove, text_of};
use crate::{
    raw_text::{ApplyError, TextBase, TextProblem, apply_plan, parse_text, plan_apply},
    session::EditorSession,
};
use pleochroma_cut_core::{ConstraintTier, Design, Edit, History, HistoryEntry};

const C1: usize = 1;
const C2: usize = 2;

fn assert_design_eq(actual: &Design, expected: &Design) {
    assert_eq!(actual, expected);
    assert_eq!(actual.tier_ids, expected.tier_ids);
    assert_eq!(actual.concave_tier_ids, expected.concave_tier_ids);
    assert_eq!(actual.next_tier_id, expected.next_tier_id);
}

struct SessionState {
    design: Design,
    generation: u64,
    dirty: bool,
    history: History,
    entries: Vec<HistoryEntry>,
}

impl SessionState {
    fn capture(session: &EditorSession) -> Self {
        Self {
            design: session.design.clone(),
            generation: session.current_generation(),
            dirty: session.is_dirty(),
            history: session.history().clone(),
            entries: session.history_entries(),
        }
    }

    fn assert_unchanged(&self, session: &EditorSession) {
        assert_design_eq(&session.design, &self.design);
        assert_eq!(session.current_generation(), self.generation);
        assert_eq!(session.is_dirty(), self.dirty);
        assert_eq!(session.history(), &self.history);
        assert_eq!(session.history_entries(), self.entries);
    }
}

fn assert_stale(problem: &TextProblem) {
    assert_eq!(problem.line, None);
    assert_eq!(
        problem.message,
        "This text no longer matches the open design. Use Revert to write it again."
    );
}

fn edit_c1(text: &str) -> String {
    let edited = text.replace("a 34.5 0.59", "a 35 0.59");
    assert_ne!(edited, text, "the text must contain the C1 angle");
    edited
}

fn replace_c1(session: &mut EditorSession, tier: ConstraintTier) {
    session
        .apply(Edit::Batch(vec![
            Edit::RemoveTier { index: C1 },
            Edit::AddTier { index: C1, tier },
        ]))
        .expect("replace C1 with a newly allocated tier");
}

fn capture_text_base(design: &Design) -> TextBase {
    let solved = design.solve().expect("every tier is pinned");
    TextBase::generate(design, &solved, &[]).expect("the design writes")
}

#[test]
fn old_c1_text_is_refused_after_reorder_and_revert_edits_only_c1() {
    let mut session = EditorSession::with_history(fixture(), History::new());
    let base = text_of(&session.design);
    assert_eq!(session.design.tiers[C1].name, "C1");
    assert_eq!(session.design.tiers[C2].name, "C2");
    let [c1_id, c2_id] = [session.design.tier_ids[C1], session.design.tier_ids[C2]];
    assert_ne!(c1_id, c2_id);

    session
        .move_tier(C1, 1)
        .expect("the reorder succeeds")
        .expect("C1 moves down one row");
    assert_eq!(session.design.tier_ids[C1], c2_id);
    assert_eq!(session.design.tier_ids[C2], c1_id);
    assert!(session.is_dirty());
    let before = SessionState::capture(&session);

    let problem = plan_apply(&session.design, &base, &edit_c1(&base), &[])
        .expect_err("old C1 text is stale after moving C2 into that row");
    assert_stale(&problem);
    before.assert_unchanged(&session);

    let fresh = text_of(&session.design);
    let plan = plan_apply(&session.design, &fresh, &edit_c1(&fresh), &[])
        .expect("fresh text accepts the C1 edit");
    apply_plan(&mut session, plan)
        .expect("the session accepts a fresh plan")
        .expect("the angle changes");
    let mut expected = before.design.clone();
    expected.tiers[C2].angle_deg = 35.0;
    assert_design_eq(&session.design, &expected);
    assert_eq!(session.current_generation(), before.generation + 1);
    assert_eq!(session.history_entries().len(), before.entries.len() + 1);
    assert!(session.undo().expect("undo the text edit").is_some());
    assert_design_eq(&session.design, &before.design);
}

#[test]
fn an_equal_length_visible_replacement_invalidates_the_old_text() {
    let mut session = EditorSession::with_history(fixture(), History::new());
    let base = text_of(&session.design);
    let ids = session.design.tier_ids.clone();
    let mut replacement = session.design.tiers[C1].clone();
    "X1".clone_into(&mut replacement.name);
    replace_c1(&mut session, replacement);

    let fresh = text_of(&session.design);
    assert_eq!(session.design.tier_ids.len(), ids.len());
    assert_ne!(session.design.tier_ids[C1], ids[C1]);
    assert_eq!(session.design.tiers[C1].name, "X1");
    assert_eq!(fresh.len(), base.len());
    assert_ne!(fresh, base);
    let before = SessionState::capture(&session);

    let problem = plan_apply(&session.design, &base, &edit_c1(&base), &[])
        .expect_err("equal row counts cannot make old text a valid base");
    assert_stale(&problem);
    before.assert_unchanged(&session);
}

#[test]
fn equivalent_base_formatting_accepts_a_real_edit() {
    let mut session = EditorSession::with_history(fixture(), History::new());
    let base = text_of(&session.design);
    let formatted_base = base
        .replace("a 34.5 0.59", "a\t34.5000  0.590")
        .replace('\n', "\r\n");
    assert!(formatted_base.contains("a\t34.5000  0.590"));
    let plan = plan_apply(&session.design, &formatted_base, &edit_c1(&base), &[])
        .expect("equivalent numeric spelling and whitespace are accepted");

    let mut expected = session.design.clone();
    expected.tiers[C1].angle_deg = 35.0;
    apply_plan(&mut session, plan)
        .expect("the session accepts the plan")
        .expect("the angle changes");
    assert_design_eq(&session.design, &expected);
}

#[test]
fn the_base_keeps_full_angle_precision() {
    let angle = 34.123_456_789_012_34_f64;
    let mut design = fixture();
    design.tiers[C1].angle_deg = angle;
    let mut session = EditorSession::with_history(design, History::new());
    let base = text_of(&session.design);
    let edited = base.replace("a 41 0.67", "a 42 0.67");
    assert_ne!(edited, base);
    assert_eq!(
        parse_text(&base)
            .expect("generated text parses")
            .schedule
            .tiers[C1]
            .angle_deg
            .to_bits(),
        angle.to_bits()
    );
    let plan = plan_apply(&session.design, &base, &edited, &[]).expect("full-precision base");
    assert_eq!(plan.state.tiers[C1].angle_deg.to_bits(), angle.to_bits());

    let mut c1 = session.design.tiers[C1].clone();
    c1.angle_deg = angle.next_up();
    session
        .apply(Edit::ModifyTier {
            index: C1,
            tier: c1,
        })
        .expect("move C1 by one representable step");
    assert_eq!(
        session.design.tiers[C1].angle_deg.to_bits(),
        angle.next_up().to_bits()
    );
    let before = SessionState::capture(&session);
    let problem = plan_apply(&session.design, &base, &edited, &[])
        .expect_err("the stale check must distinguish adjacent angles");
    assert_stale(&problem);
    before.assert_unchanged(&session);
}

#[test]
fn a_text_base_and_prepared_plan_reject_a_visually_identical_new_tier() {
    let mut session = EditorSession::with_history(fixture(), History::new());
    let base = capture_text_base(&session.design);
    let edited = edit_c1(base.text());
    let plan = base
        .plan_apply(&session.design, &edited, &[])
        .expect("the captured text belongs to this design");
    let old_id = session.design.tier_ids[C1];
    let replacement = session.design.tiers[C1].clone();
    replace_c1(&mut session, replacement);
    session.mark_saved();

    let fresh = capture_text_base(&session.design);
    assert_eq!(fresh.text(), base.text());
    assert_ne!(session.design.tier_ids[C1], old_id);
    assert!(!session.is_dirty());
    let before = SessionState::capture(&session);

    let problem = base
        .plan_apply(&session.design, &edited, &[])
        .expect_err("the captured tier id was retired");
    assert_stale(&problem);
    before.assert_unchanged(&session);
    assert_eq!(apply_plan(&mut session, plan), Err(ApplyError::DesignMoved));
    before.assert_unchanged(&session);

    let fresh_plan = fresh
        .plan_apply(&session.design, &edited, &[])
        .expect("capturing the replacement tier allows the edit");
    apply_plan(&mut session, fresh_plan)
        .expect("the fresh plan applies")
        .expect("the new C1's angle changes");
    let mut expected = before.design;
    expected.tiers[C1].angle_deg = 35.0;
    assert_design_eq(&session.design, &expected);
}

#[test]
fn a_prepared_rename_is_stale_after_a_concave_tier_takes_the_name() {
    let mut session = EditorSession::with_history(fixture(), History::new());
    let base = capture_text_base(&session.design);
    let edited = base.text().replace("n C1", "n Groove");
    let plan = base
        .plan_apply(&session.design, &edited, &[])
        .expect("Groove is an available name");
    assert_eq!(plan.state.tiers[C1].name, "Groove");

    session
        .apply(Edit::AddConcaveTier {
            index: 0,
            tier: groove(),
        })
        .expect("add a concave tier named Groove");
    let before = SessionState::capture(&session);
    assert_eq!(apply_plan(&mut session, plan), Err(ApplyError::DesignMoved));
    before.assert_unchanged(&session);
}
