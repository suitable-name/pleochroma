//! Starting a guide: arranging the state it starts from (a new design or a design that must
//! be open), then opening its first step.
//!
//! The decisions are pure and live in `pleochroma_editor::guide` (`plan_start`,
//! `launch_status`). This module is the shell around them: it asks the editor for a new design
//! through the callback the New Design dialog uses, so the unsaved-changes question and every
//! other guard apply unchanged, and then waits for the design to arrive. When the question is on screen, or a Save is still landing, the
//! guide opens only after the design has really been replaced; a Cancel forgets the launch.

use crate::gui::messages::MessageKind;
use super::runtime::{self, Launch};
use crate::{
    EditorModel, GuideAllow, GuideModel, GuidePane, GuideStepData, MainWindow, gui::show_toast,
};
use pleochroma_cut_core::{FreshDesignSpec, PreformShape};
use pleochroma_editor::{
    guide::{
        Group, Guide, GuideStep, LaunchObservation, LaunchStatus, StartPlan, TargetPlace,
        launch_status, plan_start, target_place,
    },
    material::gear_index_from_teeth,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

/// The New Design dialog's "Preform Shape" index for a block.
const BLOCK_SHAPE_INDEX: i32 = 0;
/// The New Design dialog's "Preform Shape" index for a cylinder.
const CYLINDER_SHAPE_INDEX: i32 = 1;
/// The New Design dialog's starting-material index for no material.
const NO_MATERIAL_INDEX: i32 = 0;

/// The New Design dialog's Empty form, filled in for a lesson's starting design.
///
/// The guides ask for their design through that form's callback, so the unsaved-changes
/// question and every other guard apply unchanged. The values come from the lesson's own
/// [`FreshDesignSpec`] (`pleochroma_editor::guide::lesson_start_spec`): a template lesson
/// keeps the template's rough and symmetry, so a deep pavilion is not clipped by the blank.
#[derive(Clone, Debug, PartialEq, Eq)]
struct EmptyFormFields {
    shape_index: i32,
    half_width: String,
    length_over_width: String,
    depth: String,
    gear_index: i32,
    gear_custom: String,
    symmetry_order: String,
    mirror: bool,
    material_index: i32,
}

impl EmptyFormFields {
    /// The form's fields for `spec`. A lesson starts without a material, and its rough is a
    /// block or a cylinder (the form's side count is fixed).
    fn of(spec: &FreshDesignSpec) -> Self {
        let gear_index = gear_index_from_teeth(spec.gear_teeth);
        Self {
            shape_index: match spec.preform.shape {
                // A planned piece has no shape of its own in the form: it shows its box.
                PreformShape::Block | PreformShape::Planes(_) => BLOCK_SHAPE_INDEX,
                PreformShape::Cylinder { .. } => CYLINDER_SHAPE_INDEX,
            },
            half_width: spec.preform.half_width.to_string(),
            length_over_width: spec.preform.length_over_width.to_string(),
            depth: spec.preform.depth.to_string(),
            gear_index,
            // A gear outside the dialog's presets is the "Custom" entry, typed in.
            gear_custom: spec.gear_teeth.to_string(),
            symmetry_order: spec.symmetry_order.to_string(),
            mirror: spec.mirror,
            material_index: NO_MATERIAL_INDEX,
        }
    }
}

/// `allow`'s groups as the Slint `GuideAllow` struct: a group not listed is locked.
pub(super) fn guide_allow(allow: &[Group]) -> GuideAllow {
    GuideAllow {
        new_design: allow.contains(&Group::NewDesign),
        tier_form: allow.contains(&Group::TierForm),
        tier_table: allow.contains(&Group::TierTable),
        design_settings: allow.contains(&Group::DesignSettings),
        solve: allow.contains(&Group::Solve),
        preform_tab: allow.contains(&Group::PreformTab),
        advanced: allow.contains(&Group::Advanced),
        view_tabs: allow.contains(&Group::ViewTabs),
        file_ops: allow.contains(&Group::FileOps),
        history: allow.contains(&Group::History),
        // Concave tiers are not part of the guided lessons: authoring one edits both the
        // tier form and the tier table, so a step leaves it open only when it leaves both of
        // those open (a step that blocks nothing).
        concave_tier: allow.contains(&Group::TierForm) && allow.contains(&Group::TierTable),
    }
}

/// The pane and the side panel tab of `target`, as `GuideStepData` carries them.
///
/// The tab is -1 where the control is not in the side panel.
fn place_of(target: &str) -> (GuidePane, i32) {
    match target_place(target) {
        None | Some(TargetPlace::Elsewhere) => (GuidePane::None, -1),
        Some(TargetPlace::Picture) => (GuidePane::Picture, -1),
        Some(TargetPlace::SidePanel(tab)) => (GuidePane::SidePanel, tab.index()),
        Some(TargetPlace::StartCardsOrTiers) => (GuidePane::Start, 0),
    }
}

/// One [`GuideStep`] (number `index` of its guide) as the Slint `GuideStepData` the panel
/// renders.
pub(super) fn step_data(index: usize, step: &GuideStep) -> GuideStepData {
    let actions: Vec<SharedString> = step
        .actions
        .iter()
        .map(|action| SharedString::from(action.as_str()))
        .collect();
    let (target_pane, target_tab) = place_of(&step.highlight_target);
    GuideStepData {
        target_pane,
        target_tab,
        title: step.title.as_str().into(),
        intro: step.intro.as_str().into(),
        actions: ModelRc::new(VecModel::from(actions)),
        check: step.check.as_str().into(),
        why: step.why.as_str().into(),
        waiting: step.waiting.as_str().into(),
        highlight_target: step.highlight_target.as_str().into(),
        completion: step.completion_key(index).into(),
        watches_ui: step.goal.watches_ui(),
        performable: step.can_perform(),
        allow: guide_allow(&step.allow),
    }
}

/// The guide on screen and its step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Running {
    id: String,
    step: i32,
}

