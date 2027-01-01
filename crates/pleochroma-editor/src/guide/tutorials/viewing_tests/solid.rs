//! Walks of the lessons in `viewing/solid.rs`.

use super::{Sim, act, event, read, viewing_events as events, walk};

#[test]
fn picking_a_facet_selects_its_tier_in_every_view() {
    walk(
        "viewing-solid-picking",
        vec![
            read(),
            read(),
            event(events::FACET_PICKED),
            act(Sim::click_path),
            event(events::FACET_PICKED),
            event(events::TIER_SELECTED),
            act(Sim::click_ray),
            read(),
        ],
    );
}

#[test]
fn the_three_handles_move_a_tier_and_one_drag_is_one_undo_step() {
    let sim = walk(
        "viewing-drag-handles",
        vec![
            event(events::TIER_SELECTED),
            act(|sim| sim.drag_angle("Crown Main", 38.0)),
            act(Sim::undo),
            act(|sim| sim.drag_depth("Crown Main", 0.65)),
            act(|sim| sim.turn("Crown Main", 2)),
            event(events::SNAP_TOGGLED),
            event(events::SNAP_TOGGLED),
            read(),
        ],
    );
    let crown = &sim.session.design.tiers[sim.row("Crown Main")];
    assert!(
        (crown.angle_deg - 34.5).abs() < 1e-9,
        "the angle drag was undone"
    );
    assert!(
        crown
            .indices
            .iter()
            .all(|index| (index % 12.0).abs() > 1e-9),
        "the index drag turned the ring off the main positions: {:?}",
        crown.indices
    );
}

#[test]
fn slice_draws_cuts_in_flips_keeps_and_undoes() {
    let sim = walk(
        "viewing-slice",
        vec![
            event(events::SLICE_STARTED),
            event(events::SLICE_DRAWN),
            event(events::SLICE_CUTS_STONE),
            event(events::SLICE_FLIPPED),
            event(events::SLICE_SYMMETRIC_TOGGLED),
            act(|sim| sim.keep_slice("C2", 20.0)),
            act(Sim::undo),
            read(),
        ],
    );
    assert_eq!(sim.session.design.tiers.len(), 4, "the slice was undone");
}

#[test]
fn the_diagram_view_picks_drags_and_enlarges() {
    walk(
        "viewing-diagram",
        vec![
            act(|sim| sim.show(3)),
            read(),
            event(events::FACET_PICKED),
            act(|sim| sim.drag_angle("Crown Main", 36.0)),
            event(events::DIAGRAM_PANEL_ENLARGED),
            read(),
        ],
    );
}

#[test]
fn the_cut_slider_goes_to_the_rough_through_a_step_to_finished() {
    walk(
        "viewing-cut-slider",
        vec![
            read(),
            event(events::CUT_SLIDER_ROUGH),
            event(events::CUT_SLIDER_STEP),
            event(events::CUT_SLIDER_FINISHED),
            read(),
        ],
    );
}

#[test]
fn a_step_that_waits_for_a_drag_is_not_met_by_a_click_alone() {
    // Selecting a tier is not changing it: the angle, depth and index steps (2, 4 and 5) ask for
    // a changed design, and the undo step (3) asks for an unchanged one only after a change.
    let guide = super::guide_named("viewing-drag-handles");
    let mut sim = Sim::start(&guide.starting_state);
    sim.fire(events::TIER_SELECTED);
    for at in [1, 3, 4] {
        let step = &guide.steps[at];
        assert!(
            !sim.met(&step.goal),
            "{:?} must wait for a drag, not for a click",
            step.title
        );
    }
}

#[test]
fn the_undo_step_is_only_reached_after_a_drag() {
    // The step before it is done by a drag, so the design differs when the undo step starts.
    let guide = super::guide_named("viewing-drag-handles");
    let mut sim = Sim::start(&guide.starting_state);
    assert!(
        !sim.met(&guide.steps[1].goal),
        "the angle step waits for a drag"
    );
    sim.drag_angle("Crown Main", 38.0);
    assert!(sim.met(&guide.steps[1].goal));
    assert!(
        !sim.met(&guide.steps[2].goal),
        "with the drag still in place the undo step has not been done"
    );
}

