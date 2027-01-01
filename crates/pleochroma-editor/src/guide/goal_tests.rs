//! Every [`Goal`] kind against designs built the way the tier form builds them, plus the
//! goal checks a guide relies on.

use super::{
    EIGHT_FOLD_INDICES, Goal, GoalContext, GuideFacts, HistoryView, InspectorTab, Interface,
    MeetKind, OptimizeView, UiFact, default_perform, goal_met,
    tests::{design_with, tier},
    viewing_events,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    ConstraintTier, Design, TierTarget,
    design::{ConcaveTier, ConcaveTool, ToolMotion},
};

mod meets;
mod tabs;
mod ui;

fn named(mut tier: ConstraintTier, targets: &[&str]) -> ConstraintTier {
    tier.constraint = MeetConstraint::MeetNamed(targets.iter().map(|t| (*t).to_owned()).collect());
    tier
}

fn unspecified(mut tier: ConstraintTier) -> ConstraintTier {
    tier.constraint = MeetConstraint::MeetExisting;
    tier
}

/// The worked example's four tiers, with a meet of each kind so the goal tests can tell them
/// apart: the girdle states a scale value, the pavilion and the crown name a facet, the table
/// is unspecified. Whether the typed values solve is pinned in `tests.rs`.
fn brilliant() -> Design {
    design_with(&[
        tier("G1", 90.0, &EIGHT_FOLD_INDICES),
        named(tier("P1", -40.0, &EIGHT_FOLD_INDICES), &["G1"]),
        named(tier("C1", 34.5, &EIGHT_FOLD_INDICES), &["G1"]),
        unspecified(tier("T", 0.0, &[])),
    ])
}

fn met(goal: &Goal, design: &Design) -> bool {
    goal_met(goal, &GoalContext::new(design))
}

#[test]
fn a_reading_step_is_never_met_from_state() {
    let design = brilliant();
    let ctx = GoalContext::new(&design)
        .solved_closed(true)
        .view_mode(0)
        .inspector_tab(0);
    assert!(!goal_met(&Goal::Manual, &ctx));
    assert!(Goal::Manual.is_manual());
    assert!(!Goal::SolvedClosed.is_manual());
}

#[test]
fn an_event_goal_needs_that_event_since_the_step_began() {
    let design = brilliant();
    let goal = Goal::Event("palette_opened".to_owned());
    assert!(!goal_met(&goal, &GoalContext::new(&design)));
    let other = ["tutorials_opened".to_owned()];
    assert!(!goal_met(&goal, &GoalContext::new(&design).events(&other)));
    let seen = ["tutorials_opened".to_owned(), "palette_opened".to_owned()];
    assert!(goal_met(&goal, &GoalContext::new(&design).events(&seen)));
}

#[test]
fn a_tier_goal_needs_the_right_name_angle_and_indices() {
    let goal = Goal::tier("G1", 90.0).with_indices(&EIGHT_FOLD_INDICES);
    assert!(met(&goal, &brilliant()));
    // Name: case and spaces do not matter, the name must.
    assert!(met(
        &goal,
        &design_with(&[tier(" g1 ", 90.0, &EIGHT_FOLD_INDICES)])
    ));
    assert!(!met(
        &goal,
        &design_with(&[tier("Girdle", 90.0, &EIGHT_FOLD_INDICES)])
    ));
    // Angle: the step's 0.05 degree allowance, no more.
    assert!(met(
        &goal,
        &design_with(&[tier("G1", 90.04, &EIGHT_FOLD_INDICES)])
    ));
    assert!(!met(
        &goal,
        &design_with(&[tier("G1", 89.9, &EIGHT_FOLD_INDICES)])
    ));
    // Indices: one short, or one too many, is a different tier.
    assert!(!met(
        &goal,
        &design_with(&[tier("G1", 90.0, &EIGHT_FOLD_INDICES[..7])])
    ));
    let mut nine = EIGHT_FOLD_INDICES.to_vec();
    nine.push(6.0);
    assert!(!met(&goal, &design_with(&[tier("G1", 90.0, &nine)])));
}

