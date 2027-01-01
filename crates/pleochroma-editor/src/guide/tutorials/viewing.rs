//! Guided lessons for viewing, exporting and finding designs, and for setting up the program.
//!
//! - `solid`: picking facets in the Solid view, the drag handles, Slice, the Diagram view and the
//!   Cut slider.
//! - `render`: the traced picture and its lighting rigs, the lighting saved with one design, and
//!   custom materials (simple and with coefficients).
//! - `output`: cutting mode, the four exports (`.asc`, `.gcs`, the HTML cutting sheet, the
//!   diagram PNG), Save and Open.
//! - `library`: importing designs, searching and filtering the library, loading a design from
//!   it, and the Rough Planner.
//! - `surface_finish` and `render_effects`: the grade of a tier's polish, the direction of its
//!   scratches, silk, play-of-color and per-ray curves (goals in `effects_common`).
//! - `color_variants`: picking, making and saving a color variant, and coloring the zones of a
//!   color pattern from variants.
//! - `stone_effects`, `optical`, `render_jobs`, `crystal_axis`, `crystal_axis_rough` and
//!   `ametrine`: the Stone tab's effects, optical diagnostics, render jobs, the crystal axis
//!   in the editor and in the Rough Planner, and the built-in Ametrine material.
//! - `app`: the Simple | Advanced switch, high contrast, the interface scale, larger handles,
//!   the command palette, the keyboard, the manual and the glossary.
//!
//! Most of what these lessons wait for happens on screen and leaves no trace in the design: a
//! facet was clicked, the Cut slider moved, a file was exported. The desktop reports those as
//! events (see [`super::viewing_events`]); a lesson waits for one with `Goal::Event`. Where the
//! design does change (a tier moved, a tier added) the goal reads the design, so every route to
//! the result counts. The tests in `viewing_tests` play every lesson in a real `EditorSession`:
//! each step's goal is false before the learner's action and true after it.
//!
//! The guide panel stays on screen beside an open dialog (Preferences, the Material Editor)
//! unless the window is too narrow for both, and the Rough Planner is a window of its own. So
//! the step that sends the learner there carries every instruction it needs and waits for the
//! one event the dialog raises. The next step is read once the dialog is closed.

mod ametrine;
mod app;
mod color_variants;
pub mod crystal_axis;
mod crystal_axis_rough;
mod effects_common;
mod library;
mod optical;
mod output;
mod planner;
mod render;
mod render_effects;
mod render_jobs;
mod solid;
mod stone_effects;
mod surface_finish;

use crate::guide::{
    EIGHT_FOLD_INDICES, Goal, GoalContext, Group, Guide, GuideStep, Perform, same_index_set,
    tier_position,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design};

/// The eight positions of a plain ring on a 96-tooth, 8-fold gear: one every 12 teeth.
const MAIN: [f64; 8] = EIGHT_FOLD_INDICES;

/// The sixteen positions of the Rich Teaching Design's girdle: one every 6 teeth.
const GIRDLE: [f64; 16] = [
    0.0, 6.0, 12.0, 18.0, 24.0, 30.0, 36.0, 42.0, 48.0, 54.0, 60.0, 66.0, 72.0, 78.0, 84.0, 90.0,
];

/// A tier of the Rich Teaching Design (card 5 of the New Design dialog) as the lessons start it.
///
/// The viewport lessons detect a move as a difference from these numbers.
struct Original {
    name: &'static str,
    angle_deg: f64,
    mast: f64,
    indices: &'static [f64],
}

/// The four tiers of the Rich Teaching Design.
const RICH: [Original; 4] = [
    Original {
        name: "Table",
        angle_deg: 0.0,
        mast: 0.30,
        indices: &[],
    },
    Original {
        name: "Crown Main",
        angle_deg: 34.5,
        mast: 0.60,
        indices: &MAIN,
    },
    Original {
        name: "Girdle",
        angle_deg: 90.0,
        mast: 1.0,
        indices: &GIRDLE,
    },
    Original {
        name: "Pavilion Main",
        angle_deg: -40.0,
        mast: 0.70,
        indices: &MAIN,
    },
];

/// How far an angle may sit from its starting value and still count as untouched: the drag
/// handles snap to a tenth of a degree by default, so a real drag goes further.
const ANGLE_SLACK_DEG: f64 = 0.05;

