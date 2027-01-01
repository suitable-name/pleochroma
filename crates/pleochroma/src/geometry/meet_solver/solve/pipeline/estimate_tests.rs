//! Phase two: the two least-squares estimators, their cutoffs and which tiers feed them.

use std::collections::BTreeMap;

use glam::{DMat3, DVec3};

use super::{
    Origin, Run, SolveContext, block_estimate,
    test_fixtures::{anchor, normal, tier},
};
use crate::geometry::meet_solver::{
    MeetConstraint, MeetTierInput, SolveControl, SolveStrategy, solve_meet_points_with_facts,
};

fn close(got: f64, want: f64) {
    assert!((got - want).abs() < 1e-12, "{got} vs {want}");
}

/// `a cos + b sin` of a tier angle.
fn curve(a: f64, b: f64, angle_deg: f64) -> f64 {
    let (sin, cos) = angle_deg.to_radians().sin_cos();
    a.mul_add(cos, b * sin)
}

fn sine(angle_deg: f64) -> f64 {
    angle_deg.to_radians().sin()
}

fn open_tier(angle_deg: f64, name: &str) -> MeetTierInput {
    tier(angle_deg, &[0.5], MeetConstraint::MeetExisting, name)
}

/// Phase two alone on the anchors: nothing but the anchors is settled. The fixtures keep
/// their largest mast between `1/sqrt2` and `sqrt2`, so the run's masts are the given ones.
fn estimated(tiers: &[MeetTierInput]) -> Run {
    let ctx = SolveContext::new(4, tiers);
    assert_eq!(ctx.scale_norm.to_bits(), 1.0_f64.to_bits());
    let mut run = ctx.start_run(&BTreeMap::new());
    ctx.estimate_phase(&mut run, &SolveControl::default())
        .expect("never cancels");
    run
}

/// Coefficients recovered from the tier's own block only; girdle
/// and pavilion members do not contribute to the crown, and a block without a measured
/// member gives no fit. Fails when a foreign block contributes.
#[test]
fn a_block_is_estimated_from_its_own_measured_tiers() {
    let tiers = vec![
        anchor(30.0, &[0.5], curve(0.4, 0.9, 30.0), "c30"),
        anchor(50.0, &[1.5], curve(0.4, 0.9, 50.0), "c50"),
        anchor(90.0, &[0.0], 1.3, "girdle"),
        anchor(-40.0, &[0.5], 0.7, "p40"),
        open_tier(40.0, "c40"),
        open_tier(-55.0, "p55"),
    ];
    let run = estimated(&tiers);
    close(run.res.mast[4], curve(0.4, 0.9, 40.0));
    // One pavilion member: b = mast / sine.
    close(run.res.mast[5], 0.7 / sine(40.0) * sine(55.0));
    assert!(run.res.origin[4] == Origin::Estimated);
    assert!(run.res.origin[5] == Origin::Estimated);

    let lonely = vec![anchor(30.0, &[0.5], 1.0, "c30"), open_tier(-55.0, "p55")];
    let run = estimated(&lonely);
    assert!(run.res.origin[1] == Origin::Unset);
    assert_eq!(
        run.res.mast[1].to_bits(),
        1.0_f64.to_bits(),
        "the scale prior stays"
    );
}

/// A two-parameter prediction that is not positive falls back to the one-parameter fit,
/// and the estimate of one tier is not a measured input of the next. Fails when the estimate
/// of the first open tier enters the second one's fit, or when the fallback is skipped.
#[test]
fn an_invalid_full_fit_falls_back_and_estimates_feed_nothing() {
    let (a, b) = (-1.0, 2.0);
    let tiers = vec![
        anchor(40.0, &[0.5], curve(a, b, 40.0), "c40"),
        anchor(60.0, &[1.5], curve(a, b, 60.0), "c60"),
        open_tier(10.0, "c10"),
        open_tier(50.0, "c50"),
    ];
    assert!(curve(a, b, 10.0) < 0.0);
    let run = estimated(&tiers);
    let mean_ratio = f64::midpoint(
        curve(a, b, 40.0) / sine(40.0),
        curve(a, b, 60.0) / sine(60.0),
    );
    close(run.res.mast[2], mean_ratio * sine(10.0));
    assert!(run.res.origin[2] == Origin::Estimated);
    // The estimate at 10 degrees lies off the curve: had it entered, this fit would move.
    close(run.res.mast[3], curve(a, b, 50.0));
}

/// Singular or unusable fits, and the mean of `mast / sine` (not a ratio of sums).
#[test]
fn repeated_slopes_fall_back_to_the_mean_of_the_ratios() {
    // Same direction, different lengths: singular. Ratios 2.5 and 1.25, mean 1.875.
    let members = [(0.3, 0.4, 1.0), (0.6, 0.8, 1.0)];
    close(
        block_estimate(&members, 0.8, 0.6).expect("sine fit"),
        1.875 * 0.6,
    );
    // One member: b = 1 / 0.8.
    close(
        block_estimate(&[(0.6, 0.8, 1.0)], 0.6, 0.8).expect("sine fit"),
        1.0,
    );
    assert_eq!(block_estimate(&[], 0.8, 0.6), None);
}

