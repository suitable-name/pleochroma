//! The result texts and the stage texts: notices, the what-was-tried line,
//! the held-back sentence, the gallery summary and the run line.

use super::{
    NO_DESIGNS_TEXT, NO_PATH_STOPPED_TEXT, NO_PATH_TEXT, SCORED_ON_SERVER_TEXT, SHORT_RESULT_LIMIT,
    STOPPED_BEFORE_DESIGNS_TEXT, STOPPED_EARLY_TEXT, counted, family_title, lower_first,
};
use crate::explore_view::observations::{base_observation_notice, has_measured_base};
use pleochroma_cut_core::explore::{
    ExploreProgress, ExploreResult, ExploreStage, FamilyTried, GateFailureKind, MoveFamily,
    NotTried, ScoredOn, TriedSummary,
};
use std::collections::BTreeSet;

/// The outcome of a short run or a base that could not be rated.
///
/// `None` when three or more paths are shown. Without a measured base, the base's observation
/// notice. A run with no path that tried no design says "No path found. The run was stopped
/// before any design was tried." when it was stopped, else "No path found. No move type could
/// make a design from this one with these options.". A run with no path that tried designs says
/// "No path found before the run was stopped." when it was stopped, else "No path found.". A run
/// of one or two paths starts with "One path found." or "Two paths found."; a stopped run adds
/// "The run was stopped before every move type was finished." and claims nothing about the rest.
/// Otherwise the count of other move types tried follows: nothing when none is left, "The other
/// move type tried yielded no paths." for one, and "The other N of the M move types tried
/// yielded no paths." for several.
#[must_use]
pub fn result_notice(result: &ExploreResult) -> Option<String> {
    if !has_measured_base(result) {
        return Some(base_observation_notice(result.observations.base));
    }
    let shown = result.paths.len();
    if shown >= SHORT_RESULT_LIMIT {
        return None;
    }
    if shown == 0 {
        let text = if result.tried.designs_tried() == 0 {
            if result.stopped_early {
                STOPPED_BEFORE_DESIGNS_TEXT
            } else {
                NO_DESIGNS_TEXT
            }
        } else if result.stopped_early {
            NO_PATH_STOPPED_TEXT
        } else {
            NO_PATH_TEXT
        };
        return Some(text.to_owned());
    }
    let head = if shown == 1 {
        "One path found."
    } else {
        "Two paths found."
    };
    if result.stopped_early {
        return Some(format!(
            "{head} The run was stopped before every move type was finished."
        ));
    }
    let tried = result.tried.families_tried();
    let with_path: BTreeSet<MoveFamily> = result.paths.iter().map(|path| path.family).collect();
    let others = tried.saturating_sub(with_path.len());
    match others {
        0 => Some(head.to_owned()),
        1 => Some(format!(
            "{head} The other move type tried yielded no paths."
        )),
        _ => Some(format!(
            "{head} The other {others} of the {tried} move types tried yielded no paths."
        )),
    }
}

/// The tried-design counts omit empty categories, except for the number of paths shown.
fn counts_text(cut: usize, sensitive: usize, same: usize, worse: usize, shown: usize) -> String {
    let mut parts = Vec::new();
    if cut > 0 {
        parts.push(format!("{cut} could not be cut to meet points"));
    }
    if sensitive > 0 {
        parts.push(format!("{sensitive} too sensitive to cutting error"));
    }
    if same > 0 {
        parts.push(format!("{same} same as an earlier design"));
    }
    if worse > 0 {
        parts.push(format!("{worse} other designs without a path"));
    }
    parts.push(format!("{shown} shown"));
    parts.join(", ")
}

/// The what-was-tried line, which always adds up.
///
/// The remaining designs without a path include candidates without a complete score. A run
/// of several steps also counts stones it met twice.
#[must_use]
pub fn tried_line(result: &ExploreResult) -> String {
    let designs = result.tried.designs_tried();
    if designs == 0 {
        return "No designs were tried.".to_owned();
    }
    let families = &result.tried.families;
    let cut: usize = families.iter().map(FamilyTried::gate_failure_count).sum();
    let sensitive: usize = families.iter().map(|tried| tried.too_sensitive).sum();
    let same: usize = families.iter().map(|tried| tried.same_as_earlier).sum();
    let shown = result.paths.len();
    let worse = designs.saturating_sub(cut + sensitive + same + shown);
    format!(
        "{}, {} tried: {}.",
        counted(result.tried.families_tried(), "move type", "move types"),
        counted(designs, "design", "designs"),
        counts_text(cut, sensitive, same, worse, shown)
    )
}

/// One family of the Advanced fold of the what-was-tried item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriedRowView {
    /// The family's title: "Girdle facets". The row reads "family: text".
    pub family: String,
    /// Whether the family was tried.
    pub tried: bool,
    /// What happened: "20 designs tried: ..." or "not tried, Keep the Outline is on".
    pub text: String,
}

/// Why a family was not tried, in the words of the option behind it.
const fn not_tried_reason(family: MoveFamily, why: NotTried) -> &'static str {
    match why {
        NotTried::OptionOff => match family {
            MoveFamily::Girdle => "Keep the Outline is on",
            MoveFamily::Culet | MoveFamily::Split | MoveFamily::Star | MoveFamily::BreakFacets => {
                "Add Facets is off"
            }
            MoveFamily::Merge | MoveFamily::Remove => "Remove or Merge Tiers is off",
            MoveFamily::Table => "Change the Table and Crown is off",
            MoveFamily::Crown | MoveFamily::Pavilion | MoveFamily::Pair | MoveFamily::Turn => {
                "an option is off"
            }
        },
        NotTried::NotRequested => "this run was limited to other moves",
        NotTried::NotApplicable => "this design has no place for it",
        NotTried::OverBudget => "the run size allows fewer move types",
    }
}

