//! The registry of guides: the built-in ones, any generated at run time, and the lists
//! that keep a guide's highlight targets and event names honest.
//!
//! **Adding a lesson** means building a [`Guide`] (with [`Guide::new`] and
//! [`GuideStep::new`]) in an area's `guides()` under `tutorials`, or in a builder listed in
//! [`BUILDERS`] for a standalone guide. A test checks that every built-in guide is fit to
//! run: unique ids, known highlight targets and events, steps that say what they wait for.

use super::{
    ANGLE_TOLERANCE_DEG, MANUAL, NEW_DESIGN_CREATED,
    curriculum::arrange,
    goal::{Goal, MeetKind},
    lesson_start_spec,
    model::{Guide, GuideCategory, GuideStep, Platform, StartingState},
    perform::attach_performs,
    steps::{AUTHORED_STEPS, EIGHT_FOLD_INDICES, Step},
    tour::welcome_tour_guide,
    tutorials,
};

/// The id of the worked example, the guide `GuideModel.start()` opens.
pub const WORKED_EXAMPLE_ID: &str = "new-design-walkthrough";

/// Every `highlight_target` some `.slint` component actually checks for, or `""` for none.
///
/// A target missing here fails a guide's check; a target listed here that no component
/// draws silently means "no outline". Add a name here, in [`super::target_place`] and in the
/// component that compares `GuideModel.highlight_target` against it in one change.
pub const HIGHLIGHT_TARGETS: &[&str] = &[
    "",
    // The New Design dialog, and the command bar's File button (its New Design... item once
    // the menu is open) and the empty-state card while it is closed.
    "new_design_dialog",
    // The inspector's Tier tab.
    "inspector_tier",
    // The Design Settings dialog. The material itself is in the Stone tab (`"stone_tab"`),
    // in the desktop's side panel and on the browser's inspector.
    "design_settings",
    // The Solve button on the command bar.
    "solve_button",
    // The tier table.
    "tier_table",
    // The inspector's Preform tab.
    "preform_tab",
    // The solving, optimizing and comparing tutorials (`tutorials::solving`).
    // The Auto-solve list of the command bar.
    "auto_solve",
    // The overall verdict badge.
    "verdict_badge",
    // The Deep Solve button of the command bar.
    "deep_solve_button",
    // The inspector's Optimize tab.
    "optimize_tab",
    // The Retarget... button of the command bar.
    "retarget_button",
    // The inspector's History tab.
    "history_tab",
    // The Set as Baseline item of the command bar's Baseline menu (the id keeps its "snapshot"
    // name).
    "snapshot_button",
    // The Compare... item of the command bar's Baseline menu.
    "compare_button",
    // The Two Tiers | One Tier switch of the Angle Sweep dialog's header, the Keep as Trial
    // buttons (the figures strip and the Trials view) and the Tune view's Accept button.
    "sweep_two_tiers",
    "keep_trial_button",
    "tune_accept_button",
    // The Add Pattern... button of the Gem Material Editor's Color Pattern section.
    "pattern_add_button",
    // The Design Paths lesson (`tutorials::solving::paths`): the Paths segment of the Optimize
    // tab, its Explore Paths button, and the gallery of cards (which outlines itself).
    "paths_mode",
    "paths_explore_button",
    "paths_gallery",
    // The viewing, output, library and app tutorials (`tutorials::viewing`).
    // The Solid viewport picture.
    "solid_viewport",
    // The Solid | Path-Traced | Ray-Traced | Diagram pills of the viewport toolbar.
    "view_modes",
    // The Cut slider of the viewport toolbar.
    "cut_slider",
    // The Snap pill of the viewport toolbar.
    "snap_pill",
    // The Slice pill of the viewport toolbar.
    "slice_pill",
    // The Crystal Axis pill of the viewport toolbar.
    "crystal_axis_toggle",
    // The Design tab of the places row above the picture (Design, Cutting Instructions, Files &
    // Downloads).
    "design_tab",
    // The four tabs of the side panel (the cells of its tab row and the buttons of its rail). A
    // step that names one opens it (`ParametersModel.show_panel`).
    "tiers_tab",
    "stone_tab",
    "lighting_tab",
    "render_output_tab",
    // The Cut Mode button of the command bar.
    "cutting_mode_button",
    // The File menu's items, outlined on the command bar's File button and, once the menu
    // is open, on the matching item: Export Edited .asc, the export menu, Save, Open and Load Selected.
    "export_asc_button",
    "export_menu",
    "save_button",
    "open_button",
    "load_button",
    // The library search box in the header.
    "library_search",
    // The Shape, Gear, Sort and Filters controls in the header.
    "library_filters",
    // The Import button in the header.
    "library_import",
    // The Simple | Advanced pill in the header.
    "mode_switch",
    // The render jobs lessons (`tutorials::viewing::render_jobs`): the picture's Export button
    // (it opens the Export menu), the export dialog's Add to Queue, the header's Jobs chip, the Render Jobs
    // window's Start Queue, Pause Queue and Export Script... buttons, and a paused job's Resume.
    "render_export_button",
    "add_to_queue_button",
    "render_jobs_chip",
    "start_queue_button",
    "pause_queue_button",
    "export_script_button",
    "job_resume_button",
];

