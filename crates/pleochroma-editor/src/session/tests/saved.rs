//! Saved revisions and result staleness have different lifetimes.

use super::*;
use crate::{optimize_view::certified_candidate, session::saved::SavedState};
use pleochroma_cut_core::{
    EditRefusal, OptimizeOutcome, TierId,
    optimize::{MaterializeError, materialize_outcome},
};

/// Compare the complete session on refusals, including the numeric generation
/// (a second handle to a shared counter alone would mask a spurious increment).
#[derive(Clone, Debug, PartialEq)]
pub struct SessionState {
    design: Design,
    tier_ids: Vec<TierId>,
    concave_tier_ids: Vec<TierId>,
    next_tier_id: u64,
    history: History,
    selection: BTreeSet<usize>,
    concave: Option<usize>,
    saved: SavedState,
    document: *const (),
    dirty: bool,
    notice: Option<RelationNotice>,
    counter: *const AtomicU64,
    generation: u64,
}

pub fn session_state(session: &EditorSession) -> SessionState {
    SessionState {
        design: session.design.clone(),
        tier_ids: session.design.tier_ids.clone(),
        concave_tier_ids: session.design.concave_tier_ids.clone(),
        next_tier_id: session.design.next_tier_id,
        history: session.history().clone(),
        selection: session.multi_selected.clone(),
        concave: session.selected_concave,
        saved: session.saved.clone(),
        document: session.saved.document_identity(),
        dirty: session.is_dirty(),
        notice: session.relation_notice.clone(),
        counter: Arc::as_ptr(&session.generation),
        generation: session.current_generation(),
    }
}

/// A waiting notice without changing the source identity of a certified design.
pub fn seed_pending_notice(session: &mut EditorSession) {
    session.relation_notice = Some(RelationNotice {
        cleared: vec![ClearedRelation {
            tier: "P2".into(),
            relation: "P1 - 2".into(),
        }],
    });
}

pub fn outcome_fixture(
    with_relation: bool,
    factor: f64,
) -> (EditorSession, Design, OptimizeOutcome) {
    let (design, accepted, candidate) = certified_candidate(with_relation, factor);
    let outcome = OptimizeOutcome {
        provenance: candidate.provenance,
        before: candidate.after,
        before_score: candidate.score,
        before_yield_loss_pct: candidate.yield_loss_pct,
        after: candidate.after,
        after_score: candidate.score,
        after_yield_loss_pct: candidate.yield_loss_pct,
        evaluations: 1,
        changes: candidate.changes,
        cancelled: false,
        polish_evaluations: 0,
        polish_improvement: 0.0,
    };
    (
        EditorSession::with_history(design, History::new()),
        accepted,
        outcome,
    )
}

fn pavilion() -> EditorSession {
    let mut design = EditorSession::from_spec(fresh_spec()).design;
    design
        .tiers
        .push(tier("P1", -40.0, &[], MeetConstraint::ScaleReference(0.5)));
    design.ensure_tier_ids();
    EditorSession::with_history(
        design,
        History::with_coalesce_window(ANGLE_NUDGE_COALESCE_WINDOW),
    )
}

fn nudge(session: &mut EditorSession, time: u64) {
    let generation = session.current_generation();
    let outcome = session
        .nudge_angles(&[0], -0.25, ms(time))
        .unwrap()
        .unwrap();
    assert_eq!(outcome.change.unwrap().generation, generation + 1);
    assert_eq!(session.current_generation(), generation + 1);
}

#[test]
fn a_replacement_continues_the_generation_counter_and_reads_clean() {
    let mut session = EditorSession::fresh();
    session
        .apply(Edit::AddTier {
            index: 0,
            tier: tier("T", 0.0, &[], MeetConstraint::ScaleReference(0.3)),
        })
        .unwrap();
    let captured = Arc::clone(&session.generation);
    assert!(session.is_dirty());
    session.replace_with(EditorSession::fresh());
    assert_eq!(captured.load(Ordering::Relaxed), 2);
    assert!(!session.is_dirty());
    session
        .apply(Edit::AddTier {
            index: 0,
            tier: tier("T", 0.0, &[], MeetConstraint::ScaleReference(0.3)),
        })
        .unwrap();
    assert!(session.is_dirty());
    session.mark_saved();
    assert!(!session.is_dirty());
}