#[test]
fn a_tier_goal_without_indices_accepts_any_and_a_blank_list_means_blank() {
    let anything = Goal::tier("T", 0.0);
    assert!(met(&anything, &design_with(&[tier("T", 0.0, &[])])));
    assert!(met(&anything, &design_with(&[tier("T", 0.0, &[12.0])])));

    let blank = Goal::tier("T", 0.0).with_indices(&[]);
    assert!(met(&blank, &design_with(&[tier("T", 0.0, &[])])));
    assert!(met(&blank, &design_with(&[tier("T", 0.0, &[0.0])])));
    assert!(!met(&blank, &design_with(&[tier("T", 0.0, &[12.0])])));
}

#[test]
fn a_tier_goal_can_demand_the_kind_of_meets_setting() {
    let design = brilliant();
    let on_p1 = |kind| Goal::tier("P1", -40.0).with_meet(kind);
    assert!(met(&on_p1(MeetKind::Named), &design));
    assert!(!met(&on_p1(MeetKind::ExactScale), &design));
    assert!(!met(&on_p1(MeetKind::Unspecified), &design));
    assert!(met(
        &Goal::tier("G1", 90.0).with_meet(MeetKind::ExactScale),
        &design
    ));
    assert!(met(
        &Goal::tier("T", 0.0).with_meet(MeetKind::Unspecified),
        &design
    ));
}

#[test]
fn the_builders_leave_other_goals_alone() {
    assert!(matches!(
        Goal::SolvedClosed
            .with_indices(&[1.0])
            .with_meet(MeetKind::Named),
        Goal::SolvedClosed
    ));
}

#[test]
fn the_tier_form_words_name_the_meet_kinds() {
    assert_eq!(MeetKind::Unspecified.label(), "Unspecified Vertex");
    assert_eq!(MeetKind::Named.label(), "Named Facet(s)");
    assert_eq!(MeetKind::ExactScale.label(), "Exact Scale Value");
    assert_eq!(
        MeetKind::Target.label(),
        "Target (Depth, Girdle, Table or Center)"
    );
    let design = design_with(&[
        unspecified(tier("T", 0.0, &[])),
        named(tier("P1", -40.0, &EIGHT_FOLD_INDICES), &["G1"]),
        tier("G1", 90.0, &EIGHT_FOLD_INDICES),
    ]);
    assert_eq!(MeetKind::of_tier(&design, 0), Some(MeetKind::Unspecified));
    assert_eq!(MeetKind::of_tier(&design, 1), Some(MeetKind::Named));
    assert_eq!(MeetKind::of_tier(&design, 2), Some(MeetKind::ExactScale));
    assert_eq!(MeetKind::of_tier(&design, 3), None);
}

#[test]
fn a_tier_exists_by_any_of_its_names() {
    let legacy = " P1 / Main Cut // p2 / ";
    let mut design = design_with(&[tier("P1", -40.0, &[0.0]), tier("P3", -42.0, &[12.0])]);
    design.tiers[0].name = legacy.to_owned();
    design.tiers[1].name = "/".to_owned();
    for name in [" P2 ", "P1", "main cut"] {
        assert!(met(&Goal::TierExists(name.to_owned()), &design));
        assert_eq!(super::tier_position(&design, name), Some(0));
    }
    for name in ["P3", "P1/P2", "", "  ", "/"] {
        assert!(!met(&Goal::TierExists(name.to_owned()), &design));
        assert_eq!(super::tier_position(&design, name), None);
    }
    assert_eq!(design.tiers[0].name, legacy);
    assert_eq!(design.tiers[1].name, "/");
}

#[test]
fn a_tier_count_goal_counts_tiers() {
    let design = brilliant();
    assert!(met(&Goal::TierCountAtLeast(4), &design));
    assert!(!met(&Goal::TierCountAtLeast(5), &design));
    assert!(!met(&Goal::TierCountAtLeast(1), &design_with(&[])));
}

#[test]
fn a_material_goal_reads_the_design_unless_the_context_names_one() {
    let mut design = brilliant();
    let goal = Goal::Material("Diamond".to_owned());
    assert!(!met(&goal, &design));
    design.material.name = Some(" diamond ".to_owned());
    assert!(met(&goal, &design));
    // The context's material wins when the UI knows better.
    assert!(!goal_met(
        &goal,
        &GoalContext::new(&design).material("Quartz")
    ));
    design.material.name = Some("Quartz".to_owned());
    assert!(goal_met(
        &goal,
        &GoalContext::new(&design).material("Diamond")
    ));
}

