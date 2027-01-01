//! Viewport tests of the angle handle and of the slice tool, end to end through the `Rig` of
//! the main viewport tests.

use pleochroma_editor::manipulate::{DiscardReason, Step, text};

use super::{
    Outcome, Pointer,
    frame::{self, FrameKind},
    gesture::Button,
    tests::Rig,
};

#[test]
#[expect(
    clippy::suboptimal_flops,
    reason = "test positions along a unit direction; unfused multiply-add is exact enough"
)]
fn dragging_the_angle_handle_edits_the_tier_as_one_undo_step() {
    let mut rig = Rig::new();
    let tier = rig.crown_tier();
    rig.selected = Some(tier);
    rig.render();
    let overlay = rig.viewport.handle_overlay(rig.selected);
    assert!(overlay.visible, "the selected crown tier carries handles");
    let before = rig.session.design.tiers[tier].angle_deg;

    let tip = overlay.angle;
    let (dx, dy) = (tip.0 - overlay.anchor.0, tip.1 - overlay.anchor.1);
    let length = dx.hypot(dy).max(1e-3);
    let dir = (dx / length, dy / length);

    rig.pointer(Pointer::Down {
        finger: 1,
        button: Button::Left,
        x: tip.0,
        y: tip.1,
    });
    assert!(rig.viewport.is_dragging(), "the press grabbed the handle");
    let mut live = false;
    for step in 1..=4 {
        rig.advance(20);
        let out = rig.pointer(Pointer::Move {
            x: tip.0 + dir.0 * 8.0 * step as f32,
            y: tip.1 + dir.1 * 8.0 * step as f32,
        });
        live |= out.live_edit;
    }
    assert!(live, "moves apply live edits");
    rig.advance(20);
    let end = rig.pointer(Pointer::Up {
        finger: 1,
        x: tip.0 + dir.0 * 32.0,
        y: tip.1 + dir.1 * 32.0,
    });
    assert!(end.edited && end.refresh);
    assert!(end.toast.is_some());
    assert!(!rig.viewport.is_dragging());
    let after = rig.session.design.tiers[tier].angle_deg;
    assert!((after - before).abs() > 1e-6, "the angle changed");
    // The whole gesture is one undo step.
    rig.session
        .undo()
        .expect("undo works")
        .expect("an edit to undo");
    assert!((rig.session.design.tiers[tier].angle_deg - before).abs() < 1e-9);
}

#[test]
#[expect(
    clippy::suboptimal_flops,
    reason = "test positions along a unit direction; unfused multiply-add is exact enough"
)]
fn cancelling_a_handle_drag_restores_the_design() {
    let mut rig = Rig::new();
    let tier = rig.crown_tier();
    rig.selected = Some(tier);
    rig.render();
    let overlay = rig.viewport.handle_overlay(rig.selected);
    let before = rig.session.design.tiers[tier].angle_deg;
    let tip = overlay.angle;
    rig.pointer(Pointer::Down {
        finger: 1,
        button: Button::Left,
        x: tip.0,
        y: tip.1,
    });
    rig.advance(20);
    let (dx, dy) = (tip.0 - overlay.anchor.0, tip.1 - overlay.anchor.1);
    let length = dx.hypot(dy).max(1e-3);
    rig.pointer(Pointer::Move {
        x: tip.0 + dx / length * 30.0,
        y: tip.1 + dy / length * 30.0,
    });
    assert_ne!(rig.session.design.tiers[tier].angle_deg, before);
    let out = rig.pointer(Pointer::Cancel);
    assert!(out.edited);
    assert!((rig.session.design.tiers[tier].angle_deg - before).abs() < 1e-9);
}

#[test]
fn handles_are_hidden_for_other_tiers_and_when_switched_off() {
    let mut rig = Rig::new();
    let tier = rig.crown_tier();
    rig.selected = Some(tier);
    rig.render();
    assert!(rig.viewport.handle_overlay(Some(tier)).visible);
    assert!(!rig.viewport.handle_overlay(Some(tier + 1)).visible);
    assert!(!rig.viewport.handle_overlay(None).visible);
    rig.viewport.handles_on = false;
    assert!(!rig.viewport.handle_overlay(Some(tier)).visible);
}

fn draw_line(rig: &mut Rig) -> Outcome {
    rig.pointer(Pointer::Down {
        finger: 1,
        button: Button::Left,
        x: 60.0,
        y: 70.0,
    });
    rig.advance(20);
    rig.pointer(Pointer::Move { x: 160.0, y: 85.0 });
    rig.advance(20);
    rig.pointer(Pointer::Up {
        finger: 1,
        x: 260.0,
        y: 100.0,
    })
}

