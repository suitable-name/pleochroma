//! What the web page reports to a lesson (aim, interface, handles, axis, contrast, palette,
//! glossary, scale, diagnostics) and the goals that wait for it.

use super::*;

#[test]
fn the_weight_boxes_report_the_aim_they_match() {
    assert_eq!(
        optimize_aim_of("1.0", "1.0", "1.0", 0.0),
        Some(ObjectivePreset::Balanced)
    );
    assert_eq!(
        optimize_aim_of("4", "1.0", "1.0", 0.0),
        Some(ObjectivePreset::LowWindowing)
    );
    assert_eq!(optimize_aim_of("4", "1.0", "1.0", 0.5), None);
    assert_eq!(optimize_aim_of("x", "1.0", "1.0", 0.0), None);
}

#[test]
fn the_optimize_lesson_waits_for_the_tab_and_the_weights() {
    let catalogue = pleochroma_editor::guide::GuideCatalog::new();
    let guide = catalogue
        .web_guide("optimizing-optimize", WebLibrary::Unavailable)
        .expect("the optimize lesson is offered on the web");
    let design = design_with_girdle();
    let tab = &guide.steps[1];
    assert!(!goal_is_met(tab, Some(&design), &facts(RENDER_TAB, 0), &[]));
    assert!(goal_is_met(tab, Some(&design), &facts(RENDER_TAB, 2), &[]));
    let weights = &guide.steps[2];
    let mut balanced = facts(RENDER_TAB, 2);
    balanced.optimize_aim = Some(ObjectivePreset::Balanced);
    assert!(!goal_is_met(weights, Some(&design), &balanced, &[]));
    let mut low = facts(RENDER_TAB, 2);
    low.optimize_aim = Some(ObjectivePreset::LowWindowing);
    assert!(goal_is_met(weights, Some(&design), &low, &[]));
    assert_eq!(wanted(&guide, 3).keep_look, Some(false));
    assert_eq!(wanted(&guide, 4).keep_look, None);
}

#[test]
fn the_web_reports_the_interface() {
    assert!(web_reports(&UiFact::Interface(Interface::Advanced)));
    assert!(web_reports(&UiFact::Interface(Interface::Simple)));
    let design = design_with_girdle();
    let advanced = step_with(Goal::Ui(UiFact::Interface(Interface::Advanced)));
    let mut shown = facts(RENDER_TAB, 0);
    shown.interface = Some(Interface::Advanced);
    assert!(goal_is_met(&advanced, Some(&design), &shown, &[]));
    shown.interface = Some(Interface::Simple);
    assert!(!goal_is_met(&advanced, Some(&design), &shown, &[]));
    let simple = step_with(Goal::Ui(UiFact::Interface(Interface::Simple)));
    assert!(goal_is_met(&simple, Some(&design), &shown, &[]));
    shown.interface = None;
    assert!(!goal_is_met(&simple, Some(&design), &shown, &[]));
}

#[test]
fn the_web_reports_larger_handles() {
    assert!(web_reports(&UiFact::LargerHandles(true)));
    assert!(web_reports(&UiFact::LargerHandles(false)));
    let design = design_with_girdle();
    let on = step_with(Goal::Ui(UiFact::LargerHandles(true)));
    let mut shown = UiFacts {
        larger_handles: Some(true),
        ..facts(RENDER_TAB, 0)
    };
    assert!(goal_is_met(&on, Some(&design), &shown, &[]));
    shown.larger_handles = Some(false);
    assert!(!goal_is_met(&on, Some(&design), &shown, &[]));
    let off = step_with(Goal::Ui(UiFact::LargerHandles(false)));
    assert!(goal_is_met(&off, Some(&design), &shown, &[]));
    shown.larger_handles = None;
    assert!(!goal_is_met(&off, Some(&design), &shown, &[]));
}

/// The browser reports whether the Rough Planner's rough has a Crystal Axis: a step waiting for
/// `UiFact::RoughAxisKnown(true)` is met only while the fact says known, and an unreported fact
/// (`None`, the planner never opened) meets neither `true` nor `false`.
#[test]
fn the_web_reports_the_rough_axis() {
    assert!(web_reports(&UiFact::RoughAxisKnown(true)));
    assert!(web_reports(&UiFact::RoughAxisKnown(false)));
    let design = design_with_girdle();
    let known = step_with(Goal::Ui(UiFact::RoughAxisKnown(true)));
    let mut shown = facts(RENDER_TAB, 0);
    shown.rough_axis_known = Some(true);
    assert!(goal_is_met(&known, Some(&design), &shown, &[]));
    shown.rough_axis_known = Some(false);
    assert!(!goal_is_met(&known, Some(&design), &shown, &[]));
    shown.rough_axis_known = None;
    assert!(!goal_is_met(&known, Some(&design), &shown, &[]));
}