#[test]
fn a_design_the_user_created_is_unsaved_until_saved() {
    // Built but not marked: a load or an app's startup placeholder reads clean.
    let built = EditorSession::from_template(fresh_spec(), 1);
    assert!(!built.is_dirty(), "a built session is clean until marked");

    let mut created = built.created_by_user();
    assert!(created.is_dirty());
    created.mark_saved();
    assert!(!created.is_dirty(), "saving makes it clean");

    // Marked after a wholesale replacement, as the front ends do.
    let mut open = EditorSession::fresh();
    open.replace_with(EditorSession::from_spec(fresh_spec()));
    assert!(!open.is_dirty(), "a replacement alone reads clean");
    open.mark_unsaved();
    assert!(open.is_dirty());
    open.apply(Edit::AddTier {
        index: 0,
        tier: tier("T", 0.0, &[], MeetConstraint::ScaleReference(0.3)),
    })
    .unwrap();
    open.undo().unwrap();
    assert!(
        open.is_dirty(),
        "edits and undo never read as the saved state"
    );
    open.mark_saved();
    assert!(!open.is_dirty());
}

#[test]
fn saving_nudging_and_undoing_reads_as_saved() {
    let mut session = pavilion();
    nudge(&mut session, 0);
    session.mark_saved();
    let saved = session.design.clone();
    let generation = session.current_generation();
    let counter = Arc::clone(&session.generation);
    nudge(&mut session, 50);
    assert!(session.is_dirty());
    assert_eq!(session.history().len_undo(), 2);
    assert_eq!(session.undo().unwrap().unwrap().generation, generation + 2);
    assert_eq!(counter.load(Ordering::Relaxed), generation + 2);
    assert_eq!(session.design, saved);
    assert_eq!(session.design.tier_ids, saved.tier_ids);
    assert!(!session.is_dirty());
    assert!(session.redo().unwrap().is_some());
    assert!(session.is_dirty());
}

#[test]
fn saving_splits_one_run_and_the_next_two_nudges_merge() {
    let mut session = pavilion();
    nudge(&mut session, 0);
    let depth = session.history().len_undo();
    session.mark_saved();
    let saved = session.design.clone();
    nudge(&mut session, 1);
    nudge(&mut session, 2);
    assert_eq!(session.history().len_undo(), depth + 1);
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, saved);
    assert!(!session.is_dirty());
}

#[test]
fn a_restored_autosave_reads_as_unsaved() {
    let mut source = pavilion();
    nudge(&mut source, 0);
    let mut restored = EditorSession::with_history(source.design, source.history);
    let design_id = restored.current_design_id();
    let history = restored.history().clone();
    assert!(!restored.is_dirty());
    restored.mark_unsaved_without_edit();
    assert!(restored.is_dirty());
    assert_eq!(restored.history(), &history);
    assert_eq!(restored.current_design_id(), design_id);
    restored.undo().unwrap().unwrap();
    assert!(restored.is_dirty());
    restored.redo().unwrap().unwrap();
    assert!(restored.is_dirty());
    restored.mark_saved();
    assert!(!restored.is_dirty());
}

#[test]
fn replacement_preserves_explicit_unsaved_marks_and_bumps_once() {
    let mut session = EditorSession::fresh();
    let counter = Arc::clone(&session.generation);
    let created = EditorSession::from_spec(fresh_spec()).created_by_user();
    assert_eq!(created.current_generation(), 0);
    session.replace_with(created);
    assert!(session.is_dirty());
    assert!(Arc::ptr_eq(&session.generation, &counter));
    assert_eq!(counter.load(Ordering::Relaxed), 1);
    session.replace_with(EditorSession::from_template(fresh_spec(), 1));
    assert!(!session.is_dirty());
    session.mark_unsaved();
    assert!(session.is_dirty());
    assert_eq!(counter.load(Ordering::Relaxed), 2);
}

