//! The stage of a guided tutorial step: the view, panels, inspector tabs and camera focus.
//!
//! Pure data and derivation rules, with no UI dependencies. The camera focus is derived in
//! the sibling `stage_focus` module.

use super::{
    Goal, Guide, GuideStep, HistoryView, InspectorTab, OptimizeView, Perform, UiFact,
    perform::command_edits_design, stage_focus::derive_focus, valid_view_mode,
};

/// What the Design place shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageView {
    /// The Design place with the Tiers tab of the side panel and the editor's own design on the
    /// picture.
    Tiers,
    /// The Design place with a look tab of the side panel (Stone unless the step names another).
    Look,
    /// Either; keeps the previous step's view.
    Either,
}

/// The design library panel state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryPanel {
    /// Collapsed to the rail.
    Hidden,
    /// Open and showing the list.
    Shown,
    /// Keep whatever state was on screen.
    Keep,
}

/// Where the camera aims.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraFocus {
    /// Canonical reset pose (0.60, 0.45).
    Whole,
    /// Crown-side view (0.60, 0.55).
    Crown,
    /// Pavilion-side view (0.60, -0.50).
    Pavilion,
    /// Girdle edge-on view (0.60, 0.08).
    Girdle,
    /// Looking straight down on the table (0.60, 1.10).
    Top,
    /// Keep the current pose.
    Keep,
}

impl CameraFocus {
    /// Yaw and pitch in radians.
    #[must_use]
    pub const fn pose(self) -> Option<(f32, f32)> {
        match self {
            Self::Whole => Some((0.60, 0.45)),
            Self::Crown => Some((0.60, 0.55)),
            Self::Pavilion => Some((0.60, -0.50)),
            Self::Girdle => Some((0.60, 0.08)),
            Self::Top => Some((0.60, 1.10)),
            Self::Keep => None,
        }
    }
}

/// The UI staging required for a tutorial step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stage {
    /// What the Design place shows (Tiers, Look, Either).
    pub view: StageView,
    /// Whether the library list should be shown, hidden, or kept.
    pub library: LibraryPanel,
    /// The inspector tab. Leave the current tab open for `None`.
    pub inspector_tab: Option<InspectorTab>,
    /// The History view a step starts from; a step that waits for a History view starts from
    /// Steps.
    pub history_view: Option<HistoryView>,
    /// The Optimize view a step starts from; a step that waits for an Optimize view starts from
    /// Search.
    pub optimize_view: Option<OptimizeView>,
    /// The Optimize tab's Keep the Design's Look switch, when the step's text says how it
    /// stands; `None` leaves the switch as it is.
    pub keep_look: Option<bool>,
    /// Whether the tier table section in the inspector should be expanded.
    pub expand_tier_table: bool,
    /// Whether the design settings section in the inspector should be expanded.
    pub expand_settings: bool,
    /// Look tab of the side panel (`stone`, `lighting`, `render_output`).
    pub parameters_tab: Option<&'static str>,
    /// The view mode a step starts from (0 Solid, 1 Path, 2 Solid+Path, 3 Diagram, 4 Ray,
    /// 5 Solid+Ray); a step that waits for a view mode starts from Solid.
    pub solid_view_mode: Option<i32>,
    /// Camera focus target.
    pub focus: CameraFocus,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            view: StageView::Either,
            library: LibraryPanel::Keep,
            inspector_tab: None,
            history_view: None,
            optimize_view: None,
            keep_look: None,
            expand_tier_table: false,
            expand_settings: false,
            parameters_tab: None,
            solid_view_mode: None,
            focus: CameraFocus::Keep,
        }
    }
}

