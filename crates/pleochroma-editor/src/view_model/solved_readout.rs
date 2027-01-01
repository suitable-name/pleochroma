//! Every figure of the Preform tab that one solve decides, read off one measured stone.
//!
//! A worker builds this once, so the window only assigns it. The single readouts of
//! [`super::yield_report`] give the same texts.

use super::{
    girdle_reading::GirdleReading,
    yield_report::{
        ProportionVerdicts, girdle_and_ratio_texts_of, measured_stone, preform_mm_texts_of,
        proportion_texts_of, proportion_verdicts_with_girdle,
    },
};
use crate::solve_policy::usable_geometry;
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;

/// Every figure of the Preform tab that one solve decides, read off one measured stone.
#[derive(Debug, Clone)]
pub struct SolvedReadout {
    /// Table percent, crown height, pavilion depth, total depth and length to width.
    pub proportions: (String, String, String, String, String),
    /// Girdle thickness and the crown, pavilion and girdle ratios.
    pub girdle_and_ratios: (String, String, String, String),
    /// The preform's half-width and depth in millimetres, empty without a scale.
    pub preform_mm: (String, String),
    /// Millimetres per model unit, `None` without a girdle width or a usable list.
    pub mm_per_unit: Option<f64>,
    /// The proportion verdicts; `None` without tiers or for a stone that does not close.
    pub verdicts: Option<ProportionVerdicts>,
}

/// The five texts of a stone that has none.
fn no_proportions() -> (String, String, String, String, String) {
    let dash = || "-".to_string();
    (dash(), dash(), dash(), dash(), dash())
}

/// The four texts of a stone that has none.
fn no_ratios() -> (String, String, String, String) {
    let dash = || "-".to_string();
    (dash(), dash(), dash(), dash())
}

impl SolvedReadout {
    /// The readout of `design` from its masts, at the refractive index `n_d`. The stone is
    /// measured once, and not at all for a list that is not usable or a design without tiers.
    #[must_use]
    pub fn of(design: &Design, solved: &[SolvedTier], n_d: f64) -> Self {
        let nothing = Self {
            proportions: no_proportions(),
            girdle_and_ratios: no_ratios(),
            preform_mm: (String::new(), String::new()),
            mm_per_unit: None,
            verdicts: None,
        };
        if !usable_geometry(design, solved) {
            return nothing;
        }
        let mm_per_unit = design.mm_per_unit_from_solved(solved);
        let scaled = Self {
            preform_mm: preform_mm_texts_of(design, mm_per_unit),
            mm_per_unit,
            ..nothing
        };
        if design.tiers.is_empty() {
            return scaled;
        }
        let Some(stone) = measured_stone(design, solved) else {
            return scaled;
        };
        let girdle = GirdleReading::of(design, solved, &stone);
        Self {
            proportions: proportion_texts_of(&stone, mm_per_unit),
            girdle_and_ratios: girdle_and_ratio_texts_of(&stone, girdle, mm_per_unit),
            verdicts: Some(proportion_verdicts_with_girdle(design, &stone, girdle, n_d)),
            ..scaled
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view_model::yield_report::{
        STONE_MEASURES, girdle_and_ratio_texts_from_solved, preform_mm_texts_from_solved,
        proportion_verdicts, proportions_texts_from_solved,
    };
    use pleochroma::geometry::meet_solver::SolveStrategy;
    use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};

    fn brilliant() -> Design {
        Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        )
    }

    fn solve(design: &Design) -> Vec<SolvedTier> {
        design.solve().expect("the design solves")
    }

    fn levels(verdicts: &ProportionVerdicts) -> [(i32, String); 5] {
        [
            &verdicts.table_pct,
            &verdicts.crown_angle,
            &verdicts.pavilion_angle,
            &verdicts.total_depth_pct,
            &verdicts.girdle_pct,
        ]
        .map(|verdict| (verdict.level, verdict.reason.clone()))
    }

    fn assert_matches(design: &Design, solved: &[SolvedTier], what: &str) {
        let readout = SolvedReadout::of(design, solved, 1.54);
        assert_eq!(
            readout.proportions,
            proportions_texts_from_solved(design, solved),
            "{what}"
        );
        assert_eq!(
            readout.girdle_and_ratios,
            girdle_and_ratio_texts_from_solved(design, solved),
            "{what}"
        );
        assert_eq!(
            readout.preform_mm,
            preform_mm_texts_from_solved(design, solved),
            "{what}"
        );
        let usable = usable_geometry(design, solved);
        let scale = usable
            .then(|| design.mm_per_unit_from_solved(solved))
            .flatten();
        assert_eq!(
            readout.mm_per_unit.map(f64::to_bits),
            scale.map(f64::to_bits),
            "{what}"
        );
        let expected = (usable && !design.tiers.is_empty())
            .then(|| design.stone_proportions(solved))
            .flatten()
            .map(|stone| levels(&proportion_verdicts(design, solved, &stone, 1.54)));
        assert_eq!(readout.verdicts.as_ref().map(levels), expected, "{what}");
    }

    /// Every figure of the readout is the one the single functions give, and a design that
    /// has no stone gives no verdict.
    #[test]
    fn one_readout_says_what_the_single_functions_say() {
        let plain = brilliant();
        let solved = solve(&plain);
        assert_matches(&plain, &solved, "brilliant");

        let mut wide = brilliant();
        wide.girdle_diameter_mm = Some(6.5);
        assert_matches(&wide, &solved, "brilliant with a width");
        let without = SolvedReadout::of(&plain, &solved, 1.54);
        assert_eq!(without.preform_mm, (String::new(), String::new()));
        assert!(!without.proportions.1.ends_with(" mm"));
        let with = SolvedReadout::of(&wide, &solved, 1.54);
        assert!(!with.preform_mm.0.is_empty() && !with.preform_mm.1.is_empty());
        assert!(with.proportions.1.ends_with(" mm"), "{}", with.proportions.1);

        let concave = Design::concave_fixture();
        assert_matches(&concave, &solve(&concave), "concave");

        let fresh = Design::fresh(PreformSpec::cylinder(96, 1.5, 1.0, 1.5), 96, 8, 1.54);
        assert_matches(&fresh, &solve(&fresh), "no tiers");
        assert!(SolvedReadout::of(&fresh, &[], 1.54).verdicts.is_none());

        let short = &solved[..solved.len() - 1];
        assert_matches(&plain, short, "a list one short");
        assert!(SolvedReadout::of(&plain, short, 1.54).verdicts.is_none());

        let mut failed = solved.clone();
        failed[5].strategy = SolveStrategy::Failed;
        assert_matches(&plain, &failed, "a failed tier");
        assert!(SolvedReadout::of(&plain, &failed, 1.54).verdicts.is_none());

        let mut no_girdle = brilliant();
        no_girdle.tiers.remove(4);
        assert_matches(&no_girdle, &solve(&no_girdle), "no girdle tier");
    }

    /// The stone is measured once for the whole readout; the single functions measure it once
    /// each, and the millimetre texts need no proportions.
    #[test]
    fn one_readout_measures_the_stone_once() {
        let design = brilliant();
        let solved = solve(&design);

        let start = STONE_MEASURES.get();
        let _ = SolvedReadout::of(&design, &solved, 1.54);
        assert_eq!(STONE_MEASURES.get() - start, 1);

        let start = STONE_MEASURES.get();
        let _ = proportions_texts_from_solved(&design, &solved);
        let _ = girdle_and_ratio_texts_from_solved(&design, &solved);
        let _ = preform_mm_texts_from_solved(&design, &solved);
        assert_eq!(STONE_MEASURES.get() - start, 2);
    }
}