#[test]
fn installing_an_edited_document_preserves_its_saved_revision() {
    let mut session = EditorSession::fresh();
    let mut edited = pavilion();
    nudge(&mut edited, 0);
    edited.mark_saved();
    let saved = edited.design.clone();
    nudge(&mut edited, 1);
    let loaded = EditorSession::with_history(edited.design.clone(), edited.history().clone());
    let counter = Arc::clone(&session.generation);
    session.replace_with(edited);
    assert_eq!(counter.load(Ordering::Relaxed), 1);
    assert!(session.is_dirty());
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, saved);
    assert!(!session.is_dirty());
    session.redo().unwrap().unwrap();
    assert!(session.is_dirty());

    let generation = session.current_generation();
    session.replace_with(loaded);
    assert!(Arc::ptr_eq(&session.generation, &counter));
    assert_eq!(counter.load(Ordering::Relaxed), generation + 1);
    assert_eq!(session.history_position(), 2);
    assert!(!session.is_dirty());
}

#[test]
fn loaded_history_ends_the_incoming_run_and_remembers_its_position() {
    let mut source = pavilion();
    nudge(&mut source, 0);
    let mut loaded = EditorSession::with_history(source.design, source.history);
    assert!(!loaded.is_dirty());
    let saved = loaded.design.clone();
    nudge(&mut loaded, 1);
    assert_eq!(loaded.history_position(), 2);
    loaded.undo().unwrap().unwrap();
    assert_eq!(loaded.design, saved);
    assert!(!loaded.is_dirty());

    let mut middle = EditorSession::with_history(loaded.design, loaded.history);
    assert!(!middle.is_dirty());
    middle.redo().unwrap().unwrap();
    assert!(middle.is_dirty());
    middle.jump_to(1).unwrap();
    assert!(!middle.is_dirty());
    middle.undo().unwrap().unwrap();
    assert!(middle.is_dirty());

    let mut base = EditorSession::with_history(middle.design, middle.history);
    assert!(!base.is_dirty());
    nudge(&mut base, 2);
    nudge(&mut base, 3);
    assert_eq!(base.history().len_total(), 1);
    base.undo().unwrap().unwrap();
    assert!(!base.is_dirty());
}

#[test]
fn jumps_return_to_the_saved_revision_but_a_branch_at_the_same_depth_is_dirty() {
    let mut session = pavilion();
    nudge(&mut session, 0);
    session.mark_saved();
    let saved = session.design.clone();
    let revision = session.history_entries()[0].revision;
    nudge(&mut session, 1);
    session.jump_to(0).unwrap();
    assert!(session.is_dirty());
    session.jump_to_mapped(1).0.unwrap();
    assert_eq!(session.design, saved);
    assert!(!session.is_dirty());
    seed_pending_notice(&mut session);
    let before = session_state(&session);
    assert_eq!(session.jump_to(1).unwrap().change, None);
    assert_eq!(session_state(&session), before);
    session.jump_to(0).unwrap();
    session.nudge_angles(&[0], -0.5, ms(2)).unwrap().unwrap();
    assert_eq!(session.history_position(), 1);
    assert_ne!(session.history_entries()[0].revision, revision);
    assert_ne!(session.design, saved);
    assert!(session.is_dirty());
    session.undo().unwrap().unwrap();
    session.redo().unwrap().unwrap();
    assert!(session.is_dirty());
}

#[test]
fn asynchronous_capture_splits_the_old_run_but_completion_keeps_the_new_run() {
    let mut session = pavilion();
    nudge(&mut session, 0);
    let snapshot = session.design.clone();
    let token = session.save_point();
    assert!(session.is_dirty());
    nudge(&mut session, 1);
    let generation = session.current_generation();
    session.mark_saved_at(token);
    assert_eq!(session.current_generation(), generation);
    assert!(session.is_dirty());
    nudge(&mut session, 2);
    assert_eq!(session.history_position(), 2);
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, snapshot);
    assert!(!session.is_dirty());
}

