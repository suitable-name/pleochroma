//! Tests for the stage model and its derivation rules.

use super::{
    CameraFocus, Goal, Guide, GuideCatalog, GuideCategory, GuideStep, HIGHLIGHT_TARGETS,
    HistoryView, InspectorTab, Interface, LibraryPanel, OptimizeView, PERFORM_COMMANDS, Perform,
    Stage, StageOverride, StageView, TierEntry, UiFact, build_this_design_guide, opening_stage,
    perform::command_edits_design,
    stage::{OVERRIDES, stage_with_overrides},
    stage_for, welcome_tour_guide,
};
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};

mod places;
mod view_mode;

/// The stage fields a highlight target decides, as the stage derivation sets them on a step
/// with no goal and no recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Expected {
    view: StageView,
    inspector_tab: Option<InspectorTab>,
    expand_tier_table: bool,
    expand_settings: bool,
    parameters_tab: Option<&'static str>,
    library: LibraryPanel,
    focus: CameraFocus,
}

impl Expected {
    /// Nothing staged: the view and the library are kept as they are.
    const NOTHING: Self = Self {
        view: StageView::Either,
        inspector_tab: None,
        expand_tier_table: false,
        expand_settings: false,
        parameters_tab: None,
        library: LibraryPanel::Keep,
        focus: CameraFocus::Keep,
    };

    /// The Design place on the Tiers tab, with the library hidden.
    const TIERS: Self = Self {
        view: StageView::Tiers,
        library: LibraryPanel::Hidden,
        ..Self::NOTHING
    };
}

/// The stage one highlight target asks for; a target missing here fails the test.
fn expected(target: &str) -> Expected {
    match target {
        // No outline, the Design place tabs, and the Render Jobs lessons' controls outside
        // the Design place pin nothing.
        ""
        | "design_tab"
        | "mode_switch"
        | "add_to_queue_button"
        | "render_jobs_chip"
        | "start_queue_button"
        | "pause_queue_button"
        | "export_script_button"
        | "job_resume_button" => Expected::NOTHING,
        "inspector_tier" => Expected {
            inspector_tab: Some(InspectorTab::Tier),
            ..Expected::TIERS
        },
        "optimize_tab" | "tune_accept_button" | "paths_mode" | "paths_explore_button" => Expected {
            inspector_tab: Some(InspectorTab::Optimize),
            ..Expected::TIERS
        },
        "history_tab" => Expected {
            inspector_tab: Some(InspectorTab::History),
            ..Expected::TIERS
        },
        "preform_tab" => Expected {
            inspector_tab: Some(InspectorTab::Preform),
            ..Expected::TIERS
        },
        "tier_table" => Expected {
            expand_tier_table: true,
            ..Expected::TIERS
        },
        "design_settings" => Expected {
            expand_settings: true,
            ..Expected::TIERS
        },
        // A new design, a solve and the verdict look at the whole stone.
        "new_design_dialog" | "solve_button" | "auto_solve" | "deep_solve_button"
        | "verdict_badge" => Expected {
            focus: CameraFocus::Whole,
            ..Expected::TIERS
        },
        "retarget_button"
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
        | "solid_viewport"
        | "view_modes"
        | "cut_slider"
        | "snap_pill"
        | "slice_pill"
        | "crystal_axis_toggle"
        | "tiers_tab"
        | "paths_gallery" => Expected::TIERS,
        "stone_tab" | "pattern_add_button" => Expected {
            parameters_tab: Some("stone"),
            ..Expected::NOTHING
        },
        "lighting_tab" => Expected {
            parameters_tab: Some("lighting"),
            ..Expected::NOTHING
        },
        "render_output_tab" => Expected {
            parameters_tab: Some("render_output"),
            ..Expected::NOTHING
        },
        "library_search" | "library_filters" | "library_import" => Expected {
            library: LibraryPanel::Shown,
            ..Expected::NOTHING
        },
        "render_export_button" => Expected {
            view: StageView::Look,
            library: LibraryPanel::Hidden,
            ..Expected::NOTHING
        },
        other => panic!("no stage expectation for highlight target {other:?}"),
    }
}

