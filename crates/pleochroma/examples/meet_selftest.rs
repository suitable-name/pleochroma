//! Runner that replays `meet_solver` unit-test scenarios as PASS/FAIL checks, without the test
//! harness.
//!
//! Run: `cargo run --profile probe -p pleochroma --example meet_selftest`

use pleochroma::geometry::meet_solver::{
    MeetConstraint, MeetTierInput, SolveControl, SolveStrategy, SolvedTier,
    meet_tier_inputs_from_asc, solve_meet_points, solve_meet_points_with_facts,
};
use pleochroma_formats::asc::AscSchedule;
use pleochroma_vault::test_designs::{self, TestDesign};

fn check(name: &str, ok: bool, detail: &str) -> bool {
    println!(
        "{}: {name}{}",
        if ok { "PASS" } else { "FAIL" },
        if ok {
            String::new()
        } else {
            format!(" -- {detail}")
        }
    );
    ok
}

/// 1. Rank-1 vertex level against a capped box.
fn check_rank1_level() -> bool {
    let tiers = vec![
        MeetTierInput {
            angle_deg: 90.0,
            indices: vec![0.0, 1.0, 2.0, 3.0],
            constraint: MeetConstraint::ScaleReference(1.0),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 0.0,
            indices: vec![],
            constraint: MeetConstraint::ScaleReference(0.6),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: -0.0,
            indices: vec![],
            constraint: MeetConstraint::ScaleReference(0.6),
            names: vec![],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 45.0,
            indices: vec![0.5],
            constraint: MeetConstraint::MeetExisting,
            names: vec![],
            pick: None,
        },
    ];
    let solved = solve_meet_points(4, &tiers);
    let expected = std::f64::consts::FRAC_1_SQRT_2.mul_add(-0.6, 1.0);
    check(
        "rank-1 level against capped box",
        solved[3].strategy == SolveStrategy::DependencyOrder
            && (solved[3].mast - expected).abs() < 1e-6,
        &format!(
            "expected {expected}, got {} ({:?}: {})",
            solved[3].mast, solved[3].strategy, solved[3].detail
        ),
    )
}

/// 2. Stated named meet overrides the rank-1 prior.
fn check_named_meet() -> bool {
    use glam::{DMat3, DVec3};
    let tiers = vec![
        MeetTierInput {
            angle_deg: 90.0,
            indices: vec![0.0, 1.0, 2.0, 3.0],
            constraint: MeetConstraint::ScaleReference(1.0),
            names: vec!["girdle".to_string()],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 0.0,
            indices: vec![],
            constraint: MeetConstraint::ScaleReference(0.6),
            names: vec!["table".to_string()],
            pick: None,
        },
        MeetTierInput {
            angle_deg: -0.0,
            indices: vec![],
            constraint: MeetConstraint::ScaleReference(0.6),
            names: vec!["culet".to_string()],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 45.0,
            indices: vec![0.5],
            constraint: MeetConstraint::MeetNamed(vec![
                "Y".to_string(),
                "girdle".to_string(),
                "table".to_string(),
            ]),
            names: vec!["X".to_string()],
            pick: None,
        },
        MeetTierInput {
            angle_deg: 60.0,
            indices: vec![0.5],
            constraint: MeetConstraint::MeetExisting,
            names: vec!["Y".to_string()],
            pick: None,
        },
    ];
    let (solved, facts) = solve_meet_points_with_facts(4, &tiers, &SolveControl::default())
        .expect("five tiers are under the plane limit");
    let x = &solved[3];
    let y = &solved[4];
    // Vertex of {Y, girdle at azimuth 0, table}:
    let phi = std::f64::consts::FRAC_PI_4;
    let (tx, ty) = (45.0_f64.to_radians(), 60.0_f64.to_radians());
    let n_x = DVec3::new(tx.sin() * phi.cos(), tx.cos(), tx.sin() * phi.sin());
    let n_y = DVec3::new(ty.sin() * phi.cos(), ty.cos(), ty.sin() * phi.sin());
    let m = DMat3::from_cols(n_y, DVec3::X, DVec3::Y).transpose();
    let v = m.inverse() * DVec3::new(y.mast, 1.0, 0.6);
    check(
        "named meet overrides rank-1 prior",
        x.strategy == SolveStrategy::DependencyOrder
            && facts[3].used_named
            && (n_x.dot(v) - x.mast).abs() < 1e-6,
        &format!(
            "X mast {} vs n_x.v {} ({:?}: {})",
            x.mast,
            n_x.dot(v),
            x.strategy,
            x.detail
        ),
    )
}