/// The guide that is open and the step it is on, `None` while no guide is open.
#[must_use]
pub(super) fn running(ui: &MainWindow) -> Option<Running> {
    let model = ui.global::<GuideModel>();
    model.get_open().then(|| Running {
        id: model.get_guide_id().to_string(),
        step: model.get_step_index(),
    })
}

/// Whether a lesson asked for while `asked` ran may open by itself now: nothing has started
/// since, and no guide waits for its design.
#[must_use]
pub(super) fn may_open_by_itself(
    asked: Option<&Running>,
    now: Option<&Running>,
    launch_pending: bool,
) -> bool {
    !launch_pending && (now.is_none() || now == asked)
}

/// Pushes `guide`'s steps into `GuideModel`, opens its first step and shows that step's stage.
///
/// Any guide that was open is replaced, and a guide that still waits for its new design is
/// forgotten. The stage is the step's view, panels and tab (`stage_nav::apply_stage`, what
/// "Show Me Where" does), shown once, so a guide started from another page does not open on
/// controls that are off screen. Every later step leaves the page alone and offers "Show Me
/// Where". A design the guide asked for has landed and refreshed by then.
pub(super) fn open_guide(ui: &MainWindow, guide: &Guide) {
    runtime::set_launch(None);
    ui.global::<GuideModel>().set_launch_pending(false);
    let steps: Vec<GuideStepData> = guide
        .steps
        .iter()
        .enumerate()
        .map(|(index, step)| step_data(index, step))
        .collect();
    let model = ui.global::<GuideModel>();
    model.set_steps(ModelRc::new(VecModel::from(steps)));
    model.set_guide_id(guide.id.as_str().into());
    model.set_guide_title(guide.title.as_str().into());
    runtime::clear_events();
    // The New Design dialog opens on its Empty template, as the guides describe it.
    ui.global::<EditorModel>().set_new_template_index(0);
    model.invoke_begin();
    super::stage_nav::apply_stage(ui);
}

