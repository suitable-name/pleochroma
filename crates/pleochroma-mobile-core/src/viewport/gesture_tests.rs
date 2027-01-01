//! Viewport gesture tests: tap, double tap, orbit, pinch, wheel, long press and the edge guard,
//! end to end through the `Rig` of the main viewport tests.

use std::collections::BTreeSet;

use super::{
    Pinch, Pointer, ViewMode,
    gesture::Button,
    pinch_distance,
    tests::{Rig, VIEW},
};

#[test]
fn tapping_a_facet_selects_its_tier_and_tapping_nothing_clears_it() {
    let mut rig = Rig::new();
    rig.viewport.set_standard_view(1);
    rig.render();
    let out = rig.tap(VIEW.0 / 2.0, VIEW.1 / 2.0);
    let Some(Some(tier)) = out.select else {
        panic!("the tap selects a tier: {out:?}");
    };
    assert_eq!(rig.selected, Some(tier));
    assert!(out.refresh && out.redraw);
    // The corner of the picture is background.
    rig.advance(800);
    let out = rig.tap(2.0, 2.0);
    assert_eq!(out.select, Some(None));
    assert_eq!(rig.selected, None);
}

#[test]
fn a_tap_clears_the_multi_selection() {
    let mut rig = Rig::new();
    rig.session.multi_selected = BTreeSet::from([0, 1]);
    rig.viewport.set_standard_view(1);
    rig.render();
    rig.tap(VIEW.0 / 2.0, VIEW.1 / 2.0);
    assert!(rig.session.multi_selected.is_empty());
}

#[test]
fn a_double_tap_resets_the_camera() {
    let mut rig = Rig::new();
    rig.render();
    rig.viewport.orbit(120.0, 40.0);
    assert_ne!(rig.viewport.camera, super::RESET_POSE);
    rig.tap(100.0, 100.0);
    rig.advance(100);
    rig.tap(101.0, 100.0);
    assert_eq!(rig.viewport.camera, super::RESET_POSE);
}

#[test]
fn a_one_finger_drag_orbits_without_selecting() {
    let mut rig = Rig::new();
    rig.render();
    let before = rig.viewport.camera;
    rig.pointer(Pointer::Down {
        finger: 1,
        button: Button::Left,
        x: 100.0,
        y: 100.0,
    });
    rig.advance(20);
    let moved = rig.pointer(Pointer::Move { x: 140.0, y: 110.0 });
    assert!(moved.redraw);
    rig.advance(20);
    let up = rig.pointer(Pointer::Up {
        finger: 1,
        x: 140.0,
        y: 110.0,
    });
    assert_eq!(up.select, None);
    assert_ne!(rig.viewport.camera.yaw, before.yaw);
    assert!(rig.viewport.camera.pitch > before.pitch);
}

#[test]
fn a_pinch_changes_the_distance_within_bounds() {
    let mut rig = Rig::new();
    rig.render();
    let before = rig.viewport.camera.distance;
    rig.step(|vp, env| vp.pinch(Pinch::Begin { x: 160.0, y: 100.0 }, env));
    rig.step(|vp, env| {
        vp.pinch(
            Pinch::Update {
                scale: 1.25,
                x: 160.0,
                y: 100.0,
            },
            env,
        )
    });
    rig.step(|vp, env| vp.pinch(Pinch::End, env));
    assert!(
        rig.viewport.camera.distance < before,
        "pinching out moves closer"
    );
    // The distance never leaves the bounds of the solid.
    let radius = rig.viewport.bounding_radius();
    let (min, max) = pleochroma_solid::preview::camera::orbit_distance_bounds(radius);
    assert_eq!(pinch_distance(before, 1000.0, radius), min);
    assert_eq!(pinch_distance(before, 0.0001, radius), max);
    assert_eq!(pinch_distance(before, f32::NAN, radius), before);
}

#[test]
fn the_wheel_zooms_and_the_right_button_pans() {
    let mut rig = Rig::new();
    rig.render();
    let before = rig.viewport.camera.distance;
    rig.step(|vp, env| vp.wheel(120.0, 160.0, 100.0, env));
    assert!(rig.viewport.camera.distance < before);
    rig.pointer(Pointer::Down {
        finger: 0,
        button: Button::Right,
        x: 150.0,
        y: 100.0,
    });
    rig.pointer(Pointer::Move { x: 170.0, y: 100.0 });
    assert!(rig.viewport.solid_view.pan_x > 0.0);
}

#[test]
fn the_diagram_zooms_between_one_and_six() {
    let mut rig = Rig::new();
    rig.viewport.set_mode(ViewMode::Diagram);
    rig.render();
    rig.step(|vp, env| vp.wheel(400.0, 160.0, 100.0, env));
    let zoomed = rig.viewport.diagram_view.zoom;
    assert!(zoomed > 1.0 && zoomed <= 6.0);
    for _ in 0..30 {
        rig.step(|vp, env| vp.wheel(400.0, 160.0, 100.0, env));
    }
    assert!((rig.viewport.diagram_view.zoom - 6.0).abs() < 1e-4);
    // A double tap restores the unzoomed layout, with or without a panel under the finger.
    rig.tap(5.0, 5.0);
    rig.advance(100);
    rig.tap(5.0, 5.0);
    assert!((rig.viewport.diagram_view.zoom - 1.0).abs() < 1e-4);
}

#[test]
fn a_long_press_opens_the_text_card_of_the_facet() {
    let mut rig = Rig::new();
    rig.viewport.set_standard_view(1);
    rig.render();
    rig.pointer(Pointer::Down {
        finger: 1,
        button: Button::Left,
        x: VIEW.0 / 2.0,
        y: VIEW.1 / 2.0,
    });
    rig.advance(500);
    let out = rig.step(super::ViewportState::long_press_tick);
    assert!(out.redraw);
    let text = rig.viewport.info.clone().expect("a text card");
    assert_ne!(text.len(), 0);
    assert!(rig.viewport.close_info());
    assert!(rig.viewport.info.is_none());
}

#[test]
fn edge_presses_do_not_orbit_on_a_compact_window() {
    let mut rig = Rig::new();
    rig.viewport.set_view(VIEW.0, VIEW.1, 1.0, true);
    rig.render();
    let before = rig.viewport.camera;
    rig.pointer(Pointer::Down {
        finger: 1,
        button: Button::Left,
        x: 6.0,
        y: 100.0,
    });
    rig.advance(20);
    rig.pointer(Pointer::Move { x: 90.0, y: 100.0 });
    assert_eq!(rig.viewport.camera, before);
}
