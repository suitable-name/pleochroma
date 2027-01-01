//! The snap to meet points: the one safety rule for a snapped design ([`judge_snap`], and
//! [`judge_snap_with`] for a caller that already holds the analysis of the original stone),
//! shared by the verdict's fix and the CLI's `snap-meets`, and the fix's plan.
//!
//! [`pleochroma_cut_core::Design::snap_depths_to_meets`] moves depths; it does not judge the stone
//! that results. A snap changes meets by its nature, so the meet-preservation gate does not apply
//! and only the finished stone is judged (`retarget::validity::judge_stone`, as for a new table).
//! The rule refuses a snapped design whose stone breaks: it does not solve or close, its girdle
//! is lost, much thinner or runs to a knife edge, or its table or culet ends up on the wrong side
//! of the girdle. Facets the new depths cut away do not refuse it; they are reported, tier by tier
//! ([`CutAway`]), so the question asked before the snap is applied can name them. When the design
//! has concave tiers, a snapped stone that gives a concave tool a new finding is refused too
//! ([`super::fix_guard::new_tool_findings`]).

use super::{FixPlan, fix::tier_label, meets::listed, plural};
use crate::retarget::validity::{InvalidReason, StoneAnalysis, Subject, analyze, judge_stone};
use pleochroma_cut_core::{
    DEFAULT_SNAP_MAX_MOVE_FRACTION, Design, Edit, design::cutting_order::flat_cutting_order,
};
use std::fmt;

/// Shown when no tier without a meet point is close enough to one for the snap to move it.
const NOTHING_TO_SNAP: &str = "No tier without a meet point is close enough to one to move it \
                               automatically. Set their depths by hand.";

/// One tier that loses facets to a snap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CutAway {
    /// The tier's position in `design.tiers`.
    pub tier: usize,
    /// How many of its facets reached the stone before the snap and no longer do.
    pub lost: usize,
    /// How many facets the tier has.
    pub total: usize,
}

/// What a snap does to the stone, when [`judge_snap`] lets it through.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SnapOutcome {
    /// The tiers whose depth moved (whose tier differs between the two designs), in cutting
    /// order.
    pub moved: Vec<usize>,
    /// The tiers that lose facets to the new depths, in cutting order. Empty when none does.
    pub cut_away: Vec<CutAway>,
}

impl SnapOutcome {
    /// The cut-away tiers as a sentence's list, named the way the tier table names them:
    /// `P3 (all 10 facets) and C3 (3 of 10 facets)`. `None` when nothing is cut away.
    #[must_use]
    pub fn cut_away_list(&self, design: &Design) -> Option<String> {
        let names = crate::retarget::plan::tier_display_names(design);
        cut_away_text(&names, &self.cut_away)
    }
}

/// The tiers of `cut` as a sentence's list, named by `names` (the tier display names by
/// position): `P3 (all 10 facets)`, `C3 (3 of 10 facets)` or `T (its facet)`. `None` when
/// nothing is cut away.
pub(super) fn cut_away_text(names: &[String], cut: &[CutAway]) -> Option<String> {
    if cut.is_empty() {
        return None;
    }
    let items: Vec<String> = cut
        .iter()
        .map(|cut| {
            let label = names
                .get(cut.tier)
                .filter(|name| !name.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| crate::tier_label::position_label(cut.tier));
            if cut.lost >= cut.total && cut.total == 1 {
                format!("{label} (its facet)")
            } else if cut.lost >= cut.total {
                format!("{label} (all {} facets)", cut.total)
            } else {
                format!("{label} ({} of {} facets)", cut.lost, cut.total)
            }
        })
        .collect();
    Some(listed(&items))
}

/// Why [`judge_snap`] refused a snapped design: one plain sentence for the cutter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapRefusal {
    /// The sentence, ending in what to do instead.
    pub sentence: String,
}

impl fmt::Display for SnapRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.sentence)
    }
}

impl std::error::Error for SnapRefusal {}

/// Whether a design snapped to its meet points may replace `design`: the safety rule both the
/// verdict's fix and the CLI apply (see the module docs).
///
/// `snapped` is `design` after [`pleochroma_cut_core::Design::snap_depths_to_meets`] (on a
/// clone). Both designs are solved here, so a caller runs this off the UI thread; a caller that
/// already holds an analysis of `design` calls [`judge_snap_with`]. A snap that moved nothing is
/// let through with an empty [`SnapOutcome`].
///
/// # Errors
///
/// A [`SnapRefusal`] when the designs have different tiers, `design` itself has no sound stone
/// to compare with, the snapped stone breaks, or a concave tool would sit differently on it.
pub fn judge_snap(design: &Design, snapped: &Design) -> Result<SnapOutcome, SnapRefusal> {
    same_tiers(design, snapped)?;
    let original = analyze(design, false).map_err(|reason| SnapRefusal {
        sentence: reason.message_for(Subject::Current),
    })?;
    judge_snap_with(design, &original, snapped)
}

/// Why `snapped` cannot be judged against `design`: the two designs do not have the same tiers.
fn same_tiers(design: &Design, snapped: &Design) -> Result<(), SnapRefusal> {
    if snapped.tiers.len() == design.tiers.len() {
        Ok(())
    } else {
        Err(SnapRefusal {
            sentence: "The snapped design does not have the same tiers. Snap the design again."
                .to_string(),
        })
    }
}