/// Per-guide override values.
#[derive(Clone, Copy, Debug, Default)]
pub struct StageOverride {
    /// Overrides [`Stage::view`]; `None` keeps the derived view.
    pub view: Option<StageView>,
    /// Overrides [`Stage::library`]; `None` keeps the derived library panel.
    pub library: Option<LibraryPanel>,
    /// Overrides [`Stage::inspector_tab`]; `None` leaves the choice to the next staging rule.
    pub inspector_tab: Option<InspectorTab>,
    /// Overrides [`Stage::expand_tier_table`]; `None` keeps the derived state.
    pub expand_tier_table: Option<bool>,
    /// Overrides [`Stage::expand_settings`]; `None` keeps the derived state.
    pub expand_settings: Option<bool>,
    /// Overrides [`Stage::parameters_tab`]; `None` keeps the derived tab.
    pub parameters_tab: Option<&'static str>,
    /// Overrides [`Stage::solid_view_mode`]; an invalid mode is ignored. A mode set here wins
    /// over the Solid a view-mode goal stages.
    pub solid_view_mode: Option<i32>,
    /// Overrides [`Stage::keep_look`]; `None` keeps the derived switch.
    pub keep_look: Option<bool>,
    /// Overrides [`Stage::focus`]; `None` keeps the derived focus.
    pub focus: Option<CameraFocus>,
}

impl StageOverride {
    /// An empty override with no fields set.
    pub const EMPTY: Self = Self {
        view: None,
        library: None,
        inspector_tab: None,
        expand_tier_table: None,
        expand_settings: None,
        parameters_tab: None,
        solid_view_mode: None,
        keep_look: None,
        focus: None,
    };

    /// Override setting only `view`.
    #[must_use]
    pub const fn view(v: StageView) -> Self {
        Self {
            view: Some(v),
            ..Self::EMPTY
        }
    }

    /// Override setting only `library`.
    #[must_use]
    pub const fn library(l: LibraryPanel) -> Self {
        Self {
            library: Some(l),
            ..Self::EMPTY
        }
    }

    /// Override setting both `view` and `library`.
    #[must_use]
    pub const fn view_and_library(v: StageView, l: LibraryPanel) -> Self {
        Self {
            view: Some(v),
            library: Some(l),
            ..Self::EMPTY
        }
    }
}

const fn ov_view(v: StageView) -> StageOverride {
    StageOverride::view(v)
}

const fn ov_both(v: StageView, l: LibraryPanel) -> StageOverride {
    StageOverride::view_and_library(v, l)
}

const fn ov_library(l: LibraryPanel) -> StageOverride {
    StageOverride::library(l)
}

const fn ov_keep_look(keep: bool) -> StageOverride {
    StageOverride {
        keep_look: Some(keep),
        ..StageOverride::EMPTY
    }
}
/// Per-guide override table entries.
///
/// Order: specific step title overrides first, then guide-wide (`None`) overrides.
#[rustfmt::skip]
pub const OVERRIDES: &[(&str, Option<&str>, StageOverride)] = &[
    // Taught with the Tiers tab, with the library kept open: the File command bar of the export
    // step stays visible, and the opened design's tiers show in the Tiers tab beside the list.
    ("library-import", Some("Make a file to import"), ov_both(StageView::Tiers, LibraryPanel::Shown)),
    ("library-load-design", Some("Open a design"), ov_both(StageView::Tiers, LibraryPanel::Shown)),
    // library-* guides show the library open throughout.
    ("library-import", None, ov_both(StageView::Either, LibraryPanel::Shown)),
    ("library-search", None, ov_both(StageView::Either, LibraryPanel::Shown)),
    ("library-filters", None, ov_both(StageView::Either, LibraryPanel::Shown)),
    ("library-load-design", None, ov_both(StageView::Either, LibraryPanel::Shown)),
    ("library-rough-planner", None, ov_both(StageView::Either, LibraryPanel::Shown)),
    ("library-planner-model-rough", None, ov_both(StageView::Either, LibraryPanel::Shown)),
    ("library-planner-results", None, ov_both(StageView::Either, LibraryPanel::Shown)),
    ("library-planner-saved-plans", None, ov_both(StageView::Either, LibraryPanel::Shown)),
    ("library-planner-open-in-editor", None, ov_both(StageView::Either, LibraryPanel::Shown)),
    ("planning-override-orientation", None, ov_both(StageView::Either, LibraryPanel::Shown)),
    // The last step of the traced-picture lesson sends the learner back to the Tiers tab; every
    // other step of the lesson shows a look tab.
    ("viewing-live-render", Some("Back to the Tiers tab"), ov_view(StageView::Tiers)),
    ("viewing-live-render", None, ov_view(StageView::Look)),
    // The lighting lesson takes place in the Lighting tab.
    ("viewing-design-lighting", None, ov_view(StageView::Look)),
    // The render jobs lessons use the picture's Export menu and the Render Jobs window.
    ("output-render-jobs", None, ov_view(StageView::Look)),
    ("output-render-jobs-queue", None, ov_view(StageView::Look)),
    // Preference and dialog guides keep the library panel as it is and pin no view: a step's
    // highlight target still sets the view for the control it names.
    ("prefs-interface-mode", None, ov_library(LibraryPanel::Keep)),
    ("prefs-high-contrast", None, ov_library(LibraryPanel::Keep)),
    ("prefs-interface-scale", None, ov_library(LibraryPanel::Keep)),
    ("prefs-larger-handles", None, ov_library(LibraryPanel::Keep)),
    ("app-help-viewer", None, ov_library(LibraryPanel::Keep)),
    ("app-glossary", None, ov_library(LibraryPanel::Keep)),
    // The Optimize lesson's "Look at what may change" step says Keep the Design's Look stays off
    // for the lesson's search.
    ("optimizing-optimize", Some("Look at what may change"), ov_keep_look(false)),
];

