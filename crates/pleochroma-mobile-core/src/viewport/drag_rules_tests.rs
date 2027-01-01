//! The shared drag rules as the phone's handle gestures reach them: a drag that comes back,
//! a design that changes under a drag, and a depth drag over masts solved for an earlier edit.

use pleochroma_cut_core::Edit;
use pleochroma_editor::manipulate::HandleKind;

use super::{Outcome, Pointer, RESET_VIEW, gesture::Button, tests::Rig};

/// What the cutter reads when the design changed under a running gesture.
const DESIGN_MOVED: &str = "Something else changed the design during the drag, so the drag stopped. Use Undo to step back.";

/// What the cutter reads when another design was opened under a running gesture.
const OTHER_DESIGN: &str = "Another design was opened during the drag, so the drag stopped.";

/// A rig showing the angle and depth handles of a crown tier; returns the tier too.
fn rig_with_handles() -> (Rig, usize) {
    let mut rig = Rig::new();
    let tier = rig.crown_tier();
    rig.selected = Some(tier);
    rig.render();
    assert!(rig.viewport.handle_overlay(rig.selected).visible);
    (rig, tier)
}

fn down(rig: &mut Rig, (x, y): (f32, f32)) -> Outcome {
    rig.pointer(Pointer::Down {
        finger: 1,
        button: Button::Left,
        x,
        y,
    })
}

fn move_to(rig: &mut Rig, (x, y): (f32, f32)) -> Outcome {
    rig.advance(20);
    rig.pointer(Pointer::Move { x, y })
}

fn up(rig: &mut Rig, (x, y): (f32, f32)) -> Outcome {
    rig.advance(20);
    rig.pointer(Pointer::Up { finger: 1, x, y })
}

/// The press point of the angle handle and a point `travel` px further along it.
fn angle_pull(rig: &Rig, travel: f32) -> ((f32, f32), (f32, f32)) {
    let overlay = rig.viewport.handle_overlay(rig.selected);
    let tip = overlay.angle;
    let (dx, dy) = (tip.0 - overlay.anchor.0, tip.1 - overlay.anchor.1);
    let step = travel / dx.hypot(dy).max(1e-3);
    (tip, (dx.mul_add(step, tip.0), dy.mul_add(step, tip.1)))
}

fn add_girdle_diameter(rig: &mut Rig) {
    rig.session
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(5.0),
        })
        .expect("a foreign edit");
}

/// A drag that comes back to its start leaves no undo step, no toast and the dirty
/// marker as it was. Fails when the release does not use `ActiveDrag::finish`: a "Set ... to"
/// toast and one more undo step.
#[test]
fn a_drag_that_comes_back_leaves_no_step_and_no_toast() {
    let (mut rig, tier) = rig_with_handles();
    let before = rig.session.design.tiers[tier].angle_deg;
    let steps = rig.session.history().len_undo();
    let dirty = rig.session.is_dirty();
    let (tip, pulled) = angle_pull(&rig, 30.0);

    down(&mut rig, tip);
    move_to(&mut rig, pulled);
    assert!(
        (rig.session.design.tiers[tier].angle_deg - before).abs() > 1e-6,
        "control: the pull edits the design"
    );
    move_to(&mut rig, tip);
    let out = up(&mut rig, tip);

    assert_eq!(out.toast, None);
    assert!(
        out.edited && out.refresh,
        "the picture and the table follow"
    );
    assert!((rig.session.design.tiers[tier].angle_deg - before).abs() < 1e-12);
    assert_eq!(rig.session.history().len_undo(), steps);
    assert_eq!(rig.session.is_dirty(), dirty);
}

/// An edit that is not the gesture's own stops the drag, at the next move and at the
/// release. Fails when the phone does not check the gesture's anchor: the pull is applied
/// over the foreign edit, or the release toasts "Set ... to".
#[test]
fn a_foreign_edit_during_a_drag_stops_it() {
    for release_only in [false, true] {
        let (mut rig, tier) = rig_with_handles();
        let (tip, pulled) = angle_pull(&rig, 30.0);
        let (_, further) = angle_pull(&rig, 50.0);
        down(&mut rig, tip);
        move_to(&mut rig, pulled);
        let applied = rig.session.design.tiers[tier].angle_deg;
        add_girdle_diameter(&mut rig);

        let out = if release_only {
            up(&mut rig, pulled)
        } else {
            move_to(&mut rig, further)
        };

        assert_eq!(out.toast.as_deref(), Some(DESIGN_MOVED), "{release_only}");
        assert!(!rig.viewport.is_dragging(), "{release_only}");
        assert!((rig.session.design.tiers[tier].angle_deg - applied).abs() < 1e-12);
        assert_eq!(rig.session.design.girdle_diameter_mm, Some(5.0));
    }
}

