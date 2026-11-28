//! Merging, ranking and deduplicating candidate layouts.
//!
//! Order: total value descending (values within 2^-32 relative of each
//! other count as equal, so that float noise cannot split a genuine tie),
//! then FEWER stones, then the composition, then the cut order. The value of a layout is its
//! total volume with each stone of a design that has an orientation rule counted at its volume
//! times the rule's factor for the pose it has (see [`Valuer`]): the same value every search
//! stage maximises. Without rules the value is the total volume, bit for bit. Layouts with
//! the same composition (the `(entry_id, count)` multiset) collapse to the
//! best one, and at most [`SAME_SET_CAP`] (three) layouts may share one design
//! set (counts ignored), which keeps the list varied. That cap is the one
//! per-set limit of every ranked list, so a selection that uses a single design
//! shows at most three layouts however many stone counts are feasible.
//!
//! Every ranked list keeps only the layouts within the planner's [`LayoutCaps`] (the design
//! cap and the stone cap): the `_valued` functions take both and the designs whose rules value
//! the stones.

use std::{
    borrow::Borrow,
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
};

use super::{
    SAME_SET_CAP,
    orientation::ResolvedRule,
    tree::orient_of_pose,
    types::{CandidateDesign, LayoutCaps, LayoutGroup, RoughLayout},
};

/// Two volumes at most this far apart, relative to the larger, count as equal (2^-32).
const VOLUME_REL_TOL: f64 = 1.0 / 4_294_967_296.0;

/// What a layout is worth to a ranking: its total volume less what the orientation rules of its
/// stones take off.
///
/// A stone of a design with a rule counts at `volume * factor`, the factor of the pose the stone
/// has: the assignment's factor for a stone in the planner's own form, the exact-fit factor for
/// a single-stone fit, the rule's factor for the axes of any other pose. A design without a
/// rule counts at its volume. The value of a layout is `total_volume_mm3` less the sum of
/// `volume * (1 - factor)` over its stones, so a layout whose stones all have factor `1` (and
/// every layout of a plan without rules) has its total volume exactly.
#[derive(Debug, Clone, Default)]
pub struct Valuer {
    /// The rule of each design that has one, with its factor per assignment.
    rules: Vec<(i64, ResolvedRule, [f64; 6])>,
}

impl Valuer {
    /// The valuer of a plan whose candidates are `designs`.
    #[must_use]
    pub fn of(designs: &[CandidateDesign]) -> Self {
        let mut rules: Vec<(i64, ResolvedRule, [f64; 6])> = Vec::new();
        for design in designs {
            if let Some(rule) = design.orientation
                && !rules.iter().any(|(id, ..)| *id == design.entry_id)
            {
                rules.push((design.entry_id, rule, rule.assignment_factors()));
            }
        }
        Self { rules }
    }

    /// The value of `layout`, see the type.
    #[must_use]
    pub fn value(&self, layout: &RoughLayout) -> f64 {
        if self.rules.is_empty() {
            return layout.total_volume_mm3;
        }
        let mut shortfall = 0.0;
        for stone in &layout.stones {
            let Some((_, rule, factors)) = self.rules.iter().find(|(id, ..)| *id == stone.entry_id)
            else {
                continue;
            };
            let factor = if layout.exact_fit {
                rule.factor_for_exact_axes(&stone.pose.axes)
            } else if let Some(orient) = orient_of_pose(&stone.pose) {
                factors[orient]
            } else {
                rule.factor_for_axes(&stone.pose.axes)
            };
            if factor < 1.0 {
                shortfall = f64::mul_add(stone.volume_mm3, 1.0 - factor.max(0.0), shortfall);
            }
        }
        layout.total_volume_mm3 - shortfall
    }
}

/// Whether two layout values are equal for ranking: `|a - b| <= 2^-32 * max(|a|, |b|)`.
///
/// This is NOT transitive (`a ~ b` and `b ~ c` do not imply `a ~ c`), so it is only ever
/// applied between a volume and the anchor of its tie group, see [`rank_indices_valued`].
fn volumes_tie(a: f64, b: f64) -> bool {
    (a - b).abs() <= VOLUME_REL_TOL * a.abs().max(b.abs())
}

