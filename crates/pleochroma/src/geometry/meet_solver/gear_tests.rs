use super::*;
use crate::geometry::{cuts::GearAngleError, stone_metrics::ExternalProportions};

fn tier(indices: Vec<f64>, constraint: MeetConstraint) -> MeetTierInput {
    MeetTierInput {
        angle_deg: 40.0,
        indices,
        constraint,
        names: Vec::new(),
        pick: None,
    }
}

#[test]
fn meet_normals_use_signed_periodic_indices_and_remain_unit_length() {
    let large = (1_i64 << 52) - 13;
    for teeth in [8, 96, 1 << 24] {
        let gear = i64::from(teeth);
        let indices = [-large, -gear, -1, 0, 1, gear, large];
        let input = tier(
            indices.into_iter().map(|i| i as f64).collect(),
            MeetConstraint::MeetExisting,
        );
        let normals = try_tier_instance_normals(teeth, &[input]).expect("valid periodic inputs");
        assert_eq!(normals[0].len(), indices.len());
        let theta = 40.0_f64.to_radians();
        for (normal, index) in normals[0].iter().zip(indices) {
            let phi = std::f64::consts::TAU * (index.rem_euclid(gear) as f64 / f64::from(teeth));
            let exact = glam::DVec3::new(
                theta.sin() * phi.cos(),
                theta.cos(),
                theta.sin() * phi.sin(),
            );
            assert!(normal.is_finite());
            assert!((normal.length_squared() - 1.0).abs() <= 4.0 * f64::EPSILON);
            assert!((*normal - exact).length() < 1e-14);
        }
    }
}

/// The only public per-instance normal builder is the checked one; an invalid
/// gear or index is a typed error, never an empty list.
#[test]
fn tier_instance_normals_refuse_invalid_gear_and_index_with_typed_errors() {
    let valid = tier(vec![0.0, 1.0], MeetConstraint::MeetExisting);
    assert!(matches!(
        try_tier_instance_normals(0, std::slice::from_ref(&valid)),
        Err(SolveError::InvalidGear {
            tier: None,
            source: GearAngleError::ToothCount { teeth: 0 }
        })
    ));
    let bad_index = tier(vec![0.0, -1e300], MeetConstraint::MeetExisting);
    assert!(matches!(
        try_tier_instance_normals(96, &[valid, bad_index]),
        Err(SolveError::InvalidGear {
            tier: Some(1),
            source: GearAngleError::IndexPrecision
        })
    ));
}

/// 2^52: from here one unit in the last place of a position is a whole tooth.
const INDEX_LIMIT: f64 = 4_503_599_627_370_496.0;

/// The analytic facet normal at azimuth `phi` for a 40 degree tier on the side `up`.
fn normal_at(up: f64, phi: f64) -> glam::DVec3 {
    let theta = 40.0_f64.to_radians();
    glam::DVec3::new(
        theta.sin() * phi.cos(),
        up * theta.cos(),
        theta.sin() * phi.sin(),
    )
}

/// The normals of one tier at `indices`. An error of one unit in the last place of `TAU`
/// in the azimuth and in each component is below `1e-14` of vector length.
fn assert_normals(teeth: u32, angle_deg: f64, indices: Vec<f64>, expected: &[glam::DVec3]) {
    let mut input = tier(indices, MeetConstraint::MeetExisting);
    input.angle_deg = angle_deg;
    let normals = try_tier_instance_normals(teeth, &[input]).expect("a valid tier");
    assert_eq!(normals[0].len(), expected.len());
    for (k, (normal, exact)) in normals[0].iter().zip(expected).enumerate() {
        assert!(
            (*normal - *exact).length() < 1e-14,
            "gear {teeth}, instance {k}: {normal} vs {exact}"
        );
    }
}

