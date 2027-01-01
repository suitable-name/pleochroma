//! Validates recipe boundaries and checks which UI reports recipes can change.

use super::{Sim, guide_named, walk_from};
use crate::guide::{
    Goal, Guide, GuideCatalog, GuideFacts, HistoryView, InspectorTab, Interface, OptimizeView,
    Perform, StartingState, UiFact, WORKED_EXAMPLE_ID, WebLibrary, default_perform,
    perform_table::MAIN_RING, viewing_events::SNAP_TOGGLED,
};

#[test]
fn the_worked_example_types_its_pavilion_angle_without_a_sign() {
    let typed = Perform::add_tier("40.0", 2, "0.56", "P1", MAIN_RING);
    let guide = guide_named(WORKED_EXAMPLE_ID);
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "Add the pavilion main facets")
        .expect("the worked example adds the pavilion mains");
    assert_eq!(step.perform.as_ref(), Some(&typed));

    let mut sim = Sim::start(&StartingState::NewEmpty).expect("an empty start");
    assert!(sim.play(&typed).expect("the tier is added"));
    assert_eq!(
        sim.session.design.tiers[0].angle_deg.to_bits(),
        (-40.0_f64).to_bits()
    );
}

pub(super) fn assert_no_default_perform(goal: &Goal) {
    let diagram = Goal::ViewMode(3);
    let all = Goal::All(vec![diagram.clone(), Goal::All(vec![goal.clone()])]);
    let any = Goal::Any(vec![diagram.clone(), goal.clone()]);
    let nested_any = Goal::All(vec![diagram, any.clone()]);
    for goal in [goal, &all, &any, &nested_any] {
        assert_eq!(default_perform(goal), None, "{goal:?}");
    }
}

#[test]
fn inspector_tab_recipes_use_only_real_tabs() {
    let mut sim = Sim::start(&StartingState::NewEmpty).expect("an empty start");
    for (index, tab) in [
        (0, InspectorTab::Tier),
        (1, InspectorTab::Preform),
        (2, InspectorTab::Optimize),
        (4, InspectorTab::History),
        (5, InspectorTab::Stone),
    ] {
        let goal = Goal::inspector_tab(index).expect("a supported inspector tab");
        let recipe = Perform::inspector_tab(index).expect("a supported inspector tab");
        assert_eq!(recipe, Perform::InspectorTab(tab));
        assert_eq!(recipe.problem(), None);
        assert_eq!(default_perform(&goal), Some(recipe.clone()));
        assert!(!sim.met(&goal));
        assert!(sim.play(&recipe).expect("the tab opens"));
        assert_eq!(sim.reports.inspector_tab, Some(tab));
        assert!(sim.met(&goal));
    }
    for index in [-1, 3, 6, 9] {
        let message = format!("inspector tab {index} does not exist");
        assert_eq!(Perform::inspector_tab(index), Err(message.clone()));
        assert_eq!(Goal::inspector_tab(index).err(), Some(message));
    }
}

#[test]
fn ui_fact_goals_without_a_recipe_imply_none_and_navigation_preserves_their_values() {
    let reports = GuideFacts {
        history_view: Some(HistoryView::Trials),
        optimize_view: Some(OptimizeView::Tune),
        library_narrowed: Some(false),
        rough_axis_known: Some(true),
        interface: Some(Interface::Simple),
        high_contrast: Some(true),
        larger_handles: Some(false),
        ..GuideFacts::UNKNOWN
    };
    let facts = [
        UiFact::LibraryNarrowed(false),
        UiFact::RoughAxisKnown(true),
        UiFact::Interface(Interface::Simple),
        UiFact::HighContrast(true),
        UiFact::LargerHandles(false),
    ];
    let mut sim = Sim::start(&StartingState::NewEmpty).expect("an empty start");
    for fact in facts {
        let goal = Goal::Ui(fact);
        assert_no_default_perform(&goal);
        assert!(!sim.met(&goal));
    }

    sim.reports.clone_from(&reports);
    let navigation = Goal::All(vec![
        Goal::Event(SNAP_TOGGLED.to_owned()),
        Goal::All(vec![
            Goal::ViewMode(3),
            Goal::InspectorTab(InspectorTab::History),
        ]),
    ]);
    let recipe = default_perform(&navigation).expect("a recipe for Diagram, History and Snap");
    assert_eq!(
        recipe,
        Perform::ViewMode(3)
            .then(Perform::InspectorTab(InspectorTab::History))
            .then(Perform::command("view.snap")),
    );
    assert!(!sim.met(&navigation));
    assert!(sim.play(&recipe).expect("navigation and Snap complete"));
    assert!(sim.met(&navigation));
    assert_eq!(
        sim.reports,
        GuideFacts {
            view_mode: Some(3),
            inspector_tab: Some(InspectorTab::History),
            ..reports
        }
    );
    for fact in facts {
        assert!(sim.met(&Goal::Ui(fact)));
    }
}