#[test]
fn a_solved_goal_needs_the_verdict_and_at_least_one_tier() {
    let design = brilliant();
    assert!(!met(&Goal::SolvedClosed, &design));
    assert!(goal_met(
        &Goal::SolvedClosed,
        &GoalContext::new(&design).solved_closed(true)
    ));
    // A zero-tier design "solves" to its bare preform, which is not the stone.
    assert!(!goal_met(
        &Goal::SolvedClosed,
        &GoalContext::new(&design_with(&[])).solved_closed(true)
    ));
}

#[test]
fn the_yield_goal_requires_a_positive_finite_girdle_width() {
    let mut design = brilliant();
    let goal = Goal::YieldApplied;
    for (width, expected) in [
        (None, false),
        (Some(0.0), false),
        (Some(-0.0), false),
        (Some(-1.0), false),
        (Some(f64::NAN), false),
        (Some(f64::NEG_INFINITY), false),
        (Some(f64::INFINITY), false),
        (Some(6.5), true),
        (Some(f64::NAN), false),
    ] {
        design.girdle_diameter_mm = width;
        assert_eq!(met(&goal, &design), expected, "{width:?}");
    }
}

#[test]
fn view_mode_and_inspector_tab_goals_need_the_ui_to_say() {
    let design = brilliant();
    assert!(!met(&Goal::ViewMode(0), &design), "unknown is not a match");
    assert!(!met(&Goal::InspectorTab(InspectorTab::Tier), &design));
    let ctx = GoalContext::new(&design).view_mode(3).inspector_tab(1);
    assert!(goal_met(&Goal::ViewMode(3), &ctx));
    assert!(!goal_met(&Goal::ViewMode(2), &ctx));
    assert!(goal_met(&Goal::InspectorTab(InspectorTab::Preform), &ctx));
    assert!(!goal_met(&Goal::InspectorTab(InspectorTab::Tier), &ctx));
}

/// A concave tier on the pavilion side.
fn groove() -> ConcaveTier {
    ConcaveTier {
        name: "Groove".to_owned(),
        angle_deg: -42.0,
        indices: vec![0.0, 12.0],
        instructions: String::new(),
        tool: ConcaveTool::Cylinder,
        tool_azimuth_deg: 0.0,
        displacement: [0.0, 0.15, 0.03],
        diameter_ratio: 0.25,
        tool_angle_deg: None,
        motion: ToolMotion::Reciprocating,
    }
}

#[test]
fn the_new_goals_refuse_values_that_are_not_numbers() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(Goal::GearIndexOffset(value).problem().is_some(), "{value}");
        assert!(
            Goal::CheaterOffset {
                tier: "P1".to_owned(),
                offset_deg: value,
            }
            .problem()
            .is_some(),
            "{value}"
        );
        assert!(
            Goal::ConcaveTierMatches {
                tier: Box::new(groove()),
                tol_deg: value,
            }
            .problem()
            .is_some(),
            "{value}"
        );
    }
    assert!(
        Goal::CheaterOffset {
            tier: "  ".to_owned(),
            offset_deg: 1.5,
        }
        .problem()
        .is_some()
    );
    let mut unnamed = groove();
    unnamed.name = " ".to_owned();
    assert!(
        Goal::ConcaveTierMatches {
            tier: Box::new(unnamed),
            tol_deg: 0.02,
        }
        .problem()
        .is_some()
    );
    assert_eq!(Goal::GearIndexOffset(2.5).problem(), None);
    assert_eq!(
        Goal::CheaterOffset {
            tier: "P1".to_owned(),
            offset_deg: 1.5,
        }
        .problem(),
        None
    );
    assert_eq!(
        Goal::ConcaveTierMatches {
            tier: Box::new(groove()),
            tol_deg: 0.02,
        }
        .problem(),
        None
    );
}

