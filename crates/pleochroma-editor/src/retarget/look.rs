//! The look of a retargeted stone against the design it started from.
//!
//! A Retarget changes the depth of a stone on purpose, so its look is read by two things only:
//! every facet row keeps its share of its zone (crown, pavilion or girdle) within a fifth, and
//! the rows of a zone keep their order of steepness. That is the guard of Optimize's "Keep the
//! Design's Look" ([`LookGuard::DEFAULT`]) without the proportion bounds that mode adds.

use super::{plan::tier_display_names, validity::StoneAnalysis};
use crate::optimize_view::look_lines;
use pleochroma_cut_core::{LookBaseline, LookGuard, LookReport};

/// The guard a retargeted stone's look is read by.
pub const LOOK_GUARD: LookGuard = LookGuard::DEFAULT;

/// The look of the stone of `original`, measured from the solve the analysis holds. `None` when
/// the analysis carries no authored design or the stone has no measurable look.
#[must_use]
pub fn look_baseline(original: &StoneAnalysis) -> Option<LookBaseline> {
    let design = original.authored.as_deref()?;
    LookBaseline::measure_solved(design, &original.solved)
}

/// How the stone of `candidate` compares with the look `baseline`. `None` when the analysis
/// carries no authored design, it has another number of tiers, or the stone does not close.
#[must_use]
pub fn look_report(baseline: &LookBaseline, candidate: &StoneAnalysis) -> Option<LookReport> {
    let design = candidate.authored.as_deref()?;
    baseline.report_for_solved(&LOOK_GUARD, design, &candidate.solved)
}

/// How the stone of `candidate` compares with the look of the stone of `original`.
#[must_use]
pub fn look_between(original: &StoneAnalysis, candidate: &StoneAnalysis) -> Option<LookReport> {
    look_report(&look_baseline(original)?, candidate)
}

/// One sentence for a stone that changes the look, naming the largest changes; `None` for one
/// that keeps every share and the order of the rows.
///
/// The proportions are a Retarget's to change, so a proportion past the bounds of Optimize's
/// keep-look mode is never named here. `names` are the tier names by index.
#[must_use]
pub fn look_warning(report: &LookReport, names: &[String]) -> Option<String> {
    if report.shares_and_order_kept() {
        return None;
    }
    let shares_and_order = LookReport {
        shape_limit: None,
        ..report.clone()
    };
    let lines = look_lines(&shares_and_order, names);
    Some(if lines.is_empty() {
        "The design's look changes.".to_string()
    } else {
        format!("The design's look changes ({}).", lines.join("; "))
    })
}

/// [`look_warning`] with the tier names of the design `original` was analysed from.
#[must_use]
pub fn look_warning_for(report: &LookReport, original: &StoneAnalysis) -> Option<String> {
    let names = original
        .authored
        .as_deref()
        .map_or_else(Vec::new, tier_display_names);
    look_warning(report, &names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::{OrderSwap, ShapeLimitHit, ShapeLimitKind, ShareChange};

    fn names() -> Vec<String> {
        ["C1", "C2", "P1"].map(str::to_string).to_vec()
    }

    fn report(share_ratio: f64, swaps: usize) -> LookReport {
        LookReport {
            kept: false,
            largest_share_change: Some(ShareChange {
                tier: 2,
                before: 0.10,
                after: 0.06,
                ratio: share_ratio,
            }),
            order_swaps: (0..swaps)
                .map(|_| OrderSwap {
                    steeper: 0,
                    shallower: 1,
                    inversion_deg: 0.4,
                })
                .collect(),
            // Past the keep-look bounds of Optimize, as most retargets are.
            shape_limit: Some(ShapeLimitHit {
                kind: ShapeLimitKind::Pavilion,
                change: 0.09,
                limit: 0.05,
            }),
        }
    }

    #[test]
    fn a_stone_that_keeps_shares_and_order_has_no_sentence_whatever_its_depth() {
        assert_eq!(look_warning(&report(0.4, 0), &names()), None);
    }

    #[test]
    fn a_changed_share_and_swapped_rows_are_named_and_the_depth_is_not() {
        assert_eq!(
            look_warning(&report(2.0, 0), &names()).as_deref(),
            Some("The design's look changes (P1: share -40 %).")
        );
        let both = look_warning(&report(2.0, 1), &names()).expect("a changed look");
        assert!(both.contains("Rows reordered: C1 and C2"), "{both}");
        assert!(both.contains("P1: share -40 %"), "{both}");
        assert!(!both.contains("Pavilion"), "{both}");
    }
}