#[test]
fn history_and_optimize_view_facts_imply_view_recipes() {
    let mut sim = Sim::start(&StartingState::NewEmpty).expect("an empty start");
    for (fact, recipe) in [
        (
            UiFact::HistoryView(HistoryView::Steps),
            Perform::HistoryView(HistoryView::Steps),
        ),
        (
            UiFact::HistoryView(HistoryView::Trials),
            Perform::HistoryView(HistoryView::Trials),
        ),
        (
            UiFact::HistoryView(HistoryView::Variants),
            Perform::HistoryView(HistoryView::Variants),
        ),
        (
            UiFact::OptimizeView(OptimizeView::Search),
            Perform::OptimizeView(OptimizeView::Search),
        ),
        (
            UiFact::OptimizeView(OptimizeView::Tune),
            Perform::OptimizeView(OptimizeView::Tune),
        ),
        (
            UiFact::OptimizeView(OptimizeView::Paths),
            Perform::OptimizeView(OptimizeView::Paths),
        ),
    ] {
        let goal = Goal::Ui(fact);
        assert_eq!(default_perform(&goal), Some(recipe.clone()), "{goal:?}");
        assert_eq!(recipe.problem(), None, "{goal:?}");
        assert!(!sim.met(&goal), "{goal:?}");
        assert!(sim.play(&recipe).expect("the view is picked"), "{goal:?}");
        assert!(sim.met(&goal), "{goal:?}");
    }

    let tune = Goal::All(vec![
        Goal::InspectorTab(InspectorTab::Optimize),
        Goal::Ui(UiFact::OptimizeView(OptimizeView::Tune)),
    ]);
    let recipe = default_perform(&tune).expect("the tab and the view are both implied");
    assert_eq!(
        recipe,
        Perform::InspectorTab(InspectorTab::Optimize)
            .then(Perform::OptimizeView(OptimizeView::Tune)),
    );
    let mut sim = Sim::start(&StartingState::NewEmpty).expect("an empty start");
    assert!(!sim.met(&tune));
    assert!(sim.play(&recipe).expect("the tab and view open"));
    assert!(sim.met(&tune));
    assert_eq!(sim.reports.inspector_tab, Some(InspectorTab::Optimize));
    assert_eq!(sim.reports.optimize_view, Some(OptimizeView::Tune));
}

#[test]
fn yield_recipe_needs_a_positive_finite_girdle_width() {
    for width in [0.0, -0.0, -6.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let recipe = Perform::Yield {
            girdle_diameter_mm: width,
        };
        assert_eq!(
            recipe.problem().as_deref(),
            Some("a girdle width must be a positive number"),
            "{width}"
        );
    }
    assert_eq!(
        Perform::Yield {
            girdle_diameter_mm: 6.5,
        }
        .problem(),
        None
    );
}

#[test]
fn the_yield_lesson_recipes_set_eight_mm_and_solve_on_desktop_and_web() {
    let catalog = GuideCatalog::new();
    let id = "solving-yield-carat";
    assert_yield_lesson_recipes(catalog.get(id).expect("the yield lesson is registered"));
    for library in [WebLibrary::Available, WebLibrary::Unavailable] {
        let guide = catalog
            .web_guides(library)
            .into_iter()
            .find(|guide| guide.id == id)
            .expect("the yield lesson is offered on the web");
        assert_yield_lesson_recipes(&guide);
    }
}

fn assert_yield_lesson_recipes(guide: &Guide) {
    let sizing = guide
        .steps
        .iter()
        .find(|step| step.title == "Give the stone a size")
        .expect("the lesson prescribes a size");
    assert_eq!(
        sizing.perform,
        Some(Perform::Yield {
            girdle_diameter_mm: 8.0,
        })
    );

    let solve = guide
        .steps
        .iter()
        .find(|step| step.title == "Solve and read the yield")
        .expect("the lesson solves after sizing");
    assert_eq!(solve.perform, Some(Perform::solve()));

    let mut sim = Sim::start(&guide.starting_state).expect("the lesson starts from its template");
    let walked = walk_from(guide, &mut sim).expect("the lesson recipes satisfy their goals");
    assert_eq!(walked.stopped, None);
    assert_eq!(walked.verified, 4);
    assert_eq!(sim.session.design.girdle_diameter_mm, Some(8.0));
    assert!(sim.solved);
}

#[test]
fn meets_in_millimeters_walk_sets_the_prescribed_girdle_width() {
    let guide = guide_named("tiers-meets-mm-targets");
    let sizing = guide
        .steps
        .iter()
        .find(|step| step.title == "Give the stone a size")
        .expect("the lesson prescribes a size");
    assert_eq!(
        sizing.perform,
        Some(Perform::Yield {
            girdle_diameter_mm: 6.5,
        })
    );

    let mut sim = Sim::start(&guide.starting_state).expect("the lesson starts from its template");
    assert!(!sim.met(&sizing.goal));
    let walked = walk_from(&guide, &mut sim).expect("the lesson recipes satisfy their goals");
    assert_eq!(walked.stopped, None);
    assert_eq!(walked.verified, guide.steps.len() - 1);
    assert!(sim.met(&sizing.goal));
    assert_eq!(sim.session.design.girdle_diameter_mm, Some(6.5));
}