/// Every UI event name a [`Goal::Event`] may wait for.
///
/// A UI reports one with `GuideModel.event("name")` (Slint or Rust). Add a name here in the
/// same change that adds the call that reports it: an event nobody reports is a step that
/// never completes.
pub const EVENTS: &[&str] = &[
    // A design was created from the New Design dialog (or by a guide starting one).
    NEW_DESIGN_CREATED,
    // The command palette opened.
    tutorials::viewing_events::PALETTE_OPENED,
    // The tutorial browser opened.
    tutorials::TUTORIALS_OPENED,
    // Two or more tiers were ticked into the tier table's multi-select group.
    tutorials::TIERS_MULTI_SELECTED,
    // The solving, optimizing and comparing tutorials (`tutorials::solving_events`; each name
    // is documented there, and `gui::tutorial_events::raise` or a Slint call reports it).
    tutorials::solving_events::SOLVE_REQUESTED,
    tutorials::solving_events::AUTO_SOLVE_OFF,
    tutorials::solving_events::AUTO_SOLVE_ON,
    tutorials::solving_events::VERDICT_OPENED,
    tutorials::solving_events::DEEP_SOLVE_STARTED,
    tutorials::solving_events::DEEP_SOLVE_FINISHED,
    tutorials::solving_events::OPTIMIZE_PRESET_CHOSEN,
    tutorials::solving_events::OPTIMIZE_RANGES_OPENED,
    tutorials::solving_events::OPTIMIZE_FINISHED,
    // Design Paths: a sensing landed, a run ended, a path was previewed, a path was applied.
    tutorials::solving_events::PATHS_SENSED,
    tutorials::solving_events::PATHS_FINISHED,
    tutorials::solving_events::PATHS_PREVIEWED,
    tutorials::solving_events::PATHS_APPLIED,
    tutorials::solving_events::OPTIMIZE_CANDIDATE_PICKED,
    tutorials::solving_events::VARIANT_SAVED,
    tutorials::solving_events::VARIANTS_COMPARED,
    tutorials::solving_events::SNAPSHOT_TAKEN,
    tutorials::solving_events::COMPARE_OPENED,
    tutorials::solving_events::COMPARE_WINDOW_OPENED,
    tutorials::solving_events::RAW_TEXT_DIFF_SHOWN,
    // Two-tier sweeps, trials and the Tune view (same module).
    tutorials::solving_events::TWO_TIER_SWEEP_RUN,
    tutorials::solving_events::TWO_TIER_APPLIED,
    tutorials::solving_events::TRIAL_KEPT,
    tutorials::solving_events::TRIAL_RESTORED,
    tutorials::solving_events::TUNE_NUDGED,
    tutorials::solving_events::TUNE_ACCEPTED,
    // The viewing, output, library and app tutorials (`tutorials::viewing_events`; each
    // name is documented there, and `gui::tutorial_events::raise` reports it).
    // Picking in the viewports and the tier table.
    tutorials::viewing_events::TIER_SELECTED,
    tutorials::viewing_events::FACET_PICKED,
    // The drag tools: Snap, Slice, the Cut slider and the Diagram panels.
    tutorials::viewing_events::SNAP_TOGGLED,
    tutorials::viewing_events::SLICE_STARTED,
    tutorials::viewing_events::SLICE_DRAWN,
    tutorials::viewing_events::SLICE_FLIPPED,
    tutorials::viewing_events::SLICE_CUTS_STONE,
    tutorials::viewing_events::SLICE_SYMMETRIC_TOGGLED,
    tutorials::viewing_events::CUT_SLIDER_ROUGH,
    tutorials::viewing_events::CUT_SLIDER_STEP,
    tutorials::viewing_events::CUT_SLIDER_FINISHED,
    tutorials::viewing_events::DIAGRAM_PANEL_ENLARGED,
    // Cutting mode, the four exports, Save, and a design replaced.
    tutorials::viewing_events::CUTTING_STEP_MARKED,
    tutorials::viewing_events::ASC_EXPORTED,
    tutorials::viewing_events::GCS_EXPORTED,
    tutorials::viewing_events::SHEET_EXPORTED,
    tutorials::viewing_events::DIAGRAM_EXPORTED,
    tutorials::viewing_events::DESIGN_SAVED,
    tutorials::viewing_events::DESIGN_REPLACED,
    // The library and the Rough Planner.
    tutorials::viewing_events::LIBRARY_IMPORTED,
    tutorials::viewing_events::LIBRARY_SEARCHED,
    tutorials::viewing_events::LIBRARY_SEARCH_CLEARED,
    tutorials::viewing_events::LIBRARY_FILTERED,
    tutorials::viewing_events::LIBRARY_SHAPE_OR_GEAR_CHOSEN,
    tutorials::viewing_events::LIBRARY_RANGE_SET,
    tutorials::viewing_events::LIBRARY_SORTED,
    tutorials::viewing_events::LIBRARY_DESIGN_SELECTED,
    tutorials::viewing_events::ROUGH_PLANNER_OPENED,
    tutorials::viewing_events::ROUGH_PLAN_FINISHED,
    // The Rough Planner in depth: model, results, saved plans and the editor hand-off.
    tutorials::viewing_events::ROUGH_SHAPE_CHOSEN,
    tutorials::viewing_events::ROUGH_VIEW_MOVED,
    tutorials::viewing_events::ROUGH_CUT_FROM_VIEW,
    tutorials::viewing_events::ROUGH_MODEL_UNDONE,
    tutorials::viewing_events::ROUGH_RESULT_SELECTED,
    tutorials::viewing_events::ROUGH_DESIGN_SELECTED,
    tutorials::viewing_events::ROUGH_CUT_PLAN_OPENED,
    tutorials::viewing_events::ROUGH_SHOWN_IN_LIBRARY,
    tutorials::viewing_events::ROUGH_PLAN_SAVED,
    tutorials::viewing_events::ROUGH_SAVED_PLAN_OPENED,
    tutorials::viewing_events::ROUGH_PLAN_EXPORTED,
    tutorials::viewing_events::ROUGH_STONE_OPENED,
    // Materials, the picture's traced views and a design's lighting. `LIVE_RENDER_OPENED` is
    // raised whenever the Design place is shown with the picture as it was; no lesson waits
    // for it.
    tutorials::viewing_events::CUSTOM_MATERIAL_SAVED,
    tutorials::viewing_events::COEFFICIENT_MATERIAL_SAVED,
    tutorials::viewing_events::AXIS_CURVE_SAVED,
    tutorials::viewing_events::PATTERN_EDITOR_OPENED,
    tutorials::viewing_events::PATTERN_TEMPLATE_PICKED,
    tutorials::viewing_events::PATTERN_SAVED,
    tutorials::viewing_events::PATTERN_WATERMELON_SAVED,
    tutorials::viewing_events::LIVE_RENDER_OPENED,
    tutorials::viewing_events::OPTICAL_DIAGNOSTICS_ENABLED,
    tutorials::viewing_events::LIGHTING_PRESET_CHOSEN,
    tutorials::viewing_events::DESIGN_LIGHTING_SAVED,
    tutorials::viewing_events::DESIGN_LIGHTING_FORGOTTEN,
    // The Stone tab's effects: inclusion haze, frosted girdle, edge rounding and girdle width.
    tutorials::viewing_events::STONE_HAZE_CHANGED,
    tutorials::viewing_events::STONE_GIRDLE_FROSTED_CHANGED,
    tutorials::viewing_events::STONE_EDGE_ROUNDING_CHANGED,
    tutorials::viewing_events::STONE_WIDTH_SET,
    // The Crystal Axis: the toolbar button, the Stone tab's section, the handle over the stone and
    // the rough's axis and stone choices in the Rough Planner.
    tutorials::viewing_events::CRYSTAL_AXIS_SHOWN,
    tutorials::viewing_events::CRYSTAL_AXIS_SET_FOR_STONE,
    tutorials::viewing_events::CRYSTAL_AXIS_AS_MATERIAL,
    tutorials::viewing_events::CRYSTAL_AXIS_THROUGH_TABLE_CHOSEN,
    tutorials::viewing_events::CRYSTAL_AXIS_IN_TABLE_PLANE_CHOSEN,
    tutorials::viewing_events::CRYSTAL_AXIS_ALONG_WIDTH_CHOSEN,
    tutorials::viewing_events::CRYSTAL_AXIS_BEST_BLUE_CHOSEN,
    tutorials::viewing_events::CRYSTAL_AXIS_VIOLET_CHOSEN,
    tutorials::viewing_events::CRYSTAL_AXIS_STRONGEST_CHANGE_CHOSEN,
    tutorials::viewing_events::CRYSTAL_AXIS_BEST_GREEN_CHOSEN,
    tutorials::viewing_events::CRYSTAL_SECOND_AXIS_CHANGED,
    tutorials::viewing_events::CRYSTAL_AXIS_DRAGGED,
    tutorials::viewing_events::CRYSTAL_AXIS_DRAG_CANCELLED,
    tutorials::viewing_events::ROUGH_AXIS_SET,
    tutorials::viewing_events::ROUGH_STONE_REASON_GIVEN,
    tutorials::viewing_events::ROUGH_STONE_LOCKED,
    // Preferences, the shortcut list, the manual and the glossary.
    tutorials::viewing_events::INTERFACE_MODE_CHANGED,
    tutorials::viewing_events::HIGH_CONTRAST_CHANGED,
    tutorials::viewing_events::UI_SCALE_CHANGED,
    tutorials::viewing_events::PREFERENCES_CLOSED,
    tutorials::viewing_events::SHORTCUTS_OPENED,
    tutorials::viewing_events::HELP_OPENED,
    tutorials::viewing_events::CONTEXT_HELP_OPENED,
    tutorials::viewing_events::GLOSSARY_SEARCHED,
    // Render jobs: the export dialog, Add to Queue, the Render Jobs window, the queue's
    // Start / Pause / Resume and the script export (`gui::render_jobs`).
    tutorials::viewing_events::RENDER_EXPORT_OPENED,
    tutorials::viewing_events::RENDER_JOB_ADDED,
    tutorials::viewing_events::RENDER_JOBS_OPENED,
    tutorials::viewing_events::RENDER_QUEUE_STARTED,
    tutorials::viewing_events::RENDER_QUEUE_PAUSED,
    tutorials::viewing_events::RENDER_JOB_RESUMED,
    tutorials::viewing_events::RENDER_SCRIPT_EXPORTED,
];

