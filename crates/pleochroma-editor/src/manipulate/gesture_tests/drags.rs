//! Drags on tiers: the dead zone around the press and the values the hint and toast show.

use super::*;
use crate::manipulate::{GestureEnd, HandleAvailability, SnapMode, drag_value};

#[test]
fn a_click_on_the_depth_handle_of_a_meet_tier_changes_nothing() {
    let mut session = brilliant_session();
    session.design.tiers[6].constraint = named(&["Girdle", "Pavilion Main"]);
    let masts = session.design.solve().expect("the brilliant solves");
    let start_mast = masts[6].mast;
    let mut handle = target();
    handle.tier = 6;
    handle.label = "P2".to_string();
    let pointer = ScreenPoint::new(120.0, 140.0);
    let mut drag = ActiveDrag::begin(
        HandleKind::Depth,
        &handle,
        inputs(Some(masts)),
        pointer,
        Duration::from_secs(1),
    )
    .expect("solved masts");
    assert_eq!(drag.start.start_mast, start_mast);
    // One pixel of wobble is inside the dead zone: the value is the exact start value.
    let value = drag_value(
        &drag.start,
        ScreenPoint::new(pointer.x + 1.0, pointer.y),
        SnapMode::Coarse,
    );
    assert_eq!(value, DragValue::Mast(start_mast));
    let now = drag.gesture_now;
    let applied = drain_value(&mut drag.progress, value, |step| {
        apply_step(&mut session, 6, step, now).ok().flatten()
    });
    assert!(!applied);
    assert!(!drag.progress.applied_any);
    assert!(matches!(
        &session.design.tiers[6].constraint,
        MeetConstraint::MeetNamed(_)
    ));
}

#[test]
fn a_refused_value_never_reaches_the_hint_or_the_toast() {
    let t = target();
    let mut drag = ActiveDrag::begin(
        HandleKind::Angle,
        &t,
        inputs(None),
        ScreenPoint::default(),
        Duration::ZERO,
    )
    .expect("begins");
    assert!(drain_value(
        &mut drag.progress,
        DragValue::AngleDeg(55.2),
        |_| Some(AppliedEdit {
            generation: 1,
            replaced: None,
        })
    ));
    drag.requested = Some(DragValue::AngleDeg(60.0));
    assert!(!drain_value(
        &mut drag.progress,
        DragValue::AngleDeg(60.0),
        |_| None
    ));
    assert_eq!(drag.live_feedback(None).0, "G1 -> 55.2 deg");
    assert_eq!(
        drag.done_toast().as_deref(),
        Some("Set G1 to 55.2 deg. Undo restores the old angle.")
    );
}

/// An angle drag on G1 from the press.
fn begun_angle_drag() -> ActiveDrag {
    ActiveDrag::begin(
        HandleKind::Angle,
        &target(),
        inputs(None),
        ScreenPoint::default(),
        Duration::ZERO,
    )
    .expect("begins")
}

/// An apply hook's answer for an edit that reached the design.
const fn reached_design() -> AppliedEdit {
    AppliedEdit {
        generation: 1,
        replaced: None,
    }
}

#[test]
fn a_refusal_is_in_the_hint_only_while_the_pointer_asks_for_it() {
    let mut drag = begun_angle_drag();
    let mut calls = 0_u32;
    let mut step = |value: f64, answer: Result<Option<AppliedEdit>, String>| {
        let applied = drag.drain(DragValue::AngleDeg(value), |_| {
            calls += 1;
            answer
        });
        (applied, drag.live_feedback(None).0, calls, drag.refusal.clone())
    };
    let first = "C2 would come out at 91.00\u{b0}.".to_owned();
    let second = "C2 would come out at 92.00\u{b0}.".to_owned();

    let (applied, hint, count, _) = step(55.2, Ok(Some(reached_design())));
    assert_eq!((applied, hint.as_str(), count), (true, "G1 -> 55.2 deg", 1));
    for _ in 0..2 {
        let (applied, hint, count, _) = step(60.0, Err(first.clone()));
        assert_eq!((applied, count), (false, 2));
        assert_eq!(hint, format!("G1 -> 55.2 deg. {first}"));
    }
    let (applied, hint, count, _) = step(61.0, Err(second.clone()));
    assert_eq!((applied, count), (false, 3));
    assert_eq!(hint, format!("G1 -> 55.2 deg. {second}"));
    let (_, hint, _, refusal) = step(55.2, Ok(None));
    assert_eq!(refusal, None);
    assert_eq!(hint, "G1 -> 55.2 deg");
}

#[test]
fn a_release_tells_the_refusal_once_and_never_for_a_moved_design() {
    let mut drag = begun_angle_drag();
    let reason = "C2 would come out at 91.00\u{b0}.";
    drag.drain(DragValue::AngleDeg(55.2), |_| Ok(Some(reached_design())));
    drag.drain(DragValue::AngleDeg(60.0), |_| Err(reason.to_owned()));
    assert_eq!(drag.refusal_to_tell(false), Some(reason));
    assert_eq!(drag.refusal_to_tell(true), None);
    assert_eq!(
        drag.done_toast().as_deref(),
        Some("Set G1 to 55.2 deg. Undo restores the old angle.")
    );

    drag.drain(DragValue::AngleDeg(55.2), |_| Ok(None));
    assert_eq!(drag.refusal_to_tell(false), None);
    assert_eq!(drag.refusal_to_tell(true), None);
}