/// The browser reports High Contrast from `PreferencesModel.high-contrast`: a step waiting for
/// `UiFact::HighContrast(true)` is met only while the fact says so, and one waiting for
/// `false` only while it says off; no report meets neither.
#[test]
fn the_web_reports_high_contrast() {
    assert!(web_reports(&UiFact::HighContrast(true)));
    assert!(web_reports(&UiFact::HighContrast(false)));
    let design = design_with_girdle();
    let on = step_with(Goal::Ui(UiFact::HighContrast(true)));
    let mut shown = UiFacts {
        high_contrast: Some(true),
        ..facts(SOLID_TAB, 0)
    };
    assert!(goal_is_met(&on, Some(&design), &shown, &[]));
    shown.high_contrast = Some(false);
    assert!(!goal_is_met(&on, Some(&design), &shown, &[]));
    let off = step_with(Goal::Ui(UiFact::HighContrast(false)));
    assert!(goal_is_met(&off, Some(&design), &shown, &[]));
    shown.high_contrast = None;
    assert!(!goal_is_met(&off, Some(&design), &shown, &[]));
}

/// The handles lesson's "Switch it on" step waits for Larger Handles on and the close of
/// Preferences: the switch alone leaves the dialog open, the close alone has no switch, and
/// Larger Handles off meets nothing. Its "Select a facet" step waits for a facet clicked in
/// the Solid tab.
#[test]
fn the_handles_lesson_reads_the_browser_fact() {
    let catalogue = pleochroma_editor::guide::GuideCatalog::new();
    let guide = catalogue
        .web_guide("prefs-larger-handles", WebLibrary::Available)
        .expect("the handles lesson is offered on the web");
    let design = design_with_girdle();
    let switch = &guide.steps[1];
    assert_eq!(switch.title, "Switch it on");
    let Goal::All(goals) = &switch.goal else {
        panic!(
            "the switch step waits for the switch and the close: {:?}",
            switch.goal
        );
    };
    assert_eq!(goals.len(), 2, "{:?}", switch.goal);
    assert!(
        matches!(&goals[0], Goal::Ui(UiFact::LargerHandles(true))),
        "{:?}",
        switch.goal
    );
    assert!(
        matches!(&goals[1], Goal::Event(name) if name == PREFERENCES_CLOSED),
        "{:?}",
        switch.goal
    );
    assert!(
        switch.perform.is_none(),
        "switching Larger Handles in Preferences has no recipe of its own"
    );
    let shown = facts(SOLID_TAB, 0);
    assert!(
        !goal_is_met(switch, Some(&design), &shown, &[]),
        "the switch step is unmet before anything happens"
    );
    let mut on = facts(SOLID_TAB, 0);
    on.larger_handles = Some(true);
    assert!(
        !goal_is_met(switch, Some(&design), &on, &[]),
        "Larger Handles on alone leaves Preferences open"
    );
    assert!(
        !goal_is_met(
            switch,
            Some(&design),
            &shown,
            &[PREFERENCES_CLOSED.to_owned()]
        ),
        "closing Preferences without the switch meets nothing"
    );
    assert!(
        goal_is_met(switch, Some(&design), &on, &[PREFERENCES_CLOSED.to_owned()]),
        "Larger Handles on and the close of Preferences finish the step"
    );
    let mut off = facts(SOLID_TAB, 0);
    off.larger_handles = Some(false);
    assert!(
        !goal_is_met(
            switch,
            Some(&design),
            &off,
            &[PREFERENCES_CLOSED.to_owned()]
        ),
        "Larger Handles off meets nothing"
    );
    let pick = &guide.steps[2];
    assert_eq!(pick.title, "Select a facet");
    assert!(
        matches!(&pick.goal, Goal::Event(name) if name == FACET_PICKED),
        "{:?}",
        pick.goal
    );
    assert!(
        pick.perform.is_none(),
        "clicking a facet has no recipe of its own"
    );
    assert!(
        !goal_is_met(pick, Some(&design), &shown, &[]),
        "the pick step is unmet before anything happens"
    );
    assert!(
        goal_is_met(pick, Some(&design), &shown, &[FACET_PICKED.to_owned()]),
        "a facet clicked meets the step"
    );
}

/// The palette lesson's "Run a command" step waits for the palette event and the Diagram tab:
/// the tab alone is not running the Diagram Tab command, and the palette alone does not switch.
#[test]
fn the_palette_step_waits_for_the_palette_and_the_diagram_tab() {
    let step = web_step("app-command-palette", "Run a command");
    let Goal::All(goals) = &step.goal else {
        panic!(
            "the palette step waits for the palette and the tab: {:?}",
            step.goal
        );
    };
    assert_eq!(goals.len(), 2, "{:?}", step.goal);
    assert!(
        matches!(&goals[0], Goal::Event(name) if name == PALETTE_OPENED),
        "{:?}",
        step.goal
    );
    assert!(matches!(&goals[1], Goal::ViewMode(3)), "{:?}", step.goal);
    assert!(
        step.perform.is_none(),
        "opening the palette has no recipe of its own"
    );
    let design = design_with_girdle();
    let diagram = facts(DIAGRAM_TAB, 0);
    assert!(
        !goal_is_met(&step, Some(&design), &diagram, &[]),
        "the Diagram tab alone is not the palette command"
    );
    assert!(
        goal_is_met(&step, Some(&design), &diagram, &[PALETTE_OPENED.to_owned()]),
        "opening the palette and showing the Diagram tab finishes the step"
    );
}