/// The ranking order of two layouts of tied volume given their precomputed compositions:
/// fewer stones, then the composition, then the cut order.
fn tie_order(
    a: &RoughLayout,
    comp_a: &[(i64, usize)],
    b: &RoughLayout,
    comp_b: &[(i64, usize)],
) -> Ordering {
    a.stones
        .len()
        .cmp(&b.stones.len())
        .then_with(|| comp_a.cmp(comp_b))
        .then(a.cut_order.cmp(&b.cut_order))
}

/// The layout behind a candidate handle (a layout or a reference to one).
pub fn as_layout<L: Borrow<RoughLayout>>(handle: &L) -> &RoughLayout {
    handle.borrow()
}

/// [`rank_indices_valued`] without caps and without rules.
#[cfg(test)]
#[must_use]
pub fn rank_indices<L: Borrow<RoughLayout>>(candidates: &[L], limit: usize) -> Vec<usize> {
    rank_indices_valued(candidates, limit, LayoutCaps::NONE, &[])
}

/// Indices into `candidates` of the ranked, deduplicated, capped selection
/// (at most `limit`); empty layouts are skipped.
///
/// The candidates are first sorted by value, largest first. Then the list is cut
/// into tie groups: a group starts at the first layout not yet placed and takes every
/// following layout whose value is within 2^-32 relative of the START of the group.
/// Anchoring to the start keeps the relation a proper equivalence (a chain of values that
/// each differ from the next by less than the tolerance does not fuse into one group, and the
/// sort never sees an inconsistent order). Within a group the order is fewer stones,
/// composition, cut order and finally the input position, so the result does not depend on
/// float noise below the tolerance. Values that straddle a group edge are ranked by value.
///
/// Only the candidates `caps` admits are ranked: at most `caps.max_designs` different designs
/// and at most `caps.max_stones` stones. The value of a layout is its value under the
/// orientation rules of `designs` (see [`Valuer`]), not its raw volume.
///
/// This is the ONE place the planner's design cap and stone cap are applied to a ranked list.
/// Layouts above either are dropped before sorting, dedup and the per-set cap, so every slot
/// goes to a qualifying layout: it is the ranking over the capped candidate set. With no design
/// that has a rule the value is the total volume, bit for bit.
#[must_use]
pub fn rank_indices_valued<L: Borrow<RoughLayout>>(
    candidates: &[L],
    limit: usize,
    caps: LayoutCaps,
    designs: &[CandidateDesign],
) -> Vec<usize> {
    let comps: Vec<Vec<(i64, usize)>> = candidates
        .iter()
        .map(|c| as_layout(c).composition())
        .collect();
    let valuer = Valuer::of(designs);
    let candidate_values: Vec<f64> = candidates
        .iter()
        .map(|c| valuer.value(as_layout(c)))
        .collect();
    let volume = |i: usize| candidate_values[i];
    let mut order: Vec<usize> = (0..candidates.len())
        .filter(|&i| caps.admits(as_layout(&candidates[i])))
        .collect();
    order.sort_by(|&i, &j| volume(j).total_cmp(&volume(i)).then(i.cmp(&j)));
    let mut start = 0;
    while start < order.len() {
        let anchor = volume(order[start]);
        let end = order[start..]
            .iter()
            .position(|&i| !volumes_tie(anchor, volume(i)))
            .map_or(order.len(), |p| start + p)
            .max(start + 1);
        order[start..end].sort_by(|&i, &j| {
            tie_order(
                as_layout(&candidates[i]),
                &comps[i],
                as_layout(&candidates[j]),
                &comps[j],
            )
            .then(i.cmp(&j))
        });
        start = end;
    }
    let mut seen: BTreeSet<&[(i64, usize)]> = BTreeSet::new();
    let mut per_set: BTreeMap<Vec<i64>, usize> = BTreeMap::new();
    let mut out = Vec::new();
    for i in order {
        if out.len() >= limit {
            break;
        }
        if !seen.insert(&comps[i]) {
            continue;
        }
        let set: Vec<i64> = comps[i].iter().map(|(id, _)| *id).collect();
        let used = per_set.entry(set).or_insert(0);
        if *used >= SAME_SET_CAP {
            continue;
        }
        *used += 1;
        out.push(i);
    }
    out
}

/// [`merge_and_rank_valued`] without caps and without rules.
#[cfg(test)]
#[must_use]
pub fn merge_and_rank(candidates: Vec<RoughLayout>, limit: usize) -> Vec<RoughLayout> {
    merge_and_rank_valued(candidates, limit, LayoutCaps::NONE, &[])
}

