//! The path utility: what a path gains on the weakness it addresses, minus what it
//! costs on the figures it is guarded by.
//!
//! ```text
//! utility = gain(target weakness) - sum of cost_i
//! gain    = (excess_base - excess_candidate) / max(1, excess_base)    // the detector's own measure
//! cost_i  = max(0, worsening of guarded figure i - free band_i) / scale_i
//! ```
//!
//! Everything here is a pure function of figures: the screening and the final scoring both build a
//! [`SenseInputs`] for the base and for the candidate and hand them in, so the detectors, the
//! guards and the costs are the same code at both fidelities.
//!
//! # Guards in this file
//!
//! - Guard 2 (guarded figures): [`guarded_worsenings`] and [`cost_of`], with the free bands and
//!   scales below.
//! - Guard 3 (second grid): [`target_gain`] and [`other_worsening`] read both grids; a gain counts
//!   only where it is on both, a loss where it is on either.
//! - Guard 6 (the viewer's reflection may not be moved): detector S1 reads the center and the face
//!   share together, and [`target_gain`] cuts a gain on S1 by the reflection that rose elsewhere.
//! - Guard 8 (facet inflation): the facet count is a guarded figure, and [`new_facets_too_small`]
//!   is the hard rule for new tiers.
//!
//! # Start values
//!
//! Every band and scale below is a start value until the owner's calibration sessions. The two tilt
//! rows are for the rated tilt, over 30 degrees by default; a run over 90 degrees uses the same
//! constants (that mean moves less, so the guard is a little looser there), and the calibration says
//! whether it needs its own pair.

use super::{
    sense::{
        S1_SEVERITY_SCALE_PCT, reflection_fills_center, weakness_excess,
        weakness_excess_second_grid, weakness_severity, weakness_severity_second_grid,
    },
    types::{Cost, GuardedFigure, PathFigures, SenseInputs, ShapeFigures, WeaknessKind},
};
use crate::manufacturability::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2;
use pleochroma::color::metrics::PatternFigures;

/// Table-up brilliance may fall this many points before it costs anything.
///
/// Start value until the calibration.
pub const TABLE_UP_BRILLIANCE_FREE_BAND: f32 = 1.0;
/// One unit of cost on table-up brilliance, in points.
///
/// Start value until the calibration.
pub const TABLE_UP_BRILLIANCE_SCALE: f32 = 5.0;
/// Table-up windowing may rise this many points before it costs anything.
///
/// Start value until the calibration.
pub const TABLE_UP_WINDOWING_FREE_BAND: f32 = 1.0;
/// One unit of cost on table-up windowing, in points.
///
/// Start value until the calibration.
pub const TABLE_UP_WINDOWING_SCALE: f32 = 4.0;
/// The rated tilt brilliance may fall this many points before it costs anything.
///
/// Start value until the calibration.
pub const RATED_TILT_BRILLIANCE_FREE_BAND: f32 = 1.0;
/// One unit of cost on the rated tilt brilliance, in points.
///
/// Start value until the calibration.
pub const RATED_TILT_BRILLIANCE_SCALE: f32 = 5.0;
/// The rated tilt windowing may rise this many points before it costs anything.
///
/// Start value until the calibration.
pub const RATED_TILT_WINDOWING_FREE_BAND: f32 = 1.5;
/// One unit of cost on the rated tilt windowing, in points.
///
/// Start value until the calibration.
pub const RATED_TILT_WINDOWING_SCALE: f32 = 5.0;
/// The severity of another fired weakness may rise this much before it costs anything.
///
/// Start value until the calibration.
pub const OTHER_WEAKNESS_FREE_BAND: f32 = 0.05;
/// One unit of cost on the severity of another fired weakness.
///
/// Start value until the calibration.
pub const OTHER_WEAKNESS_SCALE: f32 = 0.3;
/// The yield may fall this many percent, relative to the base's, before it costs anything.
///
/// Start value until the calibration.
pub const YIELD_FREE_BAND_PCT: f32 = 2.0;
/// One unit of cost on the yield, in relative percent.
///
/// Start value until the calibration.
pub const YIELD_SCALE_PCT: f32 = 10.0;
/// The facet count may rise this many facets before it costs anything.
///
/// Start value until the calibration.
pub const FACET_COUNT_FREE_BAND: f32 = 0.0;
/// One unit of cost on the facet count, in facets.
///
/// Start value until the calibration.
pub const FACET_COUNT_SCALE: f32 = 40.0;
/// The viewer's reflection may rise this many percentage points in the mid region, the rim or the
/// face before it counts against a gain on the center (guard 6).
///
/// Start value until the calibration.
pub const OBSERVER_ELSEWHERE_FREE_BAND_PCT: f32 = 2.0;
/// A candidate with more tiers than the base keeps its smallest facet above this many times the
/// undersize floor. A hard rule, not a cost.
///
/// Start value until the calibration.
pub const NEW_FACET_MIN_FACTOR: f64 = 3.0;

