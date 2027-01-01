//! A design outside the round brilliant family is judged by the generic lapidary window: the
//! verdict's proportion reasons and the Preform tab's chips judge the same five figures by the
//! same windows.

use super::{design_with, tier};
use crate::{
    verdict::{SolveFacts, gather},
    view_model::{
        girdle_reading::GirdleReading, row_format::representative_crown_and_pavilion_angles_deg,
    },
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    Design, Verdict,
    proportions_windows::{Metric, ShapeClass, verdict_for_index},
};

/// A four-fold design that closes: a vertical girdle ring, four crown facets, a table and four
/// pavilion facets that meet in a point. The schedule's symmetry order is 4, so the design is
/// not of the round brilliant family (`ShapeClass::Other`).
fn four_fold_stone() -> Design {
    design_with(vec![
        tier(
            "Girdle",
            90.0,
            MeetConstraint::ScaleReference(0.95),
            &[0.0, 24.0, 48.0, 72.0],
        ),
        tier(
            "Crown",
            34.0,
            MeetConstraint::ScaleReference(0.5),
            &[0.0, 24.0, 48.0, 72.0],
        ),
        tier("Table", 0.0, MeetConstraint::ScaleReference(0.25), &[]),
        tier(
            "Pavilion",
            -40.0,
            MeetConstraint::ScaleReference(0.7),
            &[0.0, 24.0, 48.0, 72.0],
        ),
    ])
}

#[test]
fn a_design_that_is_not_round_has_its_proportions_judged_by_the_generic_window() {
    let design = four_fold_stone();
    assert_eq!(
        design.meta.symmetry_order, 4,
        "not the round brilliant family"
    );
    let solved = design.solve().expect("every tier is pinned");
    // A diamond's refractive index: a round design would be judged by the ideal-cut diamond
    // windows there, so the generic window shows.
    let n_d = 2.417;
    let inputs = gather(&design, Some(&solved), n_d, None);
    assert_eq!(inputs.solve, SolveFacts::Closed);
    assert_eq!(inputs.proportions.len(), 5);

    let proportions = design
        .stone_proportions(&solved)
        .expect("the stone measures");
    let (crown, pavilion) = representative_crown_and_pavilion_angles_deg(&design);
    let total_depth = proportions.crown_to_width_percent.expect("a crown")
        + proportions.pavilion_to_width_percent.expect("a pavilion")
        + proportions.girdle_to_width_percent.expect("a girdle");
    let girdle = GirdleReading::from_level(design.girdle_level(&solved).as_ref(), &proportions)
        .expect("a girdle")
        .judged_percent();
    let expected = [
        (Metric::TablePercent, proportions.table_percent),
        (Metric::CrownAngle, crown),
        (Metric::PavilionAngle, pavilion),
        (Metric::TotalDepthPercent, Some(total_depth)),
        (Metric::GirdleThicknessPercent, Some(girdle)),
    ];
    for (fact, (metric, value)) in inputs.proportions.iter().zip(expected) {
        let (verdict, window) =
            verdict_for_index(ShapeClass::Other, n_d, metric, value.expect("measured"))
                .expect("the generic window exists");
        let level = match verdict {
            Verdict::Within => 0,
            Verdict::Near => 1,
            Verdict::Outside => 2,
        };
        assert_eq!(fact.level, level, "{metric:?}");
        assert_eq!(fact.reason, window.reason, "{metric:?}");
    }
}
