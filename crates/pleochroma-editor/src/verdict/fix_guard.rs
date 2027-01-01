//! Shared checks behind the verdict's fixes: comparing two analysed stones.
//!
//! [`cut_away_between`] names the tiers that lose live facets between two analyses,
//! [`lost_meets`] the tiers that lose their meet point or picked corner, and
//! [`moved_tiers`] the tiers whose live planes are no longer where they were. The snap to
//! teeth and the snap to meets name what they cut away or leave without a meet point, and
//! the removal of cut-away facets refuses a stone in which another tier moved.
//! [`new_tool_findings`] names the concave-tool findings a candidate has that the design does
//! not: a design with concave tiers refuses any fix whose candidate would change how a tool
//! sits on the stone, with the sentence of [`tool_refusal`].

use super::{fix::live_planes, snap::CutAway};
use crate::retarget::validity::StoneAnalysis;
use glam::DVec3;
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{
    DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, Design, ManufacturabilityWarning, MeetPickState,
    check_manufacturability,
};
use std::collections::{BTreeMap, BTreeSet};

/// How far apart two plane normals or offsets may be and still be the same plane.
const PLANE_TOLERANCE: f64 = 1e-9;

/// The tiers of `order` that lose live facets from `before` to `after`, in that order.
pub(super) fn cut_away_between(
    order: &[usize],
    before: &StoneAnalysis,
    after: &StoneAnalysis,
) -> Vec<CutAway> {
    order
        .iter()
        .filter_map(|&tier| {
            let was = before.facets.tiers.get(tier)?;
            let now = after.facets.tiers.get(tier)?;
            (now.alive < was.alive).then_some(CutAway {
                tier,
                lost: was.alive - now.alive,
                total: was.total,
            })
        })
        .collect()
}

/// Whether a picked corner is no longer stood on: its state is neither met nor dormant.
const fn pick_is_broken(state: MeetPickState) -> bool {
    matches!(state, MeetPickState::Lost(_) | MeetPickState::OffStone)
}

/// The positions in `after` of the tiers that lose their meet point or picked corner: a tier
/// that was not floating before `cut_meets` and is now, or whose pick stood before and is now
/// lost or off the stone. Tiers are matched between the designs by their
/// [`pleochroma_cut_core::TierId`].
pub(super) fn lost_meets(
    before: &Design,
    before_solved: &[SolvedTier],
    after: &Design,
    after_solved: &[SolvedTier],
) -> Vec<usize> {
    let floating_before = floating_positions(before, before_solved);
    let floating_after = floating_positions(after, after_solved);
    let picks_before = pick_states(before, before_solved);
    let picks_after = pick_states(after, after_solved);
    let mut lost = BTreeSet::new();
    for position in 0..after.tiers.len() {
        let Some(before_position) = after
            .tier_id_at(position)
            .and_then(|id| before.index_of_tier_id(id))
        else {
            continue;
        };
        if floating_after.contains(&position) && !floating_before.contains(&before_position) {
            lost.insert(position);
        }
        let after_pick = picks_after.get(&position).copied();
        let before_pick = picks_before.get(&before_position).copied();
        if after_pick.is_some_and(pick_is_broken) && !before_pick.is_some_and(pick_is_broken) {
            lost.insert(position);
        }
    }
    lost.into_iter().collect()
}

/// The positions of the tiers whose meet `cut_meets` calls floating.
fn floating_positions(design: &Design, solved: &[SolvedTier]) -> BTreeSet<usize> {
    design.stone_walk(solved).map_or_default(|walk| {
        walk.cut_meets()
            .floating(design)
            .into_iter()
            .map(|(tier, _)| tier)
            .collect()
    })
}

/// How every stored pick stands, by tier position.
fn pick_states(design: &Design, solved: &[SolvedTier]) -> BTreeMap<usize, MeetPickState> {
    design
        .stone_walk(solved)
        .map_or_default(|walk| walk.meet_pick_states().into_iter().collect())
}

/// The `before` positions of the tiers whose live planes moved between `before` and `after`.
///
/// `removed` is the `before` position of a tier taken out of the design, `None` when no tier
/// was removed. Every other tier is matched to its position in `after` (one lower past the
/// removed tier) and its live planes are compared: the planes of the tier's range that reach
/// the finished stone, in order, as the same number of planes with every normal component
/// and the offset within [`PLANE_TOLERANCE`]. A tier missing from either analysis's planes
/// counts as moved.
pub(super) fn moved_tiers(
    before: &StoneAnalysis,
    after: &StoneAnalysis,
    removed: Option<usize>,
) -> Vec<usize> {
    let was = live_tier_planes(before);
    let now = live_tier_planes(after);
    (0..before.ranges.len())
        .filter(|&tier| Some(tier) != removed)
        .filter(|&tier| {
            let position = match removed {
                Some(removed) if tier > removed => tier - 1,
                _ => tier,
            };
            match (was.get(tier), now.get(position)) {
                (Some(planes_before), Some(planes_after)) => {
                    !same_planes(planes_before, planes_after)
                }
                _ => true,
            }
        })
        .collect()
}

