//! The design a gesture is anchored to, the solved masts a depth drag may start from and
//! what cancelling a gesture comes to.

use super::*;
use crate::manipulate::{
    DesignChange, DragHost, GestureEnd, GestureUndo, IndexRotation, SnapMode, cancel_gesture_edit,
    target::{masts_of_generation, solved_describes},
};
use pleochroma_cut_core::EditError;

/// A session with one pinned crown tier and no open coalescing run.
fn one_tier() -> EditorSession {
    let mut session = EditorSession::fresh();
    session
        .apply(Edit::AddTier {
            index: 0,
            tier: tier("P1", 41.0, &[0.0, 12.0], MeetConstraint::MeetExisting),
        })
        .expect("add applies");
    session.history.end_coalesce_run();
    session
}

/// An angle gesture on the tier of [`one_tier`], anchored at `(epoch, generation)`.
fn angle_drag(epoch: u64, generation: u64) -> ActiveDrag {
    let mut handle = target();
    handle.tier = 0;
    handle.label = "P1".to_string();
    let mut start = inputs(None);
    start.start_angle_deg = 41.0;
    start.anchor = GestureAnchor::new(epoch, generation);
    ActiveDrag::begin(
        HandleKind::Angle,
        &handle,
        start,
        ScreenPoint::default(),
        Duration::from_secs(1),
    )
    .expect("an angle drag needs no masts")
}

/// Applies the angle `deg` through the gesture to `session`.
fn pull(drag: &mut ActiveDrag, session: &mut EditorSession, deg: f64) {
    let now = drag.gesture_now;
    assert!(drain_value(
        &mut drag.progress,
        DragValue::AngleDeg(deg),
        |step| apply_step(session, 0, step, now).expect("no error")
    ));
}

/// The gesture holds the design only at the edit it left behind, in its own document.
/// Fails without the anchor: neither an edit that is not the gesture's own nor another
/// document would be noticed.
#[test]
fn a_gesture_holds_the_design_only_at_its_own_last_edit_and_epoch() {
    let mut drag = angle_drag(3, 10);
    assert_eq!(drag.expected_generation(), 10);
    assert!(drag.holds(3, 10));
    assert!(!drag.holds(3, 11), "an edit that is not the gesture's");
    assert!(
        !drag.holds(4, 10),
        "another document at the same generation"
    );
    assert!(drain_value(
        &mut drag.progress,
        DragValue::AngleDeg(43.0),
        |_| Some(applied_at(11))
    ));
    assert_eq!(drag.expected_generation(), 11);
    assert!(drag.holds(3, 11), "the gesture's own edit advanced it");
    assert!(!drag.holds(3, 10));
}

/// The provisional tier is not in the history, so only the document counts. Fails if
/// a provisional drag were stopped by a generation it never takes part in.
#[test]
fn a_provisional_gesture_holds_by_the_document_alone() {
    let mut drag = angle_drag(3, 10);
    drag.provisional = true;
    assert!(drag.holds(3, 10));
    assert!(drag.holds(3, 99), "the committed generation does not count");
    assert!(!drag.holds(4, 10), "another document");
}

/// An edit and a replacement are told apart, and each has its own sentences. Fails when
/// both are answered alike, or a replacement is told to use Undo.
#[test]
fn a_replaced_design_is_told_apart_from_an_edit() {
    const EDITED: Option<DesignChange> = Some(DesignChange::Edited);
    const REPLACED: Option<DesignChange> = Some(DesignChange::Replaced);
    let check = |drag: &ActiveDrag, rows: &[(u64, u64, Option<DesignChange>)]| {
        for &(epoch, generation, answer) in rows {
            assert_eq!(
                drag.change(epoch, generation),
                answer,
                "({epoch}, {generation})"
            );
            assert_eq!(
                drag.holds(epoch, generation),
                answer.is_none(),
                "({epoch}, {generation})"
            );
        }
    };

    let mut drag = angle_drag(3, 10);
    check(
        &drag,
        &[
            (3, 10, None),
            (3, 11, EDITED),
            (4, 10, REPLACED),
            (4, 11, REPLACED),
        ],
    );
    assert!(drain_value(
        &mut drag.progress,
        DragValue::AngleDeg(43.0),
        |_| Some(applied_at(11))
    ));
    check(&drag, &[(3, 11, None), (3, 10, EDITED), (4, 11, REPLACED)]);
    let mut provisional = angle_drag(3, 10);
    provisional.provisional = true;
    check(&provisional, &[(3, 10, None), (3, 99, None), (4, 10, REPLACED)]);

    assert_eq!(
        DesignChange::Edited.stopped_toast(),
        "Something else changed the design during the drag, so the drag stopped. Use Undo to \
         step back."
    );
    assert_eq!(
        DesignChange::Edited.cancelled_toast(),
        "Something else changed the design during the drag, so the drag was not undone. Use \
         Undo to step back."
    );
    for toast in [
        DesignChange::Replaced.stopped_toast(),
        DesignChange::Replaced.cancelled_toast(),
    ] {
        assert_eq!(
            toast,
            "Another design was opened during the drag, so the drag stopped."
        );
        assert!(!toast.contains("Undo"), "{toast}");
    }
}