/// How much of `figure` worsening is free, in the figure's own unit.
#[must_use]
pub const fn free_band(figure: GuardedFigure) -> f32 {
    match figure {
        GuardedFigure::TableUpBrilliance => TABLE_UP_BRILLIANCE_FREE_BAND,
        GuardedFigure::TableUpWindowing => TABLE_UP_WINDOWING_FREE_BAND,
        GuardedFigure::RatedTiltBrilliance => RATED_TILT_BRILLIANCE_FREE_BAND,
        GuardedFigure::RatedTiltWindowing => RATED_TILT_WINDOWING_FREE_BAND,
        GuardedFigure::OtherWeakness(_) => OTHER_WEAKNESS_FREE_BAND,
        GuardedFigure::Yield => YIELD_FREE_BAND_PCT,
        GuardedFigure::FacetCount => FACET_COUNT_FREE_BAND,
    }
}

/// One unit of cost on `figure`, in the figure's own unit.
#[must_use]
pub const fn scale(figure: GuardedFigure) -> f32 {
    match figure {
        GuardedFigure::TableUpBrilliance => TABLE_UP_BRILLIANCE_SCALE,
        GuardedFigure::TableUpWindowing => TABLE_UP_WINDOWING_SCALE,
        GuardedFigure::RatedTiltBrilliance => RATED_TILT_BRILLIANCE_SCALE,
        GuardedFigure::RatedTiltWindowing => RATED_TILT_WINDOWING_SCALE,
        GuardedFigure::OtherWeakness(_) => OTHER_WEAKNESS_SCALE,
        GuardedFigure::Yield => YIELD_SCALE_PCT,
        GuardedFigure::FacetCount => FACET_COUNT_SCALE,
    }
}

/// The cost of a `worsening` of `figure`: what is past the free band, over the scale.
#[must_use]
pub fn cost_of(figure: GuardedFigure, worsening: f32) -> f32 {
    (worsening - free_band(figure)).max(0.0) / scale(figure)
}

/// What a path is worth: the gain on its target, what it costs, and the figures behind both.
#[derive(Debug, Clone, PartialEq)]
pub struct Utility {
    /// The utility: [`Self::gain`] minus the sum of the costs.
    pub utility: f32,
    /// The gain on the target weakness, from the severity the detector reads; negative when the
    /// target got worse. Counts only what is on both grids.
    pub gain: f32,
    /// Every guarded figure that worsened, with its cost (which is 0 inside the free band).
    pub costs: Vec<Cost>,
    /// Every guarded figure's signed worsening (negative when it improved), in a fixed order, so
    /// the selection can compare two paths figure by figure.
    pub guards: Vec<(GuardedFigure, f32)>,
}

/// How much the share of the viewer's reflection rose outside the center, in percentage points: the
/// largest rise of the mid region, the rim and the whole face.
fn observer_rise_elsewhere(base: &PatternFigures, candidate: &PatternFigures) -> f32 {
    [
        (base.mid.observer_pct, candidate.mid.observer_pct),
        (base.rim.observer_pct, candidate.rim.observer_pct),
        (base.face.observer_pct, candidate.face.observer_pct),
    ]
    .into_iter()
    .map(|(before, after)| after - before)
    .fold(0.0, f32::max)
}

/// The gain on `target` going from `base` to `candidate`: the smaller of the two grids' gains.
///
/// A gain on a pattern figure counts only when it is present on the grid and on the grid shifted by
/// half a cell. The detectors that read no pattern figure give the same
/// number on both.
///
/// A gain past full severity counts: the gain is measured on the detector's excess, not on the
/// severity limited to 1.
///
/// For a viewer's reflection that fills the center (S1) the gain is also cut by what the
/// reflection gains elsewhere (guard 6): a reflection moved to the rim or spread over the face is not gone. The rise outside the
/// center, past [`OBSERVER_ELSEWHERE_FREE_BAND_PCT`], counts against the gain in units of S1's own
/// severity scale; the rise on either grid counts.
#[must_use]
pub fn target_gain(target: WeaknessKind, base: &SenseInputs, candidate: &SenseInputs) -> f32 {
    let first = excess_gain(
        weakness_excess(target, base),
        weakness_excess(target, candidate),
    );
    let second = excess_gain(
        weakness_excess_second_grid(target, base),
        weakness_excess_second_grid(target, candidate),
    );
    let gain = first.min(second);
    // A reflection over most of the face has nowhere to move to; its share is the severity.
    if target != WeaknessKind::ViewerReflection || !reflection_fills_center(base) {
        return gain;
    }
    let (before, after) = (&base.figures, &candidate.figures);
    let rise = observer_rise_elsewhere(&before.pattern, &after.pattern).max(
        observer_rise_elsewhere(&before.pattern_second_grid, &after.pattern_second_grid),
    );
    gain - (rise - OBSERVER_ELSEWHERE_FREE_BAND_PCT).max(0.0) / S1_SEVERITY_SCALE_PCT
}

