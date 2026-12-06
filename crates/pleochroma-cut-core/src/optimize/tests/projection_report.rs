//! `project_preserved_design_report` shares the projection of the plain entry points.
use super::fixtures::{imported_rbc, rbc_445};
use crate::{
    Design, OptimizeOptions,
    design::tier_hinge_points,
    meet_preservation::MeetPreservationBaseline,
    optimize::{
        constrained::projection_probes::seam, families::axial_preference,
        project_preserved_design_controlled, project_preserved_design_report,
    },
};
use pleochroma::geometry::meet_solver::SolveControl;

fn options(original: &Design) -> OptimizeOptions {
    let solved = original.solve().expect("ordinary authoring solve");
    OptimizeOptions {
        vary_anchored: true,
        anchor_hinges: tier_hinge_points(original, &solved),
        ..Default::default()
    }
}

/// The plain projection and the report of the same inputs agree bit for bit.
fn assert_same(name: &str, original: &Design, factor: f64) {
    let proposed = axial_preference(original, factor).expect("a preference");
    let options = options(original);
    let control = SolveControl::default();
    let plain = project_preserved_design_controlled(original, &proposed, &options, &control);
    let report = project_preserved_design_report(original, &proposed, &options, &control);
    match (&plain, &report.result) {
        (Ok(a), Ok(b)) => {
            for (x, y) in a.tiers.iter().zip(&b.tiers) {
                assert_eq!(x.angle_deg.to_bits(), y.angle_deg.to_bits(), "{name}");
                assert_eq!(x.constraint, y.constraint, "{name}");
            }
            assert_eq!(a, b, "{name}");
        }
        (Err(a), Err(b)) => assert_eq!(a, b, "{name}"),
        _ => panic!("{name}: the report disagrees with the plain projection"),
    }
}

#[test]
fn the_report_and_the_plain_projection_return_the_same_design_bit_for_bit() {
    let Some(imported) = imported_rbc() else {
        return;
    };
    let Some(derived) = rbc_445() else {
        return;
    };
    assert_same("imported RBC-445", &imported, 1.015);
    assert_same("meet-derived RBC-445", &derived, 1.015);
    assert_same("imported RBC-445, large stretch", &imported, 1.5);
}

/// Runs `run` with every Jacobian of this thread taking `helpers` helper threads.
fn with_helpers<T>(helpers: usize, run: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            seam::force(None);
        }
    }
    seam::force(Some(helpers));
    let _reset = Reset;
    run()
}

#[test]
fn helper_threads_do_not_change_a_projection() {
    let Some(imported) = imported_rbc() else {
        return;
    };
    let Some(derived) = rbc_445() else {
        return;
    };
    for (name, original, factor) in [
        ("imported RBC-445", &imported, 1.015),
        ("meet-derived RBC-445", &derived, 1.015),
        ("imported RBC-445, large stretch", &imported, 1.5),
    ] {
        let proposed = axial_preference(original, factor).expect("a preference");
        let options = options(original);
        let control = SolveControl::default();
        let project = || project_preserved_design_report(original, &proposed, &options, &control);
        let alone = with_helpers(0, project);
        let shared = with_helpers(3, project);
        assert_eq!(shared.iterations, alone.iterations, "{name}");
        assert_eq!(shared.last_probe, alone.last_probe, "{name}");
        assert_eq!(shared.closest_probe, alone.closest_probe, "{name}");
        assert_eq!(shared.result, alone.result, "{name}");
    }
}

#[test]
fn a_refused_projection_reports_its_last_probe() {
    let Some(original) = imported_rbc() else {
        return;
    };
    let proposed = axial_preference(&original, 3.0).expect("a preference");
    let options = options(&original);
    let report =
        project_preserved_design_report(&original, &proposed, &options, &SolveControl::default());
    assert!(
        report.result.is_err(),
        "premise: a threefold axial stretch cannot keep every meet"
    );
    let probe = report.last_probe.expect("the refused probe is reported");
    assert_eq!(probe.tiers.len(), original.tiers.len());
    assert!(report.iterations <= 12);

    // The state the projection had reached is reported too, and it is no further from the
    // meets than the last step it tried from there: that step was refused for not improving.
    let reached = report.closest_probe.expect("the reached state is reported");
    assert_eq!(reached.tiers.len(), original.tiers.len());
    let baseline = MeetPreservationBaseline::capture(&original).expect("the original captures");
    let control = SolveControl::default();
    let squared = |design: &Design| {
        baseline
            .residuals(design, &control)
            .map(|rows| rows.iter().map(|row| row * row).sum::<f64>())
            .filter(|sum| sum.is_finite())
    };
    if let (Some(at_reached), Some(at_last)) = (squared(&reached), squared(&probe)) {
        assert!(
            at_reached <= at_last,
            "the reached state has the larger residual: {at_reached} against {at_last}"
        );
    }
}

#[test]
fn an_accepted_projection_reports_no_refused_probe() {
    let Some(original) = imported_rbc() else {
        return;
    };
    let proposed = original.clone();
    let report = project_preserved_design_report(
        &original,
        &proposed,
        &options(&original),
        &SolveControl::default(),
    );
    assert!(report.result.is_ok());
    assert!(report.last_probe.is_none());
    assert!(report.closest_probe.is_none());
    assert_eq!(report.iterations, 0);
}