#[test]
fn every_highlight_target_is_mapped_in_stage_derivation() {
    for &target in HIGHLIGHT_TARGETS {
        let step = GuideStep::new("Highlight", "").highlight(target);
        let stage = staged_step(step);
        let actual = Expected {
            view: stage.view,
            inspector_tab: stage.inspector_tab,
            expand_tier_table: stage.expand_tier_table,
            expand_settings: stage.expand_settings,
            parameters_tab: stage.parameters_tab,
            library: stage.library,
            focus: stage.focus,
        };
        assert_eq!(actual, expected(target), "{target:?}");
        assert_eq!(stage.history_view, None, "{target:?}");
        assert_eq!(stage.optimize_view, None, "{target:?}");
        assert_eq!(stage.keep_look, None, "{target:?}");
        assert_eq!(stage.solid_view_mode, None, "{target:?}");
    }
}

#[test]
#[should_panic(expected = "no stage expectation")]
fn an_unknown_highlight_target_has_no_stage_expectation() {
    let _ = expected("no_such_target");
}

/// Every recipe command that edits the design stages the Tiers view, and a solving command
/// looks at the whole stone; commands that do not touch the design leave the stage alone.
#[test]
fn every_design_command_recipe_stages_the_tiers_view() {
    for &id in PERFORM_COMMANDS {
        let step = GuideStep::new("Command", "").perform(Perform::command(id));
        let stage = staged_step(step);
        if command_edits_design(id) {
            assert_eq!(stage.view, StageView::Tiers, "{id} edits the design");
        } else {
            assert_eq!(stage.view, StageView::Either, "{id} leaves the view alone");
        }
        if matches!(id, "solve.run" | "solve.snapshot" | "solve.compare") {
            assert_eq!(stage.focus, CameraFocus::Whole, "{id}");
        } else {
            assert_eq!(stage.focus, CameraFocus::Keep, "{id}");
        }
    }
    for id in [
        "solve.run",
        "solve.snapshot",
        "solve.compare",
        "edit.undo",
        "tiers.duplicate",
        "tiers.delete",
        "tiers.move_up",
        "tiers.move_down",
        "tiers.adopt_all",
    ] {
        assert!(command_edits_design(id), "{id} edits the design");
    }
    for id in [
        "help.manual",
        "help.shortcuts",
        "view.snap",
        "view.slice",
        "no.such.command",
    ] {
        assert!(!command_edits_design(id), "{id} does not edit the design");
    }
}

#[test]
fn every_builtin_guide_opening_stage_has_concrete_view() {
    let catalog = GuideCatalog::new();
    for guide in catalog.all() {
        let opening = opening_stage(guide);
        assert_ne!(
            opening.view,
            StageView::Either,
            "Guide {:?} has Either for opening_stage view",
            guide.id
        );
    }
}

#[test]
fn spot_check_new_design_walkthrough_step_2() {
    let catalog = GuideCatalog::new();
    let guide = catalog
        .get("new-design-walkthrough")
        .expect("new-design-walkthrough exists");

    // Step 2 is index 1.
    let stage = stage_for(guide, 1);
    assert_eq!(stage.view, StageView::Tiers);
    assert_eq!(stage.inspector_tab, Some(InspectorTab::Tier));
}

#[test]
fn spot_check_the_traced_picture_lesson_shows_a_look_tab_and_ends_on_the_tiers() {
    let catalog = GuideCatalog::new();
    let guide = catalog
        .get("viewing-live-render")
        .expect("viewing-live-render exists");

    // Step 3 is index 2 ("Choose a lighting rig"): the Lighting tab of the side panel.
    let stage = stage_for(guide, 2);
    assert_eq!(stage.view, StageView::Look);
    assert_eq!(stage.parameters_tab, Some("lighting"));
    // The last step ("Back to the Tiers tab") shows the Tiers tab.
    let last = stage_for(guide, guide.steps.len() - 1);
    assert_eq!(last.view, StageView::Tiers);
    // The lesson opens on a look tab, with no "open the view" step in front.
    assert_eq!(opening_stage(guide).view, StageView::Look);
}

