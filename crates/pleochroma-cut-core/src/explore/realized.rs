//! Read the numbers in a path description from the designs on either side of the move.

use super::{
    BaseAnalysis, Gated, GatedStone, MoveFamily, MoveParams, PathFigures, PathStep, ShapeFigures,
};
use crate::design::{ConstraintTier, Design, is_girdle_angle, is_horizontal_angle};

/// The only step of a single-step run, measured from this run's base.
pub(super) fn single_step(
    base: &BaseAnalysis,
    family: MoveFamily,
    seed: &MoveParams,
    delivered: (&Design, &ShapeFigures),
    utility: f32,
    figures: &PathFigures,
) -> PathStep {
    PathStep {
        family,
        params: realized_params(seed, (&base.design, &base.shape), delivered),
        design: delivered.0.clone(),
        utility,
        full_figures: true,
        figures: Some(figures.clone()),
    }
}

/// Keep the same final shape on the gate and in the path's figures.
pub(super) fn path_gate(stone: &GatedStone, shape: ShapeFigures) -> Gated {
    let mut gated = stone.gated.clone();
    gated.shape = shape;
    gated
}

/// The move as delivered, measured against the design just before this step.
///
/// The seed keeps its original parameters for the cache. An unmeasurable change is left
/// unspecified so the sentence can omit it. The tier names, index turns and other structural
/// choices still belong to the move that made the seed.
#[must_use]
pub fn realized_params(
    seed: &MoveParams,
    (before, old_shape): (&Design, &ShapeFigures),
    (after, new_shape): (&Design, &ShapeFigures),
) -> MoveParams {
    if let Some(measured) = applied_tier_params(seed, after) {
        return measured;
    }
    let mut params = seed.clone();
    match seed.family {
        MoveFamily::Culet | MoveFamily::Star | MoveFamily::BreakFacets | MoveFamily::Split => {
            params.angle_deg = None;
            params.angle_offset_deg = None;
            params.count_change = None;
            // Do not let a later read match a rejected code after the indices are gone.
            params.tier_codes.clear();
            params.index_set.clear();
            params
                .extra
                .retain(|(key, _)| !matches!(*key, "facets" | "facets_added"));
        }
        MoveFamily::Crown | MoveFamily::Pavilion => {
            params.amount = mean_factor(&seed.tiers, before, after);
        }
        MoveFamily::Table => {
            let old = table_width(old_shape);
            let new = table_width(new_shape);
            params.amount = old
                .zip(new)
                .map(|(from, to)| 100.0 * (to / from - 1.0))
                .filter(|value| value.is_finite());
            set_extra(&mut params, "width_before_pct", old);
            set_extra(&mut params, "width_after_pct", new);
            // The first code is the table. Only TurnCrown records a second code.
            let turn = named_angles(seed, 1, before, after);
            params.angle_deg = turn.map(|(_, angle)| angle.abs());
            params.angle_offset_deg = turn.map(shift);
        }
        MoveFamily::Pair => {
            // The codes are in crown/pavilion order, the positions in storage order.
            let keys = ["crown_shift_deg", "pavilion_shift_deg"];
            for (index, key) in keys.into_iter().enumerate() {
                let angles = named_angles(seed, index, before, after);
                set_extra(&mut params, key, angles.map(shift));
            }
        }
        MoveFamily::Girdle | MoveFamily::Merge | MoveFamily::Remove | MoveFamily::Turn => {}
    }
    params
}

fn table_width(shape: &ShapeFigures) -> Option<f64> {
    shape
        .table_width_pct
        .filter(|width| width.is_finite() && *width > 0.0)
}

/// Preserve the ordering of the builder's fields and drop measurements that are unavailable.
fn set_extra(params: &mut MoveParams, key: &'static str, value: Option<f64>) {
    if let Some(value) = value {
        if let Some(entry) = params.extra.iter_mut().find(|(name, _)| *name == key) {
            entry.1 = value;
        } else {
            params.extra.push((key, value));
        }
    } else {
        params.extra.retain(|(name, _)| *name != key);
    }
}

fn facet_angle(tier: &ConstraintTier) -> Option<f64> {
    let angle = tier.angle_deg;
    (angle.abs() < 90.0 && !is_horizontal_angle(angle) && !is_girdle_angle(angle)).then_some(angle)
}

/// Follow the stable id even if the tier's position or code changed in the meantime.
fn angles_at(position: usize, before: &Design, after: &Design) -> Option<(f64, f64)> {
    let id = before.tier_id_at(position)?;
    let target = after.index_of_tier_id(id)?;
    let old = facet_angle(before.tiers.get(position)?)?;
    let new = facet_angle(after.tiers.get(target)?)?;
    Some((old, new))
}

