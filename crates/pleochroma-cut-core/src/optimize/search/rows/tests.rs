//! The row search's parameter map ([`row_angles`]), which parameters exist for a design, and
//! the points the map builds.

use super::{super::test_support::anchored_options, *};
use crate::{
    meet_preservation::{
        MeetPreservationBaseline, PreservationPolicy, PreservationViolation, ShapeMeasures,
    },
    optimize::{
        LookBaseline, LookGuard,
        constrained::movable_masts,
        free_tier_indices_with,
        space::{SearchSpace, measure_anchors},
        tests::fixtures::{brilliant, pinned_mast},
    },
    templates::TEMPLATES,
};
use core::fmt::Write as _;
use pleochroma::geometry::stone_metrics::{SolidStatus, build_solid_mesh_and_measure};

/// A pavilion of three rows and a crown of two, as absolute radians with their zones.
fn rows() -> (Vec<f64>, Vec<FacetSide>) {
    let degrees = [41.0, 43.0, 46.0, 30.0, 34.5];
    let zones = [
        FacetSide::Pavilion,
        FacetSide::Pavilion,
        FacetSide::Pavilion,
        FacetSide::Crown,
        FacetSide::Crown,
    ];
    (degrees.map(f64::to_radians).to_vec(), zones.to_vec())
}

#[test]
fn the_identity_parameters_keep_every_angle() {
    let (start, zones) = rows();
    let moved = row_angles(&start, &zones, &RowParams::IDENTITY);
    for (a, b) in start.iter().zip(&moved) {
        assert!((a - b).abs() < 1e-12, "{a} became {b}");
    }
}

#[test]
fn a_spread_keeps_the_order_of_the_rows_at_both_ends_of_its_range() {
    let (start, zones) = rows();
    for spread in [MIN_FACTOR, MAX_FACTOR] {
        let params = RowParams {
            s_pavilion: spread,
            s_crown: spread,
            ..RowParams::IDENTITY
        };
        let moved = row_angles(&start, &zones, &params);
        assert!(moved.iter().all(|a| a.is_finite()), "spread {spread}");
        assert!(
            moved[0] < moved[1] && moved[1] < moved[2],
            "the pavilion at spread {spread}: {moved:?}"
        );
        assert!(
            moved[3] < moved[4],
            "the crown at spread {spread}: {moved:?}"
        );
    }
}

#[test]
fn a_spread_below_one_draws_the_rows_together_and_above_one_apart() {
    let (start, zones) = rows();
    let width = |spread: f64| {
        let params = RowParams {
            s_pavilion: spread,
            ..RowParams::IDENTITY
        };
        let moved = row_angles(&start, &zones, &params);
        moved[2] - moved[0]
    };
    assert!(width(MIN_FACTOR) < width(1.0));
    assert!(width(1.0) < width(MAX_FACTOR));
}

#[test]
fn a_tangent_factor_scales_the_tangent_of_every_row_of_its_zone_only() {
    let (start, zones) = rows();
    let params = RowParams {
        k_pavilion: 1.1,
        ..RowParams::IDENTITY
    };
    let moved = row_angles(&start, &zones, &params);
    for index in 0..3 {
        let expected = 1.1 * start[index].tan();
        assert!(
            (moved[index].tan() - expected).abs() < 1e-12 * expected,
            "row {index}: tan {} against {expected}",
            moved[index].tan()
        );
    }
    for index in 3..5 {
        assert!(
            (moved[index] - start[index]).abs() < 1e-12,
            "crown row {index}"
        );
    }
}

