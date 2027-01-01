//! Judging a lesson step from state: the web's [`GoalContext`], and the web's reading of a
//! step's stage ("Show Me Where").
//!
//! Pure functions over plain values, so they are tested natively; `editor::guide` reads the
//! window and the app state and passes the numbers in (the page's `editor::guide` module).
//!
//! # The web's tabs, in the lessons' numbers
//!
//! The lessons count views the desktop's way (`Goal::ViewMode`: 0 Solid, 1 Path-Traced, 2 Solid
//! with Path-Traced, 3 Diagram, 4 Ray-Traced, 5 Solid with Ray-Traced) and inspector tabs by
//! number (0 Tier, 1 Preform, 2 Optimize, 3 Cutting Instructions, 4 History, 5 Stone). The browser has three
//! view tabs (0 Render, 1 Solid, 2 Diagram) and the same six inspector tabs. The Render tab stands
//! for view mode 1 or 4, as its QUALITY pill says: Path-Traced is mode 1, Ray-Traced is mode 4.
//!
//! The History tab's view (`UiFact::HistoryView`) is reported for real from
//! `InspectorModel.history-view` while the History tab shows: 0 Steps, 1 Variants, 2 Trials,
//! the desktop's numbering (`VariantsModel.view`).
//!
//! The Optimize tab's view (`UiFact::OptimizeView`) is reported by number as the tab's
//! `OptimizeModel.view-picked` callback numbers it: 0 Search, 1 Tune, 2 Paths.
//!
//! A step that outlines `keep_trial_button` wants the Solid tab: the figures card whose header
//! carries Keep as Trial stands at the left of the Solid picture (`views/edit_figures.slint`).

use pleochroma_cut_core::{Design, ObjectivePreset, PreformSpec, ScheduleMeta};
use pleochroma_editor::{
    guide::{
        Goal, GoalContext, Guide, GuideFacts, GuideStep, HistoryView, InspectorTab, Interface,
        OptimizeView, Stage, StageView, UiFact, goal_met, stage_for,
    },
    optimize_view::parse_optimize_weights,
};

/// The web's Render, Solid and Diagram view tabs (`AppModel.view-tab`).
pub const RENDER_TAB: i32 = 0;
/// See [`RENDER_TAB`].
pub const SOLID_TAB: i32 = 1;
/// See [`RENDER_TAB`].
pub const DIAGRAM_TAB: i32 = 2;

/// What the window shows besides the design, as numbers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiFacts {
    /// The current session's ticked flat tiers. Unknown when no design is open.
    pub multi_selected: Option<std::collections::BTreeSet<usize>>,
    /// The editor's own solve verdict is "solved" and not a problem.
    pub solved_closed: bool,
    /// `AppModel.view-tab`.
    pub view_tab: i32,
    /// `InspectorModel.tab`; when `inspector_collapsed` is set, no tab is reported.
    pub inspector_tab: i32,
    /// `InspectorModel.collapsed`: a folded inspector shows no tab and no History view.
    pub inspector_collapsed: bool,
    /// `RenderModel.engine`: 0 Path-Traced, 1 Ray-Traced.
    pub render_engine: i32,
    /// The solved depth of every tier of the design, parallel to its tiers. Only supplied when
    /// the step's goal compares depths (`Goal::wants_solved_masts`) and the solve is closed.
    pub masts: Option<Vec<f64>>,
    /// The Optimize tab's weights as the AIM FOR choice they equal, when they equal one.
    pub optimize_aim: Option<ObjectivePreset>,
    /// The interface the page shows: `PreferencesModel.simple-mode`, Simple when it is on.
    pub interface: Option<Interface>,
    /// Whether High Contrast is on: `PreferencesModel.high-contrast`.
    pub high_contrast: Option<bool>,
    /// Whether Larger Handles is on: `PreferencesModel.large-handles`.
    pub larger_handles: Option<bool>,
    /// `InspectorModel.history-view` as the history view it numbers
    /// ([`HistoryView::from_index`]).
    pub history_view: Option<HistoryView>,
    /// The Optimize tab's view (`OptimizeModel.view-picked`), as [`optimize_view_of`] reads it:
    /// 0 Search, 1 Tune, 2 Paths.
    pub optimize_view: i32,
    /// Whether the library's search or a filter narrows the list now, as
    /// `pleochroma_web_core::guide_events::library_is_narrowed` says of the current query.
    pub library_narrowed: Option<bool>,
    /// The Rough Planner's rough has a Crystal Axis; `None` while the planner was never opened.
    pub rough_axis_known: Option<bool>,
}