/// The stage of step `index` of `guide`.
#[must_use]
pub fn stage_for(guide: &Guide, index: usize) -> Stage {
    let Some(step) = guide.steps.get(index) else {
        return Stage::default();
    };
    stage_with_overrides(&guide.id, step, OVERRIDES)
}

pub(super) fn stage_with_overrides(
    guide_id: &str,
    step: &GuideStep,
    overrides: &[(&str, Option<&str>, StageOverride)],
) -> Stage {
    let mut plan = StagePlan::default();
    for title in [Some(step.title.as_str()), None] {
        if let Some(&(_, _, settings)) = overrides
            .iter()
            .find(|&&(id, target, _)| id == guide_id && target == title)
        {
            plan.apply_override(settings);
        }
    }

    plan.apply_highlight_target(&step.highlight_target);
    let mut requested_tabs = Vec::new();
    plan.apply_goal(&step.goal, &mut requested_tabs);
    if !requested_tabs.is_empty() {
        plan.inspector_tab = starting_tab(&requested_tabs);
    }
    match &step.perform {
        // The director films a direct switch. A sequence starts from the goal's stage.
        Some(Perform::InspectorTab(_)) => {
            let _ = plan.view.get_or_insert(StageView::Tiers);
            plan.inspector_tab = Setting::Keep;
        }
        Some(recipe) => plan.apply_recipe(recipe),
        None => {}
    }
    plan.resolve(step)
}

/// The stage that must be in place before the video's first frame (= `stage_for(guide, 0)`; a
/// first step without a view takes the view of the first step that has one).
#[must_use]
pub fn opening_stage(guide: &Guide) -> Stage {
    let mut stage = stage_for(guide, 0);

    // If still Either, look ahead to the first step with a concrete view, else Look.
    if stage.view == StageView::Either {
        stage.view = (1..guide.steps.len())
            .find_map(|i| {
                let v = stage_for(guide, i).view;
                (v != StageView::Either).then_some(v)
            })
            .unwrap_or(StageView::Look);
    }

    stage
}

/// Only an unset field can take a default from a later rule.
#[derive(Default)]
enum Setting<T> {
    #[default]
    Unset,
    Keep,
    Set(T),
}

impl<T> Setting<T> {
    fn set_if_unset(&mut self, value: T) {
        if matches!(self, Self::Unset) {
            *self = Self::Set(value);
        }
    }

    fn resolve(self) -> Option<T> {
        match self {
            Self::Set(value) => Some(value),
            Self::Unset | Self::Keep => None,
        }
    }
}

/// A switch must start outside every alternative named by the goal, even in nested groups.
fn starting_tab(requested: &[InspectorTab]) -> Setting<InspectorTab> {
    [
        InspectorTab::Tier,
        InspectorTab::Preform,
        InspectorTab::Optimize,
        InspectorTab::History,
    ]
    .into_iter()
    .find(|tab| !requested.contains(tab))
    .map_or(Setting::Keep, Setting::Set)
}

