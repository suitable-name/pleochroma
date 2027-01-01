//! The lesson runner's pure half, without the window.
//!
//! It decides which lessons the browser offers, what a step hands the panel, which controls a
//! step leaves open, and the launch of a lesson that waits for its starting design.
//!
//! The page's `editor::guide` module holds an [`Offers`], builds the panel's rows from
//! [`step_view`] and keeps a [`Launch`]; everything it decides here is tested natively.
//!
//! - [`Offers`]: the shared catalogue, the browser's [`WebLibrary`] (whether the library has
//!   opened) and the offered lessons' web views, built whenever either changes, so the page
//!   asks one object which lessons it offers and how it shows each.
//! - [`StepView`] / [`AllowFlags`]: one step as the panel renders it, and the lock groups a step
//!   leaves open, as plain values the page copies into Slint's `GuideStepData` / `GuideAllow`.
//! - [`Launch`] / [`observe`]: a lesson that has asked for its starting design and what the
//!   launch sees of the window while it waits.

use pleochroma_editor::guide::{
    Group, Guide, GuideCatalog, GuideStep, LaunchObservation, WebLibrary,
};

/// The lessons the browser offers: the catalogue (every built-in lesson, plus any generated
/// while the page runs), whether the web library exists, and the offered lessons' web views.
///
/// The views are kept until the catalogue or the library changes.
pub struct Offers {
    /// Every built-in lesson, plus any generated while the page runs.
    catalog: GuideCatalog,
    /// The web library exists (see [`Self::set_library`]).
    library: bool,
    /// The lessons the browser offers, as it shows them, in the learning path's order. Built
    /// from `catalog` and `library` and rebuilt only when one of them changes.
    offered: Vec<Guide>,
    /// How often `offered` was built, counted where it is built.
    #[cfg(any(test, feature = "native-host"))]
    projections: usize,
}

impl Default for Offers {
    fn default() -> Self {
        Self::new()
    }
}

impl Offers {
    /// The built-in lessons, with no library yet.
    #[must_use]
    pub fn new() -> Self {
        let mut offers = Self {
            catalog: GuideCatalog::new(),
            library: false,
            offered: Vec::new(),
            #[cfg(any(test, feature = "native-host"))]
            projections: 0,
        };
        offers.rebuild();
        offers
    }

    /// Rebuilds the offered web views from the catalogue and the library state.
    fn rebuild(&mut self) {
        self.offered = self.catalog.web_guides(self.library());
        #[cfg(any(test, feature = "native-host"))]
        {
            self.projections += 1;
        }
    }

    /// How often the offered views were built (tests only).
    #[cfg(any(test, feature = "native-host"))]
    #[must_use]
    pub const fn projections(&self) -> usize {
        self.projections
    }

    /// Tells the offers that the web library exists (or no longer does). The library lessons and
    /// the lessons built from a library design are offered from then on; the offered views are
    /// rebuilt only when the state changes. Returns whether it changed.
    pub fn set_library(&mut self, available: bool) -> bool {
        if self.library == available {
            return false;
        }
        self.library = available;
        self.rebuild();
        true
    }

    /// Whether the web library has opened.
    #[must_use]
    pub const fn library(&self) -> WebLibrary {
        if self.library {
            WebLibrary::Available
        } else {
            WebLibrary::Unavailable
        }
    }

    /// Lesson `id` as the web shows it, if the browser offers it.
    #[must_use]
    pub fn web_guide(&self, id: &str) -> Option<&Guide> {
        self.offered.iter().find(|guide| guide.id == id)
    }

    /// The lessons the browser offers, as it shows them, in the learning path's order.
    #[must_use]
    pub fn offered(&self) -> &[Guide] {
        &self.offered
    }

    /// Adds a lesson generated at run time (a lesson that rebuilds a library design, say) to the
    /// catalogue and the offered lessons, so the browser lists it once the library exists.
    ///
    /// # Errors
    ///
    /// A lesson that is not fit to run, or whose id belongs to a built-in lesson, is refused with
    /// the reason (`GuideCatalog::add_generated`).
    pub fn register_generated(&mut self, guide: Guide) -> Result<(), String> {
        self.catalog.add_generated(guide)?;
        self.rebuild();
        Ok(())
    }
}

/// The lock groups a step leaves open (`GuideAllow` in Slint): a group not listed is locked.
///
/// One bit per [`Group`]. The page copies the groups Slint's `GuideAllow` has fields for; the
/// web locks no view tab, so `Group::ViewTabs` has no field there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AllowFlags {
    open: u16,
}

