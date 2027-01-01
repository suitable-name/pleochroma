//! Walks of the lessons in `viewing/render.rs`.

use super::{Sim, act, event, guide_named, read, viewing_events as events, walk};
use crate::guide::Group;
use pleochroma_cut_core::material::pattern::TemplateId;

#[test]
fn the_picture_lesson_traces_changes_the_light_and_returns_to_the_tiers() {
    walk(
        "viewing-live-render",
        vec![
            act(Sim::click_path),
            read(),
            event(events::LIGHTING_PRESET_CHOSEN),
            // The Lighting tab, the stone's material, back to the Tiers tab.
            read(),
            read(),
            read(),
        ],
    );
}

#[test]
fn the_panel_lessons_outline_and_open_the_tab_they_talk_about() {
    // A step that names a tab of the side panel outlines it (and the window opens it), and the
    // lessons that send the learner to the panel use only those targets for it.
    let live = guide_named("viewing-live-render");
    let targets: Vec<&str> = live
        .steps
        .iter()
        .map(|step| step.highlight_target.as_str())
        .collect();
    assert!(targets.contains(&"lighting_tab"), "{targets:?}");
    assert!(targets.contains(&"stone_tab"), "{targets:?}");
    let lighting = guide_named("viewing-design-lighting");
    for step in &lighting.steps[0..3] {
        assert_eq!(step.highlight_target, "lighting_tab", "{:?}", step.title);
    }
    for id in ["viewing-custom-material", "viewing-material-coefficients"] {
        let guide = guide_named(id);
        for step in guide
            .steps
            .iter()
            .filter(|step| !step.highlight_target.is_empty())
        {
            assert_eq!(step.highlight_target, "stone_tab", "{id}, {:?}", step.title);
        }
    }
}

#[test]
fn a_design_can_remember_its_lighting_and_forget_it_again() {
    walk(
        "viewing-design-lighting",
        vec![
            event(events::LIGHTING_PRESET_CHOSEN),
            event(events::DESIGN_LIGHTING_SAVED),
            event(events::DESIGN_LIGHTING_FORGOTTEN),
            read(),
        ],
    );
}

#[test]
fn saving_the_lighting_is_not_done_by_choosing_a_rig() {
    // Choosing a rig only changes what is on screen; the step after it asks for the save.
    let guide = guide_named("viewing-design-lighting");
    let mut sim = Sim::start(&guide.starting_state);
    sim.fire(events::LIGHTING_PRESET_CHOSEN);
    assert!(
        !sim.met(&guide.steps[1].goal),
        "the save step waits for the save, not for a rig"
    );
    assert!(
        !sim.met(&guide.steps[2].goal),
        "the forget step waits for the forget"
    );
}

#[test]
fn a_custom_material_is_made_with_the_editor_and_leaves_the_design_alone() {
    let sim = walk(
        "viewing-custom-material",
        vec![read(), event(events::CUSTOM_MATERIAL_SAVED), read()],
    );
    let guide = guide_named("viewing-custom-material");
    let fresh = Sim::start(&guide.starting_state);
    assert_eq!(sim.session.design.tiers.len(), fresh.session.design.tiers.len());
    assert_eq!(
        sim.session.design.material, fresh.session.design.material,
        "saving a material only adds it to the lists"
    );
    let pick = &guide.steps[2];
    assert!(pick.allow.contains(&Group::DesignSettings));
    assert!(pick.actions[0].contains("alphabetical list"));
}

#[test]
fn a_coefficient_material_needs_its_own_event() {
    // A material saved with the two sliders is not one made from coefficients.
    let guide = guide_named("viewing-material-coefficients");
    let mut sim = Sim::start(&guide.starting_state);
    sim.fire(events::CUSTOM_MATERIAL_SAVED);
    assert!(
        !sim.met(&guide.steps[1].goal),
        "a slider material does not finish the coefficients lesson"
    );
    sim.fire(events::COEFFICIENT_MATERIAL_SAVED);
    assert!(sim.met(&guide.steps[1].goal));
    walk(
        "viewing-material-coefficients",
        vec![read(), event(events::COEFFICIENT_MATERIAL_SAVED), read()],
    );
}

