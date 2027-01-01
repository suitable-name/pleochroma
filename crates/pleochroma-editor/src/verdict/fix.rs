//! Planning the fixes the verdict offers.
//!
//! [`plan_fix`] turns one [`FixAction`] into a [`FixPlan`]: ONE [`Edit`] (a batch where the
//! fix needs several), a sentence for the toast, and the tier to select afterwards. The edit
//! is applied by the caller through the editor session, so it is one undo step.
//!
//! Every plan is checked before it is returned, and a fix that cannot be made safely is
//! refused with a plain sentence rather than applied half-way:
//!
//! - **Snap to teeth** rounds index positions to the nearest gear tooth and judges the
//!   stone like the snap to meets: it refuses a stone that breaks, and asks first when
//!   positions merge, facets are cut away or a tier loses its meet point.
//! - **Remove vanished facets** removes only what the finished stone does not show. Removing
//!   a whole tier also clears its live and imported meet references in the same edit. It
//!   then checks the stone is unchanged: every other tier keeps its live facets in place,
//!   and the girdle and the table keep their size.
//! - **Move after** simulates the move: it must leave fewer tiers meeting a later tier,
//!   every tier that met a point must still meet one, and the stone must pass `judge_stone`.
//! - **Steepen pavilion** turns a pavilion tier about its girdle corners (the hinge of
//!   `design::hinge`, through `retarget::anchors`), so the girdle stays, and the result must
//!   pass the Retarget validity gate (`retarget::validity::judge`). A crown or girdle tier is
//!   refused: only a pavilion facet windows.
//! - **Add a table** checks the new tier's identity and name before trying any height. It takes
//!   the quick-add height when its table is within 10 percentage points of 56 % of the stone's
//!   width; otherwise the quick-add height and the scanned heights compete and the one whose
//!   table comes nearest 56 % wins. A height must keep every crown facet, put the table on the
//!   crown side above the girdle band, pass `retarget::validity::judge_stone` and leave every
//!   concave tool as it was. It checks stored meet names before insertion. A table cuts the
//!   crown's apex away.
//! - **Snap to meets** moves each explicit-depth tier with no meet point to the nearest point
//!   already on the stone when it is cut, where that is within
//!   [`pleochroma_cut_core::DEFAULT_SNAP_MAX_MOVE_FRACTION`] of the stone's size
//!   (`Design::snap_depths_to_meets`). It changes meets by its nature, so it judges the
//!   finished stone only, by the one rule the CLI shares ([`super::judge_snap`], in
//!   `verdict::snap`): it refuses a result that does not close, loses or thins the girdle, or
//!   puts a table or culet on the wrong side of it. Facets the new depths cut away do not
//!   refuse it: the plan's question ([`FixPlan::confirm`]) names them before anything is
//!   applied, and the verdict, recomputed afterwards, offers to remove them.
//!
//! - **Concave tools**: when the design has concave tiers, every fix that plans an edit
//!   compares the concave-tool findings of the design and of its candidate
//!   ([`super::fix_guard::new_tool_findings`]) and refuses a candidate that gives a tool a new
//!   finding; a table height that does so is not a candidate.
//!
//! - **Explore Paths** plans no edit: [`FixAction::opens_paths`] tells the desktop to open the
//!   Paths mode instead of planning, and [`plan_fix`] refuses it with a sentence.
//!
//! The planner solves the design (and candidates) itself, so a caller runs it on a worker
//! thread. It never mutates the design it is given.

use super::{FixAction, meets::listed};
use crate::{
    manipulate::dependents::remove_tiers_edit,
    retarget::{
        anchors::anchored_candidate_for,
        validity::{InvalidReason, StoneAnalysis, Subject, analyze, judge, judge_stone},
    },
    session::EditorSession,
};
use pleochroma::geometry::{
    meet_solver::{Block, MeetConstraint},
    stone_metrics::SolidMesh,
};
use pleochroma_cut_core::{
    Design, Edit, History, critical_angle_deg,
    design::cutting_order::flat_cutting_order,
    is_horizontal_angle,
    manufacturability::check_cut_order,
    optics_hints::{MAX_RETARGET_ANGLE_DEG, SAFE_MARGIN_DEG},
};
use std::{collections::BTreeSet, ops::Range};

