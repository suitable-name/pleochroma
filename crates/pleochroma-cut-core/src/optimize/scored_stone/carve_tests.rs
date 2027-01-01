//! The carved volume the yield term reads, against solids whose volume is known by hand, and
//! the closure flag beside it.

use super::*;
use crate::optimize::candidate::yield_loss_pct_with_preform;
use glam::Vec3;
use pleochroma::geometry::stone_metrics::measure_solid;

/// The cube `[-1, 1]^3`: volume 8.
fn cube() -> Vec<(DVec3, f64)> {
    [
        DVec3::X,
        DVec3::NEG_X,
        DVec3::Y,
        DVec3::NEG_Y,
        DVec3::Z,
        DVec3::NEG_Z,
    ]
    .map(|normal| (normal, 1.0))
    .to_vec()
}

/// The cube carved by `tools`, as the scorer holds it.
fn cube_with(tools: Vec<ToolPrimitive>) -> ScoredStone {
    let planes = to_gpu_planes(&cube());
    ScoredStone {
        outline: StoneOutline::measure(&planes),
        planes,
        tools,
        finishes: Vec::new(),
    }
}

/// A cylinder sunk half a unit into the top face with radius 0.5 removes
/// `pi / 8`. It fails when the flat volume stands in for a carve that closed, or when anything
/// but the volume changes.
#[test]
fn a_closed_carve_reports_the_volume_left_after_the_pocket() {
    let planes = cube();
    let flat = measure_solid(&planes).expect("the cube measures");
    assert!((flat.volume - 8.0).abs() < 1e-9);

    let pocket = ToolPrimitive::cylinder(Vec3::Y, Vec3::Y, 0.5, 0.5);
    let (carved, closes) = cube_with(vec![pocket]).yield_metrics_checked(&planes, Some(&flat));
    let carved = carved.expect("the pocket leaves a stone");
    assert!(closes);
    let expected = 8.0 - std::f64::consts::PI / 8.0;
    assert!(
        (carved.volume - expected).abs() < 1e-4,
        "carved {} expected {expected}",
        carved.volume
    );
    assert_eq!(
        SolidMetrics {
            volume: flat.volume,
            ..carved
        },
        flat
    );
    // Against a preform of 16 the pocket costs yield: 100 * (1 - carved / 16).
    let loss = yield_loss_pct_with_preform(Some(16.0), Some(&carved));
    assert!(
        (loss - 52.4544).abs() < 1e-3,
        "loss {loss}: the flat cube would read 50"
    );
}

/// Without tools the flat figures are handed back and count as closed; a
/// tool that swallows the stone leaves the flat figures with the flag down. It fails when the
/// fallback volume certifies a failed carve.
#[test]
fn the_closure_flag_tells_a_fallback_volume_from_a_real_one() {
    let planes = cube();
    let flat = measure_solid(&planes).expect("the cube measures");

    let (uncarved, closes) = cube_with(Vec::new()).yield_metrics_checked(&planes, Some(&flat));
    assert_eq!((uncarved, closes), (Some(flat), true));
    assert_eq!(
        cube_with(Vec::new()).yield_metrics_checked(&planes, None),
        (None, true)
    );

    let swallow = ToolPrimitive::ball(Vec3::ZERO, 10.0);
    let (fallback, closes) = cube_with(vec![swallow]).yield_metrics_checked(&planes, Some(&flat));
    assert_eq!(fallback, Some(flat));
    assert!(!closes, "nothing is left to measure");
}
