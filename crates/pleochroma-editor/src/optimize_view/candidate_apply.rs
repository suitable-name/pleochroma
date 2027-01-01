//! Previewing and applying one Optimize candidate: its angle changes and the mast changes
//! that go with them, with the tiers that follow a relation moved along.
//!
//! Every result form keeps the complete accepted state, masts included. The session derives
//! relation followers within the same undo step.

use crate::EditorSession;
use pleochroma_cut_core::{
    AngleChange, Design, Edit, OptimizeCandidate, optimize::MaterializeError,
};

pub(super) fn checked_candidate(
    design: &Design,
    candidate: &OptimizeCandidate,
) -> Result<(Design, Edit, usize), MaterializeError> {
    let result = pleochroma_cut_core::optimize::materialize_candidate(design, candidate)?;
    crate::session::check_delivered_relations(&result.0)?;
    Ok(result)
}

/// The refusal text a front end shows when `candidate` cannot be materialized against
/// `design`: the sentence Apply gives, behind the preview's prefix.
pub(super) fn preview_error_text(
    design: &Design,
    candidate: &OptimizeCandidate,
    error: &MaterializeError,
) -> String {
    format!(
        "Cannot preview this candidate: {}",
        candidate_refusal(design, candidate, error)
    )
}

/// A clone of `design` with `candidate` applied: its angles, its masts, and the angles the
/// tiers that follow a relation then have. The candidate a preview or the compare window
/// shows.
///
/// Never touches history. Invalid or stale input returns an explicit error naming a stale
/// tier as the tier table names it.
///
/// # Errors
///
/// A message when the candidate is stale, carries no provenance, or fails the geometry gate.
pub fn build_candidate_preview_design(
    design: &Design,
    candidate: &OptimizeCandidate,
) -> Result<Design, String> {
    checked_candidate(design, candidate)
        .map(|(preview, _, _)| preview)
        .map_err(|error| preview_error_text(design, candidate, &error))
}

/// Applies a certified candidate as one undo step. Returns the number of changed tiers,
/// including followers. A positive count advances generation once. A zero count leaves
/// the session unchanged.
///
/// # Errors
///
/// A stale parameter identifies its tier. A provenance or geometry refusal reports
/// the cause for the design as a whole. A failed gate or session edit preserves the
/// session, including its saved mark, generation and any pending notice. The caller
/// owns the pending candidate and can discard it on refusal.
pub fn apply_candidate(
    session: &mut EditorSession,
    candidate: &OptimizeCandidate,
) -> Result<usize, String> {
    let (_, batch, changed) = checked_candidate(&session.design, candidate)
        .map_err(|error| candidate_refusal(&session.design, candidate, &error))?;
    let applied = session.apply_materialized(batch, changed);
    applied
        .map_err(|error| crate::edit_error_text::session_edit_error_text(&session.design, &error))
}

/// Name the parameter that no longer matches using the same row number and name as
/// Optimize. Keep the gate's own diagnostic for all other causes, including provenance.
fn candidate_refusal(
    design: &Design,
    candidate: &OptimizeCandidate,
    error: &MaterializeError,
) -> String {
    materialize_refusal(
        design,
        error,
        &candidate.changes,
        candidate
            .mast_changes
            .iter()
            .map(|change| (change.index, change.from_mast)),
    )
}