/// How far a mast may sit from its starting value and still count as untouched (the handles
/// snap to a hundredth).
const MAST_SLACK: f64 = 0.005;

/// Undo only: the Solid viewport and its view buttons are never locked, so a lesson about them
/// keeps every other panel still and leaves Undo for a slip.
const VIEWPORT: &[Group] = &[Group::History];

/// [`VIEWPORT`] with the tier table, for a lesson that also picks a row.
const VIEWPORT_TABLE: &[Group] = &[Group::TierTable, Group::History];

/// [`VIEWPORT`] with the view tabs (the Design place and the catalogue tabs).
const VIEWPORT_TABS: &[Group] = &[Group::ViewTabs, Group::History];

/// [`VIEWPORT_TABS`] with the file operations, for a step that opens the picture export.
const VIEWPORT_TABS_FILES: &[Group] = &[Group::ViewTabs, Group::FileOps, Group::History];

/// File operations (Save, Open, Load Selected, the export menu) and Undo.
const FILES: &[Group] = &[Group::FileOps, Group::History];

/// The Advanced controls (cutting mode, Preferences, the Simple | Advanced switch) and Undo.
const ADVANCED: &[Group] = &[Group::Advanced, Group::History];

/// Every viewing, output, library and app tutorial, in registration order. The browser groups
/// them by `guide::curriculum`.
#[must_use]
pub fn guides() -> Vec<Guide> {
    let mut guides = Vec::new();
    guides.extend(solid::guides());
    guides.extend(render::guides());
    guides.extend(stone_effects::guides());
    guides.extend(optical::guides());
    guides.extend(output::guides());
    guides.extend(render_jobs::guides());
    guides.extend(library::guides());
    guides.extend(planner::guides());
    guides.extend(ametrine::guides());
    guides.extend(crystal_axis::guides());
    guides.extend(crystal_axis_rough::guides());
    guides.extend(surface_finish::guides());
    guides.extend(render_effects::guides());
    guides.extend(color_variants::guides());
    guides.extend(app::guides());
    guides
}

/// A goal that holds when `test` does. `label` says in a few words what it looks for.
const fn check(label: &'static str, test: fn(&GoalContext<'_>) -> bool) -> Goal {
    Goal::Check { label, test }
}

/// A goal that holds once the desktop has reported UI event `name` during the step.
fn event(name: &str) -> Goal {
    Goal::Event(name.to_owned())
}

/// The click on Path-Traced that every lesson asking for the traced picture shares.
///
/// The group of view buttons has no caption of its own, so a lesson names the buttons by their
/// text and their place; in a narrow window the button reads "Path".
pub const CLICK_PATH_TRACED: &str = "Click [[Path-Traced]] among the view buttons at the top left of the picture (it reads Path in a narrow window), and give the picture a moment to settle.";

/// The look-for line of the shared Path-Traced step: the view buttons show the tracer chosen,
/// beside the Solid layer or on its own.
pub const PATH_TRACED_CHECK: &str = "The picture shows the stone lit with traced light, and the view buttons show Path-Traced as chosen, with Solid chosen as well or on its own.";

/// The explanation of the shared Path-Traced step: the Solid view is flat-shaded, and the
/// traced picture measures the light in the stone.
pub const PATH_TRACED_WHY: &str = "The Solid view is flat-shaded and shows neither the color of the material nor its effects. From Solid, the click gives Solid and Path-Traced, which shows them too; click Solid to turn the flat layer off. The traced picture also measures the light in the stone, so the verdict can turn to Problem and a red banner can appear for a stone that loses much light. That is the verdict at work, not an error in this lesson.";

/// The Path-Traced picture shows alone (view mode 1) or with the Solid layer (mode 2).
///
/// The view buttons are toggles: from Solid, one click on Path-Traced gives both layers, so a
/// step that says "Click Path-Traced" must accept both modes.
fn path_traced_view() -> Goal {
    Goal::Any(vec![Goal::ViewMode(1), Goal::ViewMode(2)])
}

/// The Ray-Traced picture shows, alone (view mode 4) or with the Solid layer (mode 5). See
/// [`path_traced_view`] for why both count.
fn ray_traced_view() -> Goal {
    Goal::Any(vec![Goal::ViewMode(4), Goal::ViewMode(5)])
}