#[test]
fn spot_check_the_render_jobs_lessons_show_the_design_place() {
    let catalog = GuideCatalog::new();
    for id in ["output-render-jobs", "output-render-jobs-queue"] {
        let guide = catalog.get(id).expect("the lesson exists");
        for index in 0..guide.steps.len() {
            assert_eq!(
                stage_for(guide, index).view,
                StageView::Look,
                "{id}, step {index}"
            );
        }
    }
}

#[test]
fn spot_check_library_search_steps_show_library() {
    let catalog = GuideCatalog::new();
    let guide = catalog
        .get("library-search")
        .expect("library-search exists");

    for (i, _) in guide.steps.iter().enumerate() {
        let stage = stage_for(guide, i);
        assert_eq!(
            stage.library,
            LibraryPanel::Shown,
            "library-search step {i} should have LibraryPanel::Shown"
        );
    }
}

#[test]
fn spot_check_solving_preform_step_1() {
    let catalog = GuideCatalog::new();
    let guide = catalog
        .get("solving-preform")
        .expect("solving-preform exists");

    // Step 1 is index 0 ("Open the Preform tab").
    let stage = stage_for(guide, 0);
    assert_eq!(stage.view, StageView::Tiers);
    assert_ne!(
        stage.inspector_tab,
        Some(InspectorTab::Preform),
        "solving-preform step 1 tab must not yet be Preform (tab 1)"
    );
}

#[test]
fn spot_check_tiers_step_series_focus() {
    let catalog = GuideCatalog::new();
    let guide = catalog
        .get("tiers-step-series")
        .expect("tiers-step-series exists");

    // Step 2 is index 1 ("Generate a crown ladder").
    let stage = stage_for(guide, 1);
    assert_eq!(stage.focus, CameraFocus::Crown);
}

#[test]
fn overrides_refer_only_to_existing_guides_and_steps() {
    let catalog = GuideCatalog::new();
    let all_guides = catalog.all();

    for &(g_id, s_title, _) in OVERRIDES {
        let guide = all_guides
            .iter()
            .find(|g| g.id == g_id)
            .unwrap_or_else(|| panic!("override specifies unknown guide id {g_id:?}"));

        if let Some(title) = s_title {
            let step_exists = guide.steps.iter().any(|s| s.title == title);
            assert!(
                step_exists,
                "override specifies unknown step title {title:?} for guide {g_id:?}"
            );
        }
    }
}

fn staged_step(step: GuideStep) -> Stage {
    let guide = Guide::new("sample", "Sample", "One step", GuideCategory::Tiers).step(step);
    stage_for(&guide, 0)
}

#[test]
fn direct_tab_switches_leave_the_inspector_alone() {
    for (tab, target) in [
        (InspectorTab::Tier, "inspector_tier"),
        (InspectorTab::Preform, "preform_tab"),
        (InspectorTab::Optimize, "optimize_tab"),
        (InspectorTab::History, "history_tab"),
    ] {
        let step = GuideStep::new("Switch", "")
            .highlight(target)
            .perform(Perform::InspectorTab(tab));
        for goal in [
            Goal::Event("opened".to_owned()),
            Goal::All(vec![Goal::Any(vec![Goal::InspectorTab(tab)])]),
        ] {
            let stage = staged_step(step.clone().goal(goal, "open"));
            assert_eq!(stage.inspector_tab, None, "{tab:?}");
            assert_eq!(stage.view, StageView::Tiers);
        }
    }
}

#[test]
fn indirect_tab_goals_start_on_a_different_tab_even_in_a_sequence() {
    for (tab, before) in [
        (InspectorTab::Tier, InspectorTab::Preform),
        (InspectorTab::Preform, InspectorTab::Tier),
        (InspectorTab::Optimize, InspectorTab::Tier),
        (InspectorTab::History, InspectorTab::Tier),
    ] {
        let step = GuideStep::new("Switch", "")
            .highlight("history_tab")
            .goal(Goal::InspectorTab(tab), "open");
        assert_eq!(staged_step(step.clone()).inspector_tab, Some(before));

        let stage = staged_step(step.perform(Perform::Sequence(vec![
            Perform::InspectorTab(tab),
            Perform::Sequence(vec![Perform::select("C1")]),
        ])));
        assert_eq!(stage.inspector_tab, Some(before));
        assert_eq!(stage.view, StageView::Tiers);
        assert!(stage.expand_tier_table);
        assert_eq!(stage.focus, CameraFocus::Crown);
    }
}

