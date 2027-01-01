//! The decisions of the Tune hub as plain functions: whether the view can be seen, and what to
//! do about its small sweep.

use pleochroma_editor::guide::InspectorTab;

/// Where the Tune view is, as far as the window can tell.
#[derive(Debug, Clone, Copy)]
pub(super) struct Place {
    /// `TuneModel.chosen`: Tune is what the Optimize tab shows.
    pub(super) chosen: bool,
    /// The window's `active_tab`; 0 is the Design place.
    pub(super) active_tab: i32,
    /// `EditorModel.pane_shown`: 0 the picture, 1 the side panel, -1 both.
    pub(super) pane_shown: i32,
    /// `ParametersModel.open`: the side panel is not folded to its rail.
    pub(super) panel_open: bool,
    /// `EditorModel.inspector_tab`.
    pub(super) inspector_tab: i32,
    /// `EditorModel.inspector_collapsed`.
    pub(super) collapsed: bool,
    /// `ParametersModel.panel_tab`: the side panel's open tab.
    pub(super) panel_tab: i32,
    /// `ViewportModel.view_owner`: 2 a library design, 3 a job, for which the panel lists the
    /// library's tiers.
    pub(super) view_owner: i32,
}

/// Whether the Tune view of `place` is on screen. A panel that shows alone cannot be folded,
/// so `panel_open` counts only when the picture and the panel both show.
pub(super) const fn tune_visible(place: Place) -> bool {
    let panel_there = match place.pane_shown {
        1 => true,
        -1 => place.panel_open,
        _ => false,
    };
    place.chosen
        && place.active_tab == 0
        && panel_there
        && place.inspector_tab == InspectorTab::Optimize.index()
        && !place.collapsed
        && place.panel_tab == 0
        && !matches!(place.view_owner, 2 | 3)
}

/// Whether the chart on show is the chart of the design now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Chart {
    /// Drawn from the basis now.
    Fresh,
    /// No chart, or one of another basis.
    Due,
}

/// What the timer does about the small sweep.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum SweepStep {
    /// Leave things as they are.
    Nothing,
    /// Drop the running sweep of another basis; the new one starts at the next look.
    DropOld,
    /// Start a sweep of the basis now.
    Start,
}

/// `running`: `None` no sweep runs, `Some(true)` one of this basis, `Some(false)` one of
/// another. `refused`: this basis cannot be swept. `settled`: the design stayed still long
/// enough, or no chart is on show. `may_try`: no refused thread is waiting and no ticket of an
/// ended sweep is left.
pub(super) const fn sweep_step(
    chart: Chart,
    running: Option<bool>,
    refused: bool,
    settled: bool,
    may_try: bool,
) -> SweepStep {
    if matches!(chart, Chart::Fresh)
        || refused
        || matches!(running, Some(true))
        || !settled
        || !may_try
    {
        SweepStep::Nothing
    } else if running.is_some() {
        SweepStep::DropOld
    } else {
        SweepStep::Start
    }
}