pub use table::{QUICK_ADD_TABLE_MAST, QUICK_ADD_TABLE_TOLERANCE_PERCENT, TARGET_TABLE_PERCENT};
pub(super) use table::has_table;

pub(super) mod table;

/// Shown when the design changed under the verdict (a stale tier position).
const STALE: &str = "The design changed since this was checked. Look at the verdict again.";

/// Said when [`plan_fix`] is asked for [`FixAction::ExplorePaths`]: it plans no edit.
const OPENS_PATHS: &str = "Explore Paths opens the Paths mode. It changes nothing in the design.";

/// An index position this close to a whole tooth counts as on the tooth (the manufacturability
/// check's own tolerance).
const GEAR_EPS: f64 = 1e-9;

/// What applying a fix does: the edit, the sentence for the toast, and the tier to select.
#[derive(Debug, Clone, PartialEq)]
pub struct FixPlan {
    /// The one edit to apply (a batch where the fix needs several steps).
    pub edit: Edit,
    /// What changed, as one sentence.
    pub message: String,
    /// The tier to select afterwards, as a position in the design AFTER the edit.
    pub select: Option<usize>,
    /// A question to ask before the edit is applied, built from what planning found: the snap
    /// to meet points names the facets it would cut away, and the snap to teeth names merged
    /// positions, the facets it cuts away and the tiers that lose their meet point
    /// ([`FixAction::asks_after_planning`]). `None` for a fix that asks nothing, or whose
    /// question ([`super::Reason::confirm`]) is asked before it is planned.
    pub confirm: Option<String>,
}

/// The angle a steepened pavilion tier gets at the design's effective index `n_d`: the critical
/// angle plus [`SAFE_MARGIN_DEG`], rounded UP to 0.01 degree so the margin is never a hair short.
#[must_use]
pub fn steep_target_deg(n_d: f64) -> f64 {
    ((critical_angle_deg(n_d) + SAFE_MARGIN_DEG) * 100.0).ceil() / 100.0
}

/// Plans `action` against `design` at the design's effective index `n_d` (used by the
/// windowing fix only).
///
/// # Errors
///
/// A plain sentence saying why the fix cannot be made safely (the design changed, a relation
/// drives the angle, the result would break the stone, ...). Nothing is changed then.
pub fn plan_fix(design: &Design, action: &FixAction, n_d: f64) -> Result<FixPlan, String> {
    // The tier table's names, read once per plan and handed to every planner.
    let names = crate::retarget::plan::tier_display_names(design);
    match action {
        FixAction::SnapToTeeth { tier } => snap_to_teeth(design, &names, *tier),
        FixAction::RemoveVanished { tier } => remove_vanished(design, &names, *tier),
        FixAction::MoveAfter { tier, after } => move_after(design, &names, *tier, *after),
        FixAction::SteepenPavilion { tier } => steepen_pavilion(design, &names, *tier, n_d),
        FixAction::AddTable => table::add_table(design),
        FixAction::SnapToMeets => super::snap::snap_to_meets(design, &names),
        FixAction::ExplorePaths => Err(OPENS_PATHS.to_string()),
    }
}

/// The name a person reads for tier `tier`: its display name in `names`, the tier table's Name
/// column text computed once per plan ([`crate::retarget::plan::tier_display_names`]); `tier N`
/// for a position `names` lacks.
pub(super) fn tier_label(names: &[String], tier: usize) -> String {
    names
        .get(tier)
        .cloned()
        .unwrap_or_else(|| crate::tier_label::position_label(tier))
}

const fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// The set of plane indices whose face reaches the surface of `mesh`.
pub(super) fn live_planes(mesh: &SolidMesh) -> BTreeSet<usize> {
    mesh.rings
        .iter()
        .filter(|(_, ring)| ring.len() >= 3)
        .map(|&(plane, _)| plane)
        .collect()
}

