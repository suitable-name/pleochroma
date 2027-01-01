//! The limits of a search: the angle range of each tier, the girdle floors the optimizer's
//! guard takes, the shape target and the options handed to the optimizer.

use super::{SearchInputs, SearchSettings};
use crate::retarget::{
    plan::pavilion_floor_deg,
    validity::{KNIFE_EDGE_PERCENT, MIN_GIRDLE_FRACTION, StoneAnalysis},
};
use pleochroma::geometry::meet_solver::Block;
use pleochroma_cut_core::{
    Design, OptimizeOptions, ShapeTarget,
    design::hinge::TierHinge,
    is_horizontal_angle,
    optics_hints::{MAX_RETARGET_ANGLE_DEG, MIN_RETARGET_ANGLE_DEG},
};
use std::collections::BTreeMap;

/// The weight of the shape penalty "Keep the design's look" adds to every score (see
/// [`ShapeTarget`]): 10 % of drift in the table size or the ratio costs 5 score points.
pub const KEEP_LOOK_WEIGHT: f32 = 0.5;

/// The steepest angle a search may use: half a degree under the retarget's own limit.
const SEARCH_CEILING_DEG: f64 = MAX_RETARGET_ANGLE_DEG - 0.5;

/// The angle range one tier may be searched in: `range_deg` either side of `angle_deg`.
///
/// The range is signed like the angle, never closer to the horizontal than the retarget's own
/// minimum and never steeper than [`SEARCH_CEILING_DEG`]. The start angle itself is always
/// inside.
#[must_use]
pub(super) fn angle_bounds(angle_deg: f64, range_deg: f64) -> (f64, f64) {
    let magnitude = angle_deg.abs();
    let low = (magnitude - range_deg).max(MIN_RETARGET_ANGLE_DEG);
    let low = low.min(magnitude);
    let high = (magnitude + range_deg).min(SEARCH_CEILING_DEG);
    let high = high.max(magnitude);
    if angle_deg.is_sign_negative() {
        (-high, -low)
    } else {
        (low, high)
    }
}

/// The least girdle thickness a search result may have, as a fraction of the START stone's:
/// half of the live design's, measured against the start. The gate checks the same half
/// against the live design afterwards.
pub(super) fn girdle_fraction(original: &StoneAnalysis, start: &StoneAnalysis) -> f64 {
    match (original.girdle_percent, start.girdle_percent) {
        (Some(was), Some(now)) if now > 0.0 => (MIN_GIRDLE_FRACTION * was / now).min(1.0),
        _ => MIN_GIRDLE_FRACTION,
    }
}

/// [`girdle_fraction`] for the girdle's THINNEST point: half of the live design's thinnest
/// point, measured against the start's. A start that is thinner at its corners than the live
/// design (a part of the Shift change) makes the floor a larger share of the start's own
/// figure; one that is thicker, a smaller share.
fn thinnest_fraction(original: &StoneAnalysis, start: &StoneAnalysis) -> f64 {
    match (
        original.girdle_thinnest_percent,
        start.girdle_thinnest_percent,
    ) {
        (Some(was), Some(now)) if now > KNIFE_EDGE_PERCENT => {
            (MIN_GIRDLE_FRACTION * was / now).min(1.0)
        }
        _ => MIN_GIRDLE_FRACTION,
    }
}

/// The two floors the optimizer's guard takes, each applied to its own figure: the overall
/// girdle ([`girdle_fraction`]) and its thinnest point ([`thinnest_fraction`]). The gate holds
/// each to half of the live design's figure, so a result under either would be refused
/// afterwards.
pub(super) fn guard_fractions(original: &StoneAnalysis, start: &StoneAnalysis) -> GuardFractions {
    GuardFractions {
        overall: girdle_fraction(original, start),
        thinnest: thinnest_fraction(original, start),
    }
}

/// What [`guard_fractions`] found: the share of the start's figure a result must keep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct GuardFractions {
    /// For the overall girdle thickness.
    pub(super) overall: f64,
    /// For the girdle band's thinnest point.
    pub(super) thinnest: f64,
}