impl AllowFlags {
    /// The flags of `allow`: a group not listed is locked.
    #[must_use]
    pub fn from_groups(allow: &[Group]) -> Self {
        let mut flags = Self::default();
        for group in allow {
            flags.open |= Self::bit(*group);
        }
        flags
    }

    /// Whether `group` is open.
    #[must_use]
    pub const fn allows(self, group: Group) -> bool {
        self.open & Self::bit(group) != 0
    }

    /// Whether a step that leaves these groups open also leaves concave tiers open: only with
    /// both the tier form and the tier table (the desktop's rule,
    /// `gui/editor/guide/launch.rs`).
    #[must_use]
    pub const fn concave_tier(self) -> bool {
        self.allows(Group::TierForm) && self.allows(Group::TierTable)
    }

    /// The one bit that stands for `group`.
    const fn bit(group: Group) -> u16 {
        1_u16
            << match group {
                Group::NewDesign => 0,
                Group::TierForm => 1,
                Group::TierTable => 2,
                Group::DesignSettings => 3,
                Group::Solve => 4,
                Group::PreformTab => 5,
                Group::Advanced => 6,
                Group::ViewTabs => 7,
                Group::FileOps => 8,
                Group::History => 9,
            }
    }
}

/// `allow`'s groups as [`AllowFlags`]: a group not listed is locked.
#[must_use]
pub fn allow_flags(allow: &[Group]) -> AllowFlags {
    AllowFlags::from_groups(allow)
}

/// One lesson step as the panel renders it (Slint's `GuideStepData`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepView {
    /// The step's title.
    pub title: String,
    /// The text under the title.
    pub intro: String,
    /// The things to do, one line each.
    pub actions: Vec<String>,
    /// What to look for when it worked.
    pub check: String,
    /// Why the step matters.
    pub why: String,
    /// What the step is waiting for.
    pub waiting: String,
    /// The control the step outlines.
    pub highlight_target: String,
    /// The completion key `GuideModel.notify` is given (`goal:<index>`, or `manual`).
    pub completion: String,
    /// The step's goal reads the view tab or the inspector tab.
    pub watches_ui: bool,
    /// The step has a recipe, so Next does it for the learner.
    pub performable: bool,
    /// The lock groups the step leaves open.
    pub allow: AllowFlags,
}

/// Step number `index` of its lesson as the panel renders it. `step` is from the web view of the
/// lesson, already in the browser's words.
#[must_use]
pub fn step_view(index: usize, step: &GuideStep) -> StepView {
    StepView {
        title: step.title.clone(),
        intro: step.intro.clone(),
        actions: step.actions.clone(),
        check: step.check.clone(),
        why: step.why.clone(),
        waiting: step.waiting.clone(),
        highlight_target: step.highlight_target.clone(),
        completion: step.completion_key(index),
        watches_ui: step.goal.watches_ui(),
        performable: step.can_perform(),
        allow: allow_flags(&step.allow),
    }
}

/// A lesson that has asked for its starting design and is waiting for it.
#[derive(Clone, Debug)]
pub struct Launch {
    /// The lesson to open once the design is there.
    pub guide_id: String,
    /// The design has been installed.
    pub design_arrived: bool,
}