/// Which index entries of tier `tier` have a facet that is cut away, when that can be told.
///
/// `ranges` are the tier plane ranges
/// ([`pleochroma_cut_core::design::hinge::tier_plane_ranges`]) and `live` the planes the stone
/// shows. Entry `j` of the tier is plane `range.start + j`
/// only when the tier contributes exactly one plane per index entry (a duplicated plane makes
/// the ranges shorter than the list), so anything else is `None`, and so is a tier with
/// nothing cut away or everything cut away (the whole tier goes then, not entries).
pub(super) fn vanished_positions_in(
    design: &Design,
    ranges: &[Range<usize>],
    live: &BTreeSet<usize>,
    tier: usize,
) -> Option<Vec<usize>> {
    let tier_ref = design.tiers.get(tier)?;
    let range = ranges.get(tier)?;
    if tier_ref.indices.is_empty() || range.len() != tier_ref.indices.len() {
        return None;
    }
    let gone: Vec<usize> = range
        .clone()
        .enumerate()
        .filter(|(_, plane)| !live.contains(plane))
        .map(|(position, _)| position)
        .collect();
    (!gone.is_empty() && gone.len() < range.len()).then_some(gone)
}

/// The tier's index list with `positions` taken out, as one `Edit::SetIndices`. A detached
/// mark on a removed position goes with it.
pub(super) fn partial_removal_edit(design: &Design, tier: usize, positions: &[usize]) -> Edit {
    let source = &design.tiers[tier];
    let mut removed = Vec::new();
    let mut kept = Vec::new();
    for (position, &value) in source.indices.iter().enumerate() {
        if positions.contains(&position) {
            removed.push(value);
        } else {
            kept.push(value);
        }
    }
    let detached = source
        .detached
        .iter()
        .copied()
        .filter(|mark| !removed.contains(mark) || kept.contains(mark))
        .collect();
    Edit::SetIndices {
        index: tier,
        indices: kept,
        detached,
    }
}

/// Whether two optional percentages are the same figure.
fn same_figure(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() <= 1e-6,
        (None, None) => true,
        _ => false,
    }
}

/// Whether `after` shows the same stone as `before`: every tier but `removed` keeps its live
/// facets in place ([`super::fix_guard::moved_tiers`]), and the girdle and the table keep
/// their size.
pub(super) fn same_stone(
    before: &StoneAnalysis,
    after: &StoneAnalysis,
    removed: Option<usize>,
) -> bool {
    let kept_before: Vec<usize> = before
        .facets
        .tiers
        .iter()
        .enumerate()
        .filter(|&(index, _)| Some(index) != removed)
        .map(|(_, facets)| facets.alive)
        .collect();
    let kept_after: Vec<usize> = after
        .facets
        .tiers
        .iter()
        .map(|facets| facets.alive)
        .collect();
    kept_before == kept_after
        && same_figure(before.girdle_percent, after.girdle_percent)
        && same_figure(before.table_percent, after.table_percent)
        && super::fix_guard::moved_tiers(before, after, removed).is_empty()
}

fn snap_to_teeth(design: &Design, names: &[String], tier: usize) -> Result<FixPlan, String> {
    let source = design.tiers.get(tier).ok_or_else(|| STALE.to_string())?;
    let label = tier_label(names, tier);
    let gear = f64::from(design.meta.gear_teeth_abs());
    if gear == 0.0 {
        return Err("The design states no gear, so there are no teeth to snap to.".to_owned());
    }
    let Snapped {
        indices,
        detached,
        moved,
        merged,
    } = snap_positions(&source.indices, &source.detached, gear).ok_or_else(|| {
        format!(
            "{label} has an index position that is not a number. Type it again in the tier form."
        )
    })?;
    if moved == 0 {
        return Err(format!(
            "Every index position of {label} is already on a gear tooth."
        ));
    }
    let edit = Edit::SetIndices {
        index: tier,
        indices,
        detached,
    };
    let mut parts = merge_sentences(&merged, &label);
    if let Ok(before) = analyze(design, false) {
        parts.extend(teeth_after_check(design, names, &before, &edit, &label)?);
    }
    let confirm = (!parts.is_empty()).then(|| {
        format!(
            "Snap {moved} index position{} of {label} to the nearest gear tooth? {}",
            plural(moved),
            parts.join(" ")
        )
    });
    Ok(FixPlan {
        edit,
        message: format!(
            "Snapped {moved} index position{} of {label} to the nearest gear tooth.",
            plural(moved)
        ),
        select: Some(tier),
        confirm,
    })
}