/// `bounds` (signed like the angle `start_deg`) with the low magnitude raised to `floor_deg`,
/// never above the start angle itself, so the start stays inside. A floor that is not finite
/// changes nothing.
pub(super) fn raise_floor(bounds: (f64, f64), start_deg: f64, floor_deg: f64) -> (f64, f64) {
    if !floor_deg.is_finite() {
        return bounds;
    }
    let floor = floor_deg.min(start_deg.abs());
    if start_deg.is_sign_negative() {
        (bounds.0, bounds.1.min(-floor))
    } else {
        (bounds.0.max(floor), bounds.1)
    }
}

/// The shape target of "Keep the design's look": the live design's table percent and
/// crown-to-pavilion ratio, or `None` when the setting is off.
pub(super) fn shape_target(
    settings: &SearchSettings,
    original: &StoneAnalysis,
) -> Option<ShapeTarget> {
    settings.keep_look.then_some(ShapeTarget {
        table_percent: original.table_percent,
        crown_to_pavilion: original.crown_to_pavilion,
        weight: KEEP_LOOK_WEIGHT,
    })
}

/// What to give the optimizer, resolved against the start design.
///
/// `scope` and `blocks` are [`retarget_scope`](crate::retarget::retarget_scope) of `start`, the
/// tiers the search may vary and their blocks, classified once per run.
pub(super) fn search_options(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    start: &Design,
    hinges: &BTreeMap<usize, TierHinge>,
    fractions: GuardFractions,
    scope: &[usize],
    blocks: &[Block],
) -> OptimizeOptions {
    let settings = inputs.settings;
    let mut options = OptimizeOptions {
        vary_anchored: true,
        min_girdle_fraction: Some(fractions.overall),
        min_girdle_thinnest_fraction: Some(fractions.thinnest),
        keep_candidates: settings.keep,
        shape_target: shape_target(settings, original),
        ..OptimizeOptions::default()
    };
    options.anchor_hinges = hinges
        .iter()
        .filter(|&(&i, _)| start.tier_target(i).is_none())
        .map(|(&i, h)| (i, h.point))
        .collect();
    // The flat tiers are never turned, but their pinned depths move with the facets around
    // them: a shallower or deeper pavilion takes its culet with it.
    let flats = (0..start.tiers.len()).filter(|&i| is_horizontal_angle(start.tiers[i].angle_deg));
    options.only_tiers = Some(scope.iter().copied().chain(flats).collect());
    for index in pleochroma_cut_core::free_tier_indices_with(start, &options) {
        let start_deg = start.tiers[index].angle_deg;
        let mut bounds = angle_bounds(start_deg, settings.range_deg);
        if blocks.get(index) == Some(&Block::Pavilion)
            && let Some(live) = inputs.design.tiers.get(index)
        {
            let floor = pavilion_floor_deg(live.angle_deg, inputs.plan.n_from, inputs.plan.n_to);
            bounds = raise_floor(bounds, start_deg, floor);
        }
        options.angle_bounds.insert(index, bounds);
    }
    options
}

/// Prepare the same selection, hinges, bounds and count for a probe or a real start.
/// Count after applying the bounds, since a zero-width interval locks the angle.
pub(super) fn prepared_search(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    design: &Design,
    analysis: &StoneAnalysis,
) -> (OptimizeOptions, usize) {
    // An analysis with preservation already measured hinges. Shift's candidate
    // analysis skips those measurements, so obtain them from its solved stone.
    let measured;
    let hinges = if analysis.preservation.is_some() {
        &analysis.hinges
    } else {
        measured = pleochroma_cut_core::design::hinge::tier_hinges(design, &analysis.solved);
        &measured
    };
    let (scope, blocks) = crate::retarget::retarget_scope(design);
    let mut options = search_options(
        inputs,
        original,
        design,
        hinges,
        guard_fractions(original, analysis),
        &scope,
        &blocks,
    );
    options
        .preservation_baseline
        .clone_from(&original.preservation);
    options.preservation_policy =
        pleochroma_cut_core::meet_preservation::PreservationPolicy::RETARGET;
    let count = pleochroma_cut_core::free_tier_indices_with(design, &options).len();
    (options, count)
}