/// The row of the tier called `name` (case and surrounding spaces do not matter).
fn tier_row(design: &Design, name: &str) -> Option<usize> {
    tier_position(design, name)
}

/// The tier called `name` (case and surrounding spaces do not matter).
fn tier_called<'a>(design: &'a Design, name: &str) -> Option<&'a ConstraintTier> {
    tier_row(design, name).and_then(|at| design.tiers.get(at))
}

/// The Stone tab's controls (the `DesignSettings` group gates them) and Undo.
const EFFECTS: &[Group] = &[Group::DesignSettings, Group::History];

/// The step that picks `material` in the Stone tab (the step every materials lesson opens its
/// action steps with).
fn pick_material(material: &str, intro: &'static str, why: &'static str) -> GuideStep {
    GuideStep::new(format!("Choose {material}"), intro)
        .actions([
            "Open the [[Stone]] tab of the side panel ([[View]] > [[Stone Properties...]], or Ctrl+Alt+1)."
                .to_owned(),
            format!("Set [[Material]] to {material}. It applies at once."),
        ])
        .check(format!("The Stone tab shows {material}."))
        .why(why)
        .goal(
            Goal::Material(material.to_owned()),
            format!("the material set to {material}"),
        )
        .highlight("stone_tab")
        .allow(EFFECTS)
}

/// The step that switches the Path-Traced view on, where the color of the material and its
/// effects show.
fn path_traced(intro: &'static str) -> GuideStep {
    GuideStep::new("Look at it in Path-Traced", intro)
        .actions([CLICK_PATH_TRACED])
        .check(PATH_TRACED_CHECK)
        .why(PATH_TRACED_WHY)
        .goal(path_traced_view(), "The Path-Traced view")
        .perform(Perform::ViewMode(1))
        .highlight("view_modes")
        .allow(VIEWPORT)
}

/// The tier of the design that stands for `original`, if the learner has not renamed or deleted
/// it.
fn counterpart<'a>(design: &'a Design, original: &Original) -> Option<&'a ConstraintTier> {
    tier_called(design, original.name)
}

/// Some tier of the Rich Teaching Design now has another angle.
fn angle_moved(ctx: &GoalContext<'_>) -> bool {
    RICH.iter().any(|original| {
        counterpart(ctx.design, original)
            .is_some_and(|tier| (tier.angle_deg - original.angle_deg).abs() > ANGLE_SLACK_DEG)
    })
}

/// Some tier of the Rich Teaching Design now sits at another mast, or no longer holds an exact
/// scale value.
fn depth_moved(ctx: &GoalContext<'_>) -> bool {
    RICH.iter().any(|original| {
        counterpart(ctx.design, original).is_some_and(|tier| {
            !matches!(
                &tier.constraint,
                MeetConstraint::ScaleReference(mast) if (mast - original.mast).abs() <= MAST_SLACK
            )
        })
    })
}

/// Some tier of the Rich Teaching Design has been turned round the index wheel.
fn index_moved(ctx: &GoalContext<'_>) -> bool {
    let gear = f64::from(ctx.design.meta.gear_teeth_abs());
    RICH.iter().any(|original| {
        counterpart(ctx.design, original)
            .is_some_and(|tier| !same_index_set(&tier.indices, original.indices, gear))
    })
}