/// The angle and index list the walkthrough asks for when naming tier `name`, or
/// `None` for a name no step uses.
fn expected_tier(name: &str) -> Option<(f64, &'static [f64])> {
    match name {
        "G1" => Some((90.0, &EIGHT_FOLD_INDICES)),
        "P1" => Some((-40.0, &EIGHT_FOLD_INDICES)),
        "C1" => Some((34.5, &EIGHT_FOLD_INDICES)),
        "T" => Some((0.0, &[])),
        _ => None,
    }
}

/// The goal a completion key of the shared [`super::STEPS`] stands for, or `None` for a key no
/// goal matches.
#[must_use]
pub fn goal_from_completion(key: &str) -> Option<Goal> {
    if key == MANUAL {
        return Some(Goal::Manual);
    }
    if key == NEW_DESIGN_CREATED {
        let blank = lesson_start_spec(0);
        return Some(Goal::All(vec![
            Goal::Event(NEW_DESIGN_CREATED.to_owned()),
            Goal::FreshDesign {
                gear_teeth: blank.gear_teeth.unsigned_abs(),
                symmetry_order: blank.symmetry_order,
                mirror: blank.mirror,
            },
        ]));
    }
    match key {
        "solved_closed" => return Some(Goal::SolvedClosed),
        "yield_applied" => return Some(Goal::YieldApplied),
        _ => {}
    }
    if let Some(material) = key.strip_prefix("material:") {
        return Some(Goal::Material(material.to_owned()));
    }
    let name = key.strip_prefix("tier_named:")?;
    let (angle_deg, indices) = expected_tier(name)?;
    Some(Goal::TierMatches {
        name: name.to_owned(),
        angle_deg,
        tol_deg: ANGLE_TOLERANCE_DEG,
        indices: Some(indices.to_vec()),
        constraint_kind: Some(MeetKind::ExactScale),
    })
}