#[test]
fn parameters_outside_the_range_are_refused() {
    assert!(RowParams::IDENTITY.in_range());
    for bad in [0.79, 1.26, f64::NAN, f64::INFINITY] {
        for params in [
            RowParams {
                k_crown: bad,
                ..RowParams::IDENTITY
            },
            RowParams {
                k_pavilion: bad,
                ..RowParams::IDENTITY
            },
            RowParams {
                s_crown: bad,
                ..RowParams::IDENTITY
            },
            RowParams {
                s_pavilion: bad,
                ..RowParams::IDENTITY
            },
        ] {
            assert!(!params.in_range(), "{params:?}");
        }
    }
    assert!(
        RowParams {
            k_crown: MIN_FACTOR,
            s_pavilion: MAX_FACTOR,
            ..RowParams::IDENTITY
        }
        .in_range(),
        "the ends of the range are inside it"
    );
}

#[test]
fn a_spread_that_leaves_the_quarter_circle_gives_no_angle() {
    // 5 and 85 degrees about 45: a spread of 1.25 puts the first row below zero.
    let start = [5.0_f64.to_radians(), 85.0_f64.to_radians()];
    let zones = [FacetSide::Pavilion, FacetSide::Pavilion];
    let params = RowParams {
        s_pavilion: MAX_FACTOR,
        ..RowParams::IDENTITY
    };
    let moved = row_angles(&start, &zones, &params);
    assert!(moved[0].is_nan() && moved[1].is_nan());
}

#[test]
fn a_search_vector_fills_only_the_variables_that_exist() {
    let vars = RowVars {
        k: [false, true],
        s: [true, false],
    };
    assert_eq!(vars.len(), 2);
    let params = vars.params(&[1.1, 0.9]);
    // The order is k_crown, k_pavilion, s_crown, s_pavilion, skipping what does not exist.
    assert_eq!(
        params,
        RowParams {
            k_crown: 1.0,
            k_pavilion: 1.1,
            s_crown: 0.9,
            s_pavilion: 1.0,
        }
    );
}

// --- the frame of a real design ---

fn emerald_step_cut() -> Design {
    let spec = TEMPLATES
        .iter()
        .find(|spec| spec.name == "Emerald Step Cut")
        .expect("the template list has the Emerald Step Cut");
    let mut design = Design::fresh_from_spec(spec.fresh_spec(spec.default_material_selection()));
    design.tiers = spec.tiers();
    design.ensure_tier_ids();
    design
}

/// The search space and the free tiers of a run over `design` that frees every tier with a
/// hinge.
fn anchored_space(design: &Design) -> (SearchSpace, Vec<usize>) {
    let solved = design.solve().expect("the design solves");
    let options = anchored_options(design);
    let free = free_tier_indices_with(design, &options);
    let planes = design.planes_from_solved(&solved);
    let anchors = measure_anchors(design, &options, &free, &solved, &planes);
    (SearchSpace::new(&options, anchors), free)
}

/// The flat tiers (table, culet) such a run may move with a stretch.
fn anchored_flat_tiers(design: &Design) -> Vec<usize> {
    flat_tiers(design, &movable_masts(design, &anchored_options(design)))
}

#[test]
fn the_brilliant_has_a_spread_for_its_crown_only() {
    let design = brilliant();
    let (_, free) = anchored_space(&design);
    let frame = RowFrame::new(&design, &free);
    let vars = frame.vars();
    // Three free crown tiers (star, main, upper girdle) at distinct angles and two free
    // pavilion tiers; the girdle never moves.
    assert_eq!(
        vars,
        RowVars {
            k: [true, true],
            s: [true, false],
        }
    );
    assert_eq!(vars.len(), 3);
}

#[test]
fn tiers_with_equal_angles_count_once_towards_a_spread() {
    let vars = RowFrame {
        start_free: vec![40.0, 40.02, 40.04, 45.0],
        slots: vec![0, 1, 2, 3],
        zone_of: vec![FacetSide::Pavilion; 4],
        start_abs_rad: [40.0_f64, 40.02, 40.04, 45.0].map(f64::to_radians).to_vec(),
    }
    .vars();
    // Four tiers, but only two distinct angles (the first three lie within the equal angle).
    assert_eq!(vars.k, [false, true]);
    assert_eq!(vars.s, [false, false]);
}

