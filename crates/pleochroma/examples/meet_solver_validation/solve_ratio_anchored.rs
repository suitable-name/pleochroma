//! Reports B and D: the production ratio-anchoring path.
//!
//! Each block is anchored from the design's printed `C/W` and `P/W` proportions, not from recorded
//! masts, because most catalogued designs have no `.asc` file and so no recorded masts.

use pleochroma::geometry::{
    meet_solver::{MeetConstraint, MeetTierInput, apply_ratio_anchors, meet_tier_inputs_from_asc},
    stone_metrics::ExternalProportions,
};
use pleochroma_formats::asc;

use crate::{
    scoring::{classify_named_resolution, score_solved_tiers, solve_plain, solve_verified},
    types::{AscRow, ConstraintKind, DesignResult, KindsPresent},
};

/// Report B: the production ratio-anchoring path.
///
/// Like [`solve_one`], but each block is anchored from the design's printed `C/W` and `P/W`
/// proportions ([`apply_ratio_anchors`]) instead of its recorded tier-0 mast. Only this path
/// measures production usability.
///
/// A block whose ratio is missing (a partial diagram) falls back to its tier-0 mast, as in
/// `solve_one`, so every design stays solvable. The fallback is recorded in
/// `Anchoring::fully_ratio_anchored`. Every anchor tier, whichever path supplied it, is
/// excluded from scoring: an anchor is given, not solved.
pub fn solve_one_ratio_anchored(row: &AscRow) -> DesignResult {
    solve_one_ratio_anchored_impl(row, false)
}

/// Report D: [`solve_one_ratio_anchored`] solved via `solve_meet_points_verified`.
///
/// The ratio-derived crown and pavilion anchors are *adjustable*, so the search calibrates them
/// against the printed figures, and the printed proportions are the repair targets. Anchoring and
/// scoring otherwise match Report B.
pub fn solve_one_ratio_anchored_verified(row: &AscRow) -> DesignResult {
    solve_one_ratio_anchored_impl(row, true)
}

/// Gives every block that still has no scale reference its first tier's recorded mast; returns
/// which tiers were anchored this way.
fn anchor_unanchored_blocks(tiers: &mut [MeetTierInput], schedule: &asc::AscSchedule) -> Vec<bool> {
    use pleochroma::geometry::meet_solver::{Block, classify_blocks};
    let mut fallback_anchored: Vec<bool> = vec![false; tiers.len()];
    let blocks = classify_blocks(tiers);
    for block in [Block::Crown, Block::Pavilion, Block::Girdle] {
        let members: Vec<usize> = (0..tiers.len()).filter(|&i| blocks[i] == block).collect();
        let has_anchor = members
            .iter()
            .any(|&i| matches!(tiers[i].constraint, MeetConstraint::ScaleReference(_)));
        if let (false, Some(&first)) = (has_anchor, members.first()) {
            tiers[first].constraint = MeetConstraint::ScaleReference(schedule.tiers[first].mast);
            fallback_anchored[first] = true;
        }
    }
    fallback_anchored
}

fn solve_one_ratio_anchored_impl(row: &AscRow, verified: bool) -> DesignResult {
    let mut out = DesignResult::default();

    let text = String::from_utf8_lossy(&row.content);
    let Ok(schedule) = asc::parse_asc(&text) else {
        return out; // parse_ok stays false
    };
    out.parse_ok = true;
    if schedule.tiers.is_empty() {
        out.worst_err = pleochroma::observation::Observation::unavailable(
            pleochroma::observation::ObservationReason::NoGeometry,
            0,
        );
        return out;
    }

    let mut tiers = meet_tier_inputs_from_asc(&schedule);
    let original_kinds: Vec<ConstraintKind> = tiers
        .iter()
        .map(|t| match &t.constraint {
            MeetConstraint::ScaleReference(_) => ConstraintKind::ScaleReference,
            MeetConstraint::MeetNamed(_) => ConstraintKind::MeetNamed,
            MeetConstraint::MeetExisting => ConstraintKind::MeetExisting,
        })
        .collect();
    let original_named_names: Vec<Option<Vec<String>>> = tiers
        .iter()
        .map(|t| match &t.constraint {
            MeetConstraint::MeetNamed(names) => Some(names.clone()),
            _ => None,
        })
        .collect();
    out.kinds = KindsPresent::of(&original_kinds);

    apply_ratio_anchors(&mut tiers, row.cw_ratio, row.pw_ratio);

    // Anything the ratio path newly turned into a ScaleReference (i.e. wasn't
    // already one before the call) is a ratio-derived anchor -- given, not solved.
    let ratio_anchored: Vec<bool> = (0..tiers.len())
        .map(|i| {
            original_kinds[i] != ConstraintKind::ScaleReference
                && matches!(tiers[i].constraint, MeetConstraint::ScaleReference(_))
        })
        .collect();

    // Any block that still has no anchor at all (its ratio was `None`, or it had no
    // tiers for `apply_ratio_anchors` to pick from) falls back to its own tier-0
    // real mast, same convention as `solve_one`, so the design stays solvable.
    let fallback_anchored = anchor_unanchored_blocks(&mut tiers, &schedule);
    out.anchoring.fully_ratio_anchored = !fallback_anchored.contains(&true);

    let named_resolution = classify_named_resolution(&tiers, &original_named_names);

    let result = if verified {
        let targets = ExternalProportions {
            vol_w3: row.volume,
            lw: row.lw_ratio,
            cw: row.cw_ratio,
            pw: row.pw_ratio,
            hw: row.hw_ratio,
        };
        // Ratio-derived crown/pavilion anchors are estimates the search may
        // calibrate; the girdle reference is pure unit choice (every target is
        // scale-invariant), and real-mast fallback anchors are exact.
        let blocks = pleochroma::geometry::meet_solver::classify_blocks(&tiers);
        let adjustable: Vec<usize> = (0..tiers.len())
            .filter(|&i| {
                ratio_anchored[i] && blocks[i] != pleochroma::geometry::meet_solver::Block::Girdle
            })
            .collect();
        solve_verified(schedule.gear_teeth_abs(), &tiers, &targets, &adjustable)
            .map(|(solved, report)| (solved, Some(report)))
    } else {
        solve_plain(schedule.gear_teeth_abs(), &tiers).map(|solved| (solved, None))
    };
    let (solved, facts) = match result {
        Ok((result, report)) => {
            out.verify = report;
            result
        }
        Err(error) => {
            out.solve_error = Some(error);
            (Vec::new(), Vec::new())
        }
    };

    score_solved_tiers(
        &schedule,
        (solved.as_slice(), facts.as_slice()),
        &original_kinds,
        &named_resolution,
        |i| {
            original_kinds[i] == ConstraintKind::ScaleReference
                || ratio_anchored[i]
                || fallback_anchored[i]
        },
        &mut out,
    );
    out
}
