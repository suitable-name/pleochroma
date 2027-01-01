//! Detector figures used by the first chip and the summary of each path, the brilliance and the
//! rated tilt of the card, the figure a path improved most when its target did not fire, and the
//! figure a cost of a path is about.

use super::{
    Direction, FigureSpec, PERCENT, both_measured, contrast_spec, pattern_spec, small_tilt_spec,
};
use crate::{
    explore_view::text::{default_region, fired, rated_tilt_caption},
    figure_change::{
        BRILLIANCE_NOISE_POINTS, PATTERN_NOISE_POINTS, SHAPE_NOISE_POINTS, TILT_NOISE_POINTS,
        WINDOWING_NOISE_POINTS, YIELD_NOISE_POINTS, fire_band,
    },
};
use pleochroma_cut_core::explore::{
    GuardedFigure, PathFigures, Region, Weakness, WeaknessKind as Kind,
};

/// The figure a detector is about, for the card's first chip and the sentence's main effect.
///
/// `None` when the figures the detector reads are not there (no tilt profile, no zone figures).
#[must_use]
pub fn target_figure(
    kind: Kind,
    region: Region,
    base: &PathFigures,
    path: &PathFigures,
) -> Option<FigureSpec> {
    let (a, b) = (&base.pattern, &path.pattern);
    match kind {
        Kind::ViewerReflection if region == Region::Face => Some(
            pattern_spec(
                "Face reflection",
                a.face.observer_pct,
                b.face.observer_pct,
                Direction::LowerBetter,
            )
            .with_noun("the viewer's reflection over the stone"),
        ),
        Kind::ViewerReflection => Some(
            pattern_spec(
                "Center reflection",
                a.center.observer_pct,
                b.center.observer_pct,
                Direction::LowerBetter,
            )
            .with_noun("the viewer's reflection in the center"),
        ),
        Kind::OneNoteCenter => Some(
            FigureSpec::new(
                "Center light mix",
                f64::from(a.center.zone_evenness * 100.0),
                f64::from(b.center.zone_evenness * 100.0),
                Direction::HigherBetter,
                PATTERN_NOISE_POINTS,
            )
            .with_decimals(0)
            .with_noun("the light mix of the center"),
        ),
        Kind::Static if region == Region::Face => Some(
            pattern_spec(
                "Static area",
                a.face.static_pct,
                b.face.static_pct,
                Direction::LowerBetter,
            )
            .with_noun("the static area of the stone"),
        ),
        Kind::Static => Some(
            pattern_spec(
                "Center static",
                a.center.static_pct,
                b.center.static_pct,
                Direction::LowerBetter,
            )
            .with_noun("the static area of the center"),
        ),
        Kind::CoarseCenter => Some(
            pattern_spec(
                "Center pattern size",
                a.center.grain_pct,
                b.center.grain_pct,
                Direction::LowerBetter,
            )
            .with_noun("the pattern size of the center"),
        ),
        other => later_target(other, base, path),
    }
}

/// The target figure of the detectors S5 to S12.
fn later_target(kind: Kind, base: &PathFigures, path: &PathFigures) -> Option<FigureSpec> {
    let (a, b) = (&base.pattern, &path.pattern);
    match kind {
        Kind::SmallTiltWindow => small_window_figure(base, path),
        Kind::DarkPocket => Some(
            pattern_spec(
                "Dark pocket",
                base.dark_pocket_pct,
                path.dark_pocket_pct,
                Direction::LowerBetter,
            )
            .with_noun("the dark patch"),
        ),
        Kind::LowContrast => base
            .table_up
            .contrast()
            .zip(path.table_up.contrast())
            .map(|(was, now)| contrast_spec(was, now)),
        Kind::WeakFire => (base.table_up.fire_and_scintillation_measured
            && path.table_up.fire_and_scintillation_measured)
            .then(|| {
                FigureSpec::new(
                    "Fire",
                    f64::from(base.table_up.fire_index),
                    f64::from(path.table_up.fire_index),
                    Direction::HigherBetter,
                    fire_band(f64::from(base.table_up.fire_index)),
                )
                .with_suffix(PERCENT)
            }),
        Kind::WeakSparkle => Some(
            pattern_spec(
                "Sparkle",
                a.face.edge_pct,
                b.face.edge_pct,
                Direction::HigherBetter,
            )
            .with_noun("the sparkle"),
        ),
        Kind::YieldOrDepth => yield_or_depth_figure(base, path),
        Kind::Cuttability => Some(
            FigureSpec::new(
                "Facets",
                base.shape.facet_count as f64,
                path.shape.facet_count as f64,
                Direction::LowerBetter,
                0.0,
            )
            .with_decimals(0)
            .with_noun("the facet count"),
        ),
        Kind::DarkCenter => Some(
            pattern_spec(
                "Center bright",
                a.center.lit_pct,
                b.center.lit_pct,
                Direction::HigherBetter,
            )
            .with_noun("the brightness of the center"),
        ),
        Kind::ViewerReflection | Kind::OneNoteCenter | Kind::Static | Kind::CoarseCenter => None,
    }
}

/// The windowing at the small tilt where the base is worst (5, 10 or 15 degrees).
fn small_window_figure(base: &PathFigures, path: &PathFigures) -> Option<FigureSpec> {
    if !both_measured(base, path) {
        return None;
    }
    let (was, now) = (
        base.small_tilt_windowing_pct?,
        path.small_tilt_windowing_pct?,
    );
    let tilts = [5_u32, 10, 15];
    let worst = (0..tilts.len()).fold(
        0,
        |best, index| {
            if was[index] > was[best] { index } else { best }
        },
    );
    let tilt = tilts[worst];
    Some(
        small_tilt_spec(tilt, was[worst], now[worst])
            .with_noun(&format!("the window at {tilt}\u{b0}")),
    )
}