/// The AIM FOR choice the Optimize tab's weight boxes (`windowing`, `extinction`,
/// `tilt_brilliance`) and `yield_weight` equal, or `None` when they match no preset or do not
/// parse.
///
/// The web tab has no tone slider, so tone counts 0, as `build_params` sends it.
#[must_use]
pub fn optimize_aim_of(
    windowing: &str,
    extinction: &str,
    tilt_brilliance: &str,
    yield_weight: f32,
) -> Option<ObjectivePreset> {
    let weights = parse_optimize_weights(
        windowing,
        extinction,
        tilt_brilliance,
        yield_weight,
        0.0,
        false,
    )
    .ok()?;
    ObjectivePreset::matching(&weights)
}

/// The Optimize view the tab's view number `index` names: 0 Search, 1 Tune, 2 Paths; an
/// unknown number is Search.
#[must_use]
pub const fn optimize_view_of(index: i32) -> OptimizeView {
    match index {
        1 => OptimizeView::Tune,
        2 => OptimizeView::Paths,
        _ => OptimizeView::Search,
    }
}

/// The view number of `view`: the inverse of [`optimize_view_of`].
#[must_use]
pub const fn optimize_view_index(view: OptimizeView) -> i32 {
    match view {
        OptimizeView::Search => 0,
        OptimizeView::Tune => 1,
        OptimizeView::Paths => 2,
    }
}

/// Whether the browser's [`UiFacts`] reports `fact`.
///
/// The web reports the History tab's view, the Optimize tab's view, whether the library
/// results are narrowed, whether the Rough Planner's rough has a Crystal Axis, whether the
/// Deep Solve button is usable, the Optimize weights, the interface mode, High Contrast and
/// Larger Handles. Any other fact the web cannot report, so no web lesson waits for it.
#[must_use]
pub const fn web_reports(fact: &UiFact) -> bool {
    matches!(
        fact,
        UiFact::HistoryView(_)
            | UiFact::OptimizeView(_)
            | UiFact::LibraryNarrowed(_)
            | UiFact::RoughAxisKnown(_)
            | UiFact::DeepSolveAvailable(_)
            | UiFact::OptimizeAim(_)
            | UiFact::Interface(_)
            | UiFact::HighContrast(_)
            | UiFact::LargerHandles(_)
    )
}

/// The lessons' view modes the web's view tab `view_tab` stands for. The Render tab stands for
/// the renderer its QUALITY pill chooses (`render_engine`: 0 Path-Traced is mode 1, 1
/// Ray-Traced is mode 4).
#[must_use]
pub const fn view_modes(view_tab: i32, render_engine: i32) -> &'static [i32] {
    match view_tab {
        SOLID_TAB => &[0],
        DIAGRAM_TAB => &[3],
        _ if render_engine == 1 => &[4],
        _ => &[1],
    }
}

/// The browser's tab (Render, Solid, Diagram) that shows the shared view mode `mode`, whichever
/// renderer the Render tab shows.
#[must_use]
pub fn tab_for_view_mode(mode: i32) -> Option<i32> {
    [RENDER_TAB, SOLID_TAB, DIAGRAM_TAB]
        .into_iter()
        .find(|&tab| {
            [0, 1]
                .iter()
                .any(|&engine| view_modes(tab, engine).contains(&mode))
        })
}

/// The renderer the Render tab must show for view mode `mode` to be on screen: 0 Path-Traced
/// for mode 1, 1 Ray-Traced for mode 4, and `None` for a mode that is not the Render tab's.
#[must_use]
pub const fn engine_for_view_mode(mode: i32) -> Option<i32> {
    match mode {
        1 => Some(0),
        4 => Some(1),
        _ => None,
    }
}

/// Whether a goal can be judged with no design open.
///
/// Such a goal reads only events and the tabs. Any other goal is not met without a design:
/// a placeholder design would match a goal such as `Goal::FreshDesign` by accident.
#[must_use]
pub fn is_design_free(goal: &Goal) -> bool {
    match goal {
        Goal::Event(_) | Goal::ViewMode(_) | Goal::InspectorTab(_) => true,
        Goal::All(goals) | Goal::Any(goals) => goals.iter().all(is_design_free),
        _ => false,
    }
}