#[test]
fn nested_tab_alternatives_exclude_every_requested_tab() {
    let either = Goal::Any(vec![
        Goal::InspectorTab(InspectorTab::Tier),
        Goal::All(vec![Goal::InspectorTab(InspectorTab::Preform)]),
    ]);
    let step = GuideStep::new("Switch", "")
        .highlight("preform_tab")
        .perform(Perform::select("P1"));
    let two = Goal::All(vec![either, Goal::ViewMode(3)]);
    let three = Goal::Any(vec![
        Goal::InspectorTab(InspectorTab::Optimize),
        two.clone(),
    ]);
    let all = Goal::Any(vec![
        three.clone(),
        Goal::InspectorTab(InspectorTab::History),
    ]);

    for (goal, before) in [
        (two, Some(InspectorTab::Optimize)),
        (three, Some(InspectorTab::History)),
        (all, None),
    ] {
        let stage = staged_step(step.clone().goal(goal, "open"));
        assert_eq!(stage.inspector_tab, before);
        // Every branch holds Goal::ViewMode(3), so the step starts from Solid.
        assert_eq!(stage.solid_view_mode, Some(0));
        assert_eq!(stage.focus, CameraFocus::Pavilion);
        assert!(stage.expand_tier_table);
    }
}

#[test]
fn an_override_sets_a_valid_view_mode_only() {
    let step = GuideStep::new("Override", "");
    for tab in [
        InspectorTab::Tier,
        InspectorTab::Preform,
        InspectorTab::Optimize,
        InspectorTab::History,
        InspectorTab::Stone,
    ] {
        let settings = StageOverride {
            inspector_tab: Some(tab),
            ..StageOverride::EMPTY
        };
        let stage = stage_with_overrides("sample", &step, &[("sample", None, settings)]);
        assert_eq!(stage.inspector_tab, Some(tab));
    }

    for mode in [-1, 3, 5, 6, 9] {
        let settings = StageOverride {
            solid_view_mode: Some(mode),
            ..StageOverride::EMPTY
        };
        let overrides = [("sample", None, settings)];
        let stage = stage_with_overrides("sample", &step, &overrides);
        assert_eq!(stage.inspector_tab, None);
        assert_eq!(
            stage.solid_view_mode,
            matches!(mode, 3 | 5).then_some(mode)
        );

        let highlighted = step.clone().highlight("optimize_tab");
        let stage = stage_with_overrides("sample", &highlighted, &overrides);
        assert_eq!(stage.inspector_tab, Some(InspectorTab::Optimize));
    }
}

#[test]
fn step_overrides_win_per_field_before_guide_highlight_and_recipe_defaults() {
    let guide = StageOverride {
        view: Some(StageView::Look),
        library: Some(LibraryPanel::Shown),
        inspector_tab: Some(InspectorTab::Preform),
        parameters_tab: Some("lighting"),
        solid_view_mode: Some(3),
        focus: Some(CameraFocus::Whole),
        ..StageOverride::EMPTY
    };
    let specific = StageOverride {
        view: Some(StageView::Either),
        inspector_tab: Some(InspectorTab::History),
        expand_tier_table: Some(false),
        focus: Some(CameraFocus::Keep),
        ..StageOverride::EMPTY
    };
    let overrides = [("sample", None, guide), ("sample", Some("Open"), specific)];
    let step = GuideStep::new("Open", "")
        .highlight("optimize_tab")
        .goal(Goal::ViewMode(5), "view")
        .perform(Perform::Sequence(vec![
            Perform::select("C1"),
            Perform::Material("Diamond".to_owned()),
        ]));
    let stage = stage_with_overrides("sample", &step, &overrides);
    assert_eq!(stage.view, StageView::Either);
    assert_eq!(stage.library, LibraryPanel::Shown);
    assert_eq!(stage.inspector_tab, Some(InspectorTab::History));
    assert_eq!(stage.parameters_tab, Some("lighting"));
    assert_eq!(stage.solid_view_mode, Some(3));
    assert_eq!(stage.focus, CameraFocus::Keep);
    assert!(!stage.expand_tier_table);

    let switch = step.perform(Perform::InspectorTab(InspectorTab::History));
    let stage = stage_with_overrides("sample", &switch, &overrides);
    assert_eq!(stage.inspector_tab, None);
}

