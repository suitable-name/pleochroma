//! Shared Deep Solve availability and diagnostic presentation. No UI or mutation.
use pleochroma::geometry::{
    meet_solver::{MeetConstraint, SolvedTier, VerifiedSolveReport},
    stone_metrics::ExternalProportions,
};
use pleochroma_cut_core::{Design, TierId};

/// Whether Deep Solve can run on `design`, and the hint shown next to its button.
///
/// Only externally supplied targets can verify a design. A concave design is
/// available: the verified solver measures the flat stone (the planar solve), which is
/// what printed proportions describe, and concave tools are not part of it.
pub fn availability(design: &Design, targets: Option<&ExternalProportions>) -> (bool, String) {
    let Some(targets) = targets else {
        return (false, "Deep Solve needs this design's printed proportions. Enter the figures from its published source.".into());
    };
    let values = [
        targets.vol_w3,
        targets.lw,
        targets.cw,
        targets.pw,
        targets.hw,
    ];
    if values.iter().all(Option::is_none)
        || values
            .iter()
            .flatten()
            .any(|value| !value.is_finite() || *value <= 0.0)
    {
        return (
            false,
            "Enter at least one finite positive printed proportion from the source.".into(),
        );
    }
    if design.meta.gear_teeth == 0 || design.tiers.is_empty() {
        return (
            false,
            "Add valid tiers and a positive index gear before Deep Solve.".into(),
        );
    }
    if !design
        .tiers
        .iter()
        .any(|tier| !matches!(tier.constraint, MeetConstraint::ScaleReference(_)))
    {
        return (false, "Every tier is pinned. Use Adopt on an imported meet before Deep Solve has anything to repair.".into());
    }
    let mut hint = String::from(
        "Slow. Runs in the background and can be cancelled. Verification never edits constraints.",
    );
    if !design.concave_tiers.is_empty() {
        hint.push_str(
            " Verifies the flat stone; concave tools are not part of printed proportions.",
        );
    }
    (true, hint)
}

/// One tier's mast disagreement between a plain solve and Deep Solve's externally
/// verified repair.
///
/// This is the per-tier breakdown behind
/// [`VerifiedSolveReport`]'s aggregate verdict. Display-only, like the report itself:
/// nothing here is ever written back to a `Design`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TierMastDelta {
    /// This tier's index in `Design::tiers` (and in `Design::solve`'s parallel
    /// output).
    pub tier_index: usize,
    /// The stable id of that tier in the design the run solved: Pin
    /// refuses when the tier at this id is no longer the one that was solved.
    pub tier_id: TierId,
    /// The plain solve's mast for this tier, before verification.
    pub before_mast: f64,
    /// Deep Solve's verified mast for this tier.
    pub after_mast: f64,
}

impl TierMastDelta {
    /// The signed movement `after_mast - before_mast` -- positive means Deep Solve moved
    /// the plane farther from the stone's centre (a shallower cut), negative nearer (a
    /// deeper cut).
    #[must_use]
    pub fn delta(&self) -> f64 {
        self.after_mast - self.before_mast
    }
}

/// Mast movements at or below this (in `SolvedTier::mast` units) count as unchanged,
/// filtering the floating-point noise of tiers Deep Solve left alone.
const MAST_DELTA_EPSILON: f64 = 1e-6;

/// Keeps the tiers whose mast moved by more than `MAST_DELTA_EPSILON` between `current`
/// (a plain solve) and `verified` (the masts Deep Solve searched to).
///
/// Both slices use the tier order of `Design::meet_tier_inputs`, and `solved_design` is the
/// design they were solved for: each delta carries the [`TierId`] of its tier there. The
/// pairing stops at the shorter slice instead of panicking: a design edited mid-run can change
/// its tier count, and the caller flags that case as stale. A tier the design has no id for
/// is left out, because Pin could never verify it.
#[must_use]
pub fn tier_mast_deltas(
    solved_design: &Design,
    current: &[SolvedTier],
    verified: &[SolvedTier],
) -> Vec<TierMastDelta> {
    current
        .iter()
        .zip(verified.iter())
        .enumerate()
        .filter_map(|(tier_index, (before, after))| {
            let delta = after.mast - before.mast;
            let tier_id = solved_design.tier_id_at(tier_index)?;
            (delta.abs() > MAST_DELTA_EPSILON).then_some(TierMastDelta {
                tier_index,
                tier_id,
                before_mast: before.mast,
                after_mast: after.mast,
            })
        })
        .collect()
}

/// Renders [`tier_mast_deltas`]'s result as a status-line suffix naming the tiers whose
/// verified mast disagrees with the plain solve, and by how much.
///
/// Each tier is named as the table beside it names it (the editor's shown tier names); a
/// tier index past the end of `design.tiers` reads `#N`, its one-based position. The
/// aggregate verdict stays with `format_deep_solve_report`; this suffix is appended after
/// it. Returns `""` when `deltas` is empty.
#[must_use]
pub fn format_tier_mast_deltas(deltas: &[TierMastDelta], design: &Design) -> String {
    if deltas.is_empty() {
        return String::new();
    }
    let names = crate::tier_label::shown_tier_names(design);
    let tiers: Vec<String> = deltas
        .iter()
        .map(|d| {
            let name = names.get(d.tier_index).cloned().unwrap_or_default();
            let name = if name.is_empty() {
                format!("#{}", d.tier_index + 1)
            } else {
                name
            };
            format!("{name} ({:+.4})", d.delta())
        })
        .collect();
    format!(" Disagrees with the last solve on: {}.", tiers.join(", "))
}

