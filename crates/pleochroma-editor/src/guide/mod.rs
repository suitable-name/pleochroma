//! Guided tutorials: the data model of a [`Guide`], its goals and the registry of guides.
//!
//! This covers the steps of a guide, the goals that complete a step, and the worked example's
//! static step content ([`steps`]), whose goals [`goal_from_completion`] builds and
//! [`goal_met`] judges like every other guide's.
//!
//! # Modules
//!
//! - [`steps`]: the worked example's ten static steps, shared with the web app (which
//!   indexes [`STEPS`] and pins its wording against it), and the lock [`Group`]s.
//! - `model`: [`Guide`], [`GuideStep`], [`GuideCategory`], [`StartingState`].
//! - `label` projects authored controls and keeps literal design data separate in [`GuideText`].
//! - `facts` records current UI state in [`GuideFacts`] for [`UiFact`] goals.
//! - `goal`: [`Goal`] (what completes a step) and the pure [`goal_met`].
//! - `catalog`: the built-in guides ([`worked_example_guide`], the welcome tour), the
//!   [`GuideCatalog`] that also holds guides generated at run time, and the lists of valid
//!   [`HIGHLIGHT_TARGETS`] and [`EVENTS`].
//! - `start`: what a [`StartingState`] asks of the editor ([`plan_start`], with the design a
//!   lesson is cut from, [`lesson_start_spec`], and the reason a start is blocked,
//!   [`start_block_reason`]) and how a UI waits for a design it asked for ([`launch_status`]).
//! - `listing`: the tutorial browser's rows, search and "Done" bookkeeping.
//! - `build_this_design`: [`build_this_design_guide`], the lesson that rebuilds a library
//!   design from an empty one (with `build_text`, its wording and number formats, and
//!   `rebuilt`, the [`Goal::DesignRebuilt`] comparison its last step uses).
//! - `perform`: [`Perform`], what the Next button does on a step the learner has not done
//!   (the step done for them through the editor's own paths), with the recipes derived from
//!   a step's goal ([`default_perform`]) and `perform_table`, the recipes listed by guide id
//!   and step title.
//! - `web_offer`: which lessons the browser build offers ([`WebLibrary`],
//!   [`GuideCatalog::is_offered_on_web`]) and the web wording of each lesson
//!   ([`Guide::for_platform`], [`web_view`]). The catalogue retains the desktop text.
//!
//! A UI owns navigation (start/next/back/close, the short "Done" moment before an
//! automatic advance) and every control lock, driven by the current step's allowed
//! groups. This crate owns the content and decides, from STATE, whether the current
//! step's goal is met -- never from which button was clicked, so every route to a goal
//! counts (quick add, inline edit, undo/redo, auto-solve), and a failed validation (which
//! never changes the design) can never advance.

mod build_text;
mod build_this_design;
mod catalog;
mod curriculum;
mod facts;
mod goal;
mod label;
mod listing;
mod model;
mod perform;
mod perform_table;
mod rebuilt;
mod stage;
mod stage_focus;
mod start;
pub mod steps;
mod target_place;
mod tour;
mod tutorials;
mod web_offer;

#[cfg(test)]
mod build_this_design_tests;
#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
mod goal_tests;
#[cfg(test)]
mod perform_tests;
#[cfg(test)]
mod rebuilt_tests;
#[cfg(test)]
mod stage_tests;
#[cfg(test)]
mod tests;