/// A release after a foreign edit, or in another document, says which of the two
/// happened and undoes nothing. Fails if `finish` kept or reverted the gesture there.
#[test]
fn a_release_over_a_design_that_moved_reports_it_and_undoes_nothing() {
    let mut session = one_tier();
    let mut drag = angle_drag(0, session.current_generation());
    pull(&mut drag, &mut session, 43.0);
    // Control: untouched, the gesture is kept.
    assert!(matches!(
        drag.finish(&mut session, 0).expect("finish"),
        GestureEnd::Kept { .. }
    ));
    assert_eq!(
        drag.finish(&mut session, 1).expect("finish"),
        GestureEnd::DesignMoved(DesignChange::Replaced)
    );
    session
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(5.0),
        })
        .expect("a foreign edit");
    assert_eq!(
        drag.finish(&mut session, 0).expect("finish"),
        GestureEnd::DesignMoved(DesignChange::Edited)
    );
    assert_eq!(session.design.tiers[0].angle_deg, 43.0, "not put back");
    assert_eq!(session.design.girdle_diameter_mm, Some(5.0));
}

/// Solved masts of the same tier count but another generation do not describe the
/// design a depth drag would start from. Fails on a rule that checks the count alone.
#[test]
fn solved_masts_of_another_generation_do_not_describe_the_design() {
    assert!(solved_describes(7, 7, 12, 12));
    assert!(!solved_describes(6, 7, 12, 12), "a stale solve");
    assert!(!solved_describes(7, 7, 13, 12), "a tier was added");

    let masts = [solved(0.4), solved(0.62)];
    let current = masts_of_generation(Some((7, &masts)), 2, 7).expect("current");
    assert_eq!(
        current.iter().map(|row| row.mast).collect::<Vec<_>>(),
        [0.4, 0.62]
    );
    assert!(
        masts_of_generation(Some((6, &masts)), 2, 7).is_none(),
        "stale"
    );
    assert!(
        masts_of_generation(Some((7, &masts)), 3, 7).is_none(),
        "count"
    );
    assert!(masts_of_generation(None, 2, 7).is_none(), "nothing solved");
}

/// A cancelled gesture's step is undone while it is still the newest change. Fails
/// if the decision left the step, or undid somebody else's edit.
#[test]
fn cancelling_restores_only_a_step_that_is_still_the_newest() {
    let mut session = one_tier();
    let mut drag = angle_drag(0, session.current_generation());
    pull(&mut drag, &mut session, 43.0);
    let outcome = cancel_gesture_edit(
        &mut session,
        drag.anchor,
        drag.progress.applied_generation,
        0,
    );
    assert_eq!(outcome, GestureUndo::Restored);
    assert_eq!(
        outcome.toast().as_deref(),
        Some("Drag cancelled. The design is back the way it was.")
    );
    assert_eq!(session.design.tiers[0].angle_deg, 41.0);

    let mut drag = angle_drag(0, session.current_generation());
    pull(&mut drag, &mut session, 44.0);
    session
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(5.0),
        })
        .expect("a foreign edit");
    let outcome = cancel_gesture_edit(
        &mut session,
        drag.anchor,
        drag.progress.applied_generation,
        0,
    );
    assert_eq!(outcome, GestureUndo::Skipped(DesignChange::Edited));
    assert_eq!(
        outcome.toast().as_deref(),
        Some(
            "Something else changed the design during the drag, so the drag was not undone. \
             Use Undo to step back."
        )
    );
    assert_eq!(session.design.tiers[0].angle_deg, 44.0);
    assert_eq!(session.design.girdle_diameter_mm, Some(5.0));

    // Another document at the gesture's own generation is never undone.
    let mut session = one_tier();
    let mut drag = angle_drag(0, session.current_generation());
    pull(&mut drag, &mut session, 43.0);
    let steps = session.history().len_undo();
    let outcome = cancel_gesture_edit(
        &mut session,
        drag.anchor,
        drag.progress.applied_generation,
        1,
    );
    assert_eq!(outcome, GestureUndo::Skipped(DesignChange::Replaced));
    assert_eq!(
        outcome.toast().as_deref(),
        Some("Another design was opened during the drag, so the drag stopped.")
    );
    assert_eq!(session.history().len_undo(), steps);
    assert_eq!(session.design.tiers[0].angle_deg, 43.0);
}

