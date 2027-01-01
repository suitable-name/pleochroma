//! Tests of the web judge: goal judging from state, the web's view tabs and stage
//! mapping, and the facts the browser reports.

use super::*;
use pleochroma_cut_core::ConstraintTier;
use pleochroma_editor::guide::{
    Group, InspectorTab, MANUAL, NEW_DESIGN_CREATED, WORKED_EXAMPLE_ID, WebLibrary,
    steps::STEPS,
    viewing_events::{
        FACET_PICKED, GLOSSARY_SEARCHED, HELP_OPENED, OPTICAL_DIAGNOSTICS_ENABLED, PALETTE_OPENED,
        PREFERENCES_CLOSED, UI_SCALE_CHANGED,
    },
    worked_example_guide,
};

#[test]
fn a_view_mode_has_a_tab_exactly_when_the_plan_accepts_it() {
    use crate::guide_perform::plan;
    use pleochroma_editor::guide::Perform;
    for mode in 0..=5 {
        assert_eq!(
            tab_for_view_mode(mode).is_some(),
            plan(&Perform::ViewMode(mode)).is_ok(),
            "view mode {mode}"
        );
    }
    assert_eq!(tab_for_view_mode(0), Some(SOLID_TAB));
    assert_eq!(tab_for_view_mode(3), Some(DIAGRAM_TAB));
    assert_eq!(tab_for_view_mode(1), Some(RENDER_TAB));
    assert_eq!(tab_for_view_mode(4), Some(RENDER_TAB));
    assert_eq!(tab_for_view_mode(2), None);
}

/// Whether some browser tab can satisfy `goal`, looking only at view modes: a goal made only
/// of view modes the browser has no tab for can never be met.
fn reachable(goal: &Goal) -> bool {
    match goal {
        Goal::ViewMode(mode) => tab_for_view_mode(*mode).is_some(),
        Goal::Any(goals) => goals.iter().any(reachable),
        Goal::All(goals) => goals.iter().all(reachable),
        _ => true,
    }
}

#[test]
fn no_offered_step_waits_for_a_view_mode_the_browser_has_no_tab_for() {
    let mut offers = crate::guide_runner::Offers::new();
    offers.set_library(true);
    let guides = offers.offered();
    assert!(!guides.is_empty(), "no lesson is offered");
    for guide in guides {
        for step in &guide.steps {
            assert!(
                reachable(&step.goal),
                "{} / {:?} waits for {:?}, which the browser has no tab for",
                guide.id,
                step.title,
                step.goal
            );
        }
    }
}

fn facts(view_tab: i32, inspector_tab: i32) -> UiFacts {
    UiFacts {
        view_tab,
        inspector_tab,
        ..UiFacts::default()
    }
}

fn design_with_girdle() -> Design {
    let mut design = Design::new(
        PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material.name = Some("Diamond".to_owned());
    design
}

fn step_with(goal: Goal) -> GuideStep {
    GuideStep::new("Step", "Do it.").goal(goal, "it")
}

#[test]
fn the_render_tab_shows_the_one_renderer_its_quality_pill_picks() {
    assert_eq!(view_modes(RENDER_TAB, 0), [1]);
    assert_eq!(view_modes(RENDER_TAB, 1), [4]);
    assert_eq!(view_modes(SOLID_TAB, 0), [0]);
    assert_eq!(view_modes(SOLID_TAB, 1), [0]);
    assert_eq!(view_modes(DIAGRAM_TAB, 0), [3]);
    assert_eq!(view_modes(DIAGRAM_TAB, 1), [3]);
    assert_eq!(engine_for_view_mode(1), Some(0));
    assert_eq!(engine_for_view_mode(4), Some(1));
    assert_eq!(engine_for_view_mode(0), None);
    assert_eq!(engine_for_view_mode(3), None);
    let design = design_with_girdle();
    let path = step_with(Goal::Any(vec![Goal::ViewMode(1), Goal::ViewMode(2)]));
    let ray = step_with(Goal::Any(vec![Goal::ViewMode(4), Goal::ViewMode(5)]));
    let diagram = step_with(Goal::ViewMode(3));
    let solid = step_with(Goal::ViewMode(0));
    for (tab, engine, expected) in [
        (RENDER_TAB, 0, [true, false, false, false]),
        (RENDER_TAB, 1, [false, true, false, false]),
        (SOLID_TAB, 0, [false, false, false, true]),
        (DIAGRAM_TAB, 0, [false, false, true, false]),
    ] {
        let mut shown = facts(tab, 0);
        shown.render_engine = engine;
        let got = [&path, &ray, &diagram, &solid]
            .map(|step| goal_is_met(step, Some(&design), &shown, &[]));
        assert_eq!(got, expected, "view tab {tab} with engine {engine}");
    }
}

/// The web view of the step titled `title` in `guide_id`.
fn web_step(guide_id: &str, title: &str) -> GuideStep {
    let catalogue = pleochroma_editor::guide::GuideCatalog::new();
    let guide = catalogue
        .web_guide(guide_id, WebLibrary::Available)
        .unwrap_or_else(|| panic!("{guide_id} is offered on the web"));
    guide
        .steps
        .into_iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("{guide_id} has no step titled {title:?}"))
}