/// The refusal text for a candidate or outcome that cannot be materialized against
/// `design`.
///
/// A stale parameter names its tier and parameter as the tier table shows them, followed
/// by "Run Optimize again"; a tier the design no longer has names its one-based position;
/// any other cause keeps the gate's own diagnostic.
pub(super) fn materialize_refusal(
    design: &Design,
    error: &MaterializeError,
    angles: &[AngleChange],
    masts: impl Iterator<Item = (usize, f64)>,
) -> String {
    let MaterializeError::Edit(edit) = error else {
        return error.to_string();
    };
    crate::session::stale_parameter(design, edit, angles, masts)
        .unwrap_or_else(|| crate::edit_error_text::edit_error_text(design, edit))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        optimize_view::{certified_candidate, test_support::tier},
        session::{
            SessionEditError,
            tests::saved::{seed_pending_notice, session_state},
        },
    };
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{
        AngleChange, EditError, History, MastChange, ObjectiveComponents, design::RelationError,
        optimize::materialize_candidate,
    };
    use std::time::Duration;

    /// `A` (tier 1) at 40 degrees with mast 0.6, `B` at 38 degrees with mast 0.5, and `C`
    /// at 20 degrees.
    fn session() -> EditorSession {
        let mut session = EditorSession::fresh();
        session
            .design
            .tiers
            .push(tier("A", 40.0, MeetConstraint::ScaleReference(0.6)));
        session
            .design
            .tiers
            .push(tier("B", 38.0, MeetConstraint::ScaleReference(0.5)));
        session
            .design
            .tiers
            .push(tier("C", 20.0, MeetConstraint::ScaleReference(0.4)));
        session.design.ensure_tier_ids();
        session
    }

    /// Makes `B` follow `A - 2`.
    fn follow(session: &mut EditorSession) {
        let relation = session.design.parse_relation("A - 2").expect("reads");
        let id = session.design.tier_ids[1];
        session.design.tier_relations.insert(id, relation);
    }

    fn candidate(changes: Vec<AngleChange>, mast_changes: Vec<MastChange>) -> OptimizeCandidate {
        OptimizeCandidate {
            provenance: None,
            preservation_baseline: None,
            changes,
            mast_changes,
            after: ObjectiveComponents {
                windowing_pct: 0.0,
                extinction_pct: 0.0,
                tilt_brilliance_pct: 0.0,
            },
            score: 0.0,
            tone: None,
            yield_loss_pct: 0.0,
            look: None,
        }
    }

    fn move_a() -> OptimizeCandidate {
        candidate(
            vec![AngleChange {
                index: 0,
                from_deg: 40.0,
                to_deg: 42.0,
            }],
            vec![MastChange {
                index: 0,
                from_mast: 0.6,
                to_mast: 0.62,
            }],
        )
    }

    fn mast(design: &Design, index: usize) -> f64 {
        let MeetConstraint::ScaleReference(mast) = design.tiers[index].constraint else {
            panic!("tier {index} must be pinned");
        };
        mast
    }

    // --- the preview ---

    #[test]
    fn uncertified_preview_is_rejected_without_mutation() {
        let session = session();
        let preview = build_candidate_preview_design(&session.design, &move_a());
        assert!(
            preview.is_err(),
            "uncertified hand-built candidates cannot be previewed"
        );
        assert_eq!(session.design.tiers[0].angle_deg, 40.0);
        assert_eq!(mast(&session.design, 0), 0.6);
    }

    #[test]
    fn relations_do_not_authorize_an_uncertified_preview() {
        let mut session = session();
        follow(&mut session);
        let preview = build_candidate_preview_design(&session.design, &move_a());
        assert!(preview.is_err(), "relations do not replace source identity");
    }

    #[test]
    fn the_preview_rejects_a_change_for_a_missing_tier() {
        let session = session();
        let gone = candidate(
            vec![AngleChange {
                index: 9,
                from_deg: 1.0,
                to_deg: 2.0,
            }],
            vec![MastChange {
                index: 9,
                from_mast: 1.0,
                to_mast: 2.0,
            }],
        );
        let preview = build_candidate_preview_design(&session.design, &gone);
        assert!(preview.is_err(), "missing tiers cannot be silently skipped");
    }

    #[test]
    fn a_stale_preview_names_the_tier_that_moved() {
        let mut session = session();
        session.design.tiers[0].angle_deg = 41.0;
        let name = crate::tier_label::shown_tier_name(&session.design, 0);
        assert_eq!(
            build_candidate_preview_design(&session.design, &move_a()).unwrap_err(),
            format!(
                "Cannot preview this candidate: The angle of tier #1 ({name}) has changed. Run Optimize again."
            )
        );
    }

    // --- the edits ---

    #[test]
    fn uncertified_parameters_are_refused_by_the_candidate_gate() {
        let session = session();
        assert!(checked_candidate(&session.design, &move_a()).is_err());
    }

    /// The tier a refusal names, `None` for a geometry refusal that belongs to no tier.
    fn refused_tier(error: &MaterializeError) -> Option<usize> {
        match error {
            MaterializeError::Edit(edit) => Some(edit.index),
            _ => None,
        }
    }

    #[test]
    fn an_uncertified_candidate_is_a_geometry_refusal_that_names_no_tier() {
        // Tier 0 is a real, in-range tier: reporting a provenance refusal as "tier 0" would
        // point the cutter at a facet that is not the problem.
        let session = session();
        let error = checked_candidate(&session.design, &move_a()).unwrap_err();
        assert_eq!(refused_tier(&error), None, "{error}");
    }

    #[test]
    fn a_change_that_no_longer_fits_the_design_is_refused_by_tier() {
        let session = session();
        let wrong_angle = candidate(
            vec![AngleChange {
                index: 2,
                from_deg: 21.0,
                to_deg: 22.0,
            }],
            Vec::new(),
        );
        assert_eq!(
            refused_tier(&checked_candidate(&session.design, &wrong_angle).unwrap_err()),
            Some(2)
        );
        let wrong_mast = candidate(
            Vec::new(),
            vec![MastChange {
                index: 1,
                from_mast: 0.55,
                to_mast: 0.6,
            }],
        );
        assert_eq!(
            refused_tier(&checked_candidate(&session.design, &wrong_mast).unwrap_err()),
            Some(1)
        );
        let missing = candidate(
            vec![AngleChange {
                index: 7,
                from_deg: 40.0,
                to_deg: 41.0,
            }],
            Vec::new(),
        );
        assert_eq!(
            refused_tier(&checked_candidate(&session.design, &missing).unwrap_err()),
            Some(7)
        );
    }

    // --- applying ---

    #[test]
    fn uncertified_changes_leave_history_empty() {
        let mut session = session();
        let original = session.design.clone();
        assert!(apply_candidate(&mut session, &move_a()).is_err());
        assert_eq!(session.design, original);
        assert!(session.undo().expect("undo").is_none());
    }

    #[test]
    fn uncertified_changes_cannot_move_followers() {
        let mut session = session();
        follow(&mut session);
        let original = session.design.clone();
        assert!(apply_candidate(&mut session, &move_a()).is_err());
        assert_eq!(session.design, original);
        assert!(session.undo().expect("undo").is_none());
    }

    fn prepare_saved(session: &mut EditorSession) {
        session.multi_selected.extend([0, 2]);
        session.selected_concave = Some(0);
        session.mark_saved();
        seed_pending_notice(session);
        assert!(!session.is_dirty());
    }

    pub(super) fn refused_apply(
        session: &mut EditorSession,
        candidate: &OptimizeCandidate,
    ) -> String {
        prepare_saved(session);
        let before = session_state(session);
        let error = apply_candidate(session, candidate).unwrap_err();
        assert_eq!(session_state(session), before);
        assert!(!session.is_dirty());
        error
    }

    #[test]
    fn a_stale_candidate_changes_nothing_and_says_which_tier() {
        let mut session = session();
        session.design.tiers[0].angle_deg = 41.0;
        let name = crate::tier_label::shown_tier_name(&session.design, 0);
        assert_eq!(
            refused_apply(&mut session, &move_a()),
            format!("The angle of tier #1 ({name}) has changed. Run Optimize again.")
        );
    }

    #[test]
    fn a_refused_apply_leaves_the_session_saved_and_its_generation_alone() {
        let (source, accepted, candidate) = certified_candidate(true, 1.03);
        assert_eq!(
            build_candidate_preview_design(&source, &candidate).unwrap(),
            accepted
        );
        let mut session = EditorSession::with_history(source, History::new());
        session
            .set_tier_angle(0, 41.0, Duration::ZERO)
            .unwrap()
            .unwrap();
        let generation = session.current_generation();
        assert_eq!(
            refused_apply(&mut session, &candidate),
            "The angle of tier #1 (C0) has changed. Run Optimize again."
        );
        assert_eq!(session.current_generation(), generation);
    }

    #[test]
    fn a_missing_tier_uses_its_one_based_position() {
        let mut session = session();
        let mut candidate = move_a();
        candidate.changes[0].index = 7;
        assert_eq!(
            refused_apply(&mut session, &candidate),
            "Tier #8 no longer exists. Run Optimize again."
        );
    }

    #[test]
    fn a_missing_position_cannot_wrap_or_turn_a_design_error_into_a_tier_error() {
        let design = session().design;
        let mut candidate = move_a();
        candidate.changes[0].index = usize::MAX;
        let missing = MaterializeError::Edit(EditError::at(usize::MAX, design.tiers.len()));
        assert_eq!(
            candidate_refusal(&design, &candidate, &missing),
            "A tier in this result no longer exists. Run Optimize again."
        );

        let unrelated = MaterializeError::Edit(EditError::at(7, design.tiers.len()));
        assert_eq!(
            candidate_refusal(&design, &candidate, &unrelated),
            "Tier 8 is out of range: the design has 3 tiers."
        );
        let whole = MaterializeError::Edit(EditError::whole_design(design.tiers.len()));
        candidate.mast_changes[0].from_mast = 0.1;
        assert_eq!(
            candidate_refusal(&design, &candidate, &whole),
            whole.to_string()
        );
    }

    #[test]
    fn a_stale_mast_names_its_own_tier() {
        let (source, _, candidate) = certified_candidate(true, 1.03);
        let mut session = EditorSession::with_history(source, History::new());
        session.design.tiers[2].constraint = MeetConstraint::ScaleReference(0.55);
        assert_eq!(
            refused_apply(&mut session, &candidate),
            "The mast of tier #3 (C2) has changed. Run Optimize again."
        );
    }

    #[test]
    fn missing_provenance_reports_the_gate_reason_without_naming_a_tier() {
        let (source, _, mut candidate) = certified_candidate(true, 1.03);
        assert!(materialize_candidate(&source, &candidate).is_ok());
        candidate.provenance = None;
        let gate = materialize_candidate(&source, &candidate).unwrap_err();
        assert!(matches!(gate, MaterializeError::Preservation(_)));
        let mut session = EditorSession::with_history(source, History::new());
        let error = refused_apply(&mut session, &candidate);
        assert_eq!(error, gate.to_string());
        assert!(!error.is_empty() && !error.contains("tier #"), "{error}");
    }

    #[test]
    fn a_relation_refusal_leaves_the_session_saved() {
        let (source, accepted, candidate) = certified_candidate(true, 1.03);
        let (preview, batch, changed) = materialize_candidate(&source, &candidate).unwrap();
        assert_eq!(preview, accepted);
        assert_eq!(changed, source.tiers.len());

        // The public apply settles the same relations twice with the same drivers.
        // Exercise the session commit independently. Changing this relation *after*
        // materialization gives 89.5 degrees now but exceeds 90 after the stretch.
        let mut session = EditorSession::with_history(source, History::new());
        session.set_tier_relation(1, "C0 + 44.5").unwrap().unwrap();
        prepare_saved(&mut session);
        let before = session_state(&session);
        let error = session.apply_materialized(batch, changed).unwrap_err();
        assert_eq!(session_state(&session), before);
        assert!(!session.is_dirty());
        assert!(
            matches!(
                &error,
                SessionEditError::Relation(RelationError::OutOfRange { tier, value })
                    if tier == "C1" && *value > 90.0
            ),
            "{error}"
        );
        assert!(
            error.to_string().starts_with("C1 would come out at 90.35"),
            "{error}"
        );
    }

    #[test]
    fn a_certified_empty_apply_leaves_the_entire_session_untouched() {
        let (source, _, candidate) = certified_candidate(true, 1.0);
        let mut session = EditorSession::with_history(source, History::new());
        prepare_saved(&mut session);
        let before = session_state(&session);
        assert_eq!(apply_candidate(&mut session, &candidate), Ok(0));
        assert_eq!(session_state(&session), before);
    }

    #[test]
    fn a_change_to_a_tier_that_follows_a_relation_is_refused() {
        let mut session = session();
        follow(&mut session);
        let before = session.design.clone();
        let direct = candidate(
            vec![AngleChange {
                index: 1,
                from_deg: 38.0,
                to_deg: 36.0,
            }],
            Vec::new(),
        );
        let error = refused_apply(&mut session, &direct);
        assert!(error.contains("follows a relation"), "{error}");
        assert_eq!(session.design, before);
    }

    #[test]
    fn an_empty_uncertified_candidate_is_rejected() {
        let mut session = session();
        let before = session.design.clone();
        let empty = candidate(Vec::new(), Vec::new());
        let error = refused_apply(&mut session, &empty);
        assert_eq!(
            error,
            checked_candidate(&before, &empty).unwrap_err().to_string()
        );
        assert_eq!(session.design, before);
        assert!(session.undo().expect("undo").is_none());
    }
}

#[cfg(test)]
mod delivery_tests;

#[cfg(test)]
pub(super) mod reproduction_tests;
