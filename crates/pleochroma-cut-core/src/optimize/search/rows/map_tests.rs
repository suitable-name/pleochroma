//! The row map against angles worked out by hand: each zone's own middle, the spread before the
//! tangent stretch, signs, girdle tiers, the variables that exist and the refused spread.

use super::*;
use crate::{design::tier::scale_tier, optimize::tests::fixtures::brilliant};

/// The brilliant's preform and schedule with one tier per angle of `angles`, all free.
fn frame_of(angles: &[f64]) -> (Design, Vec<usize>, RowFrame) {
    let mut design = brilliant();
    design.tiers = angles
        .iter()
        .map(|&angle| scale_tier("T", angle, &[0.0, 48.0], 0.6))
        .collect();
    let free: Vec<usize> = (0..angles.len()).collect();
    let frame = RowFrame::new(&design, &free);
    (design, free, frame)
}

/// `atan(k * tan b)` in degrees: the tangent stretch of a spread angle `b`.
fn stretched(k: f64, b_deg: f64) -> f64 {
    (k * b_deg.to_radians().tan()).atan().to_degrees()
}

fn assert_angles(found: &[f64], expected: &[f64]) {
    assert_eq!(found.len(), expected.len());
    for (index, (&a, &b)) in found.iter().zip(expected).enumerate() {
        assert!((a - b).abs() < 1e-9, "tier {index}: {a} against {b}");
    }
}

/// Each zone spreads about its own middle and is stretched afterwards, pavilion angles
/// keep their sign and girdle tiers neither move nor count. Fails on one joint middle, on the
/// stretch before the spread, or when a girdle tier enters a middle.
#[test]
fn each_zone_spreads_about_its_own_middle_and_then_stretches() {
    let (_, _, frame) = frame_of(&[90.0, -41.0, -43.0, -46.0, 30.0, 34.0, 38.0, -89.999]);
    let params = RowParams {
        k_crown: 0.95,
        k_pavilion: 1.1,
        s_crown: 0.9,
        s_pavilion: 1.2,
    };

    // Pavilion middle 43.5: 43.5 + 1.2 * (-2.5, -0.5, 2.5). Crown middle 34:
    // 34 + 0.9 * (-4, 0, 4).
    let expected = [
        90.0,
        -stretched(1.1, 40.5),
        -stretched(1.1, 42.9),
        -stretched(1.1, 46.5),
        stretched(0.95, 30.4),
        stretched(0.95, 34.0),
        stretched(0.95, 37.6),
        -89.999,
    ];
    let found = frame.angles(&params);
    assert_angles(&found, &expected);
    assert_eq!(found[0].to_bits(), 90.0_f64.to_bits());
    assert_eq!(found[7].to_bits(), (-89.999_f64).to_bits());

    // The two wrong maps give other angles for the same parameters.
    let joint = stretched(1.1, 1.2_f64.mul_add(41.0 - 38.0, 38.0));
    assert!(
        (found[1].abs() - joint).abs() > 0.1,
        "one middle for both zones"
    );
    let swapped = 1.2_f64.mul_add(
        stretched(1.1, 41.0) - stretched(1.1, 43.5),
        stretched(1.1, 43.5),
    );
    assert!(
        (found[1].abs() - swapped).abs() > 1e-3,
        "stretch before spread"
    );
}

/// A zone gets a spread from three angles more than 0.05 degrees apart, and a tangent
/// factor from two tiers. Fails when the cutoff or a count moves.
#[test]
fn the_variables_follow_the_tier_count_and_the_distinct_angles() {
    let vars = |angles: &[f64]| frame_of(angles).2.vars();
    let pavilion = |k: bool, s: bool| RowVars {
        k: [false, k],
        s: [false, s],
    };
    assert_eq!(vars(&[-40.0]), pavilion(false, false), "one tier");
    assert_eq!(vars(&[-40.0, -45.0]), pavilion(true, false), "two tiers");
    assert_eq!(
        vars(&[-40.0, -40.049, -45.0]),
        pavilion(true, false),
        "two distinct angles"
    );
    assert_eq!(
        vars(&[-40.0, -40.051, -45.0]),
        pavilion(true, true),
        "three distinct angles"
    );
    assert_eq!(
        vars(&[90.0, -90.0, -40.0]),
        pavilion(false, false),
        "girdle tiers are no row"
    );
    assert_eq!(vars(&[]), pavilion(false, false));
}

/// A parameter without a variable stays at one, so its zone keeps its angles. Fails when
/// a search vector spills into an inactive dimension.
#[test]
fn a_zone_without_a_variable_keeps_its_angles() {
    let (_, _, frame) = frame_of(&[30.0, 34.0, -41.0]);
    let vars = frame.vars();
    assert_eq!(vars.len(), 1, "the crown's tangent factor alone");
    let params = vars.params(&[1.1]);

    assert_angles(
        &frame.angles(&params),
        &[stretched(1.1, 30.0), stretched(1.1, 34.0), -41.0],
    );
}

/// A spread that takes a row out of the quarter circle refuses the point before the
/// stretch can fold it back to an angle. Fails when the stretch of such an angle is used.
#[test]
fn a_spread_out_of_the_quarter_circle_builds_no_point() {
    let (design, free, frame) = frame_of(&[-5.0, -45.0, -85.0]);
    // About 45: 45 + 1.25 * (-40, 0, 40) is -5, 45 and 95 degrees.
    let wide = RowParams {
        k_pavilion: 1.1,
        s_pavilion: 1.25,
        ..RowParams::IDENTITY
    };
    let angles = frame.angles(&wide);
    assert!(angles[0].is_nan() && angles[2].is_nan(), "{angles:?}");
    assert!((angles[1] + stretched(1.1, 45.0)).abs() < 1e-9);
    let space = SearchSpace::default();
    assert!(frame.point(&design, &free, &wide, &space, &[]).is_none());

    let narrow = RowParams {
        s_pavilion: 1.1,
        ..wide
    };
    let point = frame
        .point(&design, &free, &narrow, &space, &[])
        .expect("inside the quarter circle");
    assert!((point.tiers[0].angle_deg + stretched(1.1, 1.0)).abs() < 1e-9);
}