#[test]
fn the_gear_index_offset_and_cheater_offset_goals_judge_the_design() {
    let mut design = brilliant();
    assert!(met(&Goal::GearIndexOffset(0.0), &design));
    assert!(!met(&Goal::GearIndexOffset(2.5), &design));
    design.meta.gear_index_offset = 2.5;
    assert!(met(&Goal::GearIndexOffset(2.5), &design));
    assert!(met(&Goal::GearIndexOffset(2.5 + 1e-10), &design));
    assert!(!met(&Goal::GearIndexOffset(2.5 + 1e-6), &design));
    let at = design
        .tiers
        .iter()
        .position(|tier| tier.name == "P1")
        .expect("the brilliant has a P1");
    let goal = Goal::CheaterOffset {
        tier: "P1".to_owned(),
        offset_deg: 1.5,
    };
    assert!(!met(&goal, &design), "no offset is zero");
    assert!(met(
        &Goal::CheaterOffset {
            tier: "P1".to_owned(),
            offset_deg: 0.0,
        },
        &design
    ));
    design.cheater_offsets_deg.insert(at, 1.5);
    assert!(met(&goal, &design));
    assert!(met(
        &Goal::CheaterOffset {
            tier: "p1".to_owned(),
            offset_deg: 1.5,
        },
        &design
    ));
    assert!(!met(
        &Goal::CheaterOffset {
            tier: "P2".to_owned(),
            offset_deg: 1.5,
        },
        &design
    ));
    assert!(!met(
        &Goal::CheaterOffset {
            tier: "P1".to_owned(),
            offset_deg: 0.0,
        },
        &design
    ));
}

fn check_ui_pair<T: Copy>(
    requirement: fn(T) -> UiFact,
    report: impl Fn(T) -> GuideFacts,
    first: T,
    second: T,
) {
    let design = brilliant();
    let ctx = GoalContext::new(&design);
    for (expected, other) in [(first, second), (second, first)] {
        let fact = requirement(expected);
        let goal = Goal::Ui(fact);
        let wrong = report(other);
        let right = report(expected);
        assert!(goal.watches_ui(), "{goal:?}");
        assert_eq!(goal.problem(), None, "{goal:?}");
        assert!(goal.events().is_empty(), "{goal:?}");
        let recipe_fact = matches!(fact, UiFact::HistoryView(_) | UiFact::OptimizeView(_));
        assert_eq!(default_perform(&goal).is_none(), !recipe_fact, "{goal:?}");
        assert!(!fact.holds(&GuideFacts::UNKNOWN), "{fact:?}");
        assert!(!goal_met(&goal, &ctx), "{goal:?}");
        assert!(!fact.holds(&wrong), "{fact:?}");
        assert!(!goal_met(&goal, &ctx.facts(&wrong)), "{goal:?}");
        assert!(fact.holds(&right), "{fact:?}");
        assert!(goal_met(&goal, &ctx.facts(&right)), "{goal:?}");
        assert!(!goal_met(&goal, &ctx.facts(&wrong)), "{goal:?}");

        let nested = Goal::All(vec![Goal::SolvedClosed, goal]);
        assert_eq!(
            default_perform(&nested).is_none(),
            !recipe_fact,
            "{nested:?}"
        );
        assert!(!goal_met(&nested, &ctx.facts(&right)), "{nested:?}");
        assert!(goal_met(&nested, &ctx.facts(&right).solved_closed(true)));
    }
}

#[test]
fn a_ui_fact_is_met_only_when_the_ui_reports_it() {
    assert_eq!(GuideFacts::default(), GuideFacts::UNKNOWN);
    let history = |view| GuideFacts {
        history_view: Some(view),
        ..GuideFacts::UNKNOWN
    };
    let optimize = |view| GuideFacts {
        optimize_view: Some(view),
        ..GuideFacts::UNKNOWN
    };
    for (a, b) in [
        (HistoryView::Steps, HistoryView::Trials),
        (HistoryView::Steps, HistoryView::Variants),
        (HistoryView::Trials, HistoryView::Variants),
    ] {
        check_ui_pair(UiFact::HistoryView, history, a, b);
    }
    for (a, b) in [
        (OptimizeView::Search, OptimizeView::Tune),
        (OptimizeView::Search, OptimizeView::Paths),
        (OptimizeView::Tune, OptimizeView::Paths),
    ] {
        check_ui_pair(UiFact::OptimizeView, optimize, a, b);
    }
    check_ui_pair(
        UiFact::Interface,
        |value| GuideFacts {
            interface: Some(value),
            ..GuideFacts::UNKNOWN
        },
        Interface::Simple,
        Interface::Advanced,
    );
    check_ui_pair(
        UiFact::LibraryNarrowed,
        |value| GuideFacts {
            library_narrowed: Some(value),
            ..GuideFacts::UNKNOWN
        },
        false,
        true,
    );
    check_ui_pair(
        UiFact::RoughAxisKnown,
        |value| GuideFacts {
            rough_axis_known: Some(value),
            ..GuideFacts::UNKNOWN
        },
        false,
        true,
    );
    check_ui_pair(
        UiFact::HighContrast,
        |value| GuideFacts {
            high_contrast: Some(value),
            ..GuideFacts::UNKNOWN
        },
        false,
        true,
    );
    check_ui_pair(
        UiFact::LargerHandles,
        |value| GuideFacts {
            larger_handles: Some(value),
            ..GuideFacts::UNKNOWN
        },
        false,
        true,
    );
}