/// A drag whose net effect is its start value leaves no undo step and no toast.
///
/// On release the gesture reverts its own coalesced step silently while that step is
/// still the session's newest.
#[test]
fn a_drag_that_comes_back_to_its_start_leaves_no_step_and_no_toast() {
    let mut session = EditorSession::fresh();
    session
        .apply(Edit::AddTier {
            index: 0,
            tier: tier("P1", 41.0, &[0.0, 12.0], MeetConstraint::MeetExisting),
        })
        .expect("add applies");
    session.history.end_coalesce_run();
    let mut handle = target();
    handle.tier = 0;
    handle.label = "P1".to_string();
    let mut angle_inputs = inputs(None);
    angle_inputs.start_angle_deg = 41.0;
    angle_inputs.anchor = GestureAnchor::new(0, session.current_generation());
    let now = Duration::from_secs(1);
    let mut drag = ActiveDrag::begin(
        HandleKind::Angle,
        &handle,
        angle_inputs,
        ScreenPoint::default(),
        now,
    )
    .expect("begins");
    for deg in [41.3, 41.0] {
        let applied = drain_value(&mut drag.progress, DragValue::AngleDeg(deg), |step| {
            apply_step(&mut session, 0, step, now).expect("no error")
        });
        assert!(applied, "the pointer value {deg} reaches the design");
    }
    assert!(drag.returned_to_start());
    assert_eq!(
        drag.finish(&mut session, 0).expect("finish"),
        GestureEnd::Reverted,
        "a drag that ends where it started is undone without a toast"
    );
    assert_eq!(session.design.tiers[0].angle_deg, 41.0);
    assert_eq!(
        session.history().len_undo(),
        1,
        "only the AddTier step is left"
    );

    let mut index_inputs = inputs(None);
    index_inputs.anchor = GestureAnchor::new(0, session.current_generation());
    let mut index_drag = ActiveDrag::begin(
        HandleKind::Index,
        &handle,
        index_inputs,
        ScreenPoint::default(),
        now,
    )
    .expect("begins");
    for teeth in [3, 0] {
        let applied = drain_value(
            &mut index_drag.progress,
            DragValue::IndexTeeth(teeth),
            |step| apply_step(&mut session, 0, step, now).expect("no error"),
        );
        assert!(
            applied,
            "the index turn to {teeth} teeth reaches the design"
        );
    }
    assert!(
        index_drag.returned_to_start(),
        "three teeth and back is zero"
    );
    assert_eq!(
        index_drag.finish(&mut session, 0).expect("finish"),
        GestureEnd::Reverted
    );
    assert_eq!(session.design.tiers[0].indices, vec![0.0, 12.0]);
    assert_eq!(session.history().len_undo(), 1);
    // One undo takes the tier away.
    session.undo().expect("undo applies").expect("a step");
    assert!(session.design.tiers.is_empty(), "the undo removes the tier");
    assert!(!session.history().can_undo());
}

/// The provisional slice's hint words its keep and discard steps for the input.
///
/// A pointer reads the keys, touch the Keep and Discard buttons, and the hint names the
/// depth handle only while the facet does not touch the stone.
#[test]
fn a_provisional_slice_hint_words_its_keep_and_discard_steps_for_the_input() {
    let committed = committed_design();
    let mut slice = build(&committed);
    let pointer = slice.hint(text::InputStyle::Pointer);
    assert!(
        pointer.ends_with("Drag its handles to adjust; Enter keeps it, Esc discards it."),
        "{pointer}"
    );
    let touch = slice.hint(text::InputStyle::Touch);
    assert!(
        touch.ends_with("Drag its handles to adjust; Tap Keep to keep it or Discard to drop it."),
        "{touch}"
    );
    assert!(
        !touch.contains("Esc") && !touch.contains("Enter"),
        "{touch}"
    );

    slice.note_masts(vec![solved(0.7), solved(0.5)]);
    let map = slice.facet_map().expect("the masts describe the design");
    let mut geometry = frame_geometry();
    geometry.facet_centroids = Arc::new(vec![None; map.facet_count()]);
    slice
        .take_outline_update(Some((&geometry, drawn_as(&map))))
        .expect("new masts");
    let pointer = slice.hint(text::InputStyle::Pointer);
    assert!(
        pointer.ends_with(
            "Drag the depth handle inward first: the facet does not touch the stone yet. Esc discards it."
        ),
        "{pointer}"
    );
    let touch = slice.hint(text::InputStyle::Touch);
    assert!(
        touch.ends_with(
            "Drag the depth handle inward first: the facet does not touch the stone yet. Tap Discard to drop it."
        ),
        "{touch}"
    );
    assert!(
        !touch.contains("Esc") && !touch.contains("Enter") && !touch.contains("Shift"),
        "{touch}"
    );

    // Turned head on, the depth handle is hidden: the hint and the refused Keep ask for
    // the stone to be turned first.
    let head_on = HandleAvailability {
        depth: false,
        ..HandleAvailability::ALL
    };
    assert!(slice.note_shown_handles(head_on));
    let hidden = slice.hint(text::InputStyle::Pointer);
    assert!(!hidden.contains("Drag the depth handle"), "{hidden}");
    assert!(hidden.contains(text::SLICE_TURN_FOR_DEPTH_HINT), "{hidden}");
    assert_eq!(slice.keep_refusal(), Some(text::SLICE_TURN_FOR_DEPTH_HINT));
}