#[test]
fn the_identity_point_is_the_starting_free_angles() {
    let design = brilliant();
    let (_, free) = anchored_space(&design);
    let frame = RowFrame::new(&design, &free);
    let angles = frame.angles(&RowParams::IDENTITY);
    assert_eq!(angles.len(), free.len());
    for ((angle, start), &tier) in angles.iter().zip(&frame.start_free).zip(&free) {
        assert!(
            (angle - start).abs() < 1e-9,
            "tier {tier}: {angle} / {start}"
        );
        assert_eq!(angle.is_sign_negative(), start.is_sign_negative());
    }
}

/// Every free tier of the stretch: its index, name, angle before and after, in degrees.
fn stretch_report(design: &Design, free: &[usize], frame: &RowFrame, angles: &[f64]) -> String {
    let mut text = String::from("free tiers of the stretch:\n");
    for ((&tier, &before), &after) in free.iter().zip(&frame.start_free).zip(angles) {
        let _ = writeln!(
            text,
            "  tier {tier} {:?}: {before:.9} -> {after:.9} degrees (change {:+.9})",
            design.tiers[tier].name,
            after - before
        );
    }
    text
}

/// The shape measures of `design` as the gate takes them, or why they cannot be taken.
fn shape_of(design: &Design) -> Result<ShapeMeasures, String> {
    let solved = design
        .solve()
        .map_err(|error| format!("does not solve: {error}"))?;
    let planes = design.planes_from_solved(&solved);
    let (SolidStatus::Closed(mesh), metrics) = build_solid_mesh_and_measure(&planes) else {
        return Err("does not close into a solid".to_owned());
    };
    let metrics = metrics.ok_or_else(|| format!("{:?}", PreservationViolation::Unrepresentable))?;
    ShapeMeasures::measure_with_metrics(&planes, &mesh, &metrics)
        .map_err(|error| format!("{error:?}"))
}

/// One line of the shape table: both values, the change, the limit and whether the gate's
/// `optional` comparison passes.
fn shape_line(text: &mut String, label: &str, pair: (Option<f64>, Option<f64>), limit: f64) {
    let (before, after) = pair;
    let change = before.zip(after).map(|(a, b)| b - a);
    let within = match pair {
        (Some(a), Some(b)) => (a - b).abs() <= limit,
        (None, None) => true,
        (None, Some(b)) => b.abs() <= limit,
        (Some(_), None) => false,
    };
    let _ = writeln!(
        text,
        "  {label}: before {before:.9?} after {after:.9?} change {change:.9?} limit {limit} \
         within {within}"
    );
}

/// The candidate's shape against the original's, with the limits `policy` holds each to.
fn shape_table(
    before: &ShapeMeasures,
    after: &ShapeMeasures,
    policy: &PreservationPolicy,
) -> String {
    let mut text = String::new();
    let rows = [
        (
            "aspect",
            (Some(before.aspect), Some(after.aspect)),
            policy.max_aspect_change,
        ),
        (
            "table percent",
            (before.table_percent, after.table_percent),
            policy.max_table_percent_change,
        ),
        (
            "crown",
            (before.crown, after.crown),
            policy.max_depth_change,
        ),
        (
            "pavilion",
            (before.pavilion, after.pavilion),
            policy.max_depth_change,
        ),
        (
            "girdle",
            (before.girdle, after.girdle),
            policy.max_girdle_change,
        ),
    ];
    for (label, pair, limit) in rows {
        shape_line(&mut text, label, pair, limit);
    }
    text
}