#[test]
fn nested_ui_goals_distinguish_current_settings_from_past_events() {
    let design = brilliant();
    let events = [viewing_events::HIGH_CONTRAST_CHANGED.to_owned()];
    let event = Goal::Event(events[0].clone());
    let setting = Goal::Ui(UiFact::HighContrast(false));
    let reports = GuideFacts {
        high_contrast: Some(false),
        ..GuideFacts::UNKNOWN
    };
    let ctx = GoalContext::new(&design);
    assert!(!event.watches_ui());
    assert!(goal_met(&event, &ctx.events(&events)));
    assert!(!goal_met(&event, &ctx.facts(&reports)));
    assert!(!goal_met(&setting, &ctx.events(&events)));
    assert!(goal_met(&setting, &ctx.facts(&reports)));

    let both = Goal::All(vec![event, setting]);
    assert!(default_perform(&both).is_none());
    let nested = Goal::Any(vec![Goal::SolvedClosed, both]);
    assert!(nested.watches_ui());
    assert_eq!(nested.problem(), None);
    assert_eq!(nested.events(), [viewing_events::HIGH_CONTRAST_CHANGED]);
    assert!(!goal_met(&nested, &ctx.events(&events)));
    assert!(!goal_met(&nested, &ctx.facts(&reports)));
    assert!(goal_met(&nested, &ctx.events(&events).facts(&reports)));
    assert!(goal_met(&nested, &ctx.solved_closed(true)));
}

#[test]
fn the_inspector_tab_numbers_are_the_ones_the_models_use() {
    let design = brilliant();
    let ctx = GoalContext::new(&design);
    let invalid = [-1, 3, 6, 9];
    for index in invalid {
        assert_eq!(InspectorTab::from_index(index), None);
        assert_eq!(ctx.inspector_tab(index).reported_inspector_tab(), None);
        assert_eq!(
            Goal::inspector_tab(index).err(),
            Some(format!("inspector tab {index} does not exist"))
        );
    }
    for (index, tab) in [
        (0, InspectorTab::Tier),
        (1, InspectorTab::Preform),
        (2, InspectorTab::Optimize),
        (4, InspectorTab::History),
        (5, InspectorTab::Stone),
    ] {
        assert_eq!(InspectorTab::from_index(index), Some(tab));
        assert_eq!(tab.index(), index);
        assert!(matches!(Goal::inspector_tab(index), Ok(Goal::InspectorTab(t)) if t == tab));
        let goal = Goal::InspectorTab(tab);
        assert_eq!(goal.problem(), None);
        assert!(goal.watches_ui());
        assert!(!goal_met(&goal, &ctx));
        assert!(goal_met(&goal, &ctx.inspector_tab(index)));
        let reports = GuideFacts {
            inspector_tab: Some(tab),
            ..GuideFacts::UNKNOWN
        };
        let nested = Goal::All(vec![Goal::Any(vec![Goal::SolvedClosed, goal])]);
        assert_eq!(nested.problem(), None);
        assert!(goal_met(&nested, &ctx.facts(&reports)));
        for bad in invalid {
            assert!(!goal_met(&nested, &ctx.facts(&reports).inspector_tab(bad)));
        }
    }
}