/// A tooth more than one authored position lands on, with those positions in order.
type MergeGroup = (f64, Vec<f64>);

struct Snapped {
    indices: Vec<f64>,
    detached: Vec<f64>,
    moved: usize,
    merged: Vec<MergeGroup>,
}

/// Group positions by their nearest physical tooth. Rounding before taking the remainder
/// gives an exact integer key even when the retained value has round-trip noise, or the
/// two authored positions straddle the end of the wheel.
fn snap_positions(values: &[f64], marks: &[f64], gear: f64) -> Option<Snapped> {
    let mut indices = Vec::with_capacity(values.len());
    let mut groups: Vec<MergeGroup> = Vec::new();
    let mut moved = 0;
    for &value in values {
        if !value.is_finite() {
            return None;
        }
        let rounded = value.round();
        let tooth = rounded.rem_euclid(gear).abs();
        let snapped = if (value - rounded).abs() > GEAR_EPS {
            moved += 1;
            tooth
        } else {
            value
        };
        if let Some((_, origins)) = groups.iter_mut().find(|(key, _)| *key == tooth) {
            origins.push(value);
        } else {
            indices.push(snapped);
            groups.push((tooth, vec![value]));
        }
    }

    // A mark must belong to an authored position before snapping. A stale mark can round
    // to the very same tooth as a live position without ever having belonged to it.
    let mut detached = Vec::new();
    for &mark in marks {
        let closest = values
            .iter()
            .filter(|&&value| (value - mark).abs() <= GEAR_EPS)
            .min_by(|&&a, &&b| (a - mark).abs().total_cmp(&(b - mark).abs()));
        if let Some(&value) = closest {
            let tooth = value.round().rem_euclid(gear).abs();
            let position = groups.iter().position(|(key, _)| *key == tooth)?;
            let retained = indices[position];
            if !detached.contains(&retained) {
                detached.push(retained);
            }
        }
    }
    groups.retain(|(_, origins)| origins.len() > 1);
    Some(Snapped {
        indices,
        detached,
        moved,
        merged: groups,
    })
}

/// One sentence per merged tooth: `24.2 and 24.4 land on tooth 24, so P1 loses 1 facet.`
fn merge_sentences(merged: &[MergeGroup], label: &str) -> Vec<String> {
    merged
        .iter()
        .map(|(tooth, values)| {
            let texts: Vec<String> = values.iter().map(ToString::to_string).collect();
            let lost = values.len() - 1;
            format!(
                "{} land on tooth {tooth}, so {label} loses {lost} facet{}.",
                listed(&texts),
                plural(lost)
            )
        })
        .collect()
}

/// What the snap to teeth does to the stone, for its question: the facets it cuts away and
/// the tiers that lose their meet point. The candidate `edit` is applied to a clone of
/// `design` and judged with [`judge_stone`] against `before`; the first reason that is not
/// about facets alone ([`super::snap::is_about_facets`]) refuses the snap.
fn teeth_after_check(
    design: &Design,
    names: &[String],
    before: &StoneAnalysis,
    edit: &Edit,
    label: &str,
) -> Result<Vec<String>, String> {
    let mut candidate = design.clone();
    candidate
        .apply_edit(edit.clone())
        .map_err(|error| crate::edit_error_text::edit_error_text(&candidate, &error))?;
    let after = analyze(&candidate, false);
    if let Some(first) = judge_stone(design, before, &after)
        .into_iter()
        .find(|reason| !super::snap::is_about_facets(reason))
    {
        return Err(format!(
            "Snapping {label} to the gear teeth would break the stone: {} Change the index \
             positions by hand.",
            first.message_for(Subject::Current)
        ));
    }
    let Ok(after) = &after else {
        return Ok(Vec::new());
    };
    if let Some(finding) =
        super::fix_guard::new_tool_findings(design, &before.solved, &candidate, &after.solved)
            .first()
    {
        return Err(super::fix_guard::tool_refusal(
            &format!("Snapping {label} to the gear teeth"),
            finding,
        ));
    }
    let mut parts = Vec::new();
    let order = flat_cutting_order(&design.tiers);
    let cut_away = super::fix_guard::cut_away_between(&order, before, after);
    if let Some(list) = super::snap::cut_away_text(names, &cut_away) {
        parts.push(format!("It cuts away {list}."));
    }
    let lost = super::fix_guard::lost_meets(design, &before.solved, &candidate, &after.solved);
    if !lost.is_empty() {
        let labels: Vec<String> = lost
            .iter()
            .map(|&position| tier_label(names, position))
            .collect();
        parts.push(format!(
            "{} no longer meet{} a point.",
            listed(&labels),
            if labels.len() == 1 { "s" } else { "" }
        ));
    }
    Ok(parts)
}