#[test]
fn only_successful_writes_move_the_saved_point() {
    let mut session = pavilion();
    nudge(&mut session, 0);
    let token = session.save_point();
    let saved = session.design.clone();
    session.mark_saved_at(token);
    assert!(!session.is_dirty());
    assert_eq!(session.current_generation(), 1);
    nudge(&mut session, 1);
    let failed = session.save_point();
    drop(failed);
    assert!(session.is_dirty());
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, saved);
    assert!(!session.is_dirty());
}

#[test]
fn a_replaced_documents_token_cannot_mark_the_same_revision_saved() {
    let mut session = pavilion();
    nudge(&mut session, 0);
    let token = session.save_point();
    let previous = session.history_entries()[0].revision;
    let counter = Arc::clone(&session.generation);
    let mut other = pavilion();
    other.nudge_angles(&[0], -1.0, ms(0)).unwrap().unwrap();
    assert_eq!(other.history_entries()[0].revision, previous);
    session.replace_with(other.created_by_user());
    assert!(Arc::ptr_eq(&session.generation, &counter));
    assert_eq!(counter.load(Ordering::Relaxed), 2);
    let before = session_state(&session);
    session.mark_saved_at(token);
    assert_eq!(session_state(&session), before);
    assert!(session.is_dirty());
}

#[test]
fn two_live_documents_sharing_a_counter_keep_separate_save_tokens() {
    let mut first = pavilion();
    let mut second = pavilion();
    second.continue_generation_from(&first);
    nudge(&mut first, 0);
    nudge(&mut second, 0);
    assert!(Arc::ptr_eq(&first.generation, &second.generation));
    assert_eq!(
        first.history_entries()[0].revision,
        second.history_entries()[0].revision
    );
    let token = first.save_point();
    second.mark_saved_at(token);
    assert!(second.is_dirty());
    assert!(first.is_dirty());
    second.undo().unwrap().unwrap();
    assert!(!second.is_dirty());
}

// Alternate exact angles. These are separately applied edits, never a nudge run.
fn push_step(session: &mut EditorSession) {
    let old = session.design.tiers[0].angle_deg;
    let new = if old < -40.0 { -40.0 } else { -41.0 };
    session
        .apply(Edit::RetargetAngles {
            changes: vec![(0, old, new)],
        })
        .unwrap();
}

fn history_capacity() -> usize {
    let mut session = pavilion();
    for depth in 0..10_000 {
        push_step(&mut session);
        if session.history_position() == depth {
            return depth;
        }
    }
    panic!("the bounded history never evicted an independent step");
}

#[test]
fn merging_at_capacity_preserves_the_base_until_a_real_push() {
    let capacity = history_capacity();
    let mut session = pavilion();
    let start = session.design.clone();
    for _ in 1..capacity {
        push_step(&mut session);
    }
    nudge(&mut session, 0);
    let first = session.history_entries()[0].revision;
    nudge(&mut session, 1);
    assert_eq!(session.history_position(), capacity);
    assert_eq!(session.history_entries()[0].revision, first);
    session.jump_to(0).unwrap();
    assert_eq!(session.design, start);
    assert!(!session.is_dirty());
    session.jump_to(capacity).unwrap();
    push_step(&mut session);
    assert_ne!(session.history_entries()[0].revision, first);
    session.jump_to(0).unwrap();
    assert_ne!(session.design, start);
    assert!(session.is_dirty());
}

#[test]
fn an_evicted_revision_can_be_the_saved_base_for_exactly_one_push() {
    let capacity = history_capacity();
    let mut session = pavilion();
    nudge(&mut session, 0);
    nudge(&mut session, 1);
    let saved = session.design.clone();
    let token = session.save_point();
    for _ in 0..capacity {
        push_step(&mut session);
    }
    assert_eq!(session.history_position(), capacity);
    session.mark_saved_at(token);
    assert!(session.is_dirty());
    session.jump_to(0).unwrap();
    assert_eq!(session.design, saved);
    assert!(!session.is_dirty());
    session.jump_to(capacity).unwrap();
    push_step(&mut session);
    session.jump_to(0).unwrap();
    assert!(session.is_dirty());
}

