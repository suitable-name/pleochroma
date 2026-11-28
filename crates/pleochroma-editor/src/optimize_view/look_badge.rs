//! The "look kept / look changed" badge of a candidate row and the texts around the "Keep the
//! Design's Look" switch.
//!
//! A free run (the switch off) asks the optimizer for a [`LookReport`] per candidate; this module
//! turns a report into a short label and a tooltip that names the largest changes.

use super::ranking::CandidateLine;
use pleochroma_cut_core::{
    Design, LookReport, OptimizeResult, ShapeLimitHit, ShapeLimitKind,
    optimize::look::EQUAL_ANGLE_DEG,
};

/// The switch's label, on every front end.
pub const KEEP_LOOK_LABEL: &str = "Keep the Design's Look";

/// The switch's tooltip.
pub const KEEP_LOOK_TOOLTIP: &str = "Fine-tunes the angles only. Every facet keeps its place and its size within a fifth, the rows keep their order, and the table, crown and pavilion stay close to the design. Turn this off to let Optimize reshape the design.";

/// The badge text of a candidate that keeps the look.
pub const LOOK_KEPT: &str = "Look kept";

/// The badge text of a candidate that changes the look.
pub const LOOK_CHANGED: &str = "Look changed";

/// The tooltip of a kept look.
pub const LOOK_KEPT_TOOLTIP: &str =
    "Every facet keeps its share within a fifth and the rows keep their order.";

/// The most lines a changed look's tooltip lists.
const MAX_LOOK_LINES: usize = 3;

/// The badge of one candidate row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LookBadge {
    /// Whether the candidate keeps the design's look.
    pub kept: bool,
    /// [`LOOK_KEPT`] or [`LOOK_CHANGED`].
    pub label: String,
    /// [`LOOK_KEPT_TOOLTIP`], or the lines of [`look_lines`] joined with newlines.
    pub tooltip: String,
}

/// `value` with its sign and `decimals` decimals; a value that rounds to zero reads `+0`.
fn signed(value: f64, decimals: usize) -> String {
    let text = format!("{value:+.decimals$}");
    if text
        .trim_start_matches(['+', '-'])
        .chars()
        .all(|digit| digit == '0' || digit == '.')
    {
        text.replacen('-', "+", 1)
    } else {
        text
    }
}

/// The name of tier `index`, or `tier {n}` when `names` has none.
fn tier_label(names: &[String], index: usize) -> String {
    names
        .get(index)
        .filter(|name| !name.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| format!("tier {}", index + 1))
}

/// The line of a proportion that moved past its bound.
fn shape_line(hit: &ShapeLimitHit) -> String {
    let change = hit.change;
    match hit.kind {
        ShapeLimitKind::Table => format!("Table {} points", signed(change, 0)),
        ShapeLimitKind::Crown => {
            format!("Crown height {} % of width", signed(change * 100.0, 1))
        }
        ShapeLimitKind::Pavilion => {
            format!("Pavilion depth {} % of width", signed(change * 100.0, 1))
        }
        ShapeLimitKind::Girdle => format!("Girdle {} % of width", signed(change * 100.0, 1)),
        ShapeLimitKind::Aspect => format!("Length/width ratio {}", signed(change, 2)),
        ShapeLimitKind::MeetMovement => {
            format!("Meets moved {:.0} % of the stone", change.abs() * 100.0)
        }
    }
}

/// The tooltip lines of a changed look, the most severe first, at most three.
///
/// Severity of a line:
/// - a share: its `ratio`, listed only when it is above 1;
/// - a swapped pair of rows: `1 + inversion_deg / EQUAL_ANGLE_DEG`;
/// - a proportion: `|change| / limit`.
///
/// `names` are the tier names by index; a tier without one reads `tier {n}`.
#[must_use]
pub fn look_lines(report: &LookReport, names: &[String]) -> Vec<String> {
    let mut lines: Vec<(f64, String)> = Vec::new();
    if let Some(share) = report
        .largest_share_change
        .filter(|share| share.ratio > 1.0)
    {
        lines.push((
            share.ratio,
            format!(
                "{}: share {} %",
                tier_label(names, share.tier),
                signed(share.relative() * 100.0, 0)
            ),
        ));
    }
    for swap in &report.order_swaps {
        lines.push((
            1.0 + swap.inversion_deg / EQUAL_ANGLE_DEG,
            format!(
                "Rows reordered: {} and {}",
                tier_label(names, swap.steeper),
                tier_label(names, swap.shallower)
            ),
        ));
    }
    if let Some(hit) = &report.shape_limit {
        let severity = if hit.limit > 0.0 {
            hit.change.abs() / hit.limit
        } else {
            f64::INFINITY
        };
        lines.push((severity, shape_line(hit)));
    }
    lines.sort_by(|a, b| b.0.total_cmp(&a.0));
    lines
        .into_iter()
        .take(MAX_LOOK_LINES)
        .map(|(_, line)| line)
        .collect()
}

/// The badge for `report`: "Look kept" with its fixed tooltip, or "Look changed" with the
/// largest changes as the tooltip.
#[must_use]
pub fn look_badge(report: &LookReport, names: &[String]) -> LookBadge {
    if report.kept {
        LookBadge {
            kept: true,
            label: LOOK_KEPT.to_string(),
            tooltip: LOOK_KEPT_TOOLTIP.to_string(),
        }
    } else {
        LookBadge {
            kept: false,
            label: LOOK_CHANGED.to_string(),
            tooltip: look_lines(report, names).join("\n"),
        }
    }
}

