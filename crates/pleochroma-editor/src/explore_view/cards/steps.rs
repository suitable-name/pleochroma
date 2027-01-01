//! The Steps section of a path's detail page: one row per step and what that step changed.

use super::{ChipView, chip_from};
use crate::{
    explore_view::{
        figures::{FigureSpec, best_gain, brilliance_spec, rated_tilt_spec, target_figure},
        text::{fired, move_phrase, upper_first},
    },
    live_deltas::DeltaTone,
};
use pleochroma_cut_core::explore::{ExploreResult, Path, PathFigures, Region, WeaknessKind};

/// One row of the detail page's Steps section: a step of a path and what it changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRowView {
    /// The step's number within the path, from 1.
    pub number: u32,
    /// The move as a phrase with a capital: "Smaller table".
    pub phrase: String,
    /// What this step changed: the figure the path addresses (or the figure the step improved
    /// most when the addressed weakness did not fire on the base), then brilliance or the rated
    /// tilt when that one got worse. Empty when a step has no figures.
    pub chips: Vec<ChipView>,
    /// Whether this is the path's own last step.
    pub last: bool,
}

/// The chips of one step: the addressed figure at the fired region (else the figure the step
/// improved most) and the first of brilliance and the rated tilt that got worse, each against
/// the design before the step.
fn step_chips(
    kind: WeaknessKind,
    fired_region: Option<Region>,
    before: &PathFigures,
    after: &PathFigures,
) -> Vec<ChipView> {
    let mut specs: Vec<FigureSpec> = Vec::new();
    match fired_region {
        Some(region) => specs.extend(target_figure(kind, region, before, after)),
        None => specs.extend(best_gain(before, after)),
    }
    let worse = [
        brilliance_spec(before, after),
        rated_tilt_spec(before, after),
    ]
    .into_iter()
    .flatten()
    .find(|spec| spec.tone() == DeltaTone::Worse);
    if let Some(spec) = worse
        && !specs.iter().any(|shown| shown.label == spec.label)
    {
        specs.push(spec);
    }
    specs.iter().map(|spec| chip_from(spec, true)).collect()
}

/// The rows of the Steps section of `path`: one per step of this run, in order.
///
/// Each row's chips compare the step's figures with those of the step before (the first step with
/// the base's), so a row shows what that step changed. A step without figures has no chips.
#[must_use]
pub fn step_rows(result: &ExploreResult, path: &Path) -> Vec<StepRowView> {
    let fired_region = fired(&result.weaknesses, path.addresses).map(|weakness| weakness.region);
    let mut before = Some(&path.base_figures);
    let mut rows = Vec::with_capacity(path.steps.len());
    for (index, step) in path.steps.iter().enumerate() {
        let after = step.figures.as_ref();
        let chips = before.zip(after).map_or_else(Vec::new, |(was, now)| {
            step_chips(path.addresses, fired_region, was, now)
        });
        before = after;
        rows.push(StepRowView {
            number: u32::try_from(index + 1).unwrap_or(u32::MAX),
            phrase: upper_first(&move_phrase(&step.params)),
            chips,
            last: index + 1 == path.steps.len(),
        });
    }
    rows
}