/// `GuideModel.start_guide`: starts the guide with this id, after arranging the state it
/// starts from. A guide that cannot start says why in a toast.
pub(super) fn start_guide(ui: &MainWindow, id: &str) {
    let Some(guide) = runtime::guide(id) else {
        show_toast(ui, "That tutorial is not available.", MessageKind::Error);
        return;
    };
    let has_design = ui.global::<EditorModel>().get_has_design();
    match plan_start(&guide.starting_state, has_design) {
        StartPlan::Begin => open_guide(ui, &guide),
        StartPlan::Blocked(reason) => show_toast(ui, reason, MessageKind::Info),
        StartPlan::CreateNew {
            template_index,
            spec,
        } => begin_new_design(ui, &guide, template_index, spec.as_ref()),
    }
}

/// Asks the editor for the new design `spec` describes (no material), seeded from gallery card
/// `template_index`. A template lesson is cut from the template's own rough, a lesson that
/// starts from nothing from the worked example's blank. The editor asks about unsaved changes
/// first; the guide opens once the new design is there.
fn begin_new_design(ui: &MainWindow, guide: &Guide, template_index: i32, spec: &FreshDesignSpec) {
    runtime::set_launch(Some(Launch {
        guide_id: guide.id.clone(),
        design_arrived: false,
    }));
    request_new_design(ui, spec, template_index);
    evaluate_launch(ui);
}

/// Presses Create on the New Design dialog's Empty form filled in from `spec`, through the
/// callback the dialog's button calls (so the unsaved-changes question and every other guard
/// apply, and the dialog closes itself once the design is made). Next on the "start a new
/// design" step uses it too.
pub(super) fn request_new_design(ui: &MainWindow, spec: &FreshDesignSpec, template_index: i32) {
    let fields = EmptyFormFields::of(spec);
    ui.global::<EditorModel>().invoke_new_design_create(
        fields.shape_index,
        fields.half_width.into(),
        fields.length_over_width.into(),
        fields.depth.into(),
        fields.gear_index,
        fields.gear_custom.into(),
        fields.symmetry_order.into(),
        fields.mirror,
        fields.material_index,
        template_index,
    );
}

/// What the editor state says about the design a launch waits for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct StateFacts {
    /// The unsaved-changes question was answered but its action has not run yet.
    decision_pending: bool,
}

/// Reads [`StateFacts`] from the editor state, if it can be read right now.
fn state_facts() -> StateFacts {
    let Some(state) = runtime::state() else {
        return StateFacts::default();
    };
    let Ok(st) = state.try_borrow() else {
        // The state is being written (a save landing, a design replaced): not settled.
        return StateFacts {
            decision_pending: true,
        };
    };
    StateFacts {
        decision_pending: st.pending_unsaved_action.is_some() || st.has_resume_save_decision(),
    }
}

/// What the UI sees of the design a launch waits for.
fn observe(ui: &MainWindow, launch: &Launch) -> LaunchObservation {
    let dialog_open = ui.global::<EditorModel>().get_unsaved_dialog_open();
    let facts = state_facts();
    LaunchObservation {
        design_arrived: launch.design_arrived,
        dialog_open,
        decision_pending: facts.decision_pending,
    }
}

/// Checks the launch in progress (if any): opens the guide when its design has arrived,
/// keeps waiting while the editor is still deciding, forgets the launch when nothing will
/// deliver the design. Called right after the editor was asked, whenever it reports a new
/// design, and on every `GuideModel.launch_tick`.
pub(super) fn evaluate_launch(ui: &MainWindow) {
    let model = ui.global::<GuideModel>();
    let Some(launch) = runtime::launch() else {
        model.set_launch_pending(false);
        return;
    };
    match launch_status(&observe(ui, &launch)) {
        LaunchStatus::Ready => {
            runtime::set_launch(None);
            model.set_launch_pending(false);
            if let Some(guide) = runtime::guide(&launch.guide_id) {
                // The design the guide asked for has just landed (it left the page alone for
                // the guide, `gui::editor::landing`).
                open_guide(ui, &guide);
            }
        }
        LaunchStatus::Waiting => {
            model.set_launch_pending(true);
        }
        LaunchStatus::Abandoned => {
            runtime::set_launch(None);
            model.set_launch_pending(false);
        }
    }
}