/// The live planes of every tier of `analysis`, in tier order, read from the closed mesh the
/// analysis keeps ([`StoneAnalysis::mesh`]).
fn live_tier_planes(analysis: &StoneAnalysis) -> Vec<Vec<(DVec3, f64)>> {
    let live = live_planes(&analysis.mesh);
    analysis
        .ranges
        .iter()
        .map(|range| {
            range
                .clone()
                .filter(|plane| live.contains(plane))
                .filter_map(|plane| analysis.planes.get(plane).copied())
                .collect()
        })
        .collect()
}

/// Whether `before` and `after` are the same planes in the same order, each normal component
/// and offset within [`PLANE_TOLERANCE`].
fn same_planes(before: &[(DVec3, f64)], after: &[(DVec3, f64)]) -> bool {
    before.len() == after.len()
        && before.iter().zip(after).all(|(&(a, ma), &(b, mb))| {
            (a.x - b.x).abs() <= PLANE_TOLERANCE
                && (a.y - b.y).abs() <= PLANE_TOLERANCE
                && (a.z - b.z).abs() <= PLANE_TOLERANCE
                && (ma - mb).abs() <= PLANE_TOLERANCE
        })
}

/// Whether `warning` is one of the seven concave-tool findings.
///
/// A tool finding says where a tool sits on the stone; findings about the export, incomplete
/// geometry or flat tiers are not tool findings.
const fn is_tool_finding(warning: &ManufacturabilityWarning) -> bool {
    matches!(
        warning,
        ManufacturabilityWarning::ToolMissesStone { .. }
            | ManufacturabilityWarning::ToolBreaksThrough { .. }
            | ManufacturabilityWarning::ToolRemovesMeet { .. }
            | ManufacturabilityWarning::ToolsOverlap { .. }
            | ManufacturabilityWarning::ConcaveSliver { .. }
            | ManufacturabilityWarning::ToolRemovesHullVertex { .. }
            | ManufacturabilityWarning::ToolEnclosed { .. }
    )
}

/// What a tool finding is about: its variant and the concave tier it names.
///
/// `None` stands for a finding about the design as a whole, so a renumbered facet or vertex is
/// still the same finding.
const fn tool_key(
    warning: &ManufacturabilityWarning,
) -> (
    std::mem::Discriminant<ManufacturabilityWarning>,
    Option<usize>,
) {
    (std::mem::discriminant(warning), warning.concave_tier())
}

/// The tool findings of `design` solved as `solved`, in the checker's order.
fn tool_findings(design: &Design, solved: &[SolvedTier]) -> Vec<ManufacturabilityWarning> {
    check_manufacturability(design, solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2)
        .into_iter()
        .filter(is_tool_finding)
        .collect()
}

/// The concave-tool findings of `candidate` that `design` does not have; empty when neither
/// design has concave tiers.
///
/// A finding is the same as one of `design`'s when it has the same variant and names the same
/// concave tier (or neither names one), so a facet or vertex numbered differently in the
/// candidate is not counted as new. The result keeps the checker's order.
pub(super) fn new_tool_findings(
    design: &Design,
    before_solved: &[SolvedTier],
    candidate: &Design,
    after_solved: &[SolvedTier],
) -> Vec<ManufacturabilityWarning> {
    if design.concave_tiers.is_empty() && candidate.concave_tiers.is_empty() {
        return Vec::new();
    }
    let before = tool_findings(design, before_solved);
    let before_keys: Vec<_> = before.iter().map(tool_key).collect();
    tool_findings(candidate, after_solved)
        .into_iter()
        .filter(|warning| !before_keys.contains(&tool_key(warning)))
        .collect()
}

/// The sentence a fix is refused with when its candidate would move a concave tool.
///
/// `what` names the fix ("Steepening P1 to 43.82 degrees") and `finding` is the new finding
/// beside it.
pub(super) fn tool_refusal(what: &str, finding: &ManufacturabilityWarning) -> String {
    format!(
        "{what} would change how a concave tool sits on the stone: {} Change it by hand.",
        super::sentence(&super::capitalised(&finding.to_string()))
    )
}