#[test]
fn the_render_tab_counts_as_the_renderer_its_quality_pill_shows() {
    let step = web_step("viewing-solid-picking", "A Ray-Traced picture");
    let design = design_with_girdle();
    let mut shown = facts(RENDER_TAB, 0);
    shown.render_engine = 0;
    assert!(
        !goal_is_met(&step, Some(&design), &shown, &[]),
        "Path-Traced is not the Ray-Traced view"
    );
    shown.render_engine = 1;
    assert!(goal_is_met(&step, Some(&design), &shown, &[]));
}

#[test]
fn opening_the_render_tab_completes_whatever_renderer_it_shows() {
    let step = web_step("viewing-live-render", "Open the Render tab");
    let design = design_with_girdle();
    for engine in [0, 1] {
        let mut shown = facts(RENDER_TAB, 0);
        shown.render_engine = engine;
        assert!(
            goal_is_met(&step, Some(&design), &shown, &[]),
            "engine {engine}"
        );
    }
    let solid = facts(SOLID_TAB, 0);
    assert!(
        !goal_is_met(&step, Some(&design), &solid, &[]),
        "the Solid tab is not the Render view"
    );
}

#[test]
fn show_me_where_for_deep_solve_opens_the_optimize_tab() {
    let step = GuideStep::new("Run it", "Run Deep Solve.").highlight("deep_solve_button");
    let wanted = wanted_of(&Stage::default(), &step);
    assert_eq!(wanted.inspector_tab, Some(InspectorTab::Optimize));
    let plain = GuideStep::new("Read", "Read it.");
    assert_eq!(wanted_of(&Stage::default(), &plain).inspector_tab, None);
}

#[test]
fn the_stone_tab_is_inspector_tab_five() {
    assert_eq!(web_inspector_tab_of("stone_tab"), Some(InspectorTab::Stone));
    let step = GuideStep::new("Pick a material", "Pick a material.").highlight("stone_tab");
    let wanted = wanted_of(&Stage::default(), &step);
    assert_eq!(wanted.inspector_tab, Some(InspectorTab::Stone));
    assert_eq!(
        mismatch(&wanted, &shown(SOLID_TAB, 0)).as_deref(),
        Some("Open the Stone tab")
    );
    assert_eq!(mismatch(&wanted, &shown(SOLID_TAB, 5)), None);
}

#[test]
fn the_inspector_tab_is_compared_as_it_is() {
    let design = design_with_girdle();
    let preform = step_with(Goal::InspectorTab(InspectorTab::Preform));
    assert!(goal_is_met(&preform, Some(&design), &facts(1, 1), &[]));
    assert!(!goal_is_met(&preform, Some(&design), &facts(1, 0), &[]));
}