/// A host whose undo finds nothing, or fails.
struct StubHost {
    session: EditorSession,
    undo: Result<bool, EditError>,
}

impl DragHost for StubHost {
    fn session_mut(&mut self) -> &mut EditorSession {
        &mut self.session
    }

    fn undo_step(&mut self) -> Result<bool, EditError> {
        self.undo.clone()
    }
}

/// A gesture that applied nothing, a history without a step and a failing undo each
/// give their own outcome. Fails if a failure were swallowed or nothing were reported as
/// a restore.
#[test]
fn cancelling_reports_nothing_to_undo_and_a_failed_undo() {
    let mut session = one_tier();
    let anchor = GestureAnchor::new(0, session.current_generation());
    assert_eq!(
        cancel_gesture_edit(&mut session, anchor, None, 0),
        GestureUndo::Nothing
    );
    assert_eq!(
        cancel_gesture_edit(&mut session, anchor, None, 1),
        GestureUndo::Nothing
    );
    assert_eq!(GestureUndo::Nothing.toast(), None);
    assert_eq!(session.design.tiers.len(), 1, "the earlier step stays");

    let mut host = StubHost {
        session: one_tier(),
        undo: Ok(false),
    };
    let newest = host.session.current_generation();
    let anchor = GestureAnchor::new(0, newest);
    assert_eq!(
        cancel_gesture_edit(&mut host, anchor, Some(newest), 0),
        GestureUndo::Nothing
    );

    let error = EditError::whole_design(1);
    host.undo = Err(error.clone());
    let outcome = cancel_gesture_edit(&mut host, anchor, Some(newest), 0);
    assert_eq!(outcome, GestureUndo::Failed(error.to_string()));
    assert_eq!(
        outcome.toast(),
        Some(format!("Could not cancel the drag: {error}"))
    );
}

/// The default undo of a drag host is the session's: it says whether there was a step, and
/// the printed proportions are those of the position it reaches.
#[test]
fn a_cancelled_drag_takes_the_figures_of_its_position() {
    let mut session = EditorSession::fresh();
    assert_eq!(DragHost::undo_step(&mut session), Ok(false));
    assert!(session.printed_proportions().is_none());
    session
        .set_printed_proportions(Some(
            pleochroma::geometry::stone_metrics::ExternalProportions {
                lw: Some(1.1),
                ..pleochroma::geometry::stone_metrics::ExternalProportions::default()
            },
        ))
        .expect("the step applies");
    assert_eq!(DragHost::undo_step(&mut session), Ok(true));
    assert!(session.printed_proportions().is_none());
}

/// An index drag on a Diagram panel turns about the panel centre; the other handles
/// ignore the rotation. Fails if `turning_about` were not used by `request`.
#[test]
fn an_index_drag_on_a_panel_turns_about_its_centre() {
    let rotation = IndexRotation::new(ScreenPoint::new(100.0, 100.0), false, 96);
    let press = ScreenPoint::new(200.0, 100.0);
    let begin = |kind| {
        ActiveDrag::begin(kind, &target(), inputs(None), press, Duration::ZERO)
            .expect("no masts needed")
            .turning_about(Some(rotation))
    };
    // A quarter turn clockwise on screen is 24 of 96 teeth.
    let quarter = ScreenPoint::new(100.0, 200.0);
    let mut index = begin(HandleKind::Index);
    let value = index.request(quarter, SnapMode::Coarse);
    assert_eq!(value, DragValue::IndexTeeth(24));
    assert_eq!(index.requested, Some(value));
    let mut angle = begin(HandleKind::Angle);
    assert!(angle.rotation.is_none());
    assert!(matches!(
        angle.request(quarter, SnapMode::Coarse),
        DragValue::AngleDeg(_)
    ));
}
