//! The Optimize tab's "Tiers this would change" table and the one changed-tier count
//! every Optimize surface reads.
//!
//! One diff of the design against the materialized preview settles which tiers change
//! and how many, relation followers and mast-only changes included, so the table, the
//! candidate cell, the run status and the history label cannot disagree.

use super::candidate_apply::{checked_candidate, preview_error_text};
use pleochroma_cut_core::{Design, OptimizeCandidate, OptimizeOutcome};

/// One row of the "Tiers this would change" table -- see [`change_rows_between`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OptimizeChangeLine {
    /// `"#N"`, 1-based.
    pub tier_number: String,
    /// The tier's name, `""` for an index the design no longer has.
    pub name: String,
    /// The starting angle, as a magnitude rounded to the two decimals shown.
    pub from_angle: String,
    /// The proposed angle, as a magnitude rounded to the two decimals shown.
    pub to_angle: String,
    /// The signed difference of the two rounded magnitudes: `+` is steeper, `-` is flatter;
    /// a change lost in rounding reads `0.00°`.
    pub delta: String,
    /// `"follows <relation>"` when the tier's angle follows a relation, else empty.
    pub follows: String,
}

/// One [`OptimizeChangeLine`] per tier whose geometry differs between `design` and
/// `preview`, in design order.
///
/// `preview` is the design after applying a candidate to `design` (see
/// [`super::build_candidate_preview_design`]). Mast-only changes are listed too, with a
/// zero angle delta, because Apply changes them. A tier whose angle follows a relation is
/// marked with `follows <relation>` ([`Design::relation_text`]).
///
/// Both angles are magnitudes (a pavilion tier stored at -40 reads `40.00°`; the side of
/// the girdle is the tier's). Each magnitude is rounded once to the two decimals shown,
/// and the change is the difference of those rounded numbers with an explicit sign, so
/// `+1.50°` is a tier that got 1.5 degrees steeper whichever side it is on and a move
/// lost in rounding reads `0.00°`.
#[must_use]
pub fn change_rows_between(design: &Design, preview: &Design) -> Vec<OptimizeChangeLine> {
    // What the tier table calls each tier: its own name, or its standard code when the name
    // is empty or old-style.
    let names = crate::tier_label::shown_tier_names(design);
    design
        .tiers
        .iter()
        .zip(&preview.tiers)
        .enumerate()
        .filter(|(_, (before, after))| before != after)
        .map(|(index, (before, after))| {
            let from = round_degrees(before.angle_deg.abs());
            let to = round_degrees(after.angle_deg.abs());
            OptimizeChangeLine {
                tier_number: format!("#{}", index + 1),
                name: names.get(index).cloned().unwrap_or_default(),
                from_angle: format!("{from:.2}°"),
                to_angle: format!("{to:.2}°"),
                delta: signed_degrees(to - from),
                follows: if design.is_tier_driven(index) {
                    design
                        .relation_text(index)
                        .map_or_default(|text| format!("follows {text}"))
                } else {
                    String::new()
                },
            }
        })
        .collect()
}

/// `value` rounded once to the two decimals the change table shows.
fn round_degrees(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// A signed angle change at two decimals; a change lost in rounding reads `0.00°`.
fn signed_degrees(delta: f64) -> String {
    if round_degrees(delta) == 0.0 {
        "0.00°".to_string()
    } else {
        format!("{delta:+.2}°")
    }
}

/// How many tiers applying `candidate` to `design` changes: the count of the
/// materialized preview's changed tiers, relation followers and mast-only changes
/// included.
///
/// # Errors
///
/// A message when the candidate no longer fits `design`: it is stale, carries no
/// provenance, or fails the geometry gate.
pub fn candidate_change_count(
    design: &Design,
    candidate: &OptimizeCandidate,
) -> Result<usize, String> {
    checked_candidate(design, candidate)
        .map(|(_, _, changed)| changed)
        .map_err(|error| preview_error_text(design, candidate, &error))
}

/// One [`OptimizeChangeLine`] per tier a pending Optimize result would change,
/// relation followers and mast-only changes included.
///
/// The rows come from the materialized preview, the same design Preview and Apply read,
/// so the table lists every tier Apply moves and its row count is
/// [`candidate_change_count`]. A tier whose angle follows a relation is marked with
/// `follows <relation>`.
///
/// # Errors
///
/// A message when the outcome no longer fits `design`: it is stale, carries no
/// provenance, or fails the geometry gate.
pub fn optimize_change_rows(
    outcome: &OptimizeOutcome,
    design: &Design,
) -> Result<Vec<OptimizeChangeLine>, String> {
    let preview = super::build_optimize_preview_design(design, outcome)?;
    Ok(change_rows_between(design, &preview))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::optimize_view::{build_candidate_preview_design, certified_candidate};
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::ConstraintTier;

    #[test]
    fn the_change_table_lists_the_tiers_that_follow_a_relation() {
        let (original, _, candidate) = certified_candidate(true, 1.03);
        let preview = build_candidate_preview_design(&original, &candidate).expect("previews");
        let rows = change_rows_between(&original, &preview);
        assert_eq!(rows.len(), 5, "four changed angles and their follower");
        let follower = rows
            .iter()
            .find(|row| row.tier_number == "#2")
            .expect("the second tier is listed");
        assert_eq!(follower.follows, "follows C0");
        assert!(
            rows.iter()
                .filter(|row| row.tier_number != "#2")
                .all(|row| row.follows.is_empty()),
            "only the driven tier is marked"
        );
        assert_eq!(candidate_change_count(&original, &candidate), Ok(5));
    }

    #[test]
    fn a_candidate_that_no_longer_fits_has_no_change_count() {
        let (original, _, candidate) = certified_candidate(true, 1.03);
        let mut moved = original;
        moved.tiers[0].name = "Edited since search".to_string();
        let error = candidate_change_count(&moved, &candidate).unwrap_err();
        assert!(
            error.starts_with("Cannot preview this candidate: "),
            "{error}"
        );
    }

    #[test]
    fn a_polish_move_lost_in_rounding_reads_zero() {
        let mut design = crate::EditorSession::fresh().design;
        design.tiers.push(ConstraintTier {
            angle_deg: 41.501,
            name: "C1".to_string(),
            indices: vec![0.0],
            constraint: MeetConstraint::ScaleReference(0.5),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        });
        let mut preview = design.clone();
        preview.tiers[0].angle_deg = 41.499;
        let rows = change_rows_between(&design, &preview);
        assert_eq!(
            rows.len(),
            1,
            "the angles differ even though the shown values agree"
        );
        assert_eq!(rows[0].from_angle, "41.50°");
        assert_eq!(rows[0].to_angle, "41.50°");
        assert_eq!(rows[0].delta, "0.00°");
    }
}