/// The sentence after removing facets of `label`.
///
/// `removed` of the `total` facets go; `whole` says the whole tier is removed rather than only
/// its cut-away entries.
pub(super) fn removal_message(label: &str, removed: usize, total: usize, whole: bool) -> String {
    if whole && total == 1 {
        format!("Removed {label}: its facet did not reach the stone's surface.")
    } else if whole {
        format!("Removed {label}: all {total} of its facets did not reach the stone's surface.")
    } else {
        format!(
            "Removed {removed} cut-away facet{} of {label}; {}",
            plural(removed),
            super::the_others_stay(total - removed, false)
        )
    }
}

fn remove_vanished(design: &Design, names: &[String], tier: usize) -> Result<FixPlan, String> {
    if tier >= design.tiers.len() {
        return Err(STALE.to_string());
    }
    let label = tier_label(names, tier);
    let before = analyze(design, false).map_err(|reason| reason.message_for(Subject::Current))?;
    let facets = before
        .facets
        .tiers
        .get(tier)
        .ok_or_else(|| STALE.to_string())?;
    if facets.total == 0 || facets.alive == facets.total {
        return Err(format!(
            "Every facet of {label} reaches the stone's surface."
        ));
    }
    let (edit, message, removed) = if facets.alive == 0 {
        (
            remove_tiers_edit(design, &[tier])
                .map_err(|error| crate::edit_error_text::meet_plan_error_text(design, &error))?,
            removal_message(&label, facets.total, facets.total, true),
            Some(tier),
        )
    } else {
        let live = live_planes(&before.mesh);
        let positions =
            vanished_positions_in(design, &before.ranges, &live, tier).ok_or_else(|| {
                format!(
                    "{label}: the cut-away facets cannot be told apart from the others here. \
                 Remove them by hand in the tier form."
                )
            })?;
        (
            partial_removal_edit(design, tier, &positions),
            removal_message(&label, positions.len(), facets.total, false),
            None,
        )
    };

    // The session can fold relation updates into the edit. Measure the design
    // that the caller will receive after applying the plan.
    let mut candidate = EditorSession::with_history(design.clone(), History::new());
    let applied = candidate.try_apply(edit.clone());
    applied.map_err(|error| {
        crate::edit_error_text::session_edit_error_text(&candidate.design, &error)
    })?;
    let after =
        analyze(&candidate.design, false).map_err(|reason| reason.message_for(Subject::Current))?;
    if !same_stone(&before, &after, removed) {
        let moved = super::fix_guard::moved_tiers(&before, &after, removed);
        let refusal = if moved.is_empty() {
            format!(
                "Removing the cut-away facets of {label} would change other facets, so it is \
                 not done automatically. Remove them by hand if you want to."
            )
        } else {
            let labels: Vec<String> = moved
                .iter()
                .map(|&position| tier_label(names, position))
                .collect();
            format!(
                "Removing the cut-away facets of {label} would move {}, so it is not done \
                 automatically. Remove them by hand if you want to.",
                listed(&labels)
            )
        };
        return Err(refusal);
    }
    if let Some(finding) = super::fix_guard::new_tool_findings(
        design,
        &before.solved,
        &candidate.design,
        &after.solved,
    )
    .first()
    {
        return Err(super::fix_guard::tool_refusal(
            &format!("Removing the cut-away facets of {label}"),
            finding,
        ));
    }
    Ok(FixPlan {
        edit,
        message,
        select: None,
        confirm: None,
    })
}