/// The yield when both sides have one, else the depth.
fn yield_or_depth_figure(base: &PathFigures, path: &PathFigures) -> Option<FigureSpec> {
    if let Some((was, now)) = base.shape.volumetric_yield.zip(path.shape.volumetric_yield) {
        return Some(
            FigureSpec::new(
                "Yield",
                was * 100.0,
                now * 100.0,
                Direction::HigherBetter,
                YIELD_NOISE_POINTS,
            )
            .with_suffix(PERCENT)
            .with_noun("the yield"),
        );
    }
    let (was, now) = base.shape.depth_pct.zip(path.shape.depth_pct)?;
    Some(
        FigureSpec::new(
            "Depth",
            was,
            now,
            Direction::LowerBetter,
            SHAPE_NOISE_POINTS,
        )
        .with_suffix(PERCENT)
        .with_noun("the depth"),
    )
}

/// Table-up brilliance, the card's chip after the target figure; `None` when a side is not
/// measured.
pub(in crate::explore_view) fn brilliance_spec(
    base: &PathFigures,
    path: &PathFigures,
) -> Option<FigureSpec> {
    both_measured(base, path).then(|| {
        FigureSpec::new(
            "Brilliance",
            f64::from(base.table_up.brilliance_pct),
            f64::from(path.table_up.brilliance_pct),
            Direction::HigherBetter,
            BRILLIANCE_NOISE_POINTS,
        )
    })
}

/// The rated tilt's brilliance, the card's third chip: "Rated tilt, to ±30° 71.6 +0.4"; `None`
/// when a side is not measured.
pub(in crate::explore_view) fn rated_tilt_spec(
    base: &PathFigures,
    path: &PathFigures,
) -> Option<FigureSpec> {
    both_measured(base, path).then(|| {
        FigureSpec::new(
            &rated_tilt_caption(path.tilt_rating_range_deg),
            f64::from(base.tilt_means.brilliance),
            f64::from(path.tilt_means.brilliance),
            Direction::HigherBetter,
            TILT_NOISE_POINTS,
        )
    })
}

/// The figure a guarded figure's cost is about, for the card's fourth chip and for the cost in a
/// path's sentence.
///
/// Another weakness's figure is read at the region the result gives that fired weakness, else at
/// the detector's usual region. The bands are the crate's own, in [`crate::figure_change`], the
/// same ones the figures themselves are judged by.
pub(in crate::explore_view) fn cost_spec(
    figure: GuardedFigure,
    weaknesses: &[Weakness],
    base: &PathFigures,
    path: &PathFigures,
) -> Option<FigureSpec> {
    match figure {
        GuardedFigure::TableUpBrilliance => brilliance_spec(base, path),
        GuardedFigure::TableUpWindowing => both_measured(base, path).then(|| {
            FigureSpec::new(
                "Windowing",
                f64::from(base.table_up.windowing_pct),
                f64::from(path.table_up.windowing_pct),
                Direction::LowerBetter,
                WINDOWING_NOISE_POINTS,
            )
        }),
        GuardedFigure::RatedTiltBrilliance => rated_tilt_spec(base, path),
        GuardedFigure::RatedTiltWindowing => both_measured(base, path).then(|| {
            FigureSpec::new(
                &format!(
                    "{} windowing",
                    rated_tilt_caption(path.tilt_rating_range_deg)
                ),
                f64::from(base.tilt_means.windowing),
                f64::from(path.tilt_means.windowing),
                Direction::LowerBetter,
                TILT_NOISE_POINTS,
            )
        }),
        GuardedFigure::OtherWeakness(kind) => {
            let region = fired(weaknesses, kind)
                .map_or_else(|| default_region(kind), |weakness| weakness.region);
            target_figure(kind, region, base, path)
        }
        GuardedFigure::Yield => target_figure(Kind::YieldOrDepth, Region::Face, base, path),
        GuardedFigure::FacetCount => target_figure(Kind::Cuttability, Region::Face, base, path),
    }
}

/// The figure a path improved most, for a path whose addressed weakness did not fire on the base.
///
/// The candidates are the target figure of every detector at the detector's usual region, table-up
/// brilliance and the rated tilt brilliance, in that order. A candidate qualifies when it is better
/// past its noise band and has a band to measure against (the facet count has none and has its own
/// badge). The largest change over its band wins; the first in the order wins a tie. `None` when
/// no figure improved.
pub(in crate::explore_view) fn best_gain(
    base: &PathFigures,
    path: &PathFigures,
) -> Option<FigureSpec> {
    let mut best: Option<(f64, FigureSpec)> = None;
    for spec in gain_candidates(base, path) {
        if spec.band <= 0.0 || !spec.is_better() {
            continue;
        }
        let score = spec.change().abs() / spec.band;
        if !score.is_finite() {
            continue;
        }
        if best.as_ref().is_none_or(|(top, _)| score > *top) {
            best = Some((score, spec));
        }
    }
    best.map(|(_, spec)| spec)
}

/// The figures the gain of a path without a fired target weakness is chosen from, in order.
fn gain_candidates(base: &PathFigures, path: &PathFigures) -> Vec<FigureSpec> {
    let mut specs: Vec<FigureSpec> = Kind::ALL
        .into_iter()
        .filter_map(|kind| target_figure(kind, default_region(kind), base, path))
        .collect();
    specs.extend(brilliance_spec(base, path));
    specs.extend(rated_tilt_spec(base, path));
    specs
}
