//! Shared fixtures and the core tests of the compare window's shared logic: the shared
//! orbit's pitch and zoom limits, the stale-frame book and the difference overlay.

use super::{
    overlay::{ADDED_TINT, AFTER_OUTLINE, BEFORE_OUTLINE, REMOVED_TINT, difference_overlay},
    session::{
        CompareSession, CompareSide, FrameBook, FrameKind, Renderer, SideInput, fitted_pose,
        orbit, resolve_side_material, zoom,
    },
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design, MaterialSelection, PreformSpec, ScheduleMeta};
use pleochroma_solid::preview::{
    CameraPose,
    camera::{fit_distance_for_radius, orbit_distance_bounds},
};
use std::f32::consts::FRAC_PI_2;

mod build_cancel;
mod concave_tests;
mod origins_tests;
mod overlay_tests;
mod rolled_tests;
mod session_tests;
mod sizes_tests;

/// The standard round brilliant, named Diamond so the traced material resolves.
fn round_brilliant() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material = MaterialSelection {
        name: Some("Diamond".to_string()),
        ..MaterialSelection::default()
    };
    design
}

/// [`round_brilliant`] with the crown mains steepened from 34.5 to 37 degrees --
/// one tier angle changed, as a Retarget or Optimize result would.
fn round_brilliant_steeper_crown() -> Design {
    let mut design = round_brilliant();
    let main = design
        .tiers
        .iter_mut()
        .find(|tier| tier.name == "Crown Main")
        .expect("the standard round brilliant has a Crown Main tier");
    main.angle_deg = 37.0;
    design
}

/// A design with no scale-reference anchor at all: it cannot solve.
fn unsolvable_design() -> Design {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: 30.0,
        name: "A".to_string(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design
}

fn input(design: Design, label: &str) -> SideInput {
    let material = resolve_side_material(&design, &[]);
    SideInput {
        design,
        label: label.to_string(),
        material,
    }
}

/// Both sides of a session that has two.
fn pair(session: &CompareSession) -> (&CompareSide, &CompareSide) {
    (
        session.before.as_ref().expect("a before side"),
        session.after.as_ref().expect("an after side"),
    )
}

const START_POSE: CameraPose = CameraPose {
    roll: 0.0,
    yaw: 0.6,
    pitch: 0.45,
    distance: 2.4,
    pan: [0.0, 0.0],
};

#[test]
fn the_shared_orbit_keeps_its_pitch_and_zoom_limits() {
    let radius = 1.5;
    let (min, max) = orbit_distance_bounds(radius);
    // A vertical drag stops at the poles instead of wrapping over them.
    assert!((orbit(START_POSE, 0.0, 10_000.0).pitch - FRAC_PI_2).abs() < f32::EPSILON);
    assert!((orbit(START_POSE, 0.0, -10_000.0).pitch + FRAC_PI_2).abs() < f32::EPSILON);
    // A wheel turn stays inside the zoom range of the radius it is given, both ways.
    assert!((zoom(START_POSE, 1.0e6, radius).distance - min).abs() < f32::EPSILON);
    assert!((zoom(START_POSE, -1.0e6, radius).distance - max).abs() < f32::EPSILON);
    // The fitted start pose clamps the pitch and pulls the distance into the same range.
    let fitted = fitted_pose(
        CameraPose {
            pitch: 9.0,
            distance: 1.0e6,
            ..START_POSE
        },
        radius,
    );
    assert!((fitted.pitch - FRAC_PI_2).abs() < f32::EPSILON);
    assert!((fitted.distance - max).abs() < 1e-3);
    let near = fitted_pose(
        CameraPose {
            distance: -1.0,
            ..START_POSE
        },
        radius,
    );
    assert!(near.distance >= fit_distance_for_radius(radius).clamp(min, max) - 1e-4);
}

#[test]
fn the_frame_book_knows_an_older_pair() {
    let mut book = FrameBook::default();
    let first = book.bump();
    assert!(!book.is_current());
    assert!(book.accept(FrameKind::Solid, first, Renderer::Solid));
    assert!(book.is_current());
    let second = book.bump();
    let third = book.bump();
    assert!(!book.is_current());
    assert!(book.accept(FrameKind::Solid, second, Renderer::Solid));
    assert!(!book.is_current(), "the pair is older than the view");
    assert!(book.accept(FrameKind::Traced, third, Renderer::Traced));
    assert!(book.is_current());
}

#[test]
fn a_stale_frame_never_replaces_a_newer_one() {
    let mut book = FrameBook::default();
    let first = book.bump();
    let second = book.bump();
    let third = book.bump();
    assert_ne!(first, second);
    // A solid pair newer than the one on screen lands even after the view moved on...
    assert!(book.accept(FrameKind::Solid, second, Renderer::Solid));
    assert!(book.overlay_fits(second));
    // ...but an older pair never replaces it, nor does its difference layer.
    assert!(!book.accept(FrameKind::Solid, first, Renderer::Solid));
    assert!(!book.overlay_fits(first));
    // A traced pair of an older view is stale too.
    assert!(!book.accept(FrameKind::Traced, second, Renderer::Traced));
    // The traced pair of the current view replaces the solid pair...
    assert!(book.accept(FrameKind::Traced, third, Renderer::Traced));
    assert!(book.overlay_fits(third));
    // ...and a late solid pair of the same view never paints over it.
    assert!(!book.accept(FrameKind::Solid, third, Renderer::Traced));
    // A traced pair is refused once the cutter switched back to the solid renderer.
    let fourth = book.bump();
    assert_eq!(book.generation(), fourth);
    assert!(!book.accept(FrameKind::Traced, fourth, Renderer::Solid));
}

#[test]
fn the_overlay_marks_removed_red_and_added_green() {
    // Two 4x4 coverage masks: one covers the whole grid, the other covers nothing. The
    // interior pixels are away from both outlines, so their tints stand alone.
    let full = vec![1_u32; 16];
    let empty = vec![0_u32; 16];
    let px = |overlay: &[u8], x: usize, y: usize| {
        let at = (y * 4 + x) * 4;
        [
            overlay[at],
            overlay[at + 1],
            overlay[at + 2],
            overlay[at + 3],
        ]
    };
    let removed = difference_overlay(&full, &empty, None, (4, 4));
    assert_eq!(removed.len(), 4 * 4 * 4);
    assert_eq!(px(&removed, 1, 1), REMOVED_TINT, "before only -> red");
    assert_eq!(px(&removed, 2, 2), REMOVED_TINT, "before only -> red");
    assert_eq!(px(&removed, 0, 0), BEFORE_OUTLINE, "before's edge");
    let added = difference_overlay(&empty, &full, None, (4, 4));
    assert_eq!(added.len(), 4 * 4 * 4);
    assert_eq!(px(&added, 1, 1), ADDED_TINT, "after only -> green");
    assert_eq!(px(&added, 2, 2), ADDED_TINT, "after only -> green");
    assert_eq!(px(&added, 0, 0), AFTER_OUTLINE, "after's edge");
}