/// `analysis` of `candidate` with every tier-keyed entry re-indexed to `design`'s order.
///
/// A move reorders `candidate.tiers`, while `judge_stone` compares the two analyses by tier
/// position; this puts each candidate tier's facets, flats and undersized marks back on the
/// original tier's position (matched by `TierId`).
fn aligned_with_design(
    design: &Design,
    candidate: &Design,
    analysis: &StoneAnalysis,
) -> StoneAnalysis {
    let original_of: Vec<usize> = (0..candidate.tiers.len())
        .map(|new| {
            candidate
                .tier_id_at(new)
                .and_then(|id| design.index_of_tier_id(id))
                .unwrap_or(new)
        })
        .collect();
    let mut aligned = analysis.clone();
    let mut tiers: Vec<_> = aligned
        .facets
        .tiers
        .iter()
        .cloned()
        .enumerate()
        .map(|(new, facets)| (original_of.get(new).copied().unwrap_or(new), facets))
        .collect();
    tiers.sort_by_key(|(original, _)| *original);
    aligned.facets.tiers = tiers.into_iter().map(|(_, facets)| facets).collect();
    for flat in &mut aligned.flats {
        flat.tier_index = original_of
            .get(flat.tier_index)
            .copied()
            .unwrap_or(flat.tier_index);
    }
    aligned.undersized = aligned
        .undersized
        .iter()
        .map(|&new| original_of.get(new).copied().unwrap_or(new))
        .collect();
    aligned
}

fn move_after(
    design: &Design,
    names: &[String],
    tier: usize,
    after: usize,
) -> Result<FixPlan, String> {
    if after <= tier || after >= design.tiers.len() {
        return Err(STALE.to_string());
    }
    let label = tier_label(names, tier);
    let target = tier_label(names, after);
    let out_of_order_before = check_cut_order(design).len();
    let edit = Edit::MoveTier {
        from: tier,
        to: after,
    };
    let mut candidate = design.clone();
    candidate
        .apply_edit(edit.clone())
        .map_err(|error| crate::edit_error_text::edit_error_text(&candidate, &error))?;
    if check_cut_order(&candidate).len() >= out_of_order_before {
        return Err(format!(
            "Moving {label} to just after {target} would put another tier out of order, so it \
             is not done automatically. Reorder the tiers by hand."
        ));
    }
    let before = analyze(design, false);
    let after_analysis = analyze(&candidate, false);
    if let Err(InvalidReason::DoesNotSolve(error)) = &after_analysis {
        return Err(format!(
            "Moving {label} to just after {target} would leave a design that does not solve \
             ({error}). Reorder the tiers by hand."
        ));
    }
    if let Err(
        reason @ (InvalidReason::Solve(_)
        | InvalidReason::PlaneLimit
        | InvalidReason::Incomplete(_)),
    ) = &after_analysis
    {
        return Err(format!(
            "Moving {label} to just after {target} cannot be checked. {} Reorder the tiers by hand.",
            reason.message_for(Subject::Current)
        ));
    }
    if let Ok(before) = &before {
        if let Ok(analysis) = &after_analysis {
            let lost =
                super::fix_guard::lost_meets(design, &before.solved, &candidate, &analysis.solved);
            if !lost.is_empty() {
                // The candidate has the moved tier at its new position, so it has its own
                // names; only this refusal path reads them.
                let candidate_names = crate::retarget::plan::tier_display_names(&candidate);
                let labels: Vec<String> = lost
                    .iter()
                    .map(|&position| tier_label(&candidate_names, position))
                    .collect();
                return Err(format!(
                    "Moving {label} to just after {target} would leave {} without a meet \
                     point, so it is not done automatically. Reorder the tiers by hand.",
                    listed(&labels)
                ));
            }
            if let Some(finding) = super::fix_guard::new_tool_findings(
                design,
                &before.solved,
                &candidate,
                &analysis.solved,
            )
            .first()
            {
                return Err(super::fix_guard::tool_refusal(
                    &format!("Moving {label} to just after {target}"),
                    finding,
                ));
            }
        }
        let judged = match &after_analysis {
            Ok(analysis) => Ok(aligned_with_design(design, &candidate, analysis)),
            Err(reason) => Err(reason.clone()),
        };
        if let Some(first) = judge_stone(design, before, &judged).first() {
            return Err(format!(
                "Moving {label} to just after {target} would break the stone: {} Reorder the \
                 tiers by hand.",
                first.message_for(Subject::Current)
            ));
        }
    }
    Ok(FixPlan {
        edit,
        message: format!("Moved {label} to just after {target}, so {target} is cut first."),
        select: Some(after),
        confirm: None,
    })
}

