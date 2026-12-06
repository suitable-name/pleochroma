//! The view data of `pleochroma_editor::explore_view` as the Slint structs of `PathsModel`.
//!
//! Each function maps one view type field by field. No sentence is built here: the strings arrive
//! finished. The only thing computed is `PathsChip::direction`, which Slint cannot read off the
//! text of the change.

use crate::{
    PathsBadge, PathsBaseTile, PathsCard, PathsChip, PathsFigureGroup, PathsFigureRow,
    PathsRegionBar, PathsRegionSplit, PathsSheetRow, PathsStepRow, PathsTriedRow, PathsWeaknessRow,
};
use pleochroma_cut_core::explore::{
    BaseSummary, EXPLORE_MODEL_VERSION, ExploreResult, GirdleState, ScoredOn, SenseResult,
    TriedSummary,
};
use pleochroma_editor::explore_view::{
    BadgeView, BaseTileView, CardView, ChipView, FigureGroupView, FigureRowView, RegionBarView,
    RegionSplit, SheetChangeRowView, StepRowView, TriedRowView, WeaknessRowView,
};
use slint::{ModelRc, SharedString, VecModel};

/// The model of `items`.
fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// The arrow of a chip: 1 when the value went up, -1 when it went down, 0 for "same" and for the
/// tile of the base design, which has no change.
#[must_use]
pub(super) fn direction_of(change: &str) -> i32 {
    match change.chars().next() {
        Some('+') => 1,
        Some('\u{2212}' | '-') => -1,
        _ => 0,
    }
}

/// A count as the model's `int`.
fn count(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// One chip.
#[must_use]
pub(super) fn chip(view: &ChipView) -> PathsChip {
    PathsChip {
        label: SharedString::from(view.label.as_str()),
        value: SharedString::from(view.value.as_str()),
        change: SharedString::from(view.change.as_str()),
        text: SharedString::from(view.text.as_str()),
        tone: view.tone.code(),
        direction: direction_of(&view.change),
        tooltip: SharedString::from(view.tooltip.as_str()),
    }
}

/// One badge.
#[must_use]
pub(super) fn badge(view: &BadgeView) -> PathsBadge {
    PathsBadge {
        text: SharedString::from(view.text.as_str()),
        tone: view.tone.code(),
        tooltip: SharedString::from(view.tooltip.as_str()),
    }
}

/// One path card.
#[must_use]
pub(super) fn card(view: &CardView) -> PathsCard {
    PathsCard {
        id: count(view.id),
        title: SharedString::from(view.title.as_str()),
        addresses: SharedString::from(view.addresses.as_str()),
        sentence: SharedString::from(view.sentence.as_str()),
        status_line: SharedString::from(view.status_line.as_str()),
        badges: model(view.badges.iter().map(badge).collect()),
        chips: model(view.chips.iter().map(chip).collect()),
        angles_only: view.angles_only,
        has_warning: view.has_warning,
        rocked_axis: count(view.rocked_axis),
        rocked_tilt_deg: view.rocked_tilt_deg,
        steps: count(view.steps),
    }
}

/// One step of a path of several steps.
#[must_use]
pub(super) fn step_row(view: &StepRowView) -> PathsStepRow {
    PathsStepRow {
        number: count(view.number),
        phrase: SharedString::from(view.phrase.as_str()),
        chips: model(view.chips.iter().map(chip).collect()),
        last: view.last,
    }
}

/// The "Your design now" tile.
#[must_use]
pub(super) fn base_tile(view: &BaseTileView) -> PathsBaseTile {
    PathsBaseTile {
        title: SharedString::from(view.title.as_str()),
        chips: model(view.chips.iter().map(chip).collect()),
        rocked_axis: count(view.rocked_axis),
        rocked_tilt_deg: view.rocked_tilt_deg,
    }
}

/// One row of "What the app sees".
#[must_use]
pub(super) fn weakness_row(view: &WeaknessRowView) -> PathsWeaknessRow {
    PathsWeaknessRow {
        code: SharedString::from(view.code.as_str()),
        sentence: SharedString::from(view.sentence.as_str()),
        tooltip: SharedString::from(view.tooltip.as_str()),
        severity: view.severity,
        reported_only: view.reported_only,
        link: SharedString::from(view.link.as_str()),
        layer: view.layer.code(),
    }
}

/// One row of the what-was-tried fold.
#[must_use]
pub(super) fn tried_row(view: &TriedRowView) -> PathsTriedRow {
    PathsTriedRow {
        family: SharedString::from(view.family.as_str()),
        tried: view.tried,
        text: SharedString::from(view.text.as_str()),
    }
}

/// One row of a figure group.
#[must_use]
pub(super) fn figure_row(view: &FigureRowView) -> PathsFigureRow {
    PathsFigureRow {
        label: SharedString::from(view.label.as_str()),
        base: SharedString::from(view.base.as_str()),
        path: SharedString::from(view.path.as_str()),
        change: SharedString::from(view.change.as_str()),
        tone: view.tone.code(),
        tooltip: SharedString::from(view.tooltip.as_str()),
    }
}

/// One group of the Figures section.
#[must_use]
pub(super) fn figure_group(view: &FigureGroupView) -> PathsFigureGroup {
    PathsFigureGroup {
        title: SharedString::from(view.title.as_str()),
        note: SharedString::from(view.note.as_str()),
        measuring: view.measuring,
        rows: model(view.rows.iter().map(figure_row).collect()),
    }
}

/// The three shares of a region bar.
#[must_use]
const fn region_split(split: &RegionSplit) -> PathsRegionSplit {
    PathsRegionSplit {
        bright: split.bright,
        reflection: split.reflection,
        dark: split.dark,
    }
}

/// One region's pair of bars.
#[must_use]
pub(super) fn region_bar(view: &RegionBarView) -> PathsRegionBar {
    PathsRegionBar {
        region: SharedString::from(view.region),
        base: region_split(&view.base),
        path: region_split(&view.path),
    }
}

/// One row of "What changes on the sheet".
#[must_use]
pub(super) fn sheet_row(view: &SheetChangeRowView) -> PathsSheetRow {
    PathsSheetRow {
        tag: SharedString::from(view.tag.label()),
        order: count(view.order),
        code: SharedString::from(view.code.as_str()),
        name: SharedString::from(view.name.as_str()),
        from: SharedString::from(view.from.as_str()),
        to: SharedString::from(view.to.as_str()),
        meets: SharedString::from(view.meets.as_str()),
    }
}

/// A model of mapped items, for the properties that take `[T]`.
#[must_use]
pub(super) fn model_of<S, T: Clone + 'static>(items: &[S], map: fn(&S) -> T) -> ModelRc<T> {
    model(items.iter().map(map).collect())
}

/// A result with the base and no path, made from a sensing alone: what the "Your design now" tile
/// and the weakness rows need at the end of stage 1, before any path exists.
#[must_use]
pub(super) fn base_only_result(sense: &SenseResult, tilt_rating_range_deg: u16) -> ExploreResult {
    let shape = sense.inputs.figures.shape;
    ExploreResult {
        base: BaseSummary {
            figures: sense.inputs.figures.clone(),
            floating: Vec::new(),
            girdle: GirdleState::None,
            tier_count: shape.tier_count,
            facet_count: shape.facet_count,
        },
        weaknesses: sense.weaknesses.clone(),
        paths: Vec::new(),
        tried: TriedSummary::default(),
        stopped_early: false,
        model_version: EXPLORE_MODEL_VERSION,
        tilt_rating_range_deg,
        scored_on: ScoredOn::ThisComputer,
    }
}