/// One shared [`Step`] as a [`GuideStep`], word for word.
fn guide_step_from(step: &Step) -> GuideStep {
    GuideStep::new(step.title, step.intro)
        .actions(step.actions.iter().copied())
        .check(step.check)
        .why(step.why)
        .goal(
            goal_from_completion(step.completion).unwrap_or(Goal::Manual),
            step.waiting,
        )
        .highlight(step.highlight_target)
        .allow(step.allow)
}

/// The worked example as a [`Guide`], built from the same [`super::STEPS`] the web app walks
/// through: same text, same locks, same goals.
#[must_use]
pub fn worked_example_guide() -> Guide {
    Guide::new(
        WORKED_EXAMPLE_ID,
        "New Design Walkthrough",
        "Build an 8-fold round brilliant from an empty design: girdle, pavilion, crown and table.",
        GuideCategory::GettingStarted,
    )
    .starting(StartingState::CurrentDesign)
    .with_steps(AUTHORED_STEPS.iter().map(guide_step_from))
}

/// The standalone built-in guides, one builder each. Per-function lessons come from
/// [`tutorials::all`] instead.
const BUILDERS: &[fn() -> Guide] = &[welcome_tour_guide, worked_example_guide];

/// Every built-in guide, in browser order: the ones in [`BUILDERS`] and the per-function
/// tutorials of [`tutorials::all`], sorted into the learning path of
/// [`CURRICULUM`](super::curriculum::CURRICULUM).
///
/// Every action step carries what Next does for the learner
/// ([`attach_performs`]), or nothing where the step cannot be done automatically.
#[must_use]
pub fn static_guides() -> Vec<Guide> {
    let mut guides: Vec<Guide> = BUILDERS.iter().map(|build| build()).collect();
    guides.extend(tutorials::all());
    arrange(&mut guides);
    attach_performs(&mut guides);
    guides
}