#[test]
fn a_slice_line_makes_a_provisional_tier_that_can_be_discarded() {
    let mut rig = Rig::new();
    rig.render();
    rig.step(|vp, _| vp.set_slice_mode(true));
    assert!(rig.viewport.slice.mode);
    draw_line(&mut rig);
    assert!(rig.viewport.slice.session.is_some(), "the line made a tier");
    let tiers = rig.session.design.tiers.len();

    // The provisional design is what the next job draws.
    let job = rig.viewport.job(2, rig.inputs());
    assert!(job.provisional);
    assert_eq!(job.design.tiers.len(), tiers + 1);
    let frame = frame::render(&job).expect("a provisional frame");
    assert_eq!(frame.kind, FrameKind::Image);
    assert!(frame.provisional);
    rig.viewport.land(frame);

    // Keep refuses a facet that does not touch the stone yet, or commits it as one edit.
    let kept = rig.step(super::ViewportState::slice_keep);
    if kept.edited {
        assert_eq!(rig.session.design.tiers.len(), tiers + 1);
        assert_eq!(rig.selected, Some(tiers));
        assert!(!rig.viewport.slice.mode);
        rig.session.undo().expect("undo works").expect("an edit");
        assert_eq!(rig.session.design.tiers.len(), tiers);
    } else {
        assert_eq!(rig.session.design.tiers.len(), tiers);
        assert_eq!(kept.toast.as_deref(), Some(text::SLICE_NO_DEPTH_HINT));
        let dropped = rig.step(|vp, _| vp.slice_discard(DiscardReason::User));
        assert!(rig.viewport.slice.session.is_none());
        assert!(
            dropped
                .toast
                .is_some_and(|toast| toast.starts_with("Discarded"))
        );
    }
}

/// A provisional frame that was in flight when the session's design was
/// edited solved the design before the edit, so landing it gives the session no masts; the
/// frame of the edited design does, and the edit changes the key that asks for a new picture.
#[test]
fn a_provisional_frame_in_flight_when_the_design_is_edited_lands_no_masts() {
    let mut rig = Rig::new();
    rig.render();
    rig.step(|vp, _| vp.set_slice_mode(true));
    draw_line(&mut rig);
    let key_before = rig.viewport.frame_key(
        rig.session.current_generation(),
        true,
        rig.selected,
        &std::collections::BTreeSet::new(),
    );
    let in_flight = frame::render(&rig.viewport.job(2, rig.inputs())).expect("a frame");
    assert!(in_flight.provisional);

    // The edit lands while that frame is still on its way.
    let session = rig.viewport.slice.session.as_mut().expect("a session");
    assert!(session.apply_step(Step::Teeth(1)).is_some());
    let key_after = rig.viewport.frame_key(
        rig.session.current_generation(),
        true,
        rig.selected,
        &std::collections::BTreeSet::new(),
    );
    assert_ne!(key_before.generation, key_after.generation);
    rig.viewport.land(in_flight);
    let session = rig.viewport.slice.session.as_ref().expect("a session");
    assert!(session.masts.is_none(), "the old frame's masts are refused");

    let current = frame::render(&rig.viewport.job(3, rig.inputs())).expect("a frame");
    rig.viewport.land(current);
    let session = rig.viewport.slice.session.as_ref().expect("a session");
    assert!(session.masts.is_some(), "the frame of the edit lands");
}

#[test]
fn leaving_slice_mode_and_edits_underneath_end_the_session() {
    let mut rig = Rig::new();
    rig.render();
    rig.step(|vp, _| vp.set_slice_mode(true));
    draw_line(&mut rig);
    assert!(rig.viewport.slice.session.is_some());
    let generation = rig.session.current_generation();

    // Nothing moved: the session lives.
    let same = rig.viewport.check_expiry(generation, rig.selected);
    assert!(same.toast.is_none());
    assert!(rig.viewport.slice.session.is_some());

    // The design moved on.
    let changed = rig.viewport.check_expiry(generation + 1, rig.selected);
    assert_eq!(changed.toast.as_deref(), Some(text::SLICE_CHANGED_TOAST));
    assert!(rig.viewport.slice.session.is_none());

    // Leaving Slice mode drops a fresh session too.
    draw_line(&mut rig);
    assert!(rig.viewport.slice.session.is_some());
    let left = rig.step(|vp, _| vp.set_slice_mode(false));
    assert!(left.toast.is_some());
    assert!(rig.viewport.slice.session.is_none());
}

#[test]
fn a_too_short_slice_line_says_so() {
    let mut rig = Rig::new();
    rig.render();
    rig.step(|vp, _| vp.set_slice_mode(true));
    rig.pointer(Pointer::Down {
        finger: 1,
        button: Button::Left,
        x: 100.0,
        y: 100.0,
    });
    rig.pointer(Pointer::Up {
        finger: 1,
        x: 100.0,
        y: 100.0,
    });
    assert!(rig.viewport.slice.session.is_none());
    assert_eq!(rig.viewport.hint, text::SLICE_TOO_SHORT_HINT);
}