/// Another document under a running gesture stops it, even at the same generation.
/// Fails when the anchor holds no document.
#[test]
fn another_document_during_a_drag_stops_it() {
    let (mut rig, tier) = rig_with_handles();
    let before = rig.session.design.tiers[tier].angle_deg;
    let (tip, pulled) = angle_pull(&rig, 30.0);
    down(&mut rig, tip);
    rig.viewport.design_replaced();
    let out = move_to(&mut rig, pulled);
    assert_eq!(out.toast.as_deref(), Some(OTHER_DESIGN));
    assert!(!rig.viewport.is_dragging());
    assert!((rig.session.design.tiers[tier].angle_deg - before).abs() < 1e-12);

    // After a value was applied, neither a cancelled pointer nor the release touches the
    // new document.
    for release in [false, true] {
        let (mut rig, tier) = rig_with_handles();
        let before = rig.session.design.tiers[tier].angle_deg;
        let (tip, pulled) = angle_pull(&rig, 30.0);
        down(&mut rig, tip);
        move_to(&mut rig, pulled);
        let applied = rig.session.design.tiers[tier].angle_deg;
        assert!(
            (applied - before).abs() > 1e-6,
            "control: the pull edits the design"
        );
        let steps = rig.session.history().len_undo();
        rig.viewport.design_replaced();

        let out = if release {
            up(&mut rig, pulled)
        } else {
            rig.pointer(Pointer::Cancel)
        };

        assert_eq!(out.toast.as_deref(), Some(OTHER_DESIGN), "{release}");
        assert!(!out.edited, "{release}");
        assert!(!rig.viewport.is_dragging(), "{release}");
        assert!((rig.session.design.tiers[tier].angle_deg - applied).abs() < 1e-12);
        assert_eq!(rig.session.history().len_undo(), steps, "{release}");
    }
}

/// In the start view the crown facet looks almost at the camera (about 15 degrees off): its
/// depth handle is too short to drag, so it is not drawn and a press on its tip grabs no
/// depth handle. A depth drag under way keeps its handle when the view turns back. Fails
/// when the overlay draws a handle the view cannot drag.
#[test]
fn a_depth_handle_seen_head_on_is_hidden_and_not_hit() {
    let (rig, _) = rig_with_handles();
    let overlay = rig.viewport.handle_overlay(rig.selected);
    assert!(overlay.shown.angle && !overlay.shown.depth);
    let (x, y) = overlay.depth;
    assert_ne!(
        rig.viewport.hit_handle(x, y, rig.selected),
        Some(HandleKind::Depth)
    );
    assert!(
        rig.viewport
            .hint_text(rig.selected)
            .ends_with("D is hidden while you look straight at the facet.")
    );

    let (mut rig, _) = rig_seen_from_the_front();
    let overlay = rig.viewport.handle_overlay(rig.selected);
    assert!(overlay.shown.depth, "control: from the front it is drawn");
    down(&mut rig, overlay.depth);
    assert!(rig.viewport.is_dragging());
    rig.viewport.set_standard_view(RESET_VIEW);
    rig.render();
    assert!(rig.viewport.handle_overlay(rig.selected).shown.depth);
}

/// [`rig_with_handles`] in the Front view, where the crown facet is more than 40 degrees off
/// the line of sight.
fn rig_seen_from_the_front() -> (Rig, usize) {
    let (mut rig, tier) = rig_with_handles();
    rig.viewport.set_standard_view(0);
    rig.render();
    assert!(rig.viewport.handle_overlay(rig.selected).visible);
    (rig, tier)
}