#[test]
fn a_reading_step_is_never_met_from_state() {
    let design = design_with_girdle();
    let reading = GuideStep::new("Read", "Read it.");
    assert!(!goal_is_met(&reading, Some(&design), &facts(1, 0), &[]));
    assert!(!goal_is_met(&reading, None, &facts(1, 0), &[]));
}

#[test]
fn an_event_goal_needs_the_event_and_no_design() {
    let waits = step_with(Goal::Event(NEW_DESIGN_CREATED.to_owned()));
    let seen = [NEW_DESIGN_CREATED.to_owned()];
    assert!(!goal_is_met(&waits, None, &facts(1, 0), &[]));
    assert!(goal_is_met(&waits, None, &facts(1, 0), &seen));
    let design = design_with_girdle();
    assert!(goal_is_met(&waits, Some(&design), &facts(1, 0), &seen));
    assert!(!goal_is_met(&waits, Some(&design), &facts(1, 0), &[]));
}

#[test]
fn the_user_guide_step_waits_for_the_dialog() {
    let step = web_step("app-help-viewer", "Open the User Guide");
    assert!(
        !goal_is_met(&step, None, &facts(1, 0), &[]),
        "the dialog has not opened yet"
    );
    assert!(
        goal_is_met(&step, None, &facts(1, 0), &[HELP_OPENED.to_owned()]),
        "the User Guide dialog raised help_opened"
    );
}

#[test]
fn a_goal_about_the_design_is_not_met_without_one() {
    let fresh = step_with(Goal::FreshDesign {
        gear_teeth: 96,
        symmetry_order: 8,
        mirror: true,
    });
    assert!(!goal_is_met(&fresh, None, &facts(1, 0), &[]));
    let tier = step_with(Goal::tier("G1", 90.0));
    assert!(!goal_is_met(&tier, None, &facts(1, 0), &[]));
    assert!(!is_design_free(&Goal::SolvedClosed));
    assert!(!is_design_free(&Goal::All(vec![
        Goal::ViewMode(1),
        Goal::Material("Diamond".to_owned())
    ])));
    assert!(is_design_free(&Goal::All(vec![
        Goal::Event(NEW_DESIGN_CREATED.to_owned()),
        Goal::ViewMode(3)
    ])));
}

#[test]
fn the_solve_verdict_and_the_material_come_from_the_facts_and_the_design() {
    let design = design_with_girdle();
    let solved = step_with(Goal::SolvedClosed);
    let mut shown = facts(1, 0);
    assert!(!goal_is_met(&solved, Some(&design), &shown, &[]));
    shown.solved_closed = true;
    assert!(goal_is_met(&solved, Some(&design), &shown, &[]));
    let diamond = step_with(Goal::Material("diamond".to_owned()));
    assert!(goal_is_met(&diamond, Some(&design), &shown, &[]));
    let ruby = step_with(Goal::Material("Ruby".to_owned()));
    assert!(!goal_is_met(&ruby, Some(&design), &shown, &[]));
}

#[test]
fn the_walkthrough_keeps_its_ten_steps_locks_and_goals_on_the_web() {
    let catalogue = pleochroma_editor::guide::GuideCatalog::new();
    let web = catalogue
        .web_guide(WORKED_EXAMPLE_ID, WebLibrary::Available)
        .expect("the walkthrough is offered");
    assert_eq!(web.steps.len(), STEPS.len());
    for (index, (step, shared)) in web.steps.iter().zip(STEPS).enumerate() {
        assert_eq!(step.title, shared.title, "step {index}");
        // The web view keeps every lock group the shared step leaves open.
        assert!(
            shared.allow.iter().all(|group| step.allow.contains(group)),
            "the locks of step {index}"
        );
        assert_eq!(
            step.is_manual(),
            shared.completion == MANUAL,
            "step {index} is manual exactly where the shared step is"
        );
    }
    let first = &web.steps[0];
    assert_eq!(first.goal.events(), [NEW_DESIGN_CREATED]);
    // It is the same guide the desktop shows, reworded: same number of steps.
    assert_eq!(worked_example_guide().steps.len(), web.steps.len());
}