/// Fills [`CandidateLine::look`] of each line from the look report of the candidate at the same
/// position in `result.candidates`.
///
/// `lines` are the rows of `candidate_lines(result)`, without the starting stone's row. A
/// candidate without a report (a keep-look run, or one that did not ask for badges) leaves its
/// row's badge `None`. Tier names come from `design`.
pub fn attach_look_badges(lines: &mut [CandidateLine], result: &OptimizeResult, design: &Design) {
    if result
        .candidates
        .iter()
        .all(|candidate| candidate.look.is_none())
    {
        return;
    }
    let names = crate::retarget::plan::tier_display_names(design);
    for (line, candidate) in lines.iter_mut().zip(&result.candidates) {
        line.look = candidate
            .look
            .as_ref()
            .map(|report| look_badge(report, &names));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::{OrderSwap, ShareChange};

    fn names() -> Vec<String> {
        ["C1", "C2", "P1", "P2"].map(str::to_string).to_vec()
    }

    fn report() -> LookReport {
        LookReport {
            kept: false,
            largest_share_change: None,
            order_swaps: Vec::new(),
            shape_limit: None,
        }
    }

    fn share(tier: usize, before: f64, after: f64, ratio: f64) -> ShareChange {
        ShareChange {
            tier,
            before,
            after,
            ratio,
        }
    }

    #[test]
    fn a_share_line_has_its_sign_and_is_rounded() {
        let mut grew = report();
        grew.largest_share_change = Some(share(1, 0.10, 0.1462, 2.3));
        assert_eq!(look_lines(&grew, &names()), vec!["C2: share +46 %"]);
        let mut shrank = report();
        shrank.largest_share_change = Some(share(2, 0.10, 0.0786, 1.1));
        assert_eq!(look_lines(&shrank, &names()), vec!["P1: share -21 %"]);
    }

    #[test]
    fn a_share_within_its_allowance_has_no_line() {
        let mut within = report();
        within.largest_share_change = Some(share(0, 0.10, 0.11, 0.5));
        assert!(
            look_lines(&within, &names()).is_empty(),
            "a share inside its allowance is not listed"
        );
    }

    #[test]
    fn a_tier_without_a_name_reads_tier_and_its_number() {
        let mut swapped = report();
        swapped.order_swaps = vec![OrderSwap {
            steeper: 7,
            shallower: 1,
            inversion_deg: 0.4,
        }];
        assert_eq!(
            look_lines(&swapped, &names()),
            vec!["Rows reordered: tier 8 and C2"]
        );
    }

    #[test]
    fn the_lines_are_sorted_by_severity_and_capped_at_three() {
        let mut changed = report();
        // Severity 1.5.
        changed.largest_share_change = Some(share(0, 0.10, 0.13, 1.5));
        // Severities 1 + 0.1 / 0.05 = 3 and 1 + 0.5 / 0.05 = 11.
        changed.order_swaps = vec![
            OrderSwap {
                steeper: 2,
                shallower: 3,
                inversion_deg: 0.1,
            },
            OrderSwap {
                steeper: 0,
                shallower: 1,
                inversion_deg: 0.5,
            },
        ];
        // Severity 9 / 5 = 1.8.
        changed.shape_limit = Some(ShapeLimitHit {
            kind: ShapeLimitKind::Table,
            change: 9.0,
            limit: 5.0,
        });
        assert_eq!(
            look_lines(&changed, &names()),
            vec![
                "Rows reordered: C1 and C2",
                "Rows reordered: P1 and P2",
                "Table +9 points",
            ],
            "four lines exist, the share (1.5) is the mildest and is dropped"
        );
    }

    #[test]
    fn the_proportion_lines_read_in_the_units_of_the_plan() {
        let line = |kind, change, limit| {
            let mut one = report();
            one.shape_limit = Some(ShapeLimitHit {
                kind,
                change,
                limit,
            });
            look_lines(&one, &names())
        };
        assert_eq!(
            line(ShapeLimitKind::Crown, 0.061, 0.05),
            vec!["Crown height +6.1 % of width"]
        );
        assert_eq!(
            line(ShapeLimitKind::Pavilion, -0.061, 0.05),
            vec!["Pavilion depth -6.1 % of width"]
        );
        assert_eq!(
            line(ShapeLimitKind::Girdle, 0.023, 0.02),
            vec!["Girdle +2.3 % of width"]
        );
        assert_eq!(
            line(ShapeLimitKind::Aspect, 0.08, 0.05),
            vec!["Length/width ratio +0.08"]
        );
        assert_eq!(
            line(ShapeLimitKind::MeetMovement, 0.08, 0.05),
            vec!["Meets moved 8 % of the stone"]
        );
    }

    #[test]
    fn the_badge_is_fixed_when_kept_and_lists_the_lines_when_changed() {
        let kept = LookReport {
            kept: true,
            ..report()
        };
        assert_eq!(
            look_badge(&kept, &names()),
            LookBadge {
                kept: true,
                label: LOOK_KEPT.to_string(),
                tooltip: LOOK_KEPT_TOOLTIP.to_string(),
            }
        );
        let mut changed = report();
        changed.largest_share_change = Some(share(0, 0.10, 0.15, 2.5));
        changed.shape_limit = Some(ShapeLimitHit {
            kind: ShapeLimitKind::Table,
            change: 9.0,
            limit: 5.0,
        });
        let badge = look_badge(&changed, &names());
        assert!(!badge.kept);
        assert_eq!(badge.label, LOOK_CHANGED);
        assert_eq!(badge.tooltip, "C1: share +50 %\nTable +9 points");
    }
}