fn named_angles(
    seed: &MoveParams,
    index: usize,
    before: &Design,
    after: &Design,
) -> Option<(f64, f64)> {
    let code = seed.tier_codes.get(index)?;
    let position = before
        .tier_codes()
        .flat
        .iter()
        .position(|label| label.code == *code)?;
    angles_at(position, before, after)
}

const fn shift((old, new): (f64, f64)) -> f64 {
    new.abs() - old.abs()
}

/// Crown can include an adopted table. Horizontal and girdle tiers have no usable slope.
fn mean_factor(tiers: &[usize], before: &Design, after: &Design) -> Option<f64> {
    let mut sum = 0.0;
    let mut count = 0_u32;
    for &position in tiers {
        let Some((old, new)) = angles_at(position, before, after) else {
            continue;
        };
        sum += new.abs().to_radians().tan() / old.abs().to_radians().tan();
        count += 1;
    }
    (count > 0 && sum.is_finite()).then(|| sum / f64::from(count))
}

/// Re-read a culet, star, break or split angle and the size of an appended tier.
///
/// Use the design immediately after the move. A different family or an unidentified tier
/// gives `None`. A split refined to two angles has no single angle to display.
#[must_use]
pub fn applied_tier_params(seed: &MoveParams, design: &Design) -> Option<MoveParams> {
    let code = seed.tier_codes.first()?;
    if seed.family == MoveFamily::Split {
        return split_params(seed, design);
    }
    // All three builders append the new tier. An older tier may share its index set.
    let tier = design.tiers.last()?;
    let angle = facet_angle(tier)?;
    let identified = match seed.family {
        MoveFamily::Culet => angle < 0.0 && design.tier_codes().flat.last()?.code == *code,
        // Star and break record the fresh name, which can differ from its sheet code.
        MoveFamily::Star => angle > 0.0 && tier.name == *code,
        MoveFamily::BreakFacets => tier.name == *code,
        _ => false,
    };
    if !identified {
        return None;
    }
    let mut params = seed.clone();
    params.index_set = applied_indices(seed, tier)?;
    let facets = params.index_set.len();
    if seed.family == MoveFamily::Culet {
        params.angle_deg = Some(angle.abs());
        params.count_change = Some(i32::try_from(facets).ok()?);
    } else {
        params.angle_deg = Some(angle);
        params.count_change = Some(1);
        set_extra(&mut params, "facets", Some(facets as f64));
    }
    Some(params)
}

/// An index set supplied by the move must agree with the tier. Refinement can only turn angles.
fn applied_indices(seed: &MoveParams, tier: &ConstraintTier) -> Option<Vec<f64>> {
    let mut indices = tier.indices.clone();
    if indices.is_empty() || indices.iter().any(|index| !index.is_finite()) {
        return None;
    }
    indices.sort_by(f64::total_cmp);
    if !seed.index_set.is_empty() {
        let mut expected = seed.index_set.clone();
        expected.sort_by(f64::total_cmp);
        if expected != indices {
            return None;
        }
    }
    Some(indices)
}

/// A split keeps the first tier in place. Off the mirror axis the additional orbit is
/// on the next tier, and the move records that second tier's indices.
fn split_params(seed: &MoveParams, design: &Design) -> Option<MoveParams> {
    let &position = seed.tiers.first()?;
    let labels = design.tier_codes();
    let first = design.tiers.get(position)?;
    let angle = facet_angle(first).filter(|angle| *angle < 0.0)?;
    if labels.flat.get(position)?.code != *seed.tier_codes.first()? {
        return None;
    }
    let mut params = seed.clone();
    // The builder counts the facets added against the original tier. The finished
    // design alone cannot supply that difference, and refinement leaves the sets intact.
    match seed.tier_codes.as_slice() {
        [_] if seed.count_change.is_none_or(|count| count == 0) => {
            params.index_set = applied_indices(seed, first)?;
            params.count_change = Some(0);
            params.angle_deg = Some(angle);
        }
        [_, code] if seed.count_change.is_none_or(|count| count == 1) => {
            let second = design.tiers.get(position + 1)?;
            if labels.flat.get(position + 1)?.code != *code
                || first.indices.len() != second.indices.len()
            {
                return None;
            }
            params.index_set = applied_indices(seed, second)?;
            params.count_change = Some(1);
            let other = facet_angle(second).filter(|angle| *angle < 0.0)?;
            params.angle_deg = (angle == other).then_some(angle);
            if params.angle_deg.is_none() {
                params.angle_offset_deg = None;
            }
        }
        _ => return None,
    }
    Some(params)
}