#[test]
fn a_wish_for_a_view_knows_which_tabs_fit() {
    assert!(ViewWish::Any.fits(RENDER_TAB) && ViewWish::Any.fits(DIAGRAM_TAB));
    assert!(ViewWish::Render.fits(RENDER_TAB) && !ViewWish::Render.fits(SOLID_TAB));
    assert!(ViewWish::Edit.fits(SOLID_TAB) && ViewWish::Edit.fits(DIAGRAM_TAB));
    assert!(!ViewWish::Edit.fits(RENDER_TAB));
    assert!(ViewWish::Solid.fits(SOLID_TAB) && !ViewWish::Solid.fits(DIAGRAM_TAB));
    assert!(ViewWish::Diagram.fits(DIAGRAM_TAB) && !ViewWish::Diagram.fits(SOLID_TAB));
    assert_eq!(ViewWish::Any.target(), None);
    assert_eq!(ViewWish::Edit.target(), Some(SOLID_TAB));
    assert_eq!(ViewWish::Render.target(), Some(RENDER_TAB));
}

fn shown(view_tab: i32, inspector_tab: i32) -> Shown {
    Shown {
        view_tab,
        inspector_tab,
        inspector_collapsed: false,
    }
}

#[test]
fn a_step_on_the_wrong_tab_is_reported_with_what_to_do() {
    let wanted = Wanted {
        view: ViewWish::Edit,
        inspector_tab: Some(InspectorTab::Preform),
        keep_look: None,
        history_view: None,
    };
    assert_eq!(mismatch(&wanted, &shown(SOLID_TAB, 1)), None);
    assert_eq!(mismatch(&wanted, &shown(DIAGRAM_TAB, 1)), None);
    assert_eq!(
        mismatch(&wanted, &shown(RENDER_TAB, 1)).as_deref(),
        Some("Switch to the Solid tab")
    );
    assert_eq!(
        mismatch(&wanted, &shown(RENDER_TAB, 0)).as_deref(),
        Some("Switch to the Solid tab and open the Preform tab")
    );
    assert_eq!(
        mismatch(&wanted, &shown(SOLID_TAB, 3)).as_deref(),
        Some("Open the Preform tab")
    );
    let folded = Shown {
        inspector_collapsed: true,
        ..shown(SOLID_TAB, 1)
    };
    assert_eq!(
        mismatch(&wanted, &folded).as_deref(),
        Some("Open the Preform tab"),
        "a folded inspector shows no tab"
    );
}

#[test]
fn a_render_step_is_aligned_whatever_the_step_allows() {
    let step = GuideStep::new("Ray", "Ray.")
        .goal(Goal::ViewMode(4), "The Ray-Traced view")
        .allow(&[Group::History]);
    assert!(
        !step.allow.contains(&Group::ViewTabs),
        "the step leaves no view tab group open"
    );
    let wanted = wanted_of(
        &Stage {
            view: StageView::Look,
            ..Stage::default()
        },
        &step,
    );
    assert_eq!(wanted.view, ViewWish::Render);
    let solid = shown(SOLID_TAB, 0);
    assert_eq!(
        mismatch(&wanted, &solid).as_deref(),
        Some("Switch to the Render tab")
    );
    assert_eq!(moves(&wanted, &solid), (Some(RENDER_TAB), None));
}

#[test]
fn show_me_where_moves_only_what_is_wrong() {
    let wanted = Wanted {
        view: ViewWish::Edit,
        inspector_tab: Some(InspectorTab::Optimize),
        keep_look: None,
        history_view: None,
    };
    assert_eq!(
        moves(&wanted, &shown(RENDER_TAB, 0)),
        (Some(SOLID_TAB), Some(2))
    );
    assert_eq!(moves(&wanted, &shown(DIAGRAM_TAB, 2)), (None, None));
    assert_eq!(moves(&wanted, &shown(SOLID_TAB, 0)), (None, Some(2)));
}