/// Everything the test can read about why the keep-look gate refused `point`: the violation,
/// the policy, the shape table, the junction displacement the census measures and the
/// baseline's own slack and tolerances.
fn violation_report(
    design: &Design,
    preservation: &MeetPreservationBaseline,
    point: &Design,
    error: &PreservationViolation,
) -> String {
    let policy = PreservationPolicy::KEEP_LOOK;
    let mut text = format!("violation: {error:?}\npolicy: {policy:?}\n");
    let _ = writeln!(
        text,
        "baseline: shape {:?}\n  width {:.9} extent {:.9} structure {:?}\n  largest junction slack \
         {:.3e} of the extent, identification radius {:.3e}, reproduction tolerance 2e-6 of \
         the extent (a junction maps while each support plane is within slack + tolerance)",
        preservation.shape(),
        preservation.width(),
        preservation.scale(),
        preservation.structure(),
        preservation.max_slack(),
        preservation.identify_radius(),
    );
    match (shape_of(design), shape_of(point)) {
        (Ok(before), Ok(after)) => {
            let _ = writeln!(
                text,
                "shape before {before:?}\nshape after  {after:?}\n{}",
                shape_table(&before, &after, &policy)
            );
        }
        (before, after) => {
            let _ = writeln!(text, "shape before {before:?}, after {after:?}");
        }
    }
    let _ = writeln!(
        text,
        "census deltas (junction displacement is held to {}): {:?}",
        policy.max_junction_displacement,
        preservation.measure_deltas(point)
    );
    text
}

/// The same stretch at smaller factors: what the keep-look gate says to each, so the run shows
/// where between the identity and the stretch the point starts to fail.
fn sweep_report(
    design: &Design,
    space: &SearchSpace,
    free: &[usize],
    frame: &RowFrame,
    preservation: &MeetPreservationBaseline,
) -> String {
    let flat = anchored_flat_tiers(design);
    let mut text = String::from("the pavilion factor swept:\n");
    for factor in [1.0, 1.002, 1.005, 1.01, 1.02, 1.03] {
        let params = RowParams {
            k_pavilion: factor,
            ..RowParams::IDENTITY
        };
        let Some(point) = frame.point(design, free, &params, space, &flat) else {
            let _ = writeln!(text, "  k_pavilion {factor}: the point does not build");
            continue;
        };
        let verdict = preservation
            .validate_and_solve_with(&point, PreservationPolicy::KEEP_LOOK, None)
            .map(|(facts, _)| (facts.shape_distance, facts.shape));
        let _ = writeln!(text, "  k_pavilion {factor}: {verdict:?}");
        let _ = writeln!(
            text,
            "    census deltas: {:?}",
            preservation.measure_deltas(&point)
        );
    }
    text
}

/// Stretches the pavilion of `design` by half a percent through the stage's own map and checks
/// that the result is still the same cut: the network check of the keep-look policy passes and
/// no share moves.
///
/// The map is a stretch of the stone along the axis ([`RowFrame::point`]), so a junction only
/// moves along the axis, by half a percent of its depth below the fixed height, and keeps its
/// place seen from above: no facet's share of the top view changes. Turning each tier about
/// its own hinge instead moved a junction by 0.017 on the brilliant and by 0.025 on the emerald
/// step cut, and a share by a third of its allowance and by more than all of it.
fn assert_a_pavilion_stretch_keeps_the_look(name: &str, design: &Design) {
    let (space, free) = anchored_space(design);
    let flat = anchored_flat_tiers(design);
    let frame = RowFrame::new(design, &free);
    let params = RowParams {
        k_pavilion: 1.005,
        ..RowParams::IDENTITY
    };
    let angles = frame.angles(&params);
    assert_ne!(angles, frame.start_free, "{name}: the stretch moves a row");
    let point = frame
        .point(design, &free, &params, &space, &flat)
        .unwrap_or_else(|| panic!("{name}: the stretched point builds"));
    // The culet follows the stretch: a deeper pavilion has a deeper culet.
    for &tier in &flat {
        if design.tiers[tier].angle_deg.is_sign_negative() {
            assert!(
                pinned_mast(&point, tier) > pinned_mast(design, tier),
                "{name}: flat pavilion tier {tier} moves down with the stretch"
            );
        } else {
            assert_eq!(
                pinned_mast(&point, tier).to_bits(),
                pinned_mast(design, tier).to_bits(),
                "{name}: the table does not move with the pavilion"
            );
        }
    }

    let preservation = MeetPreservationBaseline::capture(design)
        .unwrap_or_else(|error| panic!("{name}: the start captures: {error}"));
    let verdict = preservation.validate_and_solve_with(&point, PreservationPolicy::KEEP_LOOK, None);
    if let Err(error) = &verdict {
        println!("{name}: the stretch applied: {params:?}");
        println!("{}", stretch_report(design, &free, &frame, &angles));
        println!("{}", violation_report(design, &preservation, &point, error));
        println!(
            "{}",
            sweep_report(design, &space, &free, &frame, &preservation)
        );
    }
    verdict.unwrap_or_else(|error| {
        panic!("{name}: the stretched point breaks the network: {error}\n{error:?}")
    });

    let look = LookBaseline::measure_design(design)
        .unwrap_or_else(|| panic!("{name}: the start closes into a solid"));
    let report = look
        .report_for(&LookGuard::DEFAULT, &point)
        .unwrap_or_else(|| panic!("{name}: the stretched point closes into a solid"));
    let ratio = report
        .largest_share_change
        .map_or(0.0, |change| change.ratio);
    assert!(
        ratio < 0.01,
        "{name}: the largest share moved {ratio} of its allowance ({report:?})"
    );
}