/// The gain from the excess `before` to the excess `after`.
///
/// An improvement is their difference, as a share of `before` where that is past full severity,
/// so it counts while the severity is still 1. A loss is the rise in severity.
fn excess_gain(before: f32, after: f32) -> f32 {
    if after < before {
        (before - after) / before.max(1.0)
    } else {
        before.min(1.0) - after.min(1.0)
    }
}

/// How much the severity of `kind` rose going from `base` to `candidate`: the larger of the two
/// grids' rises, so a loss that shows on either grid counts.
#[must_use]
pub fn other_worsening(kind: WeaknessKind, base: &SenseInputs, candidate: &SenseInputs) -> f32 {
    let first = weakness_severity(kind, candidate) - weakness_severity(kind, base);
    let second =
        weakness_severity_second_grid(kind, candidate) - weakness_severity_second_grid(kind, base);
    first.max(second)
}

/// The yield the candidate loses against the base, in relative percent, when both have one.
fn yield_drop_pct(base: &PathFigures, candidate: &PathFigures) -> Option<f32> {
    let before = base.shape.volumetric_yield.filter(|share| *share > 0.0)?;
    let after = candidate.shape.volumetric_yield?;
    Some(pleochroma::cast::f64_to_f32(
        100.0 * (before - after) / before,
    ))
}

/// The signed worsening of every guarded figure from `base` to `candidate`, in a fixed order.
///
/// The order is the four tilt and table-up figures, the yield (when both have one), the facet count, then the
/// severity of every weakness of `others` (the weaknesses that fired on the base, apart from the
/// target).
#[must_use]
pub fn guarded_worsenings(
    base: &SenseInputs,
    candidate: &SenseInputs,
    others: &[WeaknessKind],
) -> Vec<(GuardedFigure, f32)> {
    let (before, after) = (&base.figures, &candidate.figures);
    // Placeholder figures of a stone with no geometry are not compared: no worsening.
    let comparable = before.table_up.measured && after.table_up.measured;
    let table_up_worsening = |worse: f32| if comparable { worse } else { 0.0 };
    let mut guards = vec![
        (
            GuardedFigure::TableUpBrilliance,
            table_up_worsening(before.table_up.brilliance_pct - after.table_up.brilliance_pct),
        ),
        (
            GuardedFigure::TableUpWindowing,
            table_up_worsening(after.table_up.windowing_pct - before.table_up.windowing_pct),
        ),
        (
            GuardedFigure::RatedTiltBrilliance,
            table_up_worsening(before.tilt_means.brilliance - after.tilt_means.brilliance),
        ),
        (
            GuardedFigure::RatedTiltWindowing,
            table_up_worsening(after.tilt_means.windowing - before.tilt_means.windowing),
        ),
    ];
    if let Some(drop) = yield_drop_pct(before, after) {
        guards.push((GuardedFigure::Yield, drop));
    }
    guards.push((
        GuardedFigure::FacetCount,
        after.shape.facet_count as f32 - before.shape.facet_count as f32,
    ));
    for &kind in others {
        guards.push((
            GuardedFigure::OtherWeakness(kind),
            other_worsening(kind, base, candidate),
        ));
    }
    guards
}

/// The utility of `candidate` against `base` for a path that addresses `target`.
///
/// `others` are the weaknesses that fired on the base, apart from `target`; their severity is
/// guarded. `base` and `candidate` must come from the same fidelity (both screening, or both full),
/// or the comparison is not a comparison.
#[must_use]
pub fn path_utility(
    base: &SenseInputs,
    candidate: &SenseInputs,
    target: WeaknessKind,
    others: &[WeaknessKind],
) -> Utility {
    let gain = target_gain(target, base, candidate);
    let guards = guarded_worsenings(base, candidate, others);
    let costs: Vec<Cost> = guards
        .iter()
        .filter(|(_, worsening)| *worsening > 0.0)
        .map(|&(figure, worsening)| Cost {
            figure,
            worsening,
            cost: cost_of(figure, worsening),
        })
        .collect();
    let spent: f32 = costs.iter().map(|cost| cost.cost).sum();
    Utility {
        utility: gain - spent,
        gain,
        costs,
        guards,
    }
}

/// Whether a candidate with more tiers than the base has a facet below the floor for new tiers
///: [`NEW_FACET_MIN_FACTOR`] times the undersize floor.
///
/// A candidate with no more tiers than the base, or one whose smallest facet is unknown, is not
/// held to it; the gate already refuses any new undersized facet.
#[must_use]
pub fn new_facets_too_small(base_tier_count: usize, candidate: &ShapeFigures) -> bool {
    if candidate.tier_count <= base_tier_count {
        return false;
    }
    let floor = NEW_FACET_MIN_FACTOR * DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2;
    candidate
        .smallest_facet_area_w2
        .is_some_and(|smallest| smallest < floor)
}