pub use build_this_design::{
    BUILD_TITLE_PREFIX, BuildGuideError, BuildPlan, COMPARE_STEP_TITLE, LARGE_DESIGN_TIERS,
    MAX_TIERS_PER_STEP, REBUILD_ANGLE_TOL_DEG, REBUILD_MAST_REL_TOL, ReferenceDesign,
    SOLVE_STEP_TITLE, START_STEP_TITLE, TierRecipe, build_guide_id, build_this_design_guide,
    build_this_design_plan, is_build_guide_id, is_compare_step, original_label, reference_design,
};
// The tests follow a lesson on the preform its start step asks for.
#[cfg(test)]
use build_this_design::lesson_preform;
pub use catalog::{
    EVENTS, GuideCatalog, HIGHLIGHT_TARGETS, WORKED_EXAMPLE_ID, goal_from_completion,
    static_guides, worked_example_guide,
};
pub use curriculum::CURRICULUM;
use facts::valid_view_mode;
pub use facts::{GuideFacts, HistoryView, InspectorTab, Interface, OptimizeView, UiFact};
pub use goal::{Goal, GoalContext, MeetKind, goal_met};
pub use label::{GuideText, control_names, outside_marks, screen_text};
pub use listing::{
    BrowserRow, browser_rows, completed_count, matches_terms, progress_text, query_terms,
    record_completion, start_label, steps_text,
};
pub use model::{
    BUILD_ID_PREFIX, Guide, GuideCategory, GuideStep, Platform, StartingState, StepField,
    is_valid_guide_id,
};
pub use perform::{
    CMD_ADOPT_ALL, CMD_COMPARE, CMD_DELETE, CMD_DUPLICATE, CMD_MOVE_DOWN, CMD_MOVE_UP,
    CMD_SNAPSHOT, CMD_SOLVE, CMD_UNDO, COMMANDS as PERFORM_COMMANDS, ConcaveEntry, FacetAction,
    Perform, StepSeries, TierAction, TierEffect, TierEntry, TierGesture, TierSave,
    concave_position, default_perform, resolve_concave, resolve_tier, tier_position,
};
pub(crate) use rebuilt::lesson_compare_rows;
pub use rebuilt::{MAST_FLOOR, mast_within};
pub use stage::{
    CameraFocus, LibraryPanel, Stage, StageOverride, StageView, opening_stage, stage_for,
};
pub use start::{
    EMPTY_START_PREFORM, LaunchObservation, LaunchStatus, NEEDS_A_DESIGN, StartPlan, launch_status,
    lesson_start_spec, plan_start, start_block_reason,
};
pub use steps::{ALL_GROUPS, EIGHT_FOLD_INDICES, Group, STEPS, Step};
pub use target_place::{SidePanelTab, TargetPlace, target_place};
pub use tour::{WELCOME_TOUR_ID, welcome_tour_guide};
pub use tutorials::{TIERS_MULTI_SELECTED, TUTORIALS_OPENED, solving_events, viewing_events};
pub use web_offer::{
    DESKTOP_ONLY_PHRASES, GoalFix, GuideOverlay, PARKED_FILES, STONE_TAB_DESKTOP_PARTS,
    StepOverlay, TextEdit, WEB_ADVANCED_ONLY, WEB_LESSONS, WEB_ONLY_TARGETS, WEB_TEXT_ONLY_TARGETS,
    WebClass, WebLesson, WebLibrary, is_offered_on_web, web_adapt, web_lesson, web_text_problems,
    web_view,
};

/// The completion key of a reading step: it never completes from state, only
/// through its own Next/Finish button.
pub const MANUAL: &str = "manual";

/// Completion key reported by the New Design action itself.
///
/// It is the event the New Design action raises: the walkthrough's first step waits for it
/// together with the fresh 96-tooth, 8-fold, mirrored design it must produce.
pub const NEW_DESIGN_CREATED: &str = "new_design_created";

/// How far a tier's angle may sit from the step's number and still count: the
/// form rounds nothing, so this only absorbs float noise and a trailing digit.
const ANGLE_TOLERANCE_DEG: f64 = 0.05;

/// How far an index may sit from the expected gear position and still count.
const INDEX_TOLERANCE: f64 = 1e-6;

/// A yield step needs a positive, finite girdle width in millimeters.
fn valid_girdle_width(mm: f64) -> bool {
    mm.is_finite() && mm > 0.0
}

/// Whether `actual` and `expected` are the same gear positions, `gear` teeth
/// around (so 96 reads as 0 on a 96-tooth gear).
///
/// An empty `expected` list (a blank Indices field) also accepts the single index 0, which
/// is what a blank field means.
#[must_use]
pub fn same_index_set(actual: &[f64], expected: &[f64], gear: f64) -> bool {
    let same = |a: f64, b: f64| {
        if gear > 0.0 {
            let d = (a - b).rem_euclid(gear);
            d.min(gear - d) <= INDEX_TOLERANCE
        } else {
            (a - b).abs() <= INDEX_TOLERANCE
        }
    };
    if expected.is_empty() {
        return match actual {
            [] => true,
            [only] => same(*only, 0.0),
            _ => false,
        };
    }
    actual.len() == expected.len()
        && expected.iter().all(|&e| actual.iter().any(|&a| same(a, e)))
        && actual.iter().all(|&a| expected.iter().any(|&e| same(a, e)))
}
