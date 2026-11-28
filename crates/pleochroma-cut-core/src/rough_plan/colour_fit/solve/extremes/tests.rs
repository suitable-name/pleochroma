//! Tests of the box-constrained quadratic solver and the pull onto the ellipsoid's surface.

use super::*;

#[test]
fn the_box_qp_finds_the_interior_and_the_bound_minimum() {
    // min 1/2 (x0^2 + 2 x1^2) - 3 x0 - 0.5 x1 on [-1, 1]^2: x0 hits the bound 1, x1 = 0.25.
    let a = [1.0, 0.0, 0.0, 2.0];
    let b = [-3.0, -0.5];
    let x = box_qp(&a, &b, &[-1.0, -1.0], &[1.0, 1.0]);
    assert!((x[0] - 1.0).abs() < 1e-9, "{x:?}");
    assert!((x[1] - 0.25).abs() < 1e-6, "{x:?}");
}

#[test]
fn the_box_qp_sends_a_flat_direction_to_the_bound() {
    // No curvature in x1: the linear term alone drives it to the upper bound.
    let a = [1.0, 0.0, 0.0, 0.0];
    let b = [-0.5, -1.0];
    let x = box_qp(&a, &b, &[-2.0, -2.0], &[2.0, 3.0]);
    assert!((x[0] - 0.5).abs() < 1e-6, "{x:?}");
    assert!((x[1] - 3.0).abs() < 1e-6, "{x:?}");
}

#[test]
fn a_start_outside_the_ellipsoid_is_pulled_to_its_surface() {
    // T = x^T x (H = I, g = 0, centre 0, excess 0); limit 4: the surface is |x| = 2.
    let s = Surrogate {
        centre: vec![0.0, 0.0],
        excess: 0.0,
        g: vec![0.0, 0.0],
        h: vec![1.0, 0.0, 0.0, 1.0],
    };
    let p = pull_into(&s, &[6.0, 8.0], 4.0);
    assert!((s.value(&p) - 4.0).abs() < 1e-9, "{p:?}");
    // The direction is kept.
    assert!((p[0] / p[1] - 0.75).abs() < 1e-12);
    // A start already inside is not moved.
    assert_eq!(pull_into(&s, &[0.5, 0.5], 4.0), vec![0.5, 0.5]);
}