#[test]
fn matching_invalid_view_modes_do_not_complete_a_goal() {
    let design = brilliant();
    let ctx = GoalContext::new(&design);
    for mode in 0..=5 {
        let goal = Goal::ViewMode(mode);
        assert_eq!(goal.problem(), None);
        assert!(goal_met(&goal, &ctx.view_mode(mode)));
    }
    for mode in [-1, 6, 9] {
        let reports = GuideFacts {
            view_mode: Some(mode),
            ..GuideFacts::UNKNOWN
        };
        let goal = Goal::ViewMode(mode);
        assert!(!goal_met(&goal, &ctx.view_mode(mode)));
        assert!(!goal_met(&goal, &ctx.facts(&reports)));
        let handles = Goal::Ui(UiFact::LargerHandles(true));
        let nested = Goal::All(vec![Goal::Any(vec![handles, goal])]);
        assert_eq!(
            nested.problem(),
            Some(format!("view mode {mode} does not exist"))
        );
        assert!(!goal_met(&nested, &ctx.facts(&reports)));
    }
}

#[test]
fn numeric_reports_override_only_their_own_setting_in_either_order() {
    let design = brilliant();
    let ctx = GoalContext::new(&design);
    let reports = GuideFacts {
        view_mode: Some(3),
        inspector_tab: Some(InspectorTab::Optimize),
        interface: Some(Interface::Simple),
        ..GuideFacts::UNKNOWN
    };
    let simple = Goal::Ui(UiFact::Interface(Interface::Simple));
    let diagram = Goal::ViewMode(3);
    let optimize = Goal::InspectorTab(InspectorTab::Optimize);
    for updated in [
        ctx.facts(&reports).inspector_tab(4),
        ctx.inspector_tab(4).facts(&reports),
    ] {
        assert!(goal_met(&simple, &updated));
        assert!(goal_met(&diagram, &updated));
        assert!(!goal_met(&optimize, &updated));
        assert!(goal_met(
            &Goal::InspectorTab(InspectorTab::History),
            &updated
        ));
        assert_eq!(updated.inspector_tab(3).reported_inspector_tab(), None);
    }
    for updated in [
        ctx.facts(&reports).view_mode(5),
        ctx.view_mode(5).facts(&reports),
    ] {
        assert!(goal_met(&simple, &updated));
        assert!(!goal_met(&diagram, &updated));
        assert!(goal_met(&Goal::ViewMode(5), &updated));
        assert!(goal_met(&optimize, &updated));
        assert_eq!(updated.view_mode(6).reported_view_mode(), None);
    }
    let cleared = ctx.inspector_tab(3).view_mode(-1).facts(&reports);
    assert_eq!(cleared.reported_inspector_tab(), None);
    assert_eq!(cleared.reported_view_mode(), None);
    assert!(goal_met(&simple, &cleared));
    assert!(goal_met(&diagram, &ctx.facts(&reports)));
    assert!(goal_met(&optimize, &ctx.facts(&reports)));
}

#[test]
fn all_and_any_combine_goals() {
    let design = brilliant();
    let yes = Goal::TierCountAtLeast(1);
    let no = Goal::TierCountAtLeast(99);
    assert!(met(&Goal::All(vec![yes.clone(), yes.clone()]), &design));
    assert!(!met(&Goal::All(vec![yes.clone(), no.clone()]), &design));
    assert!(met(&Goal::Any(vec![no.clone(), yes]), &design));
    assert!(!met(&Goal::Any(vec![no.clone(), no]), &design));
    // The empty cases: All is vacuously met, Any never is.
    assert!(met(&Goal::All(Vec::new()), &design));
    assert!(!met(&Goal::Any(Vec::new()), &design));
}

#[test]
fn goals_that_read_the_ui_or_solved_masts_make_a_ui_poll() {
    assert!(Goal::ViewMode(1).watches_ui());
    assert!(Goal::InspectorTab(InspectorTab::Optimize).watches_ui());
    assert!(Goal::All(vec![Goal::SolvedClosed, Goal::ViewMode(1)]).watches_ui());
    let tier = Goal::InspectorTab(InspectorTab::Tier);
    assert!(Goal::Any(vec![Goal::All(vec![tier])]).watches_ui());
    assert!(!Goal::SolvedClosed.watches_ui());
    assert!(!Goal::Event("palette_opened".into()).watches_ui());
    assert!(!Goal::Manual.watches_ui());

    let rebuilt = |target_masts: Vec<f64>| Goal::DesignRebuilt {
        target: Box::new(brilliant()),
        angle_tol_deg: 0.05,
        mast_rel_tol: 0.01,
        target_masts,
    };
    assert!(
        rebuilt(vec![1.0]).watches_ui(),
        "solved masts arrive after the design check, so the goal rechecks when they do"
    );
    assert!(
        !rebuilt(Vec::new()).watches_ui(),
        "a cut-only comparison needs no poll"
    );
    assert!(!Goal::Any(vec![rebuilt(Vec::new()), Goal::SolvedClosed]).watches_ui());
    assert!(Goal::All(vec![rebuilt(Vec::new()), rebuilt(vec![0.5])]).watches_ui());
}