#[test]
fn recipe_defaults_fill_only_unset_fields() {
    let step = GuideStep::new("Edit", "").perform(Perform::Sequence(vec![
        Perform::Yield {
            girdle_diameter_mm: 6.0,
        },
        Perform::select("T1"),
        Perform::Material("Diamond".to_owned()),
    ]));
    let stage = staged_step(step.clone());
    assert_eq!(stage.inspector_tab, Some(InspectorTab::Preform));
    assert_eq!(stage.parameters_tab, Some("stone"));
    assert_eq!(stage.library, LibraryPanel::Hidden);
    assert!(stage.expand_tier_table);

    let stage = staged_step(step.highlight("lighting_tab"));
    assert_eq!(stage.parameters_tab, Some("lighting"));
    assert_eq!(stage.view, StageView::Either);
    assert_eq!(stage.library, LibraryPanel::Keep);
    assert_eq!(stage.focus, CameraFocus::Top);
}

#[test]
fn preference_goals_do_not_stage_interface_changes() {
    for interface in [Interface::Simple, Interface::Advanced] {
        let goal = Goal::All(vec![
            Goal::Ui(UiFact::Interface(interface)),
            Goal::Ui(UiFact::HighContrast(true)),
            Goal::Ui(UiFact::LargerHandles(false)),
        ]);
        let stage = staged_step(GuideStep::new("Preferences", "").goal(goal, "settings"));
        assert_eq!(stage, Stage::default());
    }
}

fn focus_for_title(guide: &Guide, title: &str) -> CameraFocus {
    let index = guide
        .steps
        .iter()
        .position(|step| step.title == title)
        .unwrap_or_else(|| panic!("missing step {title:?} in {}", guide.id));
    stage_for(guide, index).focus
}

#[test]
fn quick_add_shows_the_culet_from_the_pavilion_and_the_table_from_above() {
    let catalog = GuideCatalog::new();
    let guide = catalog.get("tiers-quick-add").expect("Quick Add lesson");
    assert_eq!(
        focus_for_title(guide, "Quick add a culet"),
        CameraFocus::Pavilion
    );
    assert_eq!(
        focus_for_title(guide, "Quick add a table"),
        CameraFocus::Top
    );
    assert_eq!(
        focus_for_title(guide, "Quick add a girdle"),
        CameraFocus::Girdle
    );
}

#[test]
fn the_culet_step_looks_at_the_pavilion() {
    let catalog = GuideCatalog::new();
    let guide = catalog.get("tiers-quick-add").expect("Quick Add lesson");
    assert_eq!(
        focus_for_title(guide, "Quick add a culet"),
        CameraFocus::Pavilion
    );
}

#[test]
fn a_step_about_the_tier_table_keeps_the_camera() {
    let tour = welcome_tour_guide();
    assert_eq!(focus_for_title(&tour, "The tier table"), CameraFocus::Keep);
    assert_eq!(focus_for_title(&tour, "The inspector"), CameraFocus::Keep);
    let catalog = GuideCatalog::new();
    let concave = catalog
        .get("tiers-concave-cylinder-cone")
        .expect("Concave lesson");
    assert_eq!(
        focus_for_title(concave, "Edit what you cut"),
        CameraFocus::Keep
    );
}

/// The pin step's goal is a check on the design and it has no recipe, so it names no tier and
/// keeps the camera where it was.
#[test]
fn pin_the_solved_depth_keeps_the_camera() {
    let catalog = GuideCatalog::new();
    let guide = catalog.get("tiers-pin-to-mast").expect("Pin lesson");
    assert_eq!(
        focus_for_title(guide, "Pin the solved depth"),
        CameraFocus::Keep
    );
}