/// Gears 1 to 2^24 are the domain and a position resolves strictly below 2^52 in
/// magnitude. Fails when the precision boundary or an out-of-range gear is accepted, and no
/// refused tier yields a partial normal list.
#[test]
fn gear_and_index_bounds_are_exact() {
    let valid = tier(vec![0.0], MeetConstraint::MeetExisting);
    for teeth in [0, (1 << 24) + 1] {
        assert_eq!(
            try_tier_instance_normals(teeth, std::slice::from_ref(&valid)).unwrap_err(),
            SolveError::InvalidGear {
                tier: None,
                source: GearAngleError::ToothCount { teeth },
            }
        );
        assert_eq!(
            super::candidates::tier_normals(teeth, 40.0, &[0.0], true).len(),
            0
        );
    }
    for teeth in [1, 1 << 24] {
        for index in [INDEX_LIMIT.next_down(), -INDEX_LIMIT.next_down()] {
            let input = tier(vec![index], MeetConstraint::MeetExisting);
            assert!(
                try_tier_instance_normals(teeth, &[input]).is_ok(),
                "{index}"
            );
        }
        for index in [INDEX_LIMIT, -INDEX_LIMIT] {
            let input = tier(vec![0.0, index], MeetConstraint::MeetExisting);
            assert_eq!(
                try_tier_instance_normals(teeth, &[valid.clone(), input]).unwrap_err(),
                SolveError::InvalidGear {
                    tier: Some(1),
                    source: GearAngleError::IndexPrecision,
                }
            );
            assert!(
                super::candidates::tier_normals(teeth, 40.0, &[0.0, index], true).is_empty(),
                "no partial normal vector"
            );
        }
    }
}

/// Normals on the analytic axes and rotations of both sides, through wraparound,
/// negative shifts, the exact gear endpoint, fractional positions next to 2^52 and the
/// index-free convention (`+Z`, not tooth 0).
#[test]
fn normals_match_analytic_axes_and_periodic_positions() {
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};
    for (angle, up) in [(40.0, 1.0), (-40.0, -1.0)] {
        let at = |phi: f64| normal_at(up, phi);
        let (x, z) = (at(0.0), at(FRAC_PI_2));
        let (neg_x, neg_z) = (at(PI), at(3.0 * FRAC_PI_2));
        assert_normals(
            4,
            angle,
            vec![
                0.0, 1.0, 2.0, 3.0, 4.0, -4.0, 8.0, 5.0, -1.0, -3.0, 0.5, -3.5,
            ],
            &[
                x,
                z,
                neg_x,
                neg_z,
                x,
                x,
                x,
                z,
                neg_z,
                z,
                at(FRAC_PI_4),
                at(FRAC_PI_4),
            ],
        );
        assert_normals(4, angle, Vec::new(), &[z]);
        let near = INDEX_LIMIT.next_down();
        assert_normals(1, angle, vec![0.0, 1.0, near, -near], &[x, x, neg_x, neg_x]);
        // 2^52 is a multiple of 2^24, so these lie half a tooth before and after a turn.
        let half_tooth = TAU * 0.5 / f64::from(1_u32 << 24);
        assert_normals(
            1 << 24,
            angle,
            vec![f64::from(1_u32 << 24), near, -near],
            &[x, at(-half_tooth), at(half_tooth)],
        );
    }
}

/// A box of half-width 1 and half-height 0.6 and the picking facet (row 3) whose third
/// picked plane is `third`.
fn picked_box(second_index: f64, third: MeetPickPlane) -> Vec<MeetTierInput> {
    let flat = |angle_deg: f64| MeetTierInput {
        angle_deg,
        indices: Vec::new(),
        constraint: MeetConstraint::ScaleReference(0.6),
        names: Vec::new(),
        pick: None,
    };
    let mut girdle = tier(
        vec![0.0, 1.0, 2.0, 3.0],
        MeetConstraint::ScaleReference(1.0),
    );
    girdle.angle_deg = 90.0;
    let mut picked = tier(vec![0.5], MeetConstraint::MeetExisting);
    picked.angle_deg = 45.0;
    picked.pick = Some(MeetPick {
        planes: [
            MeetPickPlane {
                tier: 0,
                index: 0.0,
            },
            MeetPickPlane {
                tier: 0,
                index: second_index,
            },
            third,
        ],
    });
    vec![girdle, flat(0.0), flat(-0.0), picked]
}