fn steepen_pavilion(
    design: &Design,
    names: &[String],
    tier: usize,
    n_d: f64,
) -> Result<FixPlan, String> {
    let source = design.tiers.get(tier).ok_or_else(|| STALE.to_string())?;
    let label = tier_label(names, tier);
    if design.is_tier_driven(tier) {
        return Err(format!(
            "{label} follows a relation, so the relation sets its angle. Change the relation \
             instead."
        ));
    }
    if is_horizontal_angle(source.angle_deg) {
        return Err(format!(
            "{label} is a flat facet and has no angle to steepen."
        ));
    }
    let blocks = super::gather::blocks_of(design);
    if blocks.get(tier) != Some(&Block::Pavilion) {
        return Err(format!(
            "{label} is not a pavilion tier. Only a pavilion facet is steepened to stop \
             windowing."
        ));
    }
    if !(n_d.is_finite() && n_d > 1.0) {
        return Err("The material has no usable refractive index.".to_string());
    }
    let target = steep_target_deg(n_d);
    if target > MAX_RETARGET_ANGLE_DEG {
        return Err(format!(
            "{label} would have to be at {target:.1}\u{b0}, steeper than the \
             {MAX_RETARGET_ANGLE_DEG:.1}\u{b0} limit. Choose a material with a higher index, or \
             change the pavilion by hand."
        ));
    }
    let current = source.angle_deg.abs();
    if current >= target {
        return Err(format!(
            "{label} is already at {current:.1}\u{b0}, at or past the safe angle."
        ));
    }
    let new_angle = target.copysign(source.angle_deg);

    let original = analyze(design, true).map_err(|reason| reason.message_for(Subject::Current))?;
    let (candidate_design, anchors) =
        anchored_candidate_for(design, &[(tier, new_angle)], &original)
            .map_err(|error| crate::session::relation_message(&error))?;
    let candidate = analyze(&candidate_design, false);
    if let Ok(after) = &candidate
        && let Some(finding) = super::fix_guard::new_tool_findings(
            design,
            &original.solved,
            &candidate_design,
            &after.solved,
        )
        .first()
    {
        return Err(super::fix_guard::tool_refusal(
            &format!("Steepening {label} to {target:.2}\u{b0}"),
            finding,
        ));
    }
    if let Some(first) = judge(design, &original, &candidate).first() {
        return Err(format!(
            "Steepening {label} to {target:.2}\u{b0} would break the stone: {} Change the \
             pavilion by hand.",
            first.message_for(Subject::Current)
        ));
    }

    let mut edits = vec![Edit::RetargetAngles {
        changes: vec![(tier, source.angle_deg, new_angle)],
    }];
    edits.extend(anchors.iter().map(|anchor| Edit::SetConstraint {
        index: anchor.tier_index,
        constraint: MeetConstraint::ScaleReference(anchor.new_mast),
    }));
    let edit = if edits.len() == 1 {
        edits.remove(0)
    } else {
        Edit::Batch(edits)
    };
    Ok(FixPlan {
        edit,
        message: format!(
            "Steepened {label} from {current:.1}\u{b0} to {target:.2}\u{b0}; it turns about its \
             girdle corners, so the girdle outline stays."
        ),
        select: Some(tier),
        confirm: None,
    })
}