#[test]
fn the_browsers_hint_names_the_tab_as_the_shared_type_does() {
    let wanted_tab = |tab| Wanted {
        view: ViewWish::Any,
        inspector_tab: tab,
        keep_look: None,
        history_view: None,
    };
    for (tab, elsewhere) in [
        (InspectorTab::Preform, 0),
        (InspectorTab::Optimize, 0),
        (InspectorTab::History, 0),
        (InspectorTab::Stone, 0),
        (InspectorTab::Tier, 1),
    ] {
        let wanted = wanted_tab(Some(tab));
        let hint = format!("Open the {} tab", tab.label());
        let other = shown(SOLID_TAB, elsewhere);
        assert_eq!(mismatch(&wanted, &other), Some(hint.clone()), "{tab:?}");
        assert_eq!(moves(&wanted, &other), (None, Some(tab.index())), "{tab:?}");
        let own = shown(SOLID_TAB, tab.index());
        assert_eq!(mismatch(&wanted, &own), None, "{tab:?}");
        assert_eq!(moves(&wanted, &own), (None, None), "{tab:?}");
        let folded = Shown {
            inspector_collapsed: true,
            ..own
        };
        assert_eq!(mismatch(&wanted, &folded), Some(hint), "{tab:?}");
        assert_eq!(moves(&wanted, &folded), (None, None), "{tab:?}");
    }
    let none = wanted_tab(None);
    assert_eq!(mismatch(&none, &shown(SOLID_TAB, 0)), None);
    assert_eq!(
        mismatch(&wanted_tab(Some(InspectorTab::History)), &shown(SOLID_TAB, 0)).as_deref(),
        Some("Open the History tab")
    );
}

#[test]
fn a_step_that_waits_for_an_inspector_tab_does_not_insist_on_one() {
    let reading = step_with(Goal::InspectorTab(InspectorTab::Preform));
    let stage = Stage {
        view: StageView::Tiers,
        inspector_tab: Some(InspectorTab::Tier),
        ..Stage::default()
    };
    assert_eq!(wanted_of(&stage, &reading).inspector_tab, None);
    let tier = step_with(Goal::tier("G1", 90.0));
    assert_eq!(
        wanted_of(&stage, &tier).inspector_tab,
        Some(InspectorTab::Tier)
    );
    let any_of = step_with(Goal::Any(vec![
        Goal::InspectorTab(InspectorTab::Optimize),
        Goal::ViewMode(0),
    ]));
    assert_eq!(wanted_of(&stage, &any_of).inspector_tab, None);
}

#[test]
fn the_stage_of_a_step_maps_onto_the_web_tabs() {
    let step = step_with(Goal::SolvedClosed);
    let of = |view, solid_view_mode| {
        wanted_of(
            &Stage {
                view,
                solid_view_mode,
                ..Stage::default()
            },
            &step,
        )
        .view
    };
    assert_eq!(of(StageView::Look, None), ViewWish::Render);
    assert_eq!(of(StageView::Tiers, None), ViewWish::Edit);
    assert_eq!(of(StageView::Tiers, Some(3)), ViewWish::Diagram);
    assert_eq!(of(StageView::Tiers, Some(0)), ViewWish::Solid);
    assert_eq!(of(StageView::Either, None), ViewWish::Any);
    assert_eq!(of(StageView::Either, Some(3)), ViewWish::Diagram);
}

#[test]
fn a_step_past_the_end_of_a_lesson_asks_for_nothing() {
    let guide = worked_example_guide();
    let nothing = wanted(&guide, guide.steps.len() + 3);
    assert_eq!(nothing.view, ViewWish::Any);
    assert_eq!(nothing.inspector_tab, None);
}

mod web_facts;

mod design_lighting;
mod high_contrast;
mod history;
mod interface_mode;
mod keep_trial;
mod library_narrowed;
mod meets;
mod optimize_view;
mod planner_results;
mod relations;
mod surface_finish;
mod walkthrough;