#[derive(Default)]
struct StagePlan {
    view: Option<StageView>,
    library: Option<LibraryPanel>,
    inspector_tab: Setting<InspectorTab>,
    history_view: Setting<HistoryView>,
    optimize_view: Setting<OptimizeView>,
    keep_look: Setting<bool>,
    expand_tier_table: Option<bool>,
    expand_settings: Option<bool>,
    parameters_tab: Option<&'static str>,
    solid_view_mode: Setting<i32>,
    focus: Option<CameraFocus>,
}

impl StagePlan {
    fn resolve(self, step: &GuideStep) -> Stage {
        let view = self.view.unwrap_or(StageView::Either);
        let library = self.library.unwrap_or(match view {
            StageView::Tiers | StageView::Look => LibraryPanel::Hidden,
            StageView::Either => LibraryPanel::Keep,
        });
        Stage {
            view,
            library,
            inspector_tab: self.inspector_tab.resolve(),
            history_view: self.history_view.resolve(),
            optimize_view: self.optimize_view.resolve(),
            keep_look: self.keep_look.resolve(),
            expand_tier_table: self.expand_tier_table.unwrap_or(false),
            expand_settings: self.expand_settings.unwrap_or(false),
            parameters_tab: self.parameters_tab,
            solid_view_mode: self.solid_view_mode.resolve(),
            focus: self.focus.unwrap_or_else(|| derive_focus(step)),
        }
    }

    fn apply_override(&mut self, settings: StageOverride) {
        self.view = self.view.or(settings.view);
        self.library = self.library.or(settings.library);
        if let Some(tab) = settings.inspector_tab {
            self.inspector_tab.set_if_unset(tab);
        }
        self.expand_tier_table = self.expand_tier_table.or(settings.expand_tier_table);
        self.expand_settings = self.expand_settings.or(settings.expand_settings);
        self.parameters_tab = self.parameters_tab.or(settings.parameters_tab);
        if let Some(keep) = settings.keep_look {
            self.keep_look.set_if_unset(keep);
        }
        if let Some(mode) = settings
            .solid_view_mode
            .filter(|&mode| valid_view_mode(mode))
        {
            self.solid_view_mode.set_if_unset(mode);
        }
        self.focus = self.focus.or(settings.focus);
    }

    fn show_inspector(&mut self, tab: InspectorTab) {
        let _ = self.view.get_or_insert(StageView::Tiers);
        self.inspector_tab.set_if_unset(tab);
    }

    fn show_parameters(&mut self, tab: &'static str) {
        let _ = self.parameters_tab.get_or_insert(tab);
        let _ = self.view.get_or_insert(StageView::Either);
    }

    fn apply_highlight_target(&mut self, target: &str) {
        // No outline at all, or the Render Jobs lessons' controls outside the Design place
        // (the export dialog's Add to Queue, the header's Jobs chip and the Render Jobs
        // window's buttons): they pin no stage of their own, and their guides set the view
        // guide-wide.
        if matches!(
            target,
            "" | "add_to_queue_button"
                | "render_jobs_chip"
                | "start_queue_button"
                | "pause_queue_button"
                | "export_script_button"
                | "job_resume_button"
        ) {
            return;
        }
        match target {
            "inspector_tier" => self.show_inspector(InspectorTab::Tier),
            "preform_tab" => self.show_inspector(InspectorTab::Preform),
            "optimize_tab" | "tune_accept_button" | "paths_mode" | "paths_explore_button" => {
                self.show_inspector(InspectorTab::Optimize);
            }
            "history_tab" => self.show_inspector(InspectorTab::History),
            "tier_table" => {
                let _ = self.view.get_or_insert(StageView::Tiers);
                let _ = self.expand_tier_table.get_or_insert(true);
            }
            "design_settings" => {
                let _ = self.view.get_or_insert(StageView::Tiers);
                let _ = self.expand_settings.get_or_insert(true);
            }
            "solve_button"
            | "auto_solve"
            | "deep_solve_button"
            | "retarget_button"
            | "cutting_mode_button"
            | "snapshot_button"
            | "compare_button"
            | "sweep_two_tiers"
            | "keep_trial_button"
            | "export_asc_button"
            | "export_menu"
            | "save_button"
            | "open_button"
            | "load_button"
            | "verdict_badge"
            | "solid_viewport"
            | "view_modes"
            | "cut_slider"
            | "snap_pill"
            | "slice_pill"
            | "crystal_axis_toggle"
            | "tiers_tab"
            | "paths_gallery"
            | "new_design_dialog" => {
                let _ = self.view.get_or_insert(StageView::Tiers);
            }
            "stone_tab" | "pattern_add_button" => self.show_parameters("stone"),
            "lighting_tab" => self.show_parameters("lighting"),
            "render_output_tab" => self.show_parameters("render_output"),
            "design_tab" | "mode_switch" => {
                let _ = self.view.get_or_insert(StageView::Either);
            }
            "library_search" | "library_filters" | "library_import" => {
                let _ = self.library.get_or_insert(LibraryPanel::Shown);
            }
            // The picture's Export button opens the Export menu, on the Look side.
            "render_export_button" => {
                let _ = self.view.get_or_insert(StageView::Look);
            }
            // Unknown text: `Guide::problem` refuses it before a guide is offered.
            _ => {}
        }
    }