/// The glossary lesson's "Open the glossary" step waits for a word searched: an open glossary
/// with no search meets nothing, and `glossary_searched` meets the step.
#[test]
fn the_glossary_step_waits_for_a_search() {
    let step = web_step("app-glossary", "Open the glossary");
    assert!(
        matches!(&step.goal, Goal::Event(name) if name == GLOSSARY_SEARCHED),
        "{:?}",
        step.goal
    );
    assert!(
        step.perform.is_none(),
        "searching the glossary has no recipe of its own"
    );
    let shown = facts(RENDER_TAB, 0);
    assert!(
        !goal_is_met(&step, None, &shown, &[]),
        "the glossary step is unmet before anything happens"
    );
    assert!(
        !goal_is_met(&step, None, &shown, &["glossary_opened".to_owned()]),
        "opening the glossary alone raises no search"
    );
    assert!(
        !goal_is_met(&step, None, &shown, &[HELP_OPENED.to_owned()]),
        "the User Guide is not the glossary"
    );
    assert!(
        goal_is_met(&step, None, &shown, &[GLOSSARY_SEARCHED.to_owned()]),
        "a word searched in the glossary meets the step"
    );
}

/// The scale lesson's "Choose a scale" step waits for the picked scale and the close of
/// Preferences: the pick alone leaves the dialog open, the close alone has no pick, and both
/// finish the step.
#[test]
fn the_scale_step_waits_for_the_choice_and_the_close() {
    let step = web_step("prefs-interface-scale", "Choose a scale");
    let Goal::All(goals) = &step.goal else {
        panic!(
            "the scale step waits for the choice and the close: {:?}",
            step.goal
        );
    };
    assert_eq!(goals.len(), 2, "{:?}", step.goal);
    assert!(
        matches!(&goals[0], Goal::Event(name) if name == UI_SCALE_CHANGED),
        "{:?}",
        step.goal
    );
    assert!(
        matches!(&goals[1], Goal::Event(name) if name == PREFERENCES_CLOSED),
        "{:?}",
        step.goal
    );
    assert!(
        step.perform.is_none(),
        "picking a scale in Preferences has no recipe of its own"
    );
    let shown = facts(RENDER_TAB, 0);
    assert!(
        !goal_is_met(&step, None, &shown, &[]),
        "the scale step is unmet before anything happens"
    );
    assert!(
        !goal_is_met(&step, None, &shown, &[UI_SCALE_CHANGED.to_owned()]),
        "a picked scale leaves Preferences open"
    );
    assert!(
        !goal_is_met(&step, None, &shown, &[PREFERENCES_CLOSED.to_owned()]),
        "closing Preferences without a pick meets nothing"
    );
    assert!(
        goal_is_met(
            &step,
            None,
            &shown,
            &[UI_SCALE_CHANGED.to_owned(), PREFERENCES_CLOSED.to_owned()]
        ),
        "a picked scale and the close of Preferences finish the step"
    );
}

/// The optical diagnostics lesson's "Switch the diagnostics on" step waits for the browser's
/// `optical_diagnostics_enabled` event, raised when Enable Optical Diagnostics is ticked; no
/// other event and no state meets it.
#[test]
fn the_diagnostics_goal_waits_for_the_browser_event() {
    let step = web_step("viewing-optical-diagnostics", "Switch the diagnostics on");
    assert!(
        matches!(&step.goal, Goal::Event(name) if name == OPTICAL_DIAGNOSTICS_ENABLED),
        "{:?}",
        step.goal
    );
    assert!(
        step.perform.is_none(),
        "ticking Enable Optical Diagnostics has no recipe of its own"
    );
    let design = design_with_girdle();
    let shown = facts(RENDER_TAB, 0);
    assert!(
        !goal_is_met(&step, Some(&design), &shown, &[]),
        "the step is unmet before the diagnostics are enabled"
    );
    assert!(
        !goal_is_met(
            &step,
            Some(&design),
            &shown,
            &["optical_diagnostics_enabled_twice".to_owned()]
        ),
        "another event does not meet the step"
    );
    assert!(
        goal_is_met(
            &step,
            Some(&design),
            &shown,
            &[OPTICAL_DIAGNOSTICS_ENABLED.to_owned()]
        ),
        "the browser's optical_diagnostics_enabled event meets the step"
    );
}
