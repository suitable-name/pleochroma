//! Positive geometry tests for the certified preview/session/History path.
use super::*;
use crate::optimize_view::test_support::{certified_fixture, stretched};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    AngleChange, History, ObjectiveComponents,
    meet_preservation::{MeetPreservationBaseline, PreservationPolicy},
    optimize::{OptimizationProvenance, authoring_identity},
};
use std::sync::Arc;

#[test]
fn preview_apply_undo_redo_reproduce_the_certified_state_with_followers() {
    let (original, accepted, candidate) = certified_fixture();
    assert_eq!(
        build_candidate_preview_design(&original, &candidate).unwrap(),
        accepted
    );
    let mut session = EditorSession::fresh();
    session.design = original.clone();
    session.mark_saved();
    let generation = session.current_generation();
    let changed = crate::optimize_view::candidate_change_count(&original, &candidate)
        .expect("the candidate fits the design");
    assert_eq!(apply_candidate(&mut session, &candidate).unwrap(), changed);
    assert_eq!(changed, original.tiers.len());
    assert_eq!(session.design, accepted);
    assert_eq!(session.current_generation(), generation + 1);
    assert!(session.is_dirty());
    assert_eq!(session.history().len_undo(), 1);
    // The label describes the cutter's action, including the number of changed tiers.
    let label = session.history_entries().last().unwrap().label.clone();
    assert!(
        label.starts_with("Optimize ") && (label.ends_with(" tier") || label.ends_with(" tiers")),
        "{label}"
    );
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design, original);
    assert_eq!(session.current_generation(), generation + 2);
    assert!(!session.is_dirty());
    assert!(session.redo().unwrap().is_some());
    assert_eq!(session.current_generation(), generation + 3);
    assert!(session.is_dirty());
    assert_eq!(session.design, accepted);
    assert!(session.undo().unwrap().is_some());
    assert!(
        session.undo().unwrap().is_none(),
        "the entire result is one edit"
    );
}

#[test]
fn altered_or_stale_certified_candidates_never_touch_history() {
    let (original, _, candidate) = certified_fixture();
    let mut altered = candidate.clone();
    altered.mast_changes.pop();
    let mut session = EditorSession::fresh();
    session.design = original.clone();
    let error = tests::refused_apply(&mut session, &altered);
    assert_eq!(
        error,
        checked_candidate(&original, &altered)
            .unwrap_err()
            .to_string()
    );
    assert_eq!(session.design, original);
    assert!(session.undo().unwrap().is_none());

    session.design.tiers[4].name = "Edited since search".into();
    let gate = checked_candidate(&session.design, &candidate).unwrap_err();
    assert!(matches!(gate, MaterializeError::Preservation(_)));
    assert_eq!(
        tests::refused_apply(&mut session, &candidate),
        gate.to_string()
    );
}

#[test]
fn a_shifted_source_retains_the_pre_shift_geometry_gate() {
    let (original, accepted, mut candidate) = certified_fixture();
    let seeded = stretched(&original, 1.01);
    for change in &mut candidate.changes {
        change.from_deg = seeded.tiers[change.index].angle_deg;
    }
    for change in &mut candidate.mast_changes {
        let MeetConstraint::ScaleReference(mast) = seeded.tiers[change.index].constraint else {
            unreachable!()
        };
        change.from_mast = mast;
    }
    let provenance = candidate.provenance.as_mut().unwrap();
    provenance.source = authoring_identity(&seeded).unwrap().into();
    provenance.masts = candidate
        .mast_changes
        .iter()
        .map(|m| (m.index, m.from_mast, m.to_mast))
        .collect();
    assert_ne!(seeded, original);
    assert_eq!(
        build_candidate_preview_design(&seeded, &candidate).unwrap(),
        accepted
    );
    assert!(
        build_candidate_preview_design(&original, &candidate).is_err(),
        "the parameter source is still exact"
    );
}

#[test]
fn a_free_tier_candidate_moves_its_follower_without_a_mast_change() {
    // The octahedron fixture with three free crown tiers: C1 follows C0, keeps its mast
    // and is re-evaluated when C0 turns. The tiny turn keeps the girdle outline inside the
    // geometry gate's accuracy bar, because C1's plane turns about its fixed mast.
    let (mut original, _, _) = certified_fixture();
    for index in [0, 2, 3] {
        original.tiers[index].constraint = MeetConstraint::MeetExisting;
    }
    let mut accepted = original.clone();
    accepted.tiers[0].angle_deg += 0.00005;
    for (index, angle) in accepted.evaluate_relations().expect("the relation reads") {
        accepted.tiers[index].angle_deg = angle;
    }
    assert_ne!(
        accepted.tiers[1].angle_deg, original.tiers[1].angle_deg,
        "C1 follows C0"
    );
    assert_eq!(
        accepted.tiers[1].constraint, original.tiers[1].constraint,
        "the follower keeps its mast"
    );
    let baseline = Arc::new(MeetPreservationBaseline::capture(&original).expect("captures"));
    let facts = baseline
        .validate(&accepted, PreservationPolicy::OPTIMIZE)
        .expect("the turn stays inside the geometry gate");
    let provenance = OptimizationProvenance {
        source: authoring_identity(&original).expect("identity").into(),
        candidate: authoring_identity(&accepted).expect("identity"),
        scoring: "geometry-only fixture".into(),
        policy: PreservationPolicy::OPTIMIZE,
        masts: Vec::new(),
        diagnostics: baseline.diagnostics(),
        preservation: facts,
    };
    let candidate = OptimizeCandidate {
        provenance: Some(provenance),
        preservation_baseline: Some(baseline),
        changes: vec![AngleChange {
            index: 0,
            from_deg: original.tiers[0].angle_deg,
            to_deg: accepted.tiers[0].angle_deg,
        }],
        mast_changes: Vec::new(),
        after: ObjectiveComponents {
            windowing_pct: 0.0,
            extinction_pct: 0.0,
            tilt_brilliance_pct: 0.0,
        },
        score: 0.0,
        tone: None,
        yield_loss_pct: 0.0,
        look: None,
    };
    let mut session = EditorSession::with_history(original.clone(), History::new());
    assert_eq!(apply_candidate(&mut session, &candidate), Ok(2));
    assert_eq!(session.design, accepted);
    assert!(session.undo().expect("undo").is_some());
    assert_eq!(session.design, original);
    assert!(
        session.undo().expect("undo").is_none(),
        "the result is one undo step"
    );
}