#[test]
fn replacing_a_full_branch_does_not_evict_its_base() {
    let capacity = history_capacity();
    for save_first in [false, true] {
        let mut session = pavilion();
        let base = session.design.clone();
        nudge(&mut session, 0);
        if save_first {
            session.mark_saved();
        }
        for _ in 1..capacity {
            push_step(&mut session);
        }
        session.jump_to(0).unwrap();
        for _ in 0..capacity {
            push_step(&mut session);
        }
        assert_eq!(session.history_position(), capacity);
        session.jump_to(0).unwrap();
        assert_eq!(session.design, base);
        assert_eq!(session.is_dirty(), save_first);
    }
}

#[test]
fn signed_and_displayed_nudges_report_only_real_changes() {
    for displayed in [false, true] {
        let mut session = pavilion();
        let start = session.design.clone();
        let action = if displayed {
            EditorSession::nudge_displayed_angles
        } else {
            EditorSession::nudge_angles
        };
        seed_pending_notice(&mut session);
        let before = session_state(&session);
        for (targets, delta) in [(&[][..], 1.0), (&[0, 9], 1.0), (&[0], 0.0)] {
            assert_eq!(action(&mut session, targets, delta, ms(0)).unwrap(), None);
            assert_eq!(session_state(&session), before);
        }
        let outcome = action(&mut session, &[0], 1.0, ms(1)).unwrap().unwrap();
        assert_eq!(outcome.stops, [] as [NudgeStop; 0]);
        assert_eq!(outcome.change.unwrap().generation, 1);
        assert_eq!(session.current_generation(), 1);
        assert_eq!(session.history_position(), 1);
        assert!(session.is_dirty());
        assert!(session.take_relation_notice().is_none());
        let target: f64 = if displayed { -41.0 } else { -39.0 };
        assert_eq!(
            session.design.tiers[0].angle_deg.to_bits(),
            target.to_bits()
        );
        session.undo().unwrap().unwrap();
        assert_eq!(session.design, start);
        assert!(!session.is_dirty());
    }
}

#[test]
fn signed_and_displayed_nudges_preserve_the_session_on_refusal() {
    let mut session = EditorSession::fresh();
    session
        .generate_step_series_linked("S", "20", "5", 2, "0 12", "")
        .unwrap();
    session.multi_selected.extend([0, 1]);
    session.mark_saved();
    seed_pending_notice(&mut session);
    let before = session_state(&session);
    for action in [
        EditorSession::nudge_angles,
        EditorSession::nudge_displayed_angles,
    ] {
        let error = action(&mut session, &[1], 0.5, ms(0)).unwrap_err();
        assert_eq!(error.reason, EditRefusal::FollowsRelation);
        assert_eq!(error.index, 1);
        assert_eq!(session_state(&session), before);
    }
}

fn prepare_apply(session: &mut EditorSession) {
    assert!(session.design.tier_relations.is_empty());
    session.multi_selected.extend([0, 2]);
    session.selected_concave = Some(0);
    seed_pending_notice(session);
    session.mark_saved();
    assert!(!session.is_dirty());
}

fn refused_outcome(session: &mut EditorSession, outcome: &OptimizeOutcome) -> EditError {
    prepare_apply(session);
    let counter = Arc::clone(&session.generation);
    let before = session_state(session);
    let error = session.apply_optimize_outcome(outcome).unwrap_err();
    assert_eq!(session_state(session), before);
    assert_eq!(counter.load(Ordering::Relaxed), before.generation);
    assert!(!session.is_dirty());
    error
}