#[test]
fn a_watermelon_tourmaline_is_made_in_the_editor_and_looked_at_in_path_traced() {
    walk(
        "viewing-color-pattern",
        vec![
            read(),
            // The Material Editor: a color picked with Pick..., then Save & Apply.
            event(events::CUSTOM_MATERIAL_SAVED),
            // The Material Editor again, Add Pattern..., the Watermelon template, Save.
            act(|sim| {
                sim.fire(events::PATTERN_EDITOR_OPENED);
                sim.fire(events::PATTERN_TEMPLATE_PICKED);
                sim.fire(events::PATTERN_SAVED);
                sim.fire(events::PATTERN_WATERMELON_SAVED);
            }),
            // The Path-Traced pill of the viewport toolbar.
            act(Sim::click_path),
            read(),
        ],
    );
}

#[test]
fn the_pattern_step_needs_the_window_a_template_and_a_save() {
    let guide = guide_named("viewing-color-pattern");
    let step = &guide.steps[2];
    let mut sim = Sim::start(&guide.starting_state);
    sim.fire(events::PATTERN_EDITOR_OPENED);
    sim.fire(events::PATTERN_SAVED);
    assert!(
        !sim.met(&step.goal),
        "saving the plain Uniform pattern is not the Watermelon lesson"
    );
    // A picked template and a save of something else is not it either.
    sim.fire(events::PATTERN_TEMPLATE_PICKED);
    assert!(!sim.met(&step.goal));
    sim.fire(events::PATTERN_WATERMELON_SAVED);
    assert!(sim.met(&step.goal));
    // A slider material saved earlier does not make the pattern.
    let mut other = Sim::start(&guide.starting_state);
    other.fire(events::CUSTOM_MATERIAL_SAVED);
    assert!(!other.met(&step.goal));
    // Path-Traced is the look-at step, not Solid.
    let look = &guide.steps[3];
    other.show(0);
    assert!(!other.met(&look.goal));
    other.click_path();
    assert!(other.met(&look.goal));
}

/// The real label "Core and Rim" (not "Core + Rim") is named, marked as a control.
#[test]
fn the_first_step_names_every_template_the_window_offers() {
    let guide = guide_named("viewing-color-pattern");
    let text = guide.steps[0].actions.join(" ");
    for id in TemplateId::ALL {
        assert!(
            text.contains(id.label()),
            "the template {:?} is not named in the first step",
            id.label()
        );
    }
}

/// The optical diagnostics lesson looks at the traced picture first and then waits for the
/// Diagnostics switch; its last three steps are reading steps.
#[test]
fn optical_diagnostics_needs_the_traced_view_and_the_switch() {
    walk(
        "viewing-optical-diagnostics",
        vec![
            act(Sim::click_path),
            event(events::OPTICAL_DIAGNOSTICS_ENABLED),
            read(),
            read(),
            read(),
        ],
    );
}

#[test]
fn the_desktop_lighting_lesson_names_stone_shadow() {
    let guide = guide_named("viewing-live-render");
    let tab = guide
        .steps
        .iter()
        .find(|step| step.title == "The Lighting tab")
        .expect("lighting tab step");
    assert!(tab.actions.join(" ").contains("Stone Shadow"));
}

#[test]
fn a_step_that_shows_an_advanced_control_allows_the_advanced_group() {
    // The Viewer card, the pose rows and Preview As... are Advanced controls: the guide shows
    // them for the step that talks about them.
    let guide = guide_named("viewing-live-render");
    for title in ["The Lighting tab", "The stone's material"] {
        let step = guide
            .steps
            .iter()
            .find(|step| step.title == title)
            .unwrap_or_else(|| panic!("no step {title:?}"));
        assert!(
            step.allow.contains(&Group::Advanced),
            "{title:?} must show its Advanced controls"
        );
    }
}

#[test]
fn the_coefficients_step_allows_the_advanced_controls() {
    // The Refractive Index Curve switch is an Advanced control, so the step that turns it to
    // Coefficients leaves Advanced open, beside the Stone tab's material controls and Undo.
    let guide = guide_named("viewing-material-coefficients");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "Type a curve")
        .expect("the coefficients lesson has its curve step");
    assert_eq!(
        step.allow.as_slice(),
        [Group::DesignSettings, Group::Advanced, Group::History]
    );
    assert!(
        step.why.contains("Advanced"),
        "the step explains why it shows its Advanced control: {:?}",
        step.why
    );
    for other in guide
        .steps
        .iter()
        .filter(|other| other.title != "Type a curve" && other.title != "Errors and warnings")
    {
        assert!(
            !other.allow.contains(&Group::Advanced),
            "{:?} names no Advanced control: {:?}",
            other.title,
            other.allow
        );
    }
}