/// The guides a UI offers: the built-in ones plus any generated while it runs.
#[derive(Clone, Debug)]
pub struct GuideCatalog {
    guides: Vec<Guide>,
    /// How many entries of `guides` are built in; the rest were generated.
    built_in: usize,
}

impl Default for GuideCatalog {
    fn default() -> Self {
        Self::new()
    }
}

impl GuideCatalog {
    /// A catalogue holding the built-in guides.
    #[must_use]
    pub fn new() -> Self {
        let guides = static_guides();
        let built_in = guides.len();
        Self { guides, built_in }
    }

    /// Every guide, built-in first, then generated, each group in the order added.
    #[must_use]
    pub fn all(&self) -> &[Guide] {
        &self.guides
    }

    /// The guide with this id.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Guide> {
        self.guides.iter().find(|guide| guide.id == id)
    }

    /// The guide with this id as `platform` shows it: the catalogue's guide itself on the
    /// desktop, and its web overlay applied on the web (see [`Guide::for_platform`]).
    #[must_use]
    pub fn guide_for(&self, id: &str, platform: Platform) -> Option<Guide> {
        self.get(id).map(|guide| guide.for_platform(platform))
    }

    /// Every guide of the catalogue as `platform` shows it, in catalogue order. Nothing is
    /// filtered: which lessons the web offers is [`GuideCatalog::web_guides`].
    #[must_use]
    pub fn guides_for(&self, platform: Platform) -> Vec<Guide> {
        self.guides
            .iter()
            .map(|guide| guide.for_platform(platform))
            .collect()
    }

    /// Whether the guide with this id was generated at run time.
    #[must_use]
    pub fn is_generated(&self, id: &str) -> bool {
        self.guides
            .iter()
            .skip(self.built_in)
            .any(|guide| guide.id == id)
    }

    /// Adds a guide generated at run time, replacing an earlier generated guide with the
    /// same id (so rebuilding the lesson for a library design twice keeps one entry).
    ///
    /// # Errors
    ///
    /// A guide that is not fit to run ([`Guide::problem`]), or one whose id belongs to a
    /// built-in guide, is refused with the reason.
    pub fn add_generated(&mut self, guide: Guide) -> Result<(), String> {
        if let Some(problem) = guide.problem() {
            return Err(problem);
        }
        if self
            .guides
            .iter()
            .take(self.built_in)
            .any(|built_in| built_in.id == guide.id)
        {
            return Err(format!("{:?} is the id of a built-in guide", guide.id));
        }
        match self
            .guides
            .iter()
            .skip(self.built_in)
            .position(|existing| existing.id == guide.id)
        {
            Some(offset) => self.guides[self.built_in + offset] = guide,
            None => self.guides.push(guide),
        }
        Ok(())
    }
}
