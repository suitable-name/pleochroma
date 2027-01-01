//! `project_preserved_design_report` shares the projection of the plain entry points.
use super::{
    fixtures::{imported_rbc, rbc_445},
    stand_ins::{imported, meet_derived, on_each},
};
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

/// The lower girdle of the brilliant. Turned at its stored depth it lifts the girdle corners
/// it cuts, which the girdle gauge refuses. (A turn of the pavilion mains is no such case:
/// all eight turn alike, so every meet of the brilliant, each on a mirror plane, stays.)
const LOWER_GIRDLE: usize = 6;

/// The sloped tiers of the brilliant: pavilion main, crown main, the girdle breaks, the star.
const SLOPED_TIERS: [usize; 5] = [5, 2, LOWER_GIRDLE, 3, 1];

/// A design as imported and as meet-derived, and on the stand-ins the tier of the imported one
/// whose turn without its pin moves the girdle, so that the projection has to correct.
struct Pair {
    imported: Design,
    derived: Design,
    turned: Option<usize>,
}

fn stand_in_pair() -> Pair {
    Pair {
        imported: imported(),
        derived: meet_derived(),
        turned: Some(LOWER_GIRDLE),
    }
}

fn library_pair() -> Option<Pair> {
    Some(Pair {
        imported: imported_rbc()?,
        derived: rbc_445()?,
        turned: None,
    })
}

/// The proposals a pair is projected with: a name, the design, the proposal and whether the
/// projection must correct it.
fn proposals(pair: &Pair) -> Vec<(&'static str, &Design, Design, bool)> {
    let mut cases: Vec<_> = [
        ("imported", &pair.imported, 1.015),
        ("meet-derived", &pair.derived, 1.015),
        ("imported, large stretch", &pair.imported, 1.5),
    ]
    .into_iter()
    .map(|(name, original, factor)| {
        let proposed = axial_preference(original, factor).expect("a preference");
        assert_ne!(
            &proposed, original,
            "{name}: the preference moves the design"
        );
        (name, original, proposed, false)
    })
    .collect();
    if let Some(tier) = pair.turned {
        let proposed = turned(&pair.imported, tier, -0.2);
        cases.push(("imported, turned", &pair.imported, proposed, true));
        let proposed = correcting_turn(&pair.derived);
        cases.push(("meet-derived, turned", &pair.derived, proposed, true));
    }
    cases
}

/// `original` with tier `tier` turned by `by` degrees at its stored depth.
fn turned(original: &Design, tier: usize, by: f64) -> Design {
    let mut proposed = original.clone();
    proposed.tiers[tier].angle_deg += by;
    proposed
}

/// The first turn of a sloped tier of `design` whose projection has to correct. A tier the
/// meet solver places follows its meet through its own turn and so may need none; which
/// turn moves a gauge depends on the meets the solver chose, so it is found here.
fn correcting_turn(design: &Design) -> Design {
    let options = options(design);
    let control = SolveControl::default();
    SLOPED_TIERS
        .into_iter()
        .flat_map(|tier| [-0.2, 0.2, -1.0, 1.0].map(|by| turned(design, tier, by)))
        .find(|proposed| {
            project_preserved_design_report(design, proposed, &options, &control).iterations > 0
        })
        .expect("premise: some turn of the meet-derived brilliant needs a correction")
}

/// The plain projection and the report of the same inputs agree bit for bit.
fn assert_same(name: &str, original: &Design, proposed: &Design, must_correct: bool) {
    let options = options(original);
    let control = SolveControl::default();
    let plain = project_preserved_design_controlled(original, proposed, &options, &control);
    let report = project_preserved_design_report(original, proposed, &options, &control);
    if must_correct {
        assert!(report.iterations > 0, "{name}: premise, a correction runs");
    }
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
    on_each(stand_in_pair(), library_pair(), |pair| {
        for (name, original, proposed, must_correct) in proposals(pair) {
            assert_same(name, original, &proposed, must_correct);
        }
    });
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
    on_each(stand_in_pair(), library_pair(), check_helpers);
}

fn check_helpers(pair: &Pair) {
    for (name, original, proposed, must_correct) in proposals(pair) {
        let options = options(original);
        let control = SolveControl::default();
        let project = || project_preserved_design_report(original, &proposed, &options, &control);
        let alone = with_helpers(0, project);
        let before = seam::shared_runs();
        let shared = with_helpers(3, project);
        if must_correct {
            assert!(
                seam::shared_runs() > before,
                "{name}: premise, helpers shared a Jacobian"
            );
        }
        assert_eq!(shared.iterations, alone.iterations, "{name}");
        assert_eq!(shared.last_probe, alone.last_probe, "{name}");
        assert_eq!(shared.closest_probe, alone.closest_probe, "{name}");
        assert_eq!(shared.result, alone.result, "{name}");
    }
}

#[test]
fn a_refused_projection_reports_its_last_probe() {
    on_each(imported(), imported_rbc(), check_refused);
}

fn check_refused(original: &Design) {
    let proposed = axial_preference(original, 3.0).expect("a preference");
    let options = options(original);
    let report =
        project_preserved_design_report(original, &proposed, &options, &SolveControl::default());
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
    let baseline = MeetPreservationBaseline::capture(original).expect("the original captures");
    let control = SolveControl::default();
    let squared = |design: &Design| {
        baseline
            .residuals(design, &control)
            .map(|rows| rows.iter().map(|row| row * row).sum::<f64>())
            .filter(|sum| sum.is_finite())
    };
    let at_reached = squared(&reached).expect("the reached state has residuals");
    let at_last = squared(&probe).expect("the last probe has residuals");
    assert!(
        at_reached <= at_last,
        "the reached state has the larger residual: {at_reached} against {at_last}"
    );
}

#[test]
fn an_accepted_projection_reports_no_refused_probe() {
    on_each(imported(), imported_rbc(), check_accepted);
}

fn check_accepted(original: &Design) {
    let proposed = original.clone();
    let report = project_preserved_design_report(
        original,
        &proposed,
        &options(original),
        &SolveControl::default(),
    );
    assert!(report.result.is_ok());
    assert!(report.last_probe.is_none());
    assert!(report.closest_probe.is_none());
    assert_eq!(report.iterations, 0);
}