/// A design to hand [`GoalContext`] when none is open and the goal is [`is_design_free`].
fn placeholder_design() -> Design {
    Design::new(
        PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        ScheduleMeta::standard_round_brilliant(),
        Vec::new(),
    )
}

/// Whether `step`'s goal is met by `design` (when one is open), the UI `facts` and the `events`
/// reported since the step began.
///
/// A reading step (`Goal::Manual`) is never met from state. A goal naming a view mode is met
/// when the window shows that mode: the Render tab is view mode 1 or 4 as its QUALITY pill
/// chooses. A step that asks for the History view is met while the History tab shows that
/// view in an unfolded inspector. A step that waits for the library's list to be narrowed or
/// widened reads [`UiFacts::library_narrowed`], and one that waits for the Rough Planner's
/// rough to have a Crystal Axis reads [`UiFacts::rough_axis_known`].
#[must_use]
pub fn goal_is_met(
    step: &GuideStep,
    design: Option<&Design>,
    facts: &UiFacts,
    events: &[String],
) -> bool {
    let placeholder;
    let design = if let Some(design) = design {
        design
    } else if is_design_free(&step.goal) {
        placeholder = placeholder_design();
        &placeholder
    } else {
        return false;
    };
    view_modes(facts.view_tab, facts.render_engine)
        .iter()
        .any(|&mode| {
            let folded = facts.inspector_collapsed;
            // The History view shows only while the History tab itself shows, in an unfolded
            // inspector.
            let on_history = !folded && facts.inspector_tab == InspectorTab::History.index();
            let reports = GuideFacts {
                multi_selected: facts.multi_selected.clone(),
                view_mode: Some(mode),
                history_view: if on_history { facts.history_view } else { None },
                optimize_view: Some(optimize_view_of(facts.optimize_view)),
                library_narrowed: facts.library_narrowed,
                rough_axis_known: facts.rough_axis_known,
                optimize_aim: facts.optimize_aim,
                interface: facts.interface,
                high_contrast: facts.high_contrast,
                larger_handles: facts.larger_handles,
                ..GuideFacts::UNKNOWN
            };
            let mut ctx = GoalContext::new(design)
                .solved_closed(facts.solved_closed)
                .events(events)
                .inspector_tab(if folded { -1 } else { facts.inspector_tab })
                .facts(&reports);
            if let Some(masts) = facts.masts.as_deref() {
                ctx = ctx.solved_masts(masts);
            }
            goal_met(&step.goal, &ctx)
        })
}

/// Which view tab(s) a step's stage asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewWish {
    /// No preference: the step works in any tab.
    Any,
    /// The Render tab.
    Render,
    /// The Solid tab or the Diagram tab (the desktop's "Edit" view).
    Edit,
    /// The Solid tab.
    Solid,
    /// The Diagram tab.
    Diagram,
}

impl ViewWish {
    /// Whether view tab `tab` is what the step asks for.
    #[must_use]
    pub const fn fits(self, tab: i32) -> bool {
        match self {
            Self::Any => true,
            Self::Render => tab == RENDER_TAB,
            Self::Edit => tab == SOLID_TAB || tab == DIAGRAM_TAB,
            Self::Solid => tab == SOLID_TAB,
            Self::Diagram => tab == DIAGRAM_TAB,
        }
    }

    /// The tab to switch to, or `None` when any tab will do.
    #[must_use]
    pub const fn target(self) -> Option<i32> {
        match self {
            Self::Any => None,
            Self::Render => Some(RENDER_TAB),
            Self::Edit | Self::Solid => Some(SOLID_TAB),
            Self::Diagram => Some(DIAGRAM_TAB),
        }
    }

    /// What the hint says to do.
    const fn action(self) -> &'static str {
        match self {
            Self::Any => "",
            Self::Render => "switch to the Render tab",
            Self::Edit | Self::Solid => "switch to the Solid tab",
            Self::Diagram => "switch to the Diagram tab",
        }
    }
}

/// What a step's stage asks of the window, in the web's terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wanted {
    /// The view tab.
    pub view: ViewWish,
    /// The inspector tab, if the step asks for one.
    pub inspector_tab: Option<InspectorTab>,
    /// Keep the Design's Look on the Optimize tab, when the step's stage says how it stands.
    pub keep_look: Option<bool>,
    /// The History tab view the step's stage starts on, when it names one.
    pub history_view: Option<HistoryView>,
}