#[test]
fn generated_round_brilliant_shows_the_culet_from_the_pavilion() {
    let target = Design::new(
        PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let guide = build_this_design_guide(
        &target,
        None,
        "Standard Round Brilliant",
        "5f0e7a52-1c3d-4c1e-9a55-0d6f3c2b7e11",
    )
    .expect("generated lesson");
    for (title, focus) in [
        ("Add Culet (culet)", CameraFocus::Pavilion),
        ("Add T Table (table)", CameraFocus::Top),
        (
            "Add P2 Lower Girdle (pavilion break)",
            CameraFocus::Pavilion,
        ),
        ("Add C3 Upper Girdle (upper break)", CameraFocus::Crown),
    ] {
        assert_eq!(focus_for_title(&guide, title), focus, "{title}");
    }
}

#[test]
fn tier_names_and_short_codes_work_independently_in_goals_and_recipes() {
    for (name, focus) in [
        ("Culet", CameraFocus::Pavilion),
        (" cUlEt ", CameraFocus::Pavilion),
        ("Pavilion Main", CameraFocus::Pavilion),
        ("Crown Main", CameraFocus::Crown),
        ("Star", CameraFocus::Crown),
        ("Upper Girdle", CameraFocus::Crown),
        ("Lower Girdle", CameraFocus::Pavilion),
        ("Upper Break", CameraFocus::Crown),
        ("Lower Break", CameraFocus::Pavilion),
        ("Break - Pavilion", CameraFocus::Pavilion),
        ("Lower Crown", CameraFocus::Crown),
        ("Upper Pavilion", CameraFocus::Pavilion),
        ("Lower Break - Crown", CameraFocus::Crown),
        ("Upper Girdle - Pavilion", CameraFocus::Pavilion),
        ("Lower Row", CameraFocus::Keep),
        ("Upper Row", CameraFocus::Keep),
        ("Girdle", CameraFocus::Girdle),
        ("Table", CameraFocus::Top),
        ("C1", CameraFocus::Crown),
        ("P1", CameraFocus::Pavilion),
        ("G1", CameraFocus::Girdle),
        ("T", CameraFocus::Top),
        ("Crystal", CameraFocus::Keep),
        ("Trial", CameraFocus::Keep),
    ] {
        let step = GuideStep::new("Edit", "");
        let goal = Goal::TierExists(name.to_owned());
        let from_goal = staged_step(step.clone().goal(goal, "tier"));
        let from_recipe = staged_step(step.perform(Perform::select(name)));
        assert_eq!(from_goal.focus, focus, "goal {name}");
        assert_eq!(from_recipe.focus, focus, "recipe {name}");
    }
}

#[test]
fn signed_angles_choose_the_block_for_unnamed_and_arbitrary_tiers() {
    for (name, angle, focus) in [
        ("Culet", 0.0, CameraFocus::Pavilion),
        ("Table", 0.0, CameraFocus::Top),
        ("", 0.0, CameraFocus::Top),
        ("", -0.0, CameraFocus::Pavilion),
        ("Upper Girdle", -41.0, CameraFocus::Crown),
        ("Lower Girdle", 41.0, CameraFocus::Pavilion),
        ("Upper Break", -41.0, CameraFocus::Crown),
        ("Lower Break", 41.0, CameraFocus::Pavilion),
        ("Girdle", 41.0, CameraFocus::Girdle),
        ("Lower Row", 41.0, CameraFocus::Crown),
        ("Upper Row", -41.0, CameraFocus::Pavilion),
        ("Flower", 41.0, CameraFocus::Crown),
        ("Crystal", -41.0, CameraFocus::Pavilion),
        ("Trial", -0.01, CameraFocus::Pavilion),
        ("Trial", 0.01, CameraFocus::Crown),
        ("Constable", -0.0, CameraFocus::Pavilion),
        ("", 90.0, CameraFocus::Girdle),
        ("", -90.0, CameraFocus::Girdle),
        ("", 89.99, CameraFocus::Crown),
        ("", -89.99, CameraFocus::Pavilion),
        ("", 90.01, CameraFocus::Keep),
        ("", -90.01, CameraFocus::Keep),
        ("", f64::NAN, CameraFocus::Keep),
        ("", f64::INFINITY, CameraFocus::Keep),
        ("", f64::NEG_INFINITY, CameraFocus::Keep),
    ] {
        let step = GuideStep::new("Edit", "");
        let goal = Goal::tier(name, angle);
        let recipe = Perform::Tier(TierEntry {
            name: (!name.is_empty()).then(|| name.to_owned()),
            angle: Some(angle.to_string()),
            ..TierEntry::default()
        });
        let from_goal = staged_step(step.clone().goal(goal, "tier"));
        let from_recipe = staged_step(step.perform(recipe));
        assert_eq!(from_goal.focus, focus, "goal {name} {angle}");
        assert_eq!(from_recipe.focus, focus, "recipe {name} {angle}");
    }
}

/// The UI facts a goal holds, looking inside `All` and `Any`.
fn ui_facts(goal: &Goal) -> Vec<UiFact> {
    match goal {
        Goal::Ui(fact) => vec![*fact],
        Goal::All(inner) | Goal::Any(inner) => inner.iter().flat_map(ui_facts).collect(),
        _ => Vec::new(),
    }
}

/// A step whose goal names a History view starts from Steps; a step whose goal names an
/// Optimize view starts from Search.
#[test]
fn a_step_that_waits_for_a_history_or_optimize_view_starts_from_the_first_view() {
    let catalog = GuideCatalog::new();
    let mut history_steps = Vec::new();
    for guide in catalog.all() {
        for (index, step) in guide.steps.iter().enumerate() {
            let stage = stage_for(guide, index);
            let at = format!("{} / {:?}", guide.id, step.title);
            for fact in ui_facts(&step.goal) {
                match fact {
                    UiFact::HistoryView(_) => {
                        assert_eq!(stage.history_view, Some(HistoryView::Steps), "{at}");
                        history_steps.push(at.clone());
                    }
                    UiFact::OptimizeView(_) => {
                        assert_eq!(stage.optimize_view, Some(OptimizeView::Search), "{at}");
                    }
                    _ => {}
                }
            }
        }
    }
    for wanted in [
        "solving-history / \"Open the History tab\"",
        "solving-variants / \"Open the Variants view\"",
        "solving-trials / \"Open the Trials view\"",
    ] {
        assert!(
            history_steps.iter().any(|at| at == wanted),
            "{wanted} is not a step that waits for a History view: {history_steps:?}"
        );
    }
    let tune = GuideStep::new("Switch", "").highlight("optimize_tab").goal(
        Goal::All(vec![
            Goal::InspectorTab(InspectorTab::Optimize),
            Goal::Ui(UiFact::OptimizeView(OptimizeView::Tune)),
        ]),
        "the Tune view open",
    );
    let stage = staged_step(tune);
    assert_eq!(stage.optimize_view, Some(OptimizeView::Search));
    assert_eq!(
        stage.inspector_tab,
        Some(InspectorTab::Tier),
        "the tab switch starts away from Optimize"
    );
    let trials = GuideStep::new("Switch", "").goal(
        Goal::Ui(UiFact::HistoryView(HistoryView::Trials)),
        "the Trials view open",
    );
    assert_eq!(staged_step(trials).history_view, Some(HistoryView::Steps));
}

#[test]
fn camera_precedence_keeps_overrides_whole_stone_and_tier_goals_in_order() {
    let step = GuideStep::new("Crown", "")
        .goal(Goal::tier("Culet", 0.0), "tier")
        .perform(Perform::select("T"));
    assert_eq!(staged_step(step.clone()).focus, CameraFocus::Pavilion);
    let solve = step.highlight("solve_button");
    assert_eq!(staged_step(solve.clone()).focus, CameraFocus::Whole);
    let settings = StageOverride {
        focus: Some(CameraFocus::Girdle),
        ..StageOverride::EMPTY
    };
    let stage = stage_with_overrides("sample", &solve, &[("sample", None, settings)]);
    assert_eq!(stage.focus, CameraFocus::Girdle);
}

/// The Optimize lesson's ranges step says Keep the Design's Look stays off; only that step
/// carries the switch.
#[test]
fn the_optimize_ranges_step_turns_keep_the_look_off() {
    let catalog = GuideCatalog::new();
    let guide = catalog
        .get("optimizing-optimize")
        .expect("the Optimize lesson");
    assert_eq!(guide.steps[3].title, "Look at what may change");
    for (index, step) in guide.steps.iter().enumerate() {
        let wanted = (index == 3).then_some(false);
        assert_eq!(
            stage_for(guide, index).keep_look,
            wanted,
            "{:?}",
            step.title
        );
    }
}