/// Every tier of the Rich Teaching Design is as the lesson started it.
fn rich_untouched(ctx: &GoalContext<'_>) -> bool {
    ctx.design.tiers.len() == RICH.len()
        && !angle_moved(ctx)
        && !depth_moved(ctx)
        && !index_moved(ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EditorSession, loading::naming::name_tokens, templates::template_spec};
    use pleochroma_cut_core::MaterialSelection;
    use std::time::Duration;

    /// A fresh Rich Teaching Design, as the New Design dialog's card 5 makes it.
    fn rich_session() -> EditorSession {
        let spec = template_spec(5).expect("the template exists");
        EditorSession::from_template(spec.fresh_spec(MaterialSelection::none()), 5)
    }

    fn row(session: &EditorSession, name: &str) -> usize {
        session
            .design
            .tiers
            .iter()
            .position(|tier| name_tokens(&tier.name).any(|known| known == name))
            .unwrap_or_else(|| panic!("no tier is called {name:?}"))
    }

    const NOW: Duration = Duration::from_millis(100);

    #[test]
    fn the_numbers_in_rich_are_the_real_template() {
        let session = rich_session();
        assert_eq!(session.design.tiers.len(), RICH.len());
        let gear = f64::from(session.design.meta.gear_teeth_abs());
        for original in &RICH {
            let tier = counterpart(&session.design, original)
                .unwrap_or_else(|| panic!("the template has no tier {:?}", original.name));
            assert!(
                (tier.angle_deg - original.angle_deg).abs() < 1e-9,
                "{}: angle {} against {}",
                original.name,
                tier.angle_deg,
                original.angle_deg
            );
            assert!(
                matches!(
                    &tier.constraint,
                    MeetConstraint::ScaleReference(mast) if (mast - original.mast).abs() < 1e-9
                ),
                "{}: constraint {:?} against mast {}",
                original.name,
                tier.constraint,
                original.mast
            );
            assert!(
                same_index_set(&tier.indices, original.indices, gear),
                "{}: indices {:?} against {:?}",
                original.name,
                tier.indices,
                original.indices
            );
        }
    }

    #[test]
    fn the_untouched_design_has_no_move() {
        let session = rich_session();
        let ctx = GoalContext::new(&session.design);
        assert!(!angle_moved(&ctx));
        assert!(!depth_moved(&ctx));
        assert!(!index_moved(&ctx));
        assert!(rich_untouched(&ctx));
    }

    #[test]
    fn the_shared_path_step_names_no_lesson_specific_effect() {
        let step = path_traced("x");
        for text in [&step.check, &step.why] {
            for lesson_specific in ["silk", "polish", "colors you chose"] {
                assert!(
                    !text.contains(lesson_specific),
                    "the shared Path-Traced step names {lesson_specific:?}: {text}"
                );
            }
        }
    }

    #[test]
    fn an_angle_drag_counts_as_an_angle_and_nothing_else() {
        let mut session = rich_session();
        let at = row(&session, "Crown Main");
        session
            .set_tier_angle(at, 38.0, NOW)
            .expect("the drag applies")
            .expect("the angle changed");
        let ctx = GoalContext::new(&session.design);
        assert!(angle_moved(&ctx));
        assert!(!index_moved(&ctx));
        assert!(!rich_untouched(&ctx));
    }

    #[test]
    fn a_depth_drag_counts_as_a_depth() {
        let mut session = rich_session();
        let at = row(&session, "Pavilion Main");
        session
            .pin_tier_mast(at, 0.65, NOW)
            .expect("the drag applies")
            .expect("the mast changed");
        let ctx = GoalContext::new(&session.design);
        assert!(depth_moved(&ctx));
        assert!(!angle_moved(&ctx));
        assert!(!rich_untouched(&ctx));
    }

    #[test]
    fn turning_a_ring_counts_as_an_index_move() {
        let mut session = rich_session();
        let at = row(&session, "Crown Main");
        session
            .rotate_tier_indices(at, 2, NOW)
            .expect("the drag applies")
            .expect("the tier turned");
        let ctx = GoalContext::new(&session.design);
        assert!(index_moved(&ctx));
        assert!(!angle_moved(&ctx));
        assert!(!rich_untouched(&ctx));
    }

    #[test]
    fn the_same_positions_in_another_order_are_not_a_move() {
        let session = rich_session();
        let mut design = session.design.clone();
        let at = row(&session, "Girdle");
        design.tiers[at].indices.reverse();
        assert!(!index_moved(&GoalContext::new(&design)));
    }

    #[test]
    fn a_tier_that_is_gone_is_not_untouched() {
        let mut session = rich_session();
        session.design.tiers.pop();
        assert!(!rich_untouched(&GoalContext::new(&session.design)));
    }

    #[test]
    fn tiers_are_found_by_name_ignoring_case_and_spaces() {
        // The lessons compare by name, so a tier the learner renamed simply stops counting.
        let session = rich_session();
        let mut design = session.design.clone();
        let at = row(&session, "Crown Main");
        let legacy = " Tier / Crown Main // ";
        design.tiers[at].name = legacy.to_owned();
        design.tiers[at].angle_deg = 50.0;
        assert!(angle_moved(&GoalContext::new(&design)));
        assert!(tier_called(&design, " crown main ").is_some());
        assert!(tier_called(&design, "No Such Tier").is_none());
        assert!(tier_called(&design, " ").is_none());
        assert_eq!(design.tiers[at].name, legacy);
    }
}