/// `n` followed by `one` for a count of 1 or by `many` otherwise: `"1 pipeline run"`,
/// `"7 pipeline runs"`.
fn counted(n: usize, one: &str, many: &str) -> String {
    let word = if n == 1 { one } else { many };
    format!("{n} {word}")
}

/// One row of the per-tier table behind a Deep Solve verdict, as display text.
///
/// Plain strings so every front end (the desktop's Slint struct, the web page) maps it
/// without repeating the number formatting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeepSolveRowText {
    /// `#N`, N being the tier's 1-based position in `Design::tiers`.
    pub tier_number: String,
    /// The tier's table name, `""` when the tier no longer exists.
    pub name: String,
    /// The plain solve's mast, four decimals.
    pub before_mast: String,
    /// Deep Solve's verified mast, four decimals.
    pub after_mast: String,
    /// The signed movement, four decimals.
    pub delta: String,
}

/// Formats [`tier_mast_deltas`]'s output as one [`DeepSolveRowText`] per delta.
///
/// `deltas` is expected to be already filtered to the tiers whose mast moved. A tier
/// index past the end of `design.tiers` (an edit landed mid-run) gets a blank name.
#[must_use]
pub fn deep_solve_row_texts(deltas: &[TierMastDelta], design: &Design) -> Vec<DeepSolveRowText> {
    let names = crate::tier_label::shown_tier_names(design);
    deltas
        .iter()
        .map(|d| DeepSolveRowText {
            tier_number: format!("#{}", d.tier_index + 1),
            name: names.get(d.tier_index).cloned().unwrap_or_default(),
            before_mast: format!("{:.4}", d.before_mast),
            after_mast: format!("{:.4}", d.after_mast),
            delta: format!("{:+.4}", d.delta()),
        })
        .collect()
}

/// [`format_deep_solve_report_for`] for a design without concave tiers.
#[must_use]
pub fn format_deep_solve_report(report: &VerifiedSolveReport, stale: bool) -> String {
    format_deep_solve_report_for(report, stale, 0)
}

/// Renders a Deep Solve verdict as the status text.
///
/// It always shows the score movement and the run count, and never presents `accepted`
/// as proof of the geometry. A positive `concave_tiers` says the verdict covers the flat
/// stone only.
#[must_use]
pub fn format_deep_solve_report_for(
    report: &VerifiedSolveReport,
    stale: bool,
    concave_tiers: usize,
) -> String {
    let verdict = if report.accepted {
        "ACCEPTED -- reproduces the printed figures to verification accuracy (not a \
         correctness proof, only a strong external signal)"
    } else {
        "not accepted -- still deviates from the printed figures"
    };
    let scores = if report.initial_score.is_finite() {
        format!(
            "combined deviation {:.4} -> {:.4} ({}, {}, {})",
            report.initial_score,
            report.final_score,
            counted(
                report.overrides_applied,
                "vertex-level repair",
                "vertex-level repairs"
            ),
            counted(
                report.anchor_moves_applied,
                "anchor calibration move",
                "anchor calibration moves"
            ),
            counted(report.pipeline_runs, "pipeline run", "pipeline runs")
        )
    } else {
        "none of this design's printed figures overlapped what could be measured -- \
         unverifiable"
            .to_string()
    };
    let concave_note = if concave_tiers > 0 {
        format!(
            " (flat stone; {} not part of the printed proportions)",
            counted(concave_tiers, "concave tier is", "concave tiers are")
        )
    } else {
        String::new()
    };
    let stale_note = if stale {
        " NOTE: the design changed while this ran -- re-run Deep Solve for a result that \
         reflects the design as it is now."
    } else {
        ""
    };
    format!("Deep Solve: {verdict}. {scores}.{concave_note}{stale_note}")
}

/// The printed proportions Deep Solve verified against, formatted for the status line.
///
/// Each field is optional, and only the ones the catalogue printed are listed, so a missing `C/W`
/// is omitted rather than shown as a placeholder. The result is empty only when every field is
/// `None`.
///
/// `source` is the name of the file the printed figures were read from. `None` prints no source
/// clause.
#[must_use]
pub fn format_verification_targets(targets: &ExternalProportions, source: Option<&str>) -> String {
    let mut parts = Vec::new();
    if let Some(v) = targets.vol_w3 {
        parts.push(format!("Vol/W\u{b3} {v:.4}"));
    }
    if let Some(v) = targets.lw {
        parts.push(format!("L/W {v:.4}"));
    }
    if let Some(v) = targets.cw {
        parts.push(format!("C/W {v:.4}"));
    }
    if let Some(v) = targets.pw {
        parts.push(format!("P/W {v:.4}"));
    }
    if let Some(v) = targets.hw {
        parts.push(format!("H/W {v:.4}"));
    }
    if parts.is_empty() {
        return String::new();
    }
    let source_clause = source.map_or_else(String::new, |name| format!(" (from \"{name}\")"));
    format!(
        " Verified against the printed proportions{source_clause}: {}.",
        parts.join(", ")
    )
}

/// The printed targets describe the design as it was printed, not as it is after edits.
///
/// `edited_since_load`: an edit has landed since the design was loaded. Not the same as unsaved
/// changes: saving clears those while the figures still describe the printed design.
#[must_use]
pub const fn edited_since_load_caveat(edited_since_load: bool) -> &'static str {
    if edited_since_load {
        " Note: this design has been edited since it was loaded -- these targets \
         may no longer describe the design you are holding."
    } else {
        ""
    }
}

#[cfg(test)]
mod tests;