/// [`judge_snap`] against `original`, the analysis of `design` the caller already holds
/// ([`StoneAnalysis`]): only the stone of `snapped` is analysed here. `original` must be the
/// analysis of `design` itself.
///
/// # Errors
///
/// As [`judge_snap`].
pub fn judge_snap_with(
    design: &Design,
    original: &StoneAnalysis,
    snapped: &Design,
) -> Result<SnapOutcome, SnapRefusal> {
    same_tiers(design, snapped)?;
    let refuse = |sentence: String| SnapRefusal { sentence };
    let order = flat_cutting_order(&design.tiers);
    let moved: Vec<usize> = order
        .iter()
        .copied()
        .filter(|&tier| design.tiers.get(tier) != snapped.tiers.get(tier))
        .collect();
    let analysis = analyze(snapped, false);
    if let Some(breaking) = judge_stone(design, original, &analysis)
        .iter()
        .find(|reason| !is_about_facets(reason))
    {
        return Err(refuse(format!(
            "Moving the depths to the meet points would break the stone: {} Set the depths by \
             hand.",
            breaking.message_for(Subject::Current)
        )));
    }
    // `judge_stone` refuses a candidate that does not analyse, so the error arm is not reached.
    let Ok(after) = &analysis else {
        return Ok(SnapOutcome {
            moved,
            cut_away: Vec::new(),
        });
    };
    if let Some(finding) =
        super::fix_guard::new_tool_findings(design, &original.solved, snapped, &after.solved)
            .first()
    {
        return Err(refuse(super::fix_guard::tool_refusal(
            "Moving the depths to the meet points",
            finding,
        )));
    }
    let cut_away = super::fix_guard::cut_away_between(&order, original, after);
    Ok(SnapOutcome { moved, cut_away })
}

/// Whether `reason` is about facets only: a tier that loses some or all of its facets, or whose
/// facets become too small. The snaps report those instead of refusing (see the module docs).
pub(super) const fn is_about_facets(reason: &InvalidReason) -> bool {
    matches!(
        reason,
        InvalidReason::TierLost { .. }
            | InvalidReason::TierPartlyLost { .. }
            | InvalidReason::FacetsTooSmall { .. }
    )
}

/// The verdict's [`super::FixAction::SnapToMeets`]: snaps a clone of `design`, judges it with
/// [`judge_snap_with`] against one analysis of `design` and plans the moves as one batch of
/// `Edit::SetConstraint` (one undo step), with the question to ask before it is applied
/// ([`FixPlan::confirm`]). `names` are the tier display names
/// ([`crate::retarget::plan::tier_display_names`]). The verdict that offered the action may be
/// older.
pub(super) fn snap_to_meets(design: &Design, names: &[String]) -> Result<FixPlan, String> {
    let original = analyze(design, false).map_err(|reason| reason.message_for(Subject::Current))?;
    let solved = original.solved.clone();
    let meets = design
        .cut_meets(&solved)
        .ok_or_else(|| InvalidReason::NotClosed.message_for(Subject::Current))?;
    let mut snapped = design.clone();
    let report = snapped
        .snap_depths_to_meets(&solved, DEFAULT_SNAP_MAX_MOVE_FRACTION * meets.size)
        .ok_or_else(|| InvalidReason::NotClosed.message_for(Subject::Current))?;
    // One step per moved tier: the constraint the snap gave it.
    let mut steps: Vec<Edit> = report
        .moved
        .iter()
        .filter_map(|moved| {
            snapped
                .tiers
                .get(moved.tier)
                .map(|tier| Edit::SetConstraint {
                    index: moved.tier,
                    constraint: tier.constraint.clone(),
                })
        })
        .collect();
    let Some(first_moved) = report.moved.first().map(|moved| moved.tier) else {
        return Err(NOTHING_TO_SNAP.to_string());
    };
    if steps.is_empty() {
        return Err(NOTHING_TO_SNAP.to_string());
    }
    let count = steps.len();
    let edit = if count == 1 {
        steps.remove(0)
    } else {
        Edit::Batch(steps)
    };
    // The stone judged is the one the edit makes, applied to a fresh copy.
    let mut candidate = design.clone();
    candidate
        .apply_edit(edit.clone())
        .map_err(|error| crate::edit_error_text::edit_error_text(&candidate, &error))?;
    let outcome =
        judge_snap_with(design, &original, &candidate).map_err(|refusal| refusal.sentence)?;
    let cut_away = cut_away_text(names, &outcome.cut_away);

    let mut confirm = format!(
        "Move the depth of {count} tier{} to the nearest meet point? This changes the design; \
         check the optics afterwards.",
        plural(count)
    );
    if let Some(list) = &cut_away {
        confirm = format!("{confirm} It cuts away {list}.");
    }

    let moved = labels_of(names, report.moved.iter().map(|moved| moved.tier));
    let mut sentences = vec![format!(
        "Moved the depth of {} to the nearest meet point.",
        listed(&moved)
    )];
    let still = labels_of(names, report.still_floating.iter().copied());
    if !still.is_empty() {
        sentences.push(format!(
            "{} still {} no meet point.",
            listed(&still),
            if still.len() == 1 { "has" } else { "have" }
        ));
    }
    if let Some(list) = &cut_away {
        sentences.push(format!("The new depths cut away {list}."));
    }
    Ok(FixPlan {
        edit,
        message: sentences.join(" "),
        select: Some(first_moved),
        confirm: Some(confirm),
    })
}

/// What a person reads for each of `tiers`: the display name at `tier` in `names`
/// ([`crate::retarget::plan::tier_display_names`]), or `tier N` for a missing position.
fn labels_of(names: &[String], tiers: impl IntoIterator<Item = usize>) -> Vec<String> {
    tiers
        .into_iter()
        .map(|tier| tier_label(names, tier))
        .collect()
}