/// The inspector tab of a highlight target in the browser, when the shared stage names none:
/// the desktop's Deep Solve button sits in the command bar, the web's in the Optimize tab;
/// the desktop's Stone tab is the side panel's (`parameters_tab`), the web's the inspector's
/// Stone tab.
fn web_inspector_tab_of(target: &str) -> Option<InspectorTab> {
    match target {
        "deep_solve_button" => Some(InspectorTab::Optimize),
        "stone_tab" => Some(InspectorTab::Stone),
        _ => None,
    }
}

/// The view, inspector tab and History view that `stage` of `step` asks for.
///
/// The desktop's library panel, accordion sections, side panel and camera pose have no web
/// counterpart and are ignored. A step outlined on `keep_trial_button` wants the Solid tab
/// whatever its stage says: the figures card with Keep as Trial in its header shows only in
/// the Solid picture.
#[must_use]
pub fn wanted_of(stage: &Stage, step: &GuideStep) -> Wanted {
    let view = if step.highlight_target == "keep_trial_button" {
        ViewWish::Solid
    } else {
        match (stage.view, stage.solid_view_mode) {
            (StageView::Look, _) => ViewWish::Render,
            (StageView::Tiers | StageView::Either, Some(3)) => ViewWish::Diagram,
            (StageView::Tiers | StageView::Either, Some(0)) => ViewWish::Solid,
            (StageView::Tiers, _) => ViewWish::Edit,
            (StageView::Either, _) => ViewWish::Any,
        }
    };
    let inspector_tab = if step.goal.reads_inspector_tab() {
        None
    } else {
        stage
            .inspector_tab
            .or_else(|| web_inspector_tab_of(&step.highlight_target))
    };
    Wanted {
        view,
        inspector_tab,
        keep_look: stage.keep_look,
        history_view: stage.history_view,
    }
}

/// What step `index` of `guide` asks of the window.
#[must_use]
pub fn wanted(guide: &Guide, index: usize) -> Wanted {
    guide.steps.get(index).map_or(
        Wanted {
            view: ViewWish::Any,
            inspector_tab: None,
            keep_look: None,
            history_view: None,
        },
        |step| wanted_of(&stage_for(guide, index), step),
    )
}

/// What the window shows of the stage: the view tab, the inspector tab and whether the dock's
/// inspector is folded away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    /// `AppModel.view-tab`.
    pub view_tab: i32,
    /// `InspectorModel.tab`.
    pub inspector_tab: i32,
    /// `InspectorModel.collapsed`.
    pub inspector_collapsed: bool,
}

/// Joins the things the learner must do, e.g. "Switch to the Solid tab and open the Preform tab".
fn hint(actions: &[String]) -> String {
    let mut text = String::new();
    for (i, action) in actions.iter().enumerate() {
        if i == 0 {
            let mut chars = action.chars();
            if let Some(first) = chars.next() {
                text.extend(first.to_uppercase());
                text.push_str(chars.as_str());
            }
        } else if i + 1 == actions.len() {
            text.push_str(" and ");
            text.push_str(action);
        } else {
            text.push_str(", ");
            text.push_str(action);
        }
    }
    text
}

/// What stands between the window and `wanted`: the hint for "Show Me Where", or `None` when
/// the window already shows what the step asks for.
#[must_use]
pub fn mismatch(wanted: &Wanted, shown: &Shown) -> Option<String> {
    let mut actions: Vec<String> = Vec::new();
    if !wanted.view.fits(shown.view_tab) {
        actions.push(wanted.view.action().to_owned());
    }
    if let Some(tab) = wanted.inspector_tab
        && (shown.inspector_tab != tab.index() || shown.inspector_collapsed)
    {
        actions.push(format!("open the {} tab", tab.label()));
    }
    (!actions.is_empty()).then(|| hint(&actions))
}

/// The tabs "Show Me Where" switches to: the view tab and the inspector tab, each `None` when it
/// is already right.
#[must_use]
pub fn moves(wanted: &Wanted, shown: &Shown) -> (Option<i32>, Option<i32>) {
    let view = if wanted.view.fits(shown.view_tab) {
        None
    } else {
        wanted.view.target()
    };
    let inspector = wanted
        .inspector_tab
        .map(InspectorTab::index)
        .filter(|&tab| shown.inspector_tab != tab);
    (view, inspector)
}

#[cfg(test)]
mod tests;