#[test]
fn a_pavilion_stretch_keeps_the_pattern_of_the_brilliant() {
    assert_a_pavilion_stretch_keeps_the_look("brilliant", &brilliant());
}

#[test]
fn a_pavilion_stretch_keeps_the_pattern_of_the_emerald_step_cut() {
    assert_a_pavilion_stretch_keeps_the_look("emerald step cut", &emerald_step_cut());
}

#[test]
fn a_row_stretch_preserves_signed_hinge_and_flat_depths() {
    let positive = brilliant();
    let (_, free) = anchored_space(&positive);
    let flat = anchored_flat_tiers(&positive);
    let mut signed = positive.clone();
    for &tier in free.iter().chain(&flat) {
        signed.tiers[tier].constraint =
            MeetConstraint::ScaleReference(-pinned_mast(&positive, tier));
    }
    let params = RowParams {
        k_crown: 1.005,
        k_pavilion: 1.005,
        ..RowParams::IDENTITY
    };
    let stretch = |design: &Design| {
        let (space, anchored) = anchored_space(design);
        assert_eq!(anchored, free);
        assert_eq!(anchored_flat_tiers(design), flat);
        RowFrame::new(design, &free)
            .point(design, &free, &params, &space, &flat)
            .expect("both zones stretch")
    };
    let reference = stretch(&positive);
    let moved = stretch(&signed);
    assert_eq!(moved.planes().unwrap(), reference.planes().unwrap());

    // A row point first turns each anchored tier, then pins it at the
    // stretched hinge height. Either write losing the sign breaks this check.
    for (kind, tiers) in [("hinge", &free), ("flat", &flat)] {
        let mut changed = false;
        for &tier in tiers {
            let before = pinned_mast(&signed, tier);
            let after = pinned_mast(&moved, tier);
            let expected = pinned_mast(&reference, tier);
            assert!(
                before < 0.0 && after < 0.0 && expected > 0.0,
                "{kind} {tier}"
            );
            assert_eq!(after.abs().to_bits(), expected.to_bits(), "{kind} {tier}");
            changed |= (after.abs() - before.abs()).abs() > 1e-6;
        }
        assert!(changed, "the stretch must move a {kind} depth");
    }
}

#[test]
fn the_budget_is_a_rounded_down_share_of_the_evaluations() {
    assert_eq!(row_budget(100, 0.15), 15);
    assert_eq!(row_budget(200, 0.15), 30);
    assert_eq!(row_budget(19, 0.15), 2);
    assert_eq!(row_budget(100, 0.0), 0);
    assert_eq!(row_budget(100, -1.0), 0);
    assert_eq!(row_budget(100, f64::NAN), 0);
    assert_eq!(row_budget(100, 7.0), 100, "never more than the evaluations");
}