/// The error of each solved mast of `tiers` relative to the size of the recorded one, whose
/// sign says on which side the tier is, not how deep it cuts. Tiers without a measurement or
/// with a zero recorded mast have no error.
fn relative_mast_errors(
    solved: &[SolvedTier],
    schedule: &AscSchedule,
    tiers: std::ops::Range<usize>,
) -> Vec<f64> {
    tiers
        .filter_map(|i| {
            let measured = solved.get(i)?.mast_observation().measured_value()?;
            let reference = schedule.tiers.get(i)?.mast.abs();
            (reference.is_finite() && reference > 0.0)
                .then(|| (measured - reference).abs() / reference)
        })
        .collect()
}

/// Check 3: the Round Trichecker-12 fixture from the design library is required.
fn check_trichecker_determinism(text: Option<&str>) -> bool {
    let Some(text) = text else {
        return check(
            "Round Trichecker-12 fixture",
            false,
            "required design missing from the library",
        );
    };
    let Ok(schedule) = pleochroma_formats::asc::parse_asc(text) else {
        return check("Round Trichecker-12 fixture", false, "invalid schedule");
    };
    if schedule.tiers.len() < 5 {
        return check(
            "Round Trichecker-12 fixture",
            false,
            "requires at least five tiers",
        );
    }
    let mut tiers = meet_tier_inputs_from_asc(&schedule);
    tiers[0].constraint = MeetConstraint::ScaleReference(schedule.tiers[0].mast);
    tiers[1].constraint = MeetConstraint::ScaleReference(schedule.tiers[1].mast);
    tiers[2].constraint = MeetConstraint::ScaleReference(schedule.tiers[2].mast);

    let a = solve_meet_points(schedule.gear_teeth_abs(), &tiers);
    let b = solve_meet_points(schedule.gear_teeth_abs(), &tiers);
    let identical = a.len() == schedule.tiers.len()
        && b.len() == a.len()
        && a.iter().zip(&b).all(|(x, y)| {
            x.mast.to_bits() == y.mast.to_bits() && x.strategy == y.strategy && x.detail == y.detail
        });
    let mut all_ok = check(
        "bitwise-identical repeat solve",
        identical,
        "results differ",
    );

    // Solved tiers B and C land near the design's true masts. The 20 % bound is a
    // smoke check, not a corpus gate.
    let errs = relative_mast_errors(&a, &schedule, 3..5);
    all_ok &= check(
        "Trichecker meet-derived tiers plausible (<20%)",
        errs.len() == 2 && errs.iter().all(|e| *e < 0.20),
        &format!("errors {errs:?}"),
    );
    all_ok
}

fn run(trichecker: Option<&str>) -> bool {
    let mut all_ok = check_rank1_level();
    all_ok &= check_named_meet();
    all_ok &= check_trichecker_determinism(trichecker);
    all_ok
}

fn main() {
    let trichecker = test_designs::asc(TestDesign::RoundTrichecker12);
    if run(trichecker.as_deref()) {
        println!("\nALL CHECKS PASSED");
    } else {
        println!("\nSOME CHECKS FAILED");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_required_design_cannot_make_the_selftest_pass() {
        assert!(check_rank1_level());
        assert!(check_named_meet());
        assert!(!run(None));
        assert!(!check_trichecker_determinism(Some("invalid fixture")));
    }

    /// Recorded masts of +2 and -2 give the same error against a solved 2.5,
    /// a quarter, and a zero mast gives none. Fails when the signed mast is the denominator: the
    /// negative one then yields no error or a negative one.
    #[test]
    fn opposite_recorded_masts_give_the_same_error_magnitude() {
        let mut schedule = pleochroma_formats::asc::parse_asc(
            "g 96 0.0\ny 8 y\nI 1.54\na 40.0 2.0 0\na 40.0 2.0 12\na 40.0 1.0 24\n",
        )
        .expect("the fixture parses");
        schedule.tiers[0].mast = 2.0;
        schedule.tiers[1].mast = -2.0;
        schedule.tiers[2].mast = 0.0;
        let solved = [2.5, 2.5, 2.5].map(|mast| SolvedTier {
            mast,
            strategy: SolveStrategy::DependencyOrder,
            detail: String::new(),
        });
        assert_eq!(relative_mast_errors(&solved, &schedule, 0..3), [0.25, 0.25]);
    }
}