    fn apply_goal(&mut self, goal: &Goal, requested_tabs: &mut Vec<InspectorTab>) {
        match goal {
            Goal::TierMatches { .. }
            | Goal::TierExists(_)
            | Goal::TierCountAtLeast(_)
            | Goal::ConcaveTierMatches { .. }
            | Goal::CheaterOffset { .. }
            | Goal::DesignRebuilt { .. }
            | Goal::SolvedClosed
            | Goal::YieldApplied
            | Goal::GearIndexOffset(_)
            | Goal::Material(_) => {
                let _ = self.view.get_or_insert(StageView::Tiers);
            }
            Goal::InspectorTab(tab) => {
                let _ = self.view.get_or_insert(StageView::Tiers);
                requested_tabs.push(*tab);
            }
            Goal::ViewMode(mode) if valid_view_mode(*mode) => {
                let _ = self.view.get_or_insert(StageView::Tiers);
                if goal.reads_view_mode() {
                    self.solid_view_mode.set_if_unset(0);
                }
            }
            Goal::Ui(UiFact::HistoryView(_)) => {
                self.history_view.set_if_unset(HistoryView::Steps);
            }
            Goal::Ui(UiFact::OptimizeView(_)) => {
                self.optimize_view.set_if_unset(OptimizeView::Search);
            }
            Goal::All(inner) | Goal::Any(inner) => {
                for part in inner {
                    self.apply_goal(part, requested_tabs);
                }
            }
            _ => {}
        }
    }

    fn apply_recipe(&mut self, recipe: &Perform) {
        match recipe {
            Perform::Tier(_)
            | Perform::TierAction(_)
            | Perform::AddConcaveTier(_)
            | Perform::EditConcaveTier { .. }
            | Perform::SelectTier(_)
            | Perform::Steps(_)
            | Perform::MirrorTier { .. }
            | Perform::ClearRelation(_)
            | Perform::TierNote { .. }
            | Perform::CheaterOffset { .. } => {
                self.show_inspector(InspectorTab::Tier);
                let _ = self.expand_tier_table.get_or_insert(true);
            }
            Perform::Yield { .. } => self.show_inspector(InspectorTab::Preform),
            Perform::GearIndexOffset(_) => {
                let _ = self.view.get_or_insert(StageView::Tiers);
                let _ = self.expand_settings.get_or_insert(true);
            }
            Perform::Material(_) => {
                let _ = self.parameters_tab.get_or_insert("stone");
            }
            Perform::Command(id) if command_edits_design(id) => {
                let _ = self.view.get_or_insert(StageView::Tiers);
            }
            Perform::Sequence(parts) => {
                for part in parts {
                    self.apply_recipe(part);
                }
            }
            Perform::NewDesign { .. } => {
                let _ = self.view.get_or_insert(StageView::Tiers);
            }
            _ => {}
        }
    }
}