/// A tier whose angle follows a relation has no angle handle: it is not drawn, a press on
/// its tip changes no angle, and the hint says why in the words of the other apps. Fails when
/// the phone offers the handle (each sample is then refused by the session with a toast).
#[test]
fn a_tier_that_follows_a_relation_has_no_angle_handle() {
    let (mut rig, tier) = rig_with_handles();
    let tip = rig.viewport.handle_overlay(rig.selected).angle;
    assert!(
        rig.viewport.handle_overlay(rig.selected).shown.angle,
        "control"
    );

    let driver = rig
        .session
        .design
        .tiers
        .iter()
        .position(|t| t.angle_deg < -20.0 && t.angle_deg > -60.0)
        .expect("the template has a pavilion tier");
    let mut named = rig.session.design.tiers[driver].clone();
    named.name = "P9".to_owned();
    rig.session
        .apply(Edit::ModifyTier {
            index: driver,
            tier: named,
        })
        .expect("the driver is named");
    // The relation keeps the crown tier at the angle it has (the pavilion mains' 41 degrees,
    // as a magnitude), so its facet stays on the stone: a shallower upper girdle cuts nothing
    // and has no handles at all.
    let before = rig.session.design.tiers[tier].angle_deg;
    rig.session
        .set_tier_relation(tier, "P9")
        .expect("the crown tier follows the pavilion tier");
    assert!((rig.session.design.tiers[tier].angle_deg - before).abs() < 1e-9);
    rig.render();

    let overlay = rig.viewport.handle_overlay(rig.selected);
    assert!(overlay.visible, "the driven tier still has handles");
    assert!(!overlay.shown.angle, "but no angle handle");
    assert_ne!(
        rig.viewport.hit_handle(tip.0, tip.1, rig.selected),
        Some(HandleKind::Angle)
    );
    let hint = rig.viewport.hint_text(rig.selected);
    assert!(
        hint.contains("follows a relation (") && hint.contains("so it has no angle handle"),
        "{hint}"
    );
    let angle = rig.session.design.tiers[tier].angle_deg;
    down(&mut rig, tip);
    let out = move_to(&mut rig, (tip.0, tip.1 - 30.0));
    up(&mut rig, (tip.0, tip.1 - 30.0));
    assert_eq!(out.toast, None);
    assert!((rig.session.design.tiers[tier].angle_deg - angle).abs() < 1e-12);
}

/// A rig with its crown tier named `K1` and another crown tier following it, so that a long
/// pull on `K1` is refused.
fn rig_with_follower() -> (Rig, f64) {
    let (mut rig, tier) = rig_with_handles();
    let mut named = rig.session.design.tiers[tier].clone();
    named.name = "K1".to_owned();
    let k = named.angle_deg;
    rig.session
        .apply(Edit::ModifyTier {
            index: tier,
            tier: named,
        })
        .expect("the driver is named");
    let (other, o) = rig
        .session
        .design
        .tiers
        .iter()
        .enumerate()
        .find(|(index, t)| *index != tier && t.angle_deg > 10.0 && t.angle_deg < 60.0)
        .map(|(index, t)| (index, t.angle_deg))
        .expect("the template has another crown tier");
    let relation = format!("K1 * 2 - {}", 2.0f64.mul_add(k, -o));
    rig.session
        .set_tier_relation(other, &relation)
        .expect("the other tier follows K1");
    rig.render();
    (rig, k)
}

#[test]
fn a_refused_pull_is_told_once_at_the_release() {
    for back in [false, true] {
        let (mut rig, _) = rig_with_follower();
        let (tip, small) = angle_pull(&rig, 30.0);
        let (_, far) = angle_pull(&rig, 2000.0);
        down(&mut rig, tip);
        assert_eq!(move_to(&mut rig, small).toast, None, "{back}");
        assert_eq!(move_to(&mut rig, far).toast, None, "{back}");
        assert!(
            rig.viewport
                .hint_text(rig.selected)
                .contains("would come out at"),
            "{back}"
        );
        let release = if back {
            move_to(&mut rig, small);
            up(&mut rig, small)
        } else {
            up(&mut rig, far)
        };
        let toast = release.toast.expect("the release says something");
        if back {
            assert!(toast.starts_with("Set K1 to"), "{toast}");
        } else {
            assert!(toast.contains("would come out at"), "{toast}");
        }
    }
}

/// A depth drag does not start from masts solved for an earlier edit. Fails when the
/// masts are taken by tier count alone: the drag starts and no hint is shown.
#[test]
fn masts_of_an_earlier_edit_refuse_a_depth_drag() {
    // Control: the masts of the frame on screen start the drag.
    let (mut rig, _) = rig_seen_from_the_front();
    let depth = rig.viewport.handle_overlay(rig.selected).depth;
    down(&mut rig, depth);
    assert!(rig.viewport.is_dragging());
    assert_eq!(rig.viewport.handle_overlay(rig.selected).active, 1);

    let (mut rig, _) = rig_seen_from_the_front();
    add_girdle_diameter(&mut rig);
    down(&mut rig, depth);
    assert!(!rig.viewport.is_dragging());
    assert_eq!(
        rig.viewport.hint_text(rig.selected),
        "Solve the design first: a depth drag needs the tier's solved mast."
    );
}