/// What a UI sees while a lesson waits for its starting design.
///
/// A launch waits while the unsaved-changes question is on screen (`dialog_open`) or while a
/// decision it took is still landing (`decision_pending`, the Save it chose is not done yet)
/// and is dropped once nothing is pending and no design arrived.
#[must_use]
pub const fn observe(
    launch: &Launch,
    dialog_open: bool,
    decision_pending: bool,
) -> LaunchObservation {
    LaunchObservation {
        design_arrived: launch.design_arrived,
        dialog_open,
        decision_pending,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_editor::guide::{
        ALL_GROUPS, Goal, GuideCategory, HIGHLIGHT_TARGETS, InspectorTab, LaunchStatus, MANUAL,
        NEEDS_A_DESIGN, Perform, Platform, StartPlan, WEB_LESSONS, WEB_ONLY_TARGETS,
        WORKED_EXAMPLE_ID, launch_status, plan_start,
    };

    #[test]
    fn concave_tiers_are_open_only_when_both_the_form_and_the_table_are() {
        assert!(allow_flags(ALL_GROUPS).concave_tier());
        assert!(!allow_flags(&[Group::TierForm]).concave_tier());
        assert!(!allow_flags(&[Group::TierTable]).concave_tier());
        assert!(allow_flags(&[Group::TierForm, Group::TierTable]).concave_tier());
        assert!(!allow_flags(&[]).concave_tier());
    }

    #[test]
    fn a_step_leaves_exactly_the_groups_it_allows_open() {
        let allow = allow_flags(&[Group::Solve, Group::History]);
        assert!(allow.allows(Group::Solve) && allow.allows(Group::History));
        for group in [
            Group::NewDesign,
            Group::TierForm,
            Group::TierTable,
            Group::DesignSettings,
            Group::PreformTab,
            Group::Advanced,
            Group::ViewTabs,
            Group::FileOps,
        ] {
            assert!(!allow.allows(group), "{group:?} is locked");
        }
    }

    #[test]
    fn every_group_has_its_own_bit() {
        for group in ALL_GROUPS {
            let alone = allow_flags(&[*group]);
            assert!(alone.allows(*group), "{group:?} is open when it is allowed");
            for other in ALL_GROUPS {
                if other != group {
                    assert!(!alone.allows(*other), "{group:?} also opens {other:?}");
                }
            }
        }
    }

    #[test]
    fn the_browser_starts_without_the_library() {
        assert_eq!(Offers::new().library(), WebLibrary::Unavailable);
    }

    #[test]
    fn the_library_lessons_are_offered_once_the_library_exists() {
        let mut offers = Offers::new();
        let without = offers.offered().len();
        offers.set_library(true);
        let with_library = offers.offered().len();
        assert!(with_library > without);
        assert!(offers.web_guide("library-search").is_some());
        offers.set_library(false);
        assert_eq!(offers.offered().len(), without);
        assert!(offers.web_guide("library-search").is_none());
    }

    #[test]
    fn the_walkthrough_is_offered_and_a_library_lesson_waits() {
        let offers = Offers::new();
        assert!(offers.web_guide(WORKED_EXAMPLE_ID).is_some());
        assert!(offers.web_guide("library-search").is_none());
        assert!(offers.web_guide("no-such-lesson").is_none());
    }

    #[test]
    fn every_step_of_every_offered_lesson_reaches_the_panel_whole() {
        let offers = Offers::new();
        let guides = offers.offered();
        assert!(!guides.is_empty());
        for guide in guides {
            assert_eq!(
                guide.problem_on(Platform::Web),
                None,
                "{} is fit to run on the web",
                guide.id
            );
            for (index, step) in guide.steps.iter().enumerate() {
                let data = step_view(index, step);
                let key = data.completion.as_str();
                if step.is_manual() {
                    assert_eq!(key, MANUAL, "{} step {index}", guide.id);
                } else {
                    assert_eq!(key, format!("goal:{index}"), "{} step {index}", guide.id);
                }
                assert_eq!(data.title.as_str(), step.title);
                assert_eq!(data.actions.len(), step.actions.len());
                assert_eq!(data.watches_ui, step.goal.watches_ui());
                let target = data.highlight_target.as_str();
                assert!(
                    HIGHLIGHT_TARGETS.contains(&target) || WEB_ONLY_TARGETS.contains(&target),
                    "{} step {index} outlines {target:?}",
                    guide.id
                );
            }
        }
    }

    #[test]
    fn only_a_step_with_a_recipe_reaches_the_panel_as_performable() {
        let reading = GuideStep::new("Read", "Read this.");
        assert!(!step_view(0, &reading).performable);
        let skippable = GuideStep::new("Show", "Open a tab.")
            .actions(["Click the Preform tab."])
            .goal(Goal::InspectorTab(InspectorTab::Preform), "the Preform tab");
        assert!(
            !step_view(1, &skippable).performable,
            "no recipe, only Skip"
        );
        let with_recipe = skippable.perform(Perform::InspectorTab(InspectorTab::Preform));
        let data = step_view(1, &with_recipe);
        assert!(data.performable);
        assert!(
            data.watches_ui,
            "the inspector tab changes without the design"
        );
        assert_eq!(data.completion.as_str(), "goal:1");
    }

    #[test]
    fn an_offered_lesson_blocks_only_for_a_missing_design() {
        let mut offers = Offers::new();
        for library in [false, true] {
            offers.set_library(library);
            for guide in offers.offered() {
                for has_design in [false, true] {
                    let plan = plan_start(&guide.starting_state, has_design);
                    if let StartPlan::Blocked(reason) = plan {
                        assert_eq!(reason, NEEDS_A_DESIGN, "{}", guide.id);
                        assert!(!has_design, "{} blocked with a design open", guide.id);
                    }
                }
            }
        }
    }

    #[test]
    fn a_launch_is_ready_on_its_design_waits_while_anything_is_pending_and_is_dropped_otherwise() {
        let mut launch = Launch {
            guide_id: "tiers-move".to_owned(),
            design_arrived: false,
        };
        // Nothing pending and no design: the launch is dropped at once.
        let idle = observe(&launch, false, false);
        assert!(!idle.dialog_open && !idle.decision_pending);
        assert_eq!(launch_status(&idle), LaunchStatus::Abandoned);
        // The unsaved-changes question is on screen: waiting.
        let asking = observe(&launch, true, false);
        assert_eq!(launch_status(&asking), LaunchStatus::Waiting);
        // The question was answered Save and its download and continuation are landing:
        // waiting while the decision is pending.
        let saving = observe(&launch, false, true);
        assert_eq!(launch_status(&saving), LaunchStatus::Waiting);
        // The design arrived: ready, with or without anything still pending.
        launch.design_arrived = true;
        assert_eq!(
            launch_status(&observe(&launch, false, false)),
            LaunchStatus::Ready
        );
        assert_eq!(
            launch_status(&observe(&launch, true, true)),
            LaunchStatus::Ready
        );
    }

    #[test]
    fn a_generated_lesson_is_refused_when_it_is_not_fit_to_run() {
        let unfit = Guide::new(
            "build:unfit",
            "Unfit",
            "Has no steps.",
            GuideCategory::BuildThisDesign,
        );
        assert!(Offers::new().register_generated(unfit).is_err());
    }

    /// Fails when a read or an unchanged library state builds the lessons again, or
    /// when a change of the library state does not.
    #[test]
    fn the_offered_lessons_are_built_once_until_the_offer_changes() {
        let mut offers = Offers::new();
        assert_eq!(offers.projections(), 1);
        let without = offers.offered().len();
        assert!(offers.web_guide(WORKED_EXAMPLE_ID).is_some());
        assert!(!offers.set_library(false), "the state is the same");
        assert_eq!(offers.projections(), 1);

        let added = WEB_LESSONS
            .iter()
            .filter(|lesson| lesson.needs_library)
            .count();
        assert!(offers.set_library(true));
        assert_eq!(offers.projections(), 2);
        assert_eq!(offers.offered().len(), without + added);
        assert!(!offers.set_library(true));
        assert_eq!(offers.projections(), 2);
        assert!(offers.set_library(false));
        assert_eq!(offers.projections(), 3);
        assert_eq!(offers.offered().len(), without);
    }

    #[test]
    fn a_generated_lesson_joins_the_cached_offer() {
        let mut offers = Offers::new();
        offers.set_library(true);
        assert!(offers.web_guide("build:x").is_none());
        let before = offers.offered().len();
        let built = offers.projections();
        let unfit = Guide::new(
            "build:unfit",
            "Unfit",
            "Has no steps.",
            GuideCategory::BuildThisDesign,
        );
        assert!(offers.register_generated(unfit).is_err());
        assert_eq!(
            offers.projections(),
            built,
            "a refused lesson builds nothing"
        );
        assert_eq!(offers.offered().len(), before);
        let lesson = Guide::new(
            "build:x",
            "Build X",
            "Rebuilds the design X.",
            GuideCategory::BuildThisDesign,
        )
        .step(GuideStep::new("Read", "Read this."));
        assert_eq!(offers.register_generated(lesson), Ok(()));
        assert_eq!(offers.projections(), built + 1);
        assert_eq!(offers.offered().len(), before + 1);
        assert!(offers.web_guide("build:x").is_some());
        assert!(
            offers.offered().iter().any(|guide| guide.id == "build:x"),
            "the offered lessons include the generated one"
        );
    }

    #[test]
    fn the_coefficient_lesson_goal_follows_the_browser_save() {
        use crate::guide_judge::{UiFacts, goal_is_met};
        use pleochroma::optics::materials::GemMaterial;
        use pleochroma_cut_core::native::dispersion_model_to_json;
        use pleochroma_editor::{
            guide::viewing_events::{COEFFICIENT_MATERIAL_SAVED, CUSTOM_MATERIAL_SAVED},
            material_editor::{prefill, resolve_material_save},
        };
        let offers = Offers::new();
        let guide = offers
            .web_guide("viewing-material-coefficients")
            .expect("the browser offers the coefficients lesson");
        let step = guide
            .steps
            .iter()
            .find(|step| step.title == "Type a curve")
            .expect("the lesson has its curve step");
        let facts = UiFacts::default();
        assert!(
            !goal_is_met(step, None, &facts, &[]),
            "unmet before the save"
        );
        assert!(
            !goal_is_met(step, None, &facts, &[CUSTOM_MATERIAL_SAVED.to_owned()]),
            "a slider material does not finish the coefficients step"
        );
        let saved = [
            CUSTOM_MATERIAL_SAVED.to_owned(),
            COEFFICIENT_MATERIAL_SAVED.to_owned(),
        ];
        assert!(
            goal_is_met(step, None, &facts, &saved),
            "the browser raises both events for a coefficient material save"
        );

        let model = GemMaterial::by_name("Glass (N-BK7)")
            .expect("N-BK7 is a built-in")
            .dispersion;
        let mut form = prefill(None).form;
        form.name = "Tutorial coefficients".to_string();
        form.dispersion_model_json = dispersion_model_to_json(&model);
        let resolved = resolve_material_save(&form, None).expect("a valid Sellmeier 3 model saves");
        assert!(resolved.typed_coefficients);
        let mut blank = prefill(None).form;
        blank.name = "Tutorial coefficients".to_string();
        let resolved = resolve_material_save(&blank, None).expect("a blank model saves as sliders");
        assert!(!resolved.typed_coefficients);
    }

    #[test]
    fn the_axis_curves_goal_follows_the_browser_save() {
        use crate::guide_judge::{UiFacts, goal_is_met};
        use pleochroma_editor::{
            guide::viewing_events::{AXIS_CURVE_SAVED, CUSTOM_MATERIAL_SAVED},
            material_editor::{
                Keep, apply_template, curves::seeded, prefill, resolve_material_save,
            },
        };
        let offers = Offers::new();
        let guide = offers
            .web_guide("materials-axis-curves")
            .expect("the browser offers the axis-curves lesson");
        let step = guide
            .steps
            .iter()
            .find(|step| step.title == "Give the extraordinary ray a curve")
            .expect("the lesson has its curve step");
        let facts = UiFacts::default();
        assert!(
            !goal_is_met(step, None, &facts, &[]),
            "unmet before the save"
        );
        assert!(
            !goal_is_met(step, None, &facts, &[CUSTOM_MATERIAL_SAVED.to_owned()]),
            "a saved material alone does not finish the curve step"
        );
        assert!(
            goal_is_met(step, None, &facts, &[AXIS_CURVE_SAVED.to_owned()]),
            "a saved changed curve finishes it"
        );

        // The browser's save flags the lesson's own save: Sapphire, Curves, one coefficient.
        let mut form = prefill(None).form;
        assert!(apply_template(6, &mut form), "Sapphire is uniaxial");
        form.name = "Tutorial curves".to_string();
        let mut curves = seeded(&form);
        form.curves = Keep::Set(curves.clone());
        form.curves_filled = curves.clone();
        let untouched = resolve_material_save(&form, None).expect("the seeded curve saves");
        assert!(!untouched.axis_curve_changed);
        let value: f32 = curves.texts[0][0].parse().expect("a number");
        curves.texts[0][0] = format!("{:.7}", value + 0.0005);
        form.curves = Keep::Set(curves);
        let changed = resolve_material_save(&form, None).expect("the changed curve saves");
        assert!(changed.axis_curve_changed);
    }

    #[test]
    fn the_color_pattern_goals_follow_the_browsers_events() {
        use crate::guide_judge::{UiFacts, goal_is_met};
        use pleochroma_editor::guide::viewing_events::{
            PATTERN_EDITOR_OPENED, PATTERN_TEMPLATE_PICKED, PATTERN_WATERMELON_SAVED,
        };
        let offers = Offers::new();
        let guide = offers
            .web_guide("viewing-color-pattern")
            .expect("the browser offers the color pattern lesson");
        let step = guide
            .steps
            .iter()
            .find(|step| step.title == "Add the Watermelon pattern")
            .expect("the lesson has its pattern step");
        let facts = UiFacts::default();
        let events = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        assert!(
            !goal_is_met(step, None, &facts, &[]),
            "the pattern step is unmet before any Color Pattern event"
        );
        let all = [
            PATTERN_EDITOR_OPENED,
            PATTERN_TEMPLATE_PICKED,
            PATTERN_WATERMELON_SAVED,
        ];
        for missing in 0..all.len() {
            let two: Vec<&str> = all
                .iter()
                .copied()
                .enumerate()
                .filter(|&(at, _)| at != missing)
                .map(|(_, name)| name)
                .collect();
            assert!(
                !goal_is_met(step, None, &facts, &events(&two)),
                "the pattern step stays unmet without {:?}",
                all[missing]
            );
        }
        assert!(
            goal_is_met(step, None, &facts, &events(&all)),
            "the pattern step is met once the window opened, a template was picked and the pattern saved"
        );
    }
}
