//! The Tune view's tier list, without a window: which tiers it lists, the tuning order they
//! come in, the order the cutter gave them, what "Next Tier" picks and the Baseline's angle of
//! each tier.

use super::text::ACCEPT_NOT_RECORDED;
use crate::sweep::MAX_SWEEP_ANGLE_DEG;
use pleochroma_cut_core::{Design, TierId};
use std::collections::BTreeSet;

/// Which part of the stone a tier is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// A pavilion tier, below the girdle.
    Pavilion,
    /// A crown tier, above the girdle.
    Crown,
    /// A vertical tier: it has no angle to tune.
    Girdle,
}

/// What the list needs to know of one tier.
#[derive(Debug, Clone, PartialEq)]
pub struct TierInfo {
    /// The tier's position in the design.
    pub index: usize,
    /// The tier's stable ID; `None` only for a design whose IDs are not in step with its tiers.
    pub id: Option<TierId>,
    /// "P1", "C2": its code (numbered in cutting order).
    pub code: String,
    /// The name a person reads; the code again when the tier has no name.
    pub name: String,
    /// Signed, as the tier stores it (a pavilion tier's is negative).
    pub angle_deg: f64,
    /// The part of the stone the tier is on.
    pub side: Side,
    /// The angle follows a relation (`P2 = P1 - 2`): it is not free to tune.
    pub driven: bool,
    /// The relation as a cutter reads it (`P1 - 2`) for a driven tier.
    pub relation: Option<String>,
}

impl TierInfo {
    /// Whether the cutter can tune the tier: a free crown or pavilion tier.
    #[must_use]
    pub const fn tunable(&self) -> bool {
        !self.driven && !matches!(self.side, Side::Girdle)
    }
}

/// The side of a tier at `angle_deg`; `None` for a table or a culet, which have no angle to tune
/// and are not listed.
#[must_use]
pub fn side_of(angle_deg: f64) -> Option<Side> {
    let magnitude = angle_deg.abs();
    if magnitude < 1e-9 {
        None
    } else if magnitude > MAX_SWEEP_ANGLE_DEG {
        Some(Side::Girdle)
    } else if angle_deg.is_sign_negative() {
        Some(Side::Pavilion)
    } else {
        Some(Side::Crown)
    }
}

/// Every listed tier of `design` (a table and a culet are left out), in design order.
#[must_use]
pub fn tier_infos(design: &Design) -> Vec<TierInfo> {
    let names = crate::retarget::plan::tier_display_names(design);
    let codes = design.tier_codes().flat;
    design
        .tiers
        .iter()
        .enumerate()
        .filter_map(|(index, tier)| {
            let side = side_of(tier.angle_deg)?;
            let code = codes.get(index).map_or_default(|label| label.code.clone());
            Some(TierInfo {
                index,
                id: design.tier_id_at(index),
                name: names.get(index).cloned().unwrap_or_else(|| code.clone()),
                code,
                angle_deg: tier.angle_deg,
                side,
                driven: design.is_tier_driven(index),
                relation: design.relation_text(index),
            })
        })
        .collect()
}

/// A code's number for sorting (`C10` after `C2`), 0 when it has none.
fn code_number(code: &str) -> u32 {
    let digits: String = code.chars().filter(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(0)
}

/// The main tier of a side: the one named "main", else the one whose code is `P1` or `C1`, else
/// the first of the side. `None` for a side with no tier.
fn main_of(infos: &[TierInfo], side: Side) -> Option<usize> {
    let of_side = || infos.iter().filter(move |info| info.side == side);
    let by_name = of_side().find(|info| info.name.to_lowercase().contains("main"));
    let wanted = match side {
        Side::Pavilion => "P1",
        Side::Crown => "C1",
        Side::Girdle => "G1",
    };
    by_name
        .or_else(|| of_side().find(|info| info.code == wanted))
        .or_else(|| of_side().next())
        .map(|info| info.index)
}

/// The tuning order: the pavilion main, the crown main, then the other crown tiers, the other
/// pavilion tiers and the girdle tiers.
///
/// Each group is sorted by code number and then name; the result is the tiers' design
/// positions.
#[must_use]
pub fn tuning_order(infos: &[TierInfo]) -> Vec<usize> {
    let pavilion_main = main_of(infos, Side::Pavilion);
    let crown_main = main_of(infos, Side::Crown);
    let mut order: Vec<usize> = pavilion_main.into_iter().chain(crown_main).collect();
    for side in [Side::Crown, Side::Pavilion, Side::Girdle] {
        let mut group: Vec<&TierInfo> = infos
            .iter()
            .filter(|info| info.side == side && !order.contains(&info.index))
            .collect();
        group.sort_by(|a, b| {
            code_number(&a.code)
                .cmp(&code_number(&b.code))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.index.cmp(&b.index))
        });
        order.extend(group.into_iter().map(|info| info.index));
    }
    order
}

/// `order` as the cutter reordered it: the tiers `custom` names first, in its order, then the
/// rest in `order`'s. A tier `custom` names that is gone is skipped.
#[must_use]
pub fn apply_custom_order(order: &[usize], custom: &[usize]) -> Vec<usize> {
    let mut result: Vec<usize> = custom
        .iter()
        .copied()
        .filter(|tier| order.contains(tier))
        .collect();
    let mut seen = BTreeSet::new();
    result.retain(|tier| seen.insert(*tier));
    result.extend(order.iter().copied().filter(|tier| !seen.contains(tier)));
    result
}