#[test]
fn the_draw_step_quotes_the_hint_a_fresh_slice_shows() {
    let guide = super::guide_named("viewing-slice");
    let draw = &guide.steps[1];
    assert_eq!(draw.title, "Draw a line");
    assert!(
        draw.check.contains("drag the depth handle inward"),
        "the check quotes the hint a fresh slice shows: {}",
        draw.check
    );
    assert!(
        !draw.check.contains("angle and index"),
        "a fresh slice has no angle and index to show: {}",
        draw.check
    );
    assert!(
        crate::manipulate::text::SLICE_NO_DEPTH_HINT.starts_with("Drag the depth handle inward"),
        "the quoted words are the hint itself: {}",
        crate::manipulate::text::SLICE_NO_DEPTH_HINT
    );
}

#[test]
fn the_cut_slider_example_is_the_label_of_the_starting_design() {
    let design = super::template_session(5).design;
    let position = pleochroma_solid::cut_position::CutPosition::After(
        std::num::NonZeroUsize::new(2).expect("two steps is not the rough"),
    );
    let label = pleochroma_solid::cut_position::cut_label(&design, position);
    assert_eq!(label, "After G1 (Girdle) (2 of 4)");
    let guide = super::guide_named("viewing-cut-slider");
    let step = &guide.steps[2];
    assert_eq!(step.title, "Step through the cuts");
    assert!(
        step.check.contains(label.as_str()),
        "the example is the label the slider shows for the starting design: {}",
        step.check
    );
}

/// Fails when the lesson calls the control by another name or looks for it in the wrong place.
#[test]
fn the_cut_to_lesson_names_the_control_that_is_on_screen() {
    let lesson_words = |id: &str| {
        let guide = super::guide_named(id);
        let mut lines = vec![guide.title.clone()];
        for step in &guide.steps {
            lines.push(step.title.clone());
            lines.push(step.intro.clone());
            lines.extend(step.actions.iter().cloned());
            lines.push(step.check.clone());
            lines.push(step.why.clone());
        }
        lines.join("\n")
    };
    let guide = super::guide_named("viewing-cut-slider");
    assert_eq!(guide.id, "viewing-cut-slider");
    assert_eq!(guide.title, "The Cut To slider");
    assert_eq!(guide.steps[0].title, "Find the Cut To slider");
    assert_eq!(guide.steps[0].highlight_target, "cut_slider");
    let slider = lesson_words("viewing-cut-slider");
    for wanted in [
        "along the bottom edge of the picture, marked CUT TO",
        "After G1 (Girdle) (2 of 4)",
    ] {
        assert!(slider.contains(wanted), "the lesson lacks {wanted:?}: {slider}");
    }
    for text in [slider, lesson_words("viewing-diagram")] {
        for gone in ["Cut slider", "left end of the toolbar"] {
            assert!(!text.contains(gone), "a lesson still says {gone:?}: {text}");
        }
    }
}

#[test]
fn the_list_step_asks_for_another_row_and_flip_asks_for_one_click() {
    let picking = super::guide_named("viewing-solid-picking");
    let list_step = picking
        .steps
        .iter()
        .find(|step| step.title == "Pick from the list instead")
        .expect("the list step exists");
    assert!(
        list_step
            .actions
            .iter()
            .any(|action| action.contains("not selected")),
        "the list step asks for a row of a tier that is not selected: {:?}",
        list_step.actions
    );
    let slice = super::guide_named("viewing-slice");
    for title in ["Flip the side", "Symmetric or single"] {
        let step = slice
            .steps
            .iter()
            .find(|step| step.title == title)
            .unwrap_or_else(|| panic!("missing step {title:?}"));
        assert_eq!(step.actions.len(), 1, "{title}: one click is asked for");
        for action in &step.actions {
            assert!(
                !action.contains("again"),
                "{title}: the action does not ask for a second click: {action}"
            );
        }
    }
}