/// The rows of the Advanced fold: the count per move type, and the move types that were not tried
/// with their reason.
#[must_use]
pub fn tried_rows(tried: &TriedSummary) -> Vec<TriedRowView> {
    tried
        .families
        .iter()
        .map(|family| {
            let title = family_title(family.family).to_owned();
            if let Some(why) = family.not_tried {
                return TriedRowView {
                    family: title,
                    tried: false,
                    text: format!("not tried, {}", not_tried_reason(family.family, why)),
                };
            }
            let cut = family.gate_failure_count();
            let same = family.same_as_earlier;
            let worse = family
                .seeds
                .saturating_sub(cut + family.too_sensitive + same + family.shown);
            TriedRowView {
                family: title,
                tried: true,
                text: if family.seeds == 0 {
                    "tried, no designs".to_owned()
                } else {
                    format!(
                        "{} tried: {}",
                        counted(family.seeds, "design", "designs"),
                        counts_text(cut, family.too_sensitive, same, worse, family.shown)
                    )
                },
            }
        })
        .collect()
}

/// The families that meet points held back.
///
/// A move type is held back when none of its seeds passed the gate and at least one failed at step
/// 3 (a floating tier) and at no other step.
#[must_use]
pub fn held_back_families(tried: &TriedSummary) -> Vec<MoveFamily> {
    tried
        .families
        .iter()
        .filter(|family| {
            family.not_tried.is_none()
                && family.seeds > 0
                && family.gate_failure_count() == family.seeds
                && family
                    .gate_failures
                    .iter()
                    .all(|(kind, count)| *count == 0 || *kind == GateFailureKind::MoreFloatingTiers)
        })
        .map(|family| family.family)
        .collect()
}

/// The sentence before the link: "Culet facets and break facets found no meet point."
#[must_use]
pub fn held_back_sentence(families: &[MoveFamily]) -> Option<String> {
    let titles: Vec<String> = families
        .iter()
        .enumerate()
        .map(|(position, family)| {
            let title = family_title(*family);
            if position == 0 {
                title.to_owned()
            } else {
                lower_first(title)
            }
        })
        .collect();
    let (last, rest) = titles.split_last()?;
    let names = if rest.is_empty() {
        last.clone()
    } else {
        format!("{} and {last}", rest.join(", "))
    };
    Some(format!("{names} found no meet point."))
}

/// The summary line of the gallery's header: "8 paths · Standard run · figures under the grading tray".
#[must_use]
pub fn gallery_summary(path_count: usize, size_label: &str, stopped_early: bool) -> String {
    let mut line = format!(
        "{} \u{b7} {size_label} run \u{b7} figures under the grading tray",
        counted(path_count, "path", "paths")
    );
    if stopped_early {
        line.push_str(" \u{b7} ");
        line.push_str(STOPPED_EARLY_TEXT);
    }
    line
}

/// The left text of the footer's second line: where the final scoring ran, or nothing.
#[must_use]
pub const fn scored_on_text(scored_on: &ScoredOn) -> &'static str {
    match scored_on {
        ScoredOn::ThisComputer => "",
        ScoredOn::Worker(_) => SCORED_ON_SERVER_TEXT,
    }
}

/// The counter of the detail page's head: "2 of 8".
#[must_use]
pub fn counter_text(position: usize, total: usize) -> String {
    format!("{position} of {total}")
}

/// The stage text of the run line.
///
/// "Looking at your design", "Trying moves: 86 of 240", "Refining 7 of 24: Culet facets", "Scoring
/// 5 of 24" (or "Scoring on Render Server: 5 of 24"), "Choosing paths". The totals are the run's
/// own. `scoring_on_server` is whether the final scoring runs on the render server. A run of more
/// than one step puts "Step 2 of 3: " before every stage but "Choosing paths".
#[must_use]
pub fn stage_text(progress: &ExploreProgress, scoring_on_server: bool) -> String {
    let text = stage_words(progress, scoring_on_server);
    if progress.steps > 1 && progress.stage != ExploreStage::Choosing {
        format!("Step {} of {}: {text}", progress.step, progress.steps)
    } else {
        text
    }
}

/// The stage text without the step prefix.
fn stage_words(progress: &ExploreProgress, scoring_on_server: bool) -> String {
    let (done, total) = (progress.done, progress.total);
    match progress.stage {
        ExploreStage::Sensing => "Looking at your design".to_owned(),
        ExploreStage::Trying => format!("Trying moves: {done} of {total}"),
        ExploreStage::Refining => progress.family.map_or_else(
            || format!("Refining {done} of {total}"),
            |family| format!("Refining {done} of {total}: {}", family_title(family)),
        ),
        ExploreStage::Scoring if scoring_on_server => {
            format!("Scoring on Render Server: {done} of {total}")
        }
        ExploreStage::Scoring => format!("Scoring {done} of {total}"),
        ExploreStage::Choosing => "Choosing paths".to_owned(),
    }
}