/// A picked position is validated only against an indexed target. An unindexed target
/// ignores it, a missing target or a valid position without a facet falls back, and an
/// unresolvable one names the picking tier. Fails when a nonexistent facet is validated as
/// indexed, or the 2^52 boundary is accepted.
#[test]
fn pick_positions_are_validated_against_indexed_targets_only() {
    use std::f64::consts::FRAC_1_SQRT_2;
    let table = |index: f64| MeetPickPlane { tier: 1, index };
    let corner = 0.6_f64.mul_add(FRAC_1_SQRT_2, 1.0);
    let unpicked = 0.6_f64.mul_add(-FRAC_1_SQRT_2, 1.0);

    for index in [1e300, f64::NAN, f64::INFINITY] {
        let tiers = picked_box(1.0, table(index));
        assert!(try_tier_instance_normals(4, &tiers).is_ok(), "{index}");
        let solved = solve_meet_points(4, &tiers);
        assert!((solved[3].mast - corner).abs() <= 1e-12, "{index}");
        assert!(solved[3].detail.starts_with("picked corner"));
    }
    let absent = |index: f64| MeetPickPlane { tier: 9, index };
    for tiers in [
        picked_box(1.0, absent(1e300)),
        picked_box(1.0, absent(f64::NAN)),
        picked_box(INDEX_LIMIT.next_down(), table(0.0)),
    ] {
        let solved = solve_meet_points(4, &tiers);
        assert!((solved[3].mast - unpicked).abs() <= 1e-12);
        assert!(solved[3].detail.contains("a picked facet does not exist"));
    }
    for (index, source) in [
        (1e300, GearAngleError::IndexPrecision),
        (INDEX_LIMIT, GearAngleError::IndexPrecision),
        (-INDEX_LIMIT, GearAngleError::IndexPrecision),
        (f64::NAN, GearAngleError::NonFiniteIndex),
    ] {
        let tiers = picked_box(index, table(0.0));
        let expected = SolveError::InvalidGear {
            tier: Some(3),
            source,
        };
        assert_eq!(try_tier_instance_normals(4, &tiers).unwrap_err(), expected);
        assert_eq!(
            solve_meet_points_with(4, &tiers, &SolveControl::default()).unwrap_err(),
            expected
        );
        let refused = solve_meet_points(4, &tiers);
        assert_eq!(refused[3].strategy, SolveStrategy::Failed);
        assert!(refused[3].detail.contains(&expected.to_string()));
    }
}

#[test]
fn invalid_gears_and_picked_indices_refuse_without_building_partial_contexts() {
    let mut tiers = vec![
        tier(vec![0.0, 16.0], MeetConstraint::ScaleReference(1.0)),
        tier(vec![4.0], MeetConstraint::MeetExisting),
    ];
    tiers[1].pick = Some(MeetPick {
        planes: [
            MeetPickPlane {
                tier: 0,
                index: 16.0,
            },
            MeetPickPlane {
                tier: 0,
                index: 0.0,
            },
            MeetPickPlane {
                tier: 0,
                index: 16.0,
            },
        ],
    });
    let target = ExternalProportions::default();
    let control = SolveControl::default();

    let check = |teeth, tiers: &[MeetTierInput], expected| {
        assert_eq!(
            solve_meet_points_with(teeth, tiers, &control).unwrap_err(),
            expected
        );
        assert_eq!(
            solve_meet_points_verified_with(teeth, tiers, &target, &[], &control).unwrap_err(),
            expected
        );
        let plain = solve_meet_points(teeth, tiers);
        let (verified, report) = solve_meet_points_verified(teeth, tiers, &target, &[]);
        for refused in [plain, verified] {
            assert_eq!(refused.len(), 2);
            assert_eq!(refused[0].mast, 1.0);
            assert_eq!(refused[1].strategy, SolveStrategy::Failed);
            assert!(refused[1].detail.contains(&expected.to_string()));
        }
        assert!(!report.accepted);
        assert_eq!(report.pipeline_runs, 0);
    };
    check(
        0,
        &tiers,
        SolveError::InvalidGear {
            tier: None,
            source: GearAngleError::ToothCount { teeth: 0 },
        },
    );
    let mut bad_tier = tiers.clone();
    bad_tier[0].indices[1] = -1e300;
    check(
        96,
        &bad_tier,
        SolveError::InvalidGear {
            tier: Some(0),
            source: GearAngleError::IndexPrecision,
        },
    );
    tiers[1].pick.as_mut().expect("a picked facet").planes[0].index = 1e300;
    check(
        96,
        &tiers,
        SolveError::InvalidGear {
            tier: Some(1),
            source: GearAngleError::IndexPrecision,
        },
    );
}