/// The tiers at `order`'s positions as IDs: how a front end keeps the cutter's order.
///
/// A position `infos` does not list and a tier without an ID are skipped.
#[must_use]
pub fn order_ids(order: &[usize], infos: &[TierInfo]) -> Vec<TierId> {
    order
        .iter()
        .filter_map(|&tier| infos.iter().find(|info| info.index == tier)?.id)
        .collect()
}

/// Where the tiers `ids` are in `design` now, in the same order; a tier that is gone is skipped.
#[must_use]
pub fn positions_of(ids: &[TierId], design: &Design) -> Vec<usize> {
    ids.iter()
        .filter_map(|&id| design.index_of_tier_id(id))
        .collect()
}

/// Whether the tier at design position `at` can be tuned: it exists, its angle follows no
/// relation, and it is on the crown or the pavilion.
#[must_use]
pub fn tunable_at(design: &Design, at: usize) -> bool {
    design.tiers.get(at).is_some_and(|tier| {
        !design.is_tier_driven(at)
            && matches!(side_of(tier.angle_deg), Some(Side::Crown | Side::Pavilion))
    })
}

/// Moves `tier` one place up (`up`) or down in `order`; `false` when it is at that end or not
/// in the list.
#[must_use]
pub fn move_tier(order: &mut [usize], tier: usize, up: bool) -> bool {
    let Some(at) = order.iter().position(|&listed| listed == tier) else {
        return false;
    };
    let to = if up {
        match at.checked_sub(1) {
            Some(to) => to,
            None => return false,
        }
    } else {
        at + 1
    };
    if to >= order.len() {
        return false;
    }
    order.swap(at, to);
    true
}

/// What "Next Tier" picks: the first tier after `current` in `order` (then from the start of
/// the list) that can be tuned and has not been accepted; `None` when there is none other than
/// `current` itself.
#[must_use]
pub fn next_untuned(
    order: &[usize],
    current: Option<usize>,
    tunable: &dyn Fn(usize) -> bool,
    accepted: &BTreeSet<usize>,
) -> Option<usize> {
    let start = current
        .and_then(|tier| order.iter().position(|&listed| listed == tier))
        .map_or(0, |at| at + 1);
    order
        .iter()
        .cycle()
        .skip(start)
        .take(order.len())
        .copied()
        .find(|&tier| Some(tier) != current && tunable(tier) && !accepted.contains(&tier))
}

/// The tier an Up (`delta` < 0) or Down (`delta` > 0) key picks from the row at `position` of
/// `order`: the first row in that direction that `tunable` accepts, however many are skipped.
///
/// `None` at either end of the list. Every row in that direction is searched, so a run of
/// disabled rows does not stop the arrow.
#[must_use]
pub fn step_target(
    order: &[usize],
    position: usize,
    delta: i32,
    tunable: &dyn Fn(usize) -> bool,
) -> Option<usize> {
    if delta == 0 || position >= order.len() {
        return None;
    }
    if delta < 0 {
        order[..position]
            .iter()
            .rev()
            .copied()
            .find(|&t| tunable(t))
    } else {
        order[position + 1..].iter().copied().find(|&t| tunable(t))
    }
}

/// Ticks `tier` as accepted. `trial` is the number of the trial that keeps the design; without
/// one nothing is accepted, and the sentence says so.
///
/// # Errors
///
/// [`ACCEPT_NOT_RECORDED`] when there is no trial.
pub fn accept(
    accepted: &mut BTreeSet<TierId>,
    tier: TierId,
    trial: Option<u32>,
) -> Result<(), &'static str> {
    if trial.is_none() {
        return Err(ACCEPT_NOT_RECORDED);
    }
    accepted.insert(tier);
    Ok(())
}

/// The design positions of the accepted tiers `ids` in `design`; an ID that is gone (its tier
/// was removed) is skipped. Acceptance follows the tier through a reorder or a rename.
#[must_use]
pub fn accepted_positions(ids: &BTreeSet<TierId>, design: &Design) -> BTreeSet<usize> {
    ids.iter()
        .filter_map(|&id| design.index_of_tier_id(id))
        .collect()
}

/// The Baseline's angle of each tier of `design` (signed, as stored).
///
/// It is found by position when the two designs have the same tier at that position, else by
/// the tier's name; `None` for a tier the Baseline does not have.
#[must_use]
pub fn baseline_angles(baseline: &Design, design: &Design) -> Vec<Option<f64>> {
    design
        .tiers
        .iter()
        .enumerate()
        .map(|(index, tier)| {
            // The tier's stable ID finds it wherever it moved and whatever it is called;
            // position and name are only the fallback for a design whose IDs are not in step
            // with its tiers.
            let in_step = |design: &Design| design.tier_ids.len() == design.tiers.len();
            let by_id = (in_step(design) && in_step(baseline))
                .then(|| design.tier_id_at(index))
                .flatten()
                .and_then(|id| baseline.index_of_tier_id(id))
                .and_then(|at| baseline.tiers.get(at));
            if let Some(before) = by_id {
                return Some(before.angle_deg);
            }
            let same_place = baseline
                .tiers
                .get(index)
                .filter(|before| before.name == tier.name);
            let found = same_place.or_else(|| {
                (!tier.name.is_empty())
                    .then(|| {
                        baseline
                            .tiers
                            .iter()
                            .find(|before| before.name == tier.name)
                    })
                    .flatten()
            });
            found.map(|before| before.angle_deg)
        })
        .collect()
}