#[cfg(test)]
mod pane_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::editor::state::EditorState;
    use std::{cell::RefCell, rc::Rc};
    // The very constant `EditorModel.new_design_create`'s callback passes, not a copy of it.
    use crate::gui::editor::callbacks::FIXED_CYLINDER_PREFORM_SIDES;
    use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
    use pleochroma_editor::{
        guide::{
            Goal, GuideCatalog, GuideCategory, NEEDS_A_DESIGN, StartingState,
            build_this_design_guide, lesson_start_spec,
        },
        loading::{parse_new_design_form, parse_preform_form},
        material::gear_choice_to_teeth,
        templates::template_cards,
    };
    use slint::Model as _;

    /// The design the New Design dialog's Empty form builds from `fields`: the same parsing,
    /// in the same order, as `EditorModel.new_design_create`'s callback.
    fn design_the_form_builds(fields: &EmptyFormFields) -> FreshDesignSpec {
        let gear_teeth =
            gear_choice_to_teeth(fields.gear_index, &fields.gear_custom).expect("a gear");
        let preform = parse_preform_form(
            fields.shape_index,
            &fields.half_width,
            &fields.length_over_width,
            &fields.depth,
            FIXED_CYLINDER_PREFORM_SIDES,
        )
        .expect("a preform");
        parse_new_design_form(
            gear_teeth,
            preform,
            &fields.symmetry_order,
            fields.mirror,
            fields.material_index,
        )
        .expect("a design")
    }

    #[test]
    fn every_tutorial_starts_on_the_open_design_or_a_new_one() {
        let design = Design::new(
            PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let generated = build_this_design_guide(&design, None, "Round", "start-test")
            .expect("a lesson for the round brilliant");
        assert_eq!(generated.starting_state, StartingState::CurrentDesign);
        let catalog = GuideCatalog::new();
        // Current, open, new and template starts.
        let mut seen = [0_usize; 4];
        for guide in catalog.all().iter().chain([&generated]) {
            let open = plan_start(&guide.starting_state, true);
            let closed = plan_start(&guide.starting_state, false);
            let kind = match &guide.starting_state {
                StartingState::CurrentDesign => {
                    assert_eq!(open, StartPlan::Begin, "{}", guide.id);
                    assert_eq!(closed, StartPlan::Begin, "{}", guide.id);
                    0
                }
                StartingState::RequiresOpenDesign => {
                    assert_eq!(open, StartPlan::Begin, "{}", guide.id);
                    assert_eq!(closed, StartPlan::Blocked(NEEDS_A_DESIGN), "{}", guide.id);
                    1
                }
                StartingState::NewEmpty => {
                    for plan in [open, closed] {
                        assert!(
                            matches!(
                                plan,
                                StartPlan::CreateNew {
                                    template_index: 0,
                                    ..
                                }
                            ),
                            "{}: {plan:?}",
                            guide.id
                        );
                    }
                    2
                }
                StartingState::Template(card) => {
                    let wanted = i32::try_from(*card).expect("a gallery card");
                    for plan in [open, closed] {
                        assert!(
                            matches!(
                                plan,
                                StartPlan::CreateNew { template_index, .. }
                                    if template_index == wanted
                            ),
                            "{}: {plan:?}",
                            guide.id
                        );
                    }
                    3
                }
            };
            seen[kind] += 1;
        }
        assert!(seen.iter().all(|&count| count > 0), "{seen:?}");
    }

    #[test]
    fn the_form_builds_exactly_the_design_every_lesson_start_asks_for() {
        for card in 0..template_cards().len() {
            let spec = match plan_start(&StartingState::Template(card), false) {
                StartPlan::CreateNew { spec, .. } => spec,
                other => panic!("card {card} does not create a design: {other:?}"),
            };
            assert_eq!(
                design_the_form_builds(&EmptyFormFields::of(spec.as_ref())),
                *spec,
                "card {card}"
            );
        }
    }

    #[test]
    fn a_template_lesson_asks_the_form_for_the_templates_own_rough() {
        // The Standard Round Brilliant's rough is 3.4 deep (`tall_rough`, so the template can
        // be created in a material with a much deeper pavilion): its culet lies 0.88 below the
        // middle, which the 1.50-deep blank of an empty start would clip flat.
        let fields = EmptyFormFields::of(&lesson_start_spec(1));
        assert_eq!(fields.shape_index, CYLINDER_SHAPE_INDEX);
        assert_eq!(
            (
                fields.half_width.as_str(),
                fields.length_over_width.as_str(),
                fields.depth.as_str()
            ),
            ("1.5", "1", "3.4")
        );
        assert_eq!(fields.symmetry_order, "8");
        assert!(fields.mirror);
        assert_eq!(fields.material_index, NO_MATERIAL_INDEX);

        // An empty start keeps the worked example's blank, 1.50 deep.
        let empty = EmptyFormFields::of(&lesson_start_spec(0));
        assert_eq!(empty.depth, "1.5");
        assert_eq!(
            design_the_form_builds(&empty).preform,
            PreformSpec::cylinder(FIXED_CYLINDER_PREFORM_SIDES, 1.5, 1.0, 1.5)
        );
    }

    #[test]
    fn only_a_step_with_a_recipe_reaches_the_panel_as_performable() {
        use pleochroma_editor::guide::{InspectorTab, Perform};
        let guide = sample_guide();
        assert!(!step_data(0, &guide.steps[0]).performable, "a reading step");
        assert!(
            !step_data(1, &guide.steps[1]).performable,
            "an action step without a recipe only skips"
        );
        let with_recipe = guide.steps[1]
            .clone()
            .perform(Perform::InspectorTab(InspectorTab::Preform));
        assert!(step_data(1, &with_recipe).performable);
    }

    #[test]
    fn a_step_leaves_exactly_the_groups_it_allows_open() {
        let allow = guide_allow(&[Group::Solve, Group::History]);
        assert!(allow.solve && allow.history);
        assert!(!allow.new_design && !allow.tier_form && !allow.tier_table);
        assert!(!allow.design_settings && !allow.preform_tab && !allow.advanced);
        assert!(!allow.view_tabs && !allow.file_ops);
    }

    #[test]
    fn concave_tiers_are_open_only_when_both_the_form_and_the_table_are() {
        assert!(guide_allow(pleochroma_editor::guide::ALL_GROUPS).concave_tier);
        assert!(!guide_allow(&[Group::TierForm]).concave_tier);
        assert!(!guide_allow(&[Group::TierTable]).concave_tier);
        assert!(guide_allow(&[Group::TierForm, Group::TierTable]).concave_tier);
        assert!(!guide_allow(&[]).concave_tier);
    }

    fn sample_guide() -> Guide {
        Guide::new("sample", "Sample", "A sample.", GuideCategory::Tiers)
            .step(GuideStep::new("Read", "Read this."))
            .step(
                GuideStep::new("Show the inspector", "Open a tab.")
                    .actions(["Click the Preform tab."])
                    .check("the Preform tab.")
                    .goal(
                        Goal::InspectorTab(pleochroma_editor::guide::InspectorTab::Preform),
                        "the Preform tab",
                    )
                    .highlight("preform_tab")
                    .allow(&[Group::PreformTab]),
            )
    }

    #[test]
    fn a_lesson_opens_by_itself_only_when_nothing_else_was_started() {
        let at = |id: &str, step| Running {
            id: id.to_owned(),
            step,
        };
        let rows = [
            (None, None, false, true),
            (Some(at("a", 1)), None, false, true),
            (Some(at("a", 1)), Some(at("a", 1)), false, true),
            (Some(at("a", 1)), Some(at("a", 2)), false, false),
            (Some(at("a", 1)), Some(at("b", 1)), false, false),
            (None, Some(at("a", 0)), false, false),
            (None, None, true, false),
            (Some(at("a", 1)), Some(at("a", 1)), true, false),
        ];
        for (asked, now, pending, answer) in rows {
            assert_eq!(
                may_open_by_itself(asked.as_ref(), now.as_ref(), pending),
                answer,
                "{asked:?} {now:?} {pending}"
            );
        }
    }

    #[test]
    fn the_running_guide_is_read_from_the_window() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("a test window");
            let model = ui.global::<GuideModel>();
            model.set_guide_id("welcome-tour".into());
            model.set_open(false);
            assert_eq!(running(&ui), None);
            model.set_open(true);
            model.set_step_index(2);
            assert_eq!(
                running(&ui),
                Some(Running {
                    id: "welcome-tour".to_owned(),
                    step: 2
                })
            );
        });
    }

    #[test]
    fn a_guide_that_opens_ends_a_waiting_start() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("a test window");
            let model = ui.global::<GuideModel>();
            runtime::set_launch(Some(Launch {
                guide_id: "worked".into(),
                design_arrived: false,
            }));
            model.set_launch_pending(true);
            open_guide(&ui, &sample_guide());
            assert!(runtime::launch().is_none());
            assert!(!model.get_launch_pending());
            assert_eq!(model.get_guide_id().as_str(), "sample");
            runtime::mark_new_design_arrived();
            evaluate_launch(&ui);
            assert_eq!(model.get_guide_id().as_str(), "sample");
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn a_guide_shows_its_first_stage_when_it_opens() {
        use pleochroma_editor::guide::{InspectorTab, Perform, StageView, stage_for};
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("a test window");
            let state = Rc::new(RefCell::new(EditorState::fresh()));
            runtime::install_state(&state);
            let guide = Guide::new(
                "first-stage",
                "First stage",
                "A guide.",
                GuideCategory::Tiers,
            )
            .step(
                GuideStep::new("Open", "Open a tab.")
                    .actions(["Click the Preform tab."])
                    .check("the Preform tab.")
                    .goal(
                        Goal::InspectorTab(InspectorTab::Preform),
                        "the Preform tab",
                    )
                    .perform(Perform::InspectorTab(InspectorTab::Preform)),
            );
            assert_eq!(stage_for(&guide, 0).view, StageView::Tiers);
            runtime::register_generated(guide).expect("the guide is registered");
            let model = ui.global::<GuideModel>();
            let shown = |how: &str| {
                assert!(model.get_open(), "{how}");
                assert_eq!(model.get_step_index(), 0, "{how}");
                assert_eq!(ui.get_active_tab(), 0, "{how}");
            };

            runtime::set_launch(Some(Launch {
                guide_id: "first-stage".into(),
                design_arrived: true,
            }));
            ui.set_active_tab(1);
            evaluate_launch(&ui);
            shown("after a launch");

            model.set_open(false);
            ui.global::<EditorModel>().set_has_design(true);
            ui.set_active_tab(1);
            start_guide(&ui, "first-stage");
            shown("on the open design");
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn a_reading_step_reaches_the_panel_as_manual() {
        let guide = sample_guide();
        let data = step_data(0, &guide.steps[0]);
        assert_eq!(data.completion.as_str(), "manual");
        assert!(!data.watches_ui);
        assert!(data.allow.new_design, "a reading step locks nothing");
    }

    #[test]
    fn an_automatic_step_reaches_the_panel_with_its_key_target_and_locks() {
        let guide = sample_guide();
        let data = step_data(1, &guide.steps[1]);
        assert_eq!(data.completion.as_str(), "goal:1");
        assert!(
            data.watches_ui,
            "the inspector tab changes without the design changing"
        );
        assert_eq!(data.highlight_target.as_str(), "preform_tab");
        assert_eq!(data.title.as_str(), "Show the inspector");
        assert_eq!(data.waiting.as_str(), "the Preform tab");
        assert!(data.allow.preform_tab && !data.allow.solve);
        assert_eq!(data.actions.row_count(), 1);
    }
}