/// The best `limit` layouts of `candidates`, ranked and deduplicated.
///
/// The order is value descending (fewer stones first on a tie), one layout per composition (the
/// best), and at most [`SAME_SET_CAP`] (three) layouts per design set. There are fewer than
/// `limit` results when fewer distinct compositions exist or when the per-set cap drops the
/// rest: a list that uses one design never has more than three.
///
/// Only the layouts `caps` admits (its design cap and its stone cap, see
/// [`rank_indices_valued`]) are kept, ranked by their value under the orientation rules of
/// `designs` (see [`Valuer`]).
#[must_use]
pub fn merge_and_rank_valued(
    candidates: Vec<RoughLayout>,
    limit: usize,
    caps: LayoutCaps,
    designs: &[CandidateDesign],
) -> Vec<RoughLayout> {
    let keep = rank_indices_valued(&candidates, limit, caps, designs);
    take_indices(candidates, &keep)
}

/// The layouts of `candidates` at `keep`, in that order (each index at most once).
pub fn take_indices(candidates: Vec<RoughLayout>, keep: &[usize]) -> Vec<RoughLayout> {
    let mut slots: Vec<Option<RoughLayout>> = candidates.into_iter().map(Some).collect();
    keep.iter().filter_map(|&i| slots[i].take()).collect()
}

/// Every layout of `groups` in one list (group after group, layout order kept), and the
/// index of the group each came from. The layouts are borrowed, not copied.
#[must_use]
pub fn flatten_groups(groups: &[LayoutGroup]) -> (Vec<&RoughLayout>, Vec<usize>) {
    let mut flat = Vec::new();
    let mut group_of = Vec::new();
    for (index, group) in groups.iter().enumerate() {
        for layout in &group.layouts {
            flat.push(layout);
            group_of.push(index);
        }
    }
    (flat, group_of)
}

/// The single best layout under the ranking order, by the value of a layout under the
/// orientation rules of `designs` (see [`Valuer`]); with no design that has a rule, the layout
/// of the largest volume.
#[must_use]
pub fn best_layout_valued<'a>(
    layouts: &'a [RoughLayout],
    designs: &[CandidateDesign],
) -> Option<&'a RoughLayout> {
    rank_indices_valued(layouts, 1, LayoutCaps::NONE, designs)
        .first()
        .map(|&i| &layouts[i])
}

/// The entry id used most in `layout` (the lowest id on a tie).
pub fn most_used_design(layout: &RoughLayout) -> Option<i64> {
    let mut best: Option<(i64, usize)> = None;
    for (id, count) in layout.composition() {
        if best.is_none_or(|(_, b)| count > b) {
            best = Some((id, count));
        }
    }
    best.map(|(id, _)| id)
}

/// The design that contributes the least finished volume to `layout` (the highest
/// `entry_id` on a tie): the one the design-cap chain drops next.
pub fn least_contributing_design(layout: &RoughLayout) -> Option<i64> {
    least_contributing_except(layout, None)
}

/// The design that contributes the second least finished volume to `layout` (the highest
/// `entry_id` on a tie): the one the second branch of the design-cap chain drops first. `None`
/// when the layout uses fewer than two designs.
pub fn second_least_contributing_design(layout: &RoughLayout) -> Option<i64> {
    least_contributing_except(layout, least_contributing_design(layout))
}

/// [`least_contributing_design`] over the designs of `layout` other than `skip`.
fn least_contributing_except(layout: &RoughLayout, skip: Option<i64>) -> Option<i64> {
    let mut volume: BTreeMap<i64, f64> = BTreeMap::new();
    for stone in &layout.stones {
        *volume.entry(stone.entry_id).or_insert(0.0) += stone.volume_mm3;
    }
    let mut least: Option<(i64, f64)> = None;
    for (id, v) in volume {
        if Some(id) == skip {
            continue;
        }
        if least.is_none_or(|(_, l)| v <= l) {
            least = Some((id, v));
        }
    }
    least.map(|(id, _)| id)
}

/// The designs of `designs` (kept in their order) that `layout` uses, without `drop`.
pub fn pool_without(
    designs: &[CandidateDesign],
    layout: &RoughLayout,
    drop: i64,
) -> Vec<CandidateDesign> {
    designs
        .iter()
        .filter(|d| d.entry_id != drop && layout.stones.iter().any(|s| s.entry_id == d.entry_id))
        .copied()
        .collect()
}