#[test]
fn a_goal_lists_the_events_it_waits_for() {
    let goal = Goal::All(vec![
        Goal::Event("palette_opened".into()),
        Goal::Any(vec![
            Goal::Event("tutorials_opened".into()),
            Goal::SolvedClosed,
        ]),
    ]);
    assert_eq!(goal.events(), ["palette_opened", "tutorials_opened"]);
    assert!(
        Goal::Manual.events().is_empty(),
        "a reading step waits for no event"
    );
}

#[test]
fn a_malformed_goal_names_its_problem() {
    let good = [
        Goal::Manual,
        Goal::SolvedClosed,
        Goal::YieldApplied,
        Goal::Event("palette_opened".into()),
        Goal::tier("G1", 90.0),
        Goal::TierExists("G1".into()),
        Goal::TierCountAtLeast(1),
        Goal::Material("Diamond".into()),
        Goal::ViewMode(3),
        Goal::ViewMode(4),
        Goal::ViewMode(5),
        Goal::InspectorTab(InspectorTab::Tier),
        Goal::All(vec![Goal::SolvedClosed, Goal::ViewMode(0)]),
    ];
    for goal in &good {
        assert_eq!(goal.problem(), None, "{goal:?}");
    }
    let bad = [
        Goal::Event("typo_event".into()),
        Goal::tier(" ", 90.0),
        Goal::tier("G1", f64::NAN),
        Goal::TierExists(String::new()),
        Goal::Material("  ".into()),
        Goal::TierCountAtLeast(0),
        Goal::ViewMode(6),
        Goal::ViewMode(-1),
        Goal::All(Vec::new()),
        Goal::Any(Vec::new()),
        Goal::All(vec![Goal::Manual]),
        Goal::Any(vec![Goal::SolvedClosed, Goal::Event("typo_event".into())]),
    ];
    for goal in &bad {
        assert!(goal.problem().is_some(), "{goal:?} should be refused");
    }
}

#[test]
fn a_tier_goal_uses_the_target_over_the_stored_meet() {
    let mut design = brilliant();
    design.ensure_tier_ids();
    let id = design.tier_id_at(1).expect("the pavilion has an id");
    let goal = |kind| Goal::tier("P1", -40.0).with_meet(kind);
    assert!(met(&goal(MeetKind::Named), &design));
    assert!(!met(&goal(MeetKind::ExactScale), &design));
    design.tier_targets.insert(id, TierTarget::DepthMm(1.0));
    for raw in [
        design.tiers[1].constraint.clone(),
        MeetConstraint::MeetExisting,
        MeetConstraint::ScaleReference(0.0),
    ] {
        design.tiers[1].constraint = raw;
        assert!(met(&goal(MeetKind::Target), &design));
        assert!(!met(&goal(MeetKind::ExactScale), &design));
        assert!(!met(&goal(MeetKind::Named), &design));
        assert!(!met(&goal(MeetKind::Unspecified), &design));
    }
}

#[test]
fn a_tier_target_is_not_an_exact_scale_value() {
    let mut design = design_with(&[tier("P1", -40.0, &EIGHT_FOLD_INDICES)]);
    design.ensure_tier_ids();
    let id = design.tier_id_at(0).expect("the pavilion has an id");
    design.tier_targets.insert(id, TierTarget::DepthMm(3.0));
    let goal = |kind| Goal::tier("P1", -40.0).with_meet(kind);
    assert!(!met(&goal(MeetKind::ExactScale), &design));
    assert!(met(&goal(MeetKind::Target), &design));
    assert_eq!(MeetKind::of_tier(&design, 0), Some(MeetKind::Target));
    assert_eq!(MeetKind::of_tier(&design, 1), None);
}
