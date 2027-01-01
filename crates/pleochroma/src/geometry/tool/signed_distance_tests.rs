//! Tests of the signed distance estimate and normal of a tool piece (`Piece::sd_normal`),
//! reached through `contains`, `outward_normal` and the test-only `boundary_gap`.

use super::ToolPrimitive;
use glam::Vec3;

/// `sd_normal`: the estimate of a ball is `|p - c| - r` with the radial
/// outward normal, and the normal of a point inside points away from the centre as well.
#[test]
fn a_ball_estimate_is_the_radial_distance_to_its_surface() {
    let centre = Vec3::new(0.1, -0.2, 0.3);
    let ball = ToolPrimitive::ball(centre, 0.4);
    let outside = centre + Vec3::new(0.5, 0.0, 0.0);
    assert!((ball.boundary_gap(outside) - 0.1).abs() < 1e-6);
    assert!(!ball.contains(outside));
    assert_eq!(ball.outward_normal(outside), Vec3::X);
    let inside = centre + Vec3::new(0.0, 0.25, 0.0);
    assert!(ball.contains(inside));
    assert!((ball.boundary_gap(inside) - 0.15).abs() < 1e-6);
    assert_eq!(ball.outward_normal(inside), Vec3::Y);
}

/// `sd_normal`: the side of a frustum is estimated against the slant
/// (`z * -dr + (rho - rm) * 2 hl` over `sqrt(4 hl^2 + dr^2)`), with the outward normal tilted
/// away from the wider end; the end caps use the axial distance. A frustum of radii 0.2 and 0.45
/// and half length 0.5 along `+Z` has `dr = 0.25`, `len = sqrt(1.0625)` and a mid radius 0.325.
#[test]
fn a_frustum_estimate_matches_the_slant_and_cap_geometry() {
    let frustum = ToolPrimitive::frustum(Vec3::ZERO, Vec3::Z, 0.2, 0.45, 0.5);
    let len = 1.0625_f32.sqrt();

    // On the slant at mid height: zero distance, normal tilted toward -Z.
    let on_side = Vec3::new(0.325, 0.0, 0.0);
    assert!(frustum.boundary_gap(on_side) < 1e-6);
    let normal = frustum.outward_normal(on_side);
    assert!((normal - Vec3::new(1.0 / len, 0.0, -0.25 / len)).length() < 1e-6);
    assert!((normal.length() - 1.0).abs() < 1e-6);

    // Outside the slant by 0.1 in radius.
    let beside = Vec3::new(0.425, 0.0, 0.0);
    assert!(!frustum.contains(beside));
    assert!((frustum.boundary_gap(beside) - 0.1 / len).abs() < 1e-6);

    // Beyond the +Z cap the cap wins: distance 0.3 along the axis, normal +Z.
    let above = Vec3::new(0.0, 0.0, 0.8);
    assert!(!frustum.contains(above));
    assert!((frustum.boundary_gap(above) - 0.3).abs() < 1e-6);
    assert_eq!(frustum.outward_normal(above), Vec3::Z);

    // On the axis, inside.
    assert!(frustum.contains(Vec3::ZERO));
}