#[test]
fn a_failed_optimize_apply_changes_nothing() {
    let (mut session, accepted, outcome) = outcome_fixture(false, 1.03);
    assert_eq!(
        materialize_outcome(&session.design, &outcome).unwrap().0,
        accepted
    );
    let index = session.design.tiers.len() - 1;
    assert!(outcome.changes.iter().any(|change| change.index == index));
    session.apply(Edit::RemoveTier { index }).unwrap();
    assert_eq!(session.design.tiers.len(), index);
    let gate = materialize_outcome(&session.design, &outcome).unwrap_err();
    let error = refused_outcome(&mut session, &outcome);
    match gate {
        MaterializeError::Edit(edit) => {
            assert_eq!(error.reason, edit.reason);
            assert_eq!(error.index, index);
            assert_eq!(error.tier_count, edit.tier_count);
            assert_eq!(
                error.detail.as_deref(),
                Some("Tier #5 no longer exists. Run Optimize again.")
            );
        }
        other => {
            assert_eq!(error.reason, EditRefusal::WholeDesign);
            assert_eq!(error.detail, Some(other.to_string()));
        }
    }
    session.undo().unwrap().unwrap();
    assert!(session.is_dirty());
    session.redo().unwrap().unwrap();
    assert!(!session.is_dirty());
}

#[test]
fn a_failed_optimize_apply_without_relations_changes_nothing() {
    let (mut session, accepted, mut outcome) = outcome_fixture(false, 1.03);
    assert_eq!(
        materialize_outcome(&session.design, &outcome).unwrap().0,
        accepted
    );
    // Keep source identity exact and make only one recorded parameter stale.
    let index = outcome.changes[2].index;
    outcome.changes[2].from_deg += 1.0;
    let error = refused_outcome(&mut session, &outcome);
    assert_eq!(error.index, index);
    let MaterializeError::Edit(edit) = materialize_outcome(&session.design, &outcome).unwrap_err()
    else {
        panic!("a stale angle must identify its tier");
    };
    assert_eq!(error.reason, edit.reason);
    assert_eq!(error.tier_count, edit.tier_count);
    assert_eq!(
        error.detail.as_deref(),
        Some("The angle of tier #3 (C2) has changed. Run Optimize again.")
    );
}

#[test]
fn absent_provenance_preserves_the_whole_design_diagnostic() {
    let (mut session, _, mut outcome) = outcome_fixture(false, 1.03);
    outcome.provenance = None;
    let gate = materialize_outcome(&session.design, &outcome).unwrap_err();
    assert!(matches!(gate, MaterializeError::Preservation(_)));
    let error = refused_outcome(&mut session, &outcome);
    assert_eq!(error.reason, EditRefusal::WholeDesign);
    assert_eq!(error.detail, Some(gate.to_string()));
}

#[test]
fn unchanged_optimize_outcomes_return_zero_without_expiring_a_notice() {
    let (mut session, accepted, outcome) = outcome_fixture(false, 1.0);
    assert_eq!(accepted, session.design);
    assert!(outcome.provenance.is_some());
    prepare_apply(&mut session);
    let before = session_state(&session);
    assert_eq!(session.apply_optimize_outcome(&outcome), Ok(0));
    assert_eq!(session_state(&session), before);
}

#[test]
fn optimize_changes_all_accepted_tiers_in_one_undo_step() {
    let (mut session, accepted, outcome) = outcome_fixture(false, 1.03);
    let original = session.design.clone();
    let count = original.tiers.len();
    assert!(
        original
            .tiers
            .iter()
            .zip(&accepted.tiers)
            .all(|(a, b)| a != b)
    );
    prepare_apply(&mut session);
    assert_eq!(session.apply_optimize_outcome(&outcome), Ok(count));
    assert_eq!(session.design, accepted);
    assert_eq!(session.design.tier_ids, accepted.tier_ids);
    assert_eq!(session.current_generation(), 1);
    assert!(session.is_dirty());
    assert_eq!(session.history_position(), 1);
    assert!(session.undo_hint().starts_with("Optimize "));
    assert!(session.take_relation_notice().is_none());
    session.undo().unwrap().unwrap();
    assert_eq!(session.design, original);
    assert_eq!(session.current_generation(), 2);
    assert!(!session.is_dirty());
}

#[test]
fn applying_an_optimize_outcome_returns_the_number_of_changed_tiers() {
    let (source, accepted, outcome) = crate::optimize_view::test_support::certified_outcome();
    let mut session = EditorSession::with_history(source, History::new());
    assert!(outcome.provenance.is_some(), "the fixture is certified");
    assert_eq!(session.apply_optimize_outcome(&outcome), Ok(5));
    assert_eq!(session.design, accepted);
}