/// The determinant cutoff `1e-9`. The members give `det = d^2`, a full prediction of
/// `0.8 / d + 0.6`, and a one-parameter prediction of `1.5 * 0.6`.
#[test]
fn the_determinant_cutoff_is_bracketed() {
    let fit = |det: f64| {
        let d = det.sqrt();
        block_estimate(&[(0.0, 1.0, 1.0), (d, 1.0, 2.0)], 0.8, 0.6).expect("a fit")
    };
    let full = 0.8 / 2e-9_f64.sqrt() + 0.6;
    assert!((fit(2e-9) / full - 1.0).abs() < 1e-6, "{}", fit(2e-9));
    close(fit(0.5e-9), 0.9);
}

/// A member counts only with a sine strictly above 0.1, and an estimate only when
/// strictly above `1e-6`, in both estimators. Fails when a boundary value is admitted.
#[test]
fn the_sine_and_positive_cutoffs_are_strict() {
    assert_eq!(block_estimate(&[(0.5, 0.1, 1.0)], 0.8, 0.6), None);
    let above = 0.1_f64.next_up();
    close(
        block_estimate(&[(0.5, above, 1.0)], 0.8, 0.6).expect("usable sine"),
        1.0 / above * 0.6,
    );

    // One-parameter fit: the estimate is the mast itself.
    assert_eq!(block_estimate(&[(0.0, 1.0, 1e-6)], 0.0, 1.0), None);
    let next = 1e-6_f64.next_up();
    let got = block_estimate(&[(0.0, 1.0, next)], 0.0, 1.0).expect("above the cutoff");
    assert_eq!(got.to_bits(), next.to_bits());

    // Two-parameter fit: `a = mast` of the second member, `b = 0`, the target has cos 1. The
    // one-parameter fit of this target (sine 0) gives nothing.
    let full = |mast: f64| block_estimate(&[(0.0, 1.0, 0.0), (1.0, 1.0, mast)], 1.0, 0.0);
    assert_eq!(full(1e-6), None);
    assert_eq!(full(next).map(f64::to_bits), Some(next.to_bits()));
}

/// Two walls and a crown plane meet in one corner that both open facets, at azimuth 225,
/// face away from: phase one settles neither.
fn facing_away(second: bool) -> Vec<MeetTierInput> {
    let mut tiers = vec![
        anchor(90.0, &[0.0], 1.0, "east"),
        anchor(90.0, &[1.0], 1.0, "north"),
        anchor(30.0, &[0.5], 1.2, "k30"),
        tier(45.0, &[2.5], MeetConstraint::MeetExisting, "q45"),
    ];
    if second {
        tiers.push(tier(40.0, &[2.5], MeetConstraint::MeetExisting, "u40"));
    }
    tiers
}

/// An isolated fit stays an estimate, and a vertex that only appears with another
/// estimated plane resolves it in refinement. Fails when an estimate is reported as solved,
/// or when refinement does not move it to the genuine vertex.
#[test]
fn an_estimate_stays_until_a_genuine_vertex_resolves_it() {
    // One crown member: b = 1.2 / sin 30 = 2.4.
    let estimate = 2.4 * sine(45.0);
    let control = SolveControl::default();
    let (solved, _) =
        solve_meet_points_with_facts(4, &facing_away(false), &control).expect("solve");
    assert_eq!(solved[3].strategy, SolveStrategy::LeastSquaresFallback);
    close(solved[3].mast, estimate);

    let tiers = facing_away(true);
    let ctx = SolveContext::new(4, &tiers);
    let none = BTreeMap::new();
    let mut run = ctx.start_run(&BTreeMap::new());
    ctx.constructive_phase(&mut run, &none, &control)
        .expect("phase one");
    assert!(!run.settled[3] && !run.settled[4]);
    ctx.estimate_phase(&mut run, &control).expect("estimate");
    close(run.res.mast[3], estimate);
    close(run.res.mast[4], 2.4 * sine(40.0));
    ctx.refine_sweep(&mut run, &none, &control).expect("sweep");

    // The corner of the east wall, the crown anchor and the other estimate.
    let rows = [
        normal(90.0, 0.0, true),
        normal(30.0, 45.0, true),
        normal(40.0, 225.0, true),
    ];
    let vertex = DMat3::from_cols(rows[0], rows[1], rows[2])
        .transpose()
        .inverse()
        * DVec3::new(1.0, 1.2, 2.4 * sine(40.0));
    let want = normal(45.0, 225.0, true).dot(vertex);
    assert!((want - estimate).abs() > 0.1);
    assert!((run.res.mast[3] - want).abs() < 1e-9, "{}", run.res.mast[3]);
    assert!(run.res.origin[3] == Origin::Refined);
}
