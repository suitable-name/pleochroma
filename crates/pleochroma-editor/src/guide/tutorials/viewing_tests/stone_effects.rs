//! Walks of the lesson in `viewing/stone_effects.rs`.

use super::{Sim, act, event, guide_named, read, viewing_events as events, walk, walk_from};
use crate::guide::ALL_GROUPS;
use pleochroma_cut_core::{Edit, StoneRenderEffects};

/// The effects the lesson sets, as the Stone tab's commit writes them into the design.
fn effects(haze: f64, frosted: bool, rounding: f64) -> StoneRenderEffects {
    StoneRenderEffects {
        inclusion_sigma_s: haze,
        girdle_frosted: frosted,
        edge_rounding_radius: rounding,
        ..StoneRenderEffects::default()
    }
}

#[test]
fn the_four_effects_are_set_one_after_the_other_and_looked_at_in_path_traced() {
    walk(
        "viewing-stone-effects",
        vec![
            read(),
            // The Path-Traced pill of the viewport toolbar.
            act(Sim::click_path),
            event(events::STONE_HAZE_CHANGED),
            event(events::STONE_GIRDLE_FROSTED_CHANGED),
            event(events::STONE_EDGE_ROUNDING_CHANGED),
            event(events::STONE_WIDTH_SET),
            read(),
        ],
    );
}

/// A learner who left another lesson in Path-Traced starts the Path-Traced step in Solid: the
/// stage sets the view mode on entry, so the click is still the learner's to make.
#[test]
fn a_lesson_entered_in_path_traced_still_waits_for_the_click() {
    walk_from(
        "viewing-stone-effects",
        vec![
            read(),
            // The Path-Traced view button of the viewport toolbar.
            act(Sim::click_path),
            event(events::STONE_HAZE_CHANGED),
            event(events::STONE_GIRDLE_FROSTED_CHANGED),
            event(events::STONE_EDGE_ROUNDING_CHANGED),
            event(events::STONE_WIDTH_SET),
            read(),
        ],
        1,
    );
}

#[test]
fn each_effect_step_waits_for_its_own_event() {
    let guide = guide_named("viewing-stone-effects");
    let own = [
        (2, events::STONE_HAZE_CHANGED),
        (3, events::STONE_GIRDLE_FROSTED_CHANGED),
        (4, events::STONE_EDGE_ROUNDING_CHANGED),
        (5, events::STONE_WIDTH_SET),
    ];
    for (step, name) in own {
        for (_, other) in own.iter().filter(|(_, other)| *other != name) {
            let mut sim = Sim::start(&guide.starting_state);
            sim.fire(other);
            assert!(
                !sim.met(&guide.steps[step].goal),
                "{:?} must not finish on {other}",
                guide.steps[step].title
            );
        }
    }
}

/// The stone size is the axis-aligned width, and the width step says so.
#[test]
fn the_width_step_states_that_the_width_is_axis_aligned() {
    let guide = guide_named("viewing-stone-effects");
    let why = &guide.steps[5].why;
    assert!(
        why.contains("axis-aligned extent"),
        "the width step must state the axis rule: {why}"
    );
}

#[test]
fn the_look_step_needs_path_traced_and_not_solid() {
    let guide = guide_named("viewing-stone-effects");
    let mut sim = Sim::start(&guide.starting_state);
    sim.show(0);
    assert!(!sim.met(&guide.steps[1].goal));
    sim.click_path();
    assert!(sim.met(&guide.steps[1].goal));
}

#[test]
fn every_effect_is_one_undo_step_and_the_design_keeps_them() {
    let guide = guide_named("viewing-stone-effects");
    let mut sim = Sim::start(&guide.starting_state);
    let width_before = sim.session.design.girdle_diameter_mm;
    let steps = [
        effects(0.5, false, 0.0),
        effects(0.5, true, 0.0),
        effects(0.5, true, 0.01),
    ];
    for effects in steps {
        sim.session
            .apply(Edit::SetRenderEffects { effects })
            .expect("the effects apply");
    }
    sim.session
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(8.0),
        })
        .expect("the width applies");
    assert_eq!(sim.session.design.girdle_diameter_mm, Some(8.0));
    sim.undo();
    assert_eq!(sim.session.design.girdle_diameter_mm, width_before);
    assert_eq!(sim.session.design.render_effects, steps[2]);
    sim.undo();
    assert_eq!(sim.session.design.render_effects, steps[1]);
    sim.undo();
    assert_eq!(sim.session.design.render_effects, steps[0]);
    sim.undo();
    assert!(sim.session.design.render_effects.is_default());
}

#[test]
fn the_last_stone_effects_step_unlocks_save_and_says_so() {
    let guide = guide_named("viewing-stone-effects");
    let last = guide.steps.last().expect("the lesson has a last step");
    assert_eq!(last.title, "One step each, saved with the design");
    assert_eq!(last.allow.as_slice(), ALL_GROUPS);
    assert!(
        last.why.contains("Every control is unlocked again"),
        "the why says the controls are unlocked: {}",
        last.why
    );
}

#[test]
fn each_effect_step_opens_the_card_its_control_is_in() {
    let guide = guide_named("viewing-stone-effects");
    let overview = guide.steps[0].actions.join(" ");
    for card in ["Clarity", "Girdle & Edges"] {
        assert!(
            overview.contains(card),
            "the overview names the {card} card: {overview}"
        );
    }
    let expected = [
        (2, "Clarity card"),
        (3, "Girdle & Edges card"),
        (4, "Girdle & Edges card"),
    ];
    for (at, card) in expected {
        let step = &guide.steps[at];
        let actions = step.actions.join(" ");
        assert!(
            actions.contains(card),
            "{:?} opens the {card}: {actions}",
            step.title
        );
    }
}

#[test]
fn the_width_step_names_the_size_section_and_the_plain_field_label() {
    let guide = guide_named("viewing-stone-effects");
    for step in &guide.steps {
        let texts = [&step.title, &step.intro, &step.check, &step.why]
            .into_iter()
            .chain(step.actions.iter());
        for text in texts {
            assert!(
                !text.contains("(mm)"),
                "{:?} quotes a field label with a unit the Stone tab keeps beside the field: {text}",
                step.title
            );
        }
    }
    let width = &guide.steps[5];
    assert_eq!(width.title, "Set the girdle width");
    let actions = width.actions.join(" ");
    assert!(
        actions.contains("In the Stone tab, scroll to SIZE and click the Girdle Width field."),
        "{actions}"
    );
}
