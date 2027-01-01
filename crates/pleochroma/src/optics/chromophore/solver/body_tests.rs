//! Tests of the fantasy solver and the path-aware body-color solver.

use std::sync::atomic::AtomicBool;

use super::{
    BodyColorSolution, BodyColorTarget, Cancelled, f32_of, solve_body_color, solve_fantasy,
    solve_fantasy_lab,
};
use crate::{
    color::body_color::{Illuminant, body_color, delta_e_2000},
    optics::absorption::legacy_rgb_bands,
};

#[test]
fn fantasy_solver_reproduces_a_legacy_band_color() {
    let peaks = [0.4_f32, 1.8, 0.9];
    let bands = legacy_rgb_bands(peaks);
    let col = body_color(
        |l| bands.iter().map(|b| f64::from(b.evaluate(f32_of(l)))).sum(),
        1.0,
        Illuminant::D65,
    );
    let never = AtomicBool::new(false);
    let sol = solve_fantasy_lab(col.lab, &never).expect("not cancelled");
    assert!(sol.delta_e <= 1.0, "dE {}", sol.delta_e);
    // A colorless target needs no absorption at all.
    assert_eq!(solve_fantasy([1.0, 1.0, 1.0]), [0.0, 0.0, 0.0]);
    // A red pick absorbs green/blue much more than red.
    let red = solve_fantasy([0.8, 0.1, 0.1]);
    assert!(red[0] < red[1] && red[0] < red[2], "{red:?}");
}

fn body_target(lch: [f64; 3], path_mm: f64) -> BodyColorTarget {
    BodyColorTarget { lch, path_mm }
}

fn solve_body(lch: [f64; 3], path_mm: f64) -> BodyColorSolution {
    let never = AtomicBool::new(false);
    solve_body_color(&body_target(lch, path_mm), &never).expect("not cancelled")
}

/// The Lab of `amplitudes` at `path_mm` through the public forward model.
fn body_lab(amplitudes: [f32; 7], path_mm: f64) -> [f64; 3] {
    let bands = crate::optics::absorption::body_color_bands(amplitudes);
    body_color(
        |l| bands.iter().map(|b| f64::from(b.evaluate(f32_of(l)))).sum(),
        path_mm,
        Illuminant::D65,
    )
    .lab
}

#[test]
fn body_color_round_trips_a_blue_at_5_mm() {
    // A known blue: absorbs yellow through red.
    let lab = body_lab([0.0, 0.0, 0.0, 0.05, 0.15, 0.3, 0.2], 5.0);
    let lch = crate::color::body_color::lab_to_lch(lab);
    let sol = solve_body(lch, 5.0);
    assert!(sol.reachable && sol.delta_e < 1.0, "dE {}", sol.delta_e);
    // The solution, rebuilt through the public bands, lands on the target.
    let back = body_lab(sol.amplitudes_per_mm, 5.0);
    assert!(delta_e_2000(lab, back) < 1.0, "{back:?} vs {lab:?}");
    // A directly typed mid-saturation blue is reachable too.
    let typed = solve_body([50.0, 30.0, 265.0], 5.0);
    assert!(typed.reachable, "dE {}", typed.delta_e);
}

#[test]
fn body_color_clear_is_all_zero() {
    let sol = solve_body([100.0, 0.0, 0.0], 5.0);
    assert_eq!(sol.amplitudes_per_mm, [0.0; 7]);
    assert!(sol.reachable);
}

#[test]
fn body_color_doubling_the_path_halves_the_amplitudes() {
    let a = solve_body([55.0, 35.0, 140.0], 5.0);
    let b = solve_body([55.0, 35.0, 140.0], 10.0);
    for (x, y) in a.amplitudes_per_mm.iter().zip(b.amplitudes_per_mm) {
        assert!(
            (x - 2.0 * y).abs() <= 1e-4 * x.abs().max(1e-3),
            "{x} vs 2*{y}"
        );
    }
    assert!((a.delta_e - b.delta_e).abs() < 1e-6);
}

#[test]
fn body_color_solve_is_deterministic() {
    let a = solve_body([60.0, 45.0, 30.0], 7.5);
    let b = solve_body([60.0, 45.0, 30.0], 7.5);
    assert_eq!(
        a.amplitudes_per_mm.map(f32::to_bits),
        b.amplitudes_per_mm.map(f32::to_bits)
    );
    assert_eq!(a.delta_e.to_bits(), b.delta_e.to_bits());
    assert_eq!(a.evals, b.evals);
}

#[test]
fn body_color_solve_honours_cancellation() {
    let stop = AtomicBool::new(true);
    assert_eq!(
        solve_body_color(&body_target([50.0, 20.0, 90.0], 5.0), &stop),
        Err(Cancelled)
    );
}
