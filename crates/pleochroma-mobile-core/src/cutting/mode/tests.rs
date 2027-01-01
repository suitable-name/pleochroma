//! Tests for Cutting Mode's model and its diagram. They run on the standard round
//! brilliant template, solved the way the app solves it.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use pleochroma_cut_core::templates::TEMPLATES;
use pleochroma_editor::EditorSession;

use super::*;
use crate::{
    design_state::{Installed, begin_solve, install, run_solve},
    platform::Platform,
    platform_mock::MockPlatform,
};

/// A state over the standard round brilliant template, not solved yet.
fn template_state() -> AppState {
    let platform: Arc<dyn Platform> = Arc::new(MockPlatform::default());
    let mut state = AppState::new(platform);
    let template = &TEMPLATES[0];
    state.session = EditorSession::from_template(
        template.fresh_spec(template.default_material_selection()),
        1,
    );
    state
}

/// Solves the current design and installs the answer.
fn solve_now(state: &mut AppState) {
    let job = begin_solve(state).expect("a design with no answer gets a job");
    let response = run_solve(&job, &AtomicBool::new(false));
    let installed = install(state, job.generation, response, Duration::from_millis(5));
    assert_eq!(installed, Installed::Applied);
}

/// A solved template with Cutting Mode open at its first step.
fn open_state() -> AppState {
    let mut state = template_state();
    solve_now(&mut state);
    open(&mut state, None).expect("a solved template opens");
    state
}

/// Pretends the design changed: the generation moves, the solve is not current any more.
fn change_design(state: &AppState) {
    state.session.generation.fetch_add(1, Ordering::Relaxed);
}

fn current_step(state: &AppState) -> usize {
    view(state).expect("the mode is open").step
}

#[test]
fn an_unsolved_design_does_not_open() {
    let mut state = template_state();
    assert!(open(&mut state, None).is_err());
    assert!(!is_open(&state));
    assert!(view(&state).is_none());
}

#[test]
fn opening_starts_at_the_first_step_and_walks_the_whole_sequence() {
    let mut state = open_state();
    let first = view(&state).expect("open");
    assert_eq!(first.step, 0);
    assert!(first.count >= 8, "the template has at least eight tiers");
    assert!(!first.has_previous);
    assert!(first.has_next);
    assert!(!previous(&mut state), "no step before the first");
    for expected in 1..first.count {
        assert!(next(&mut state));
        assert_eq!(current_step(&state), expected);
    }
    let last = view(&state).expect("open");
    assert!(!last.has_next);
    assert!(!next(&mut state), "no step after the last");
    assert!(previous(&mut state));
    assert_eq!(current_step(&state), first.count - 2);
}

#[test]
fn opening_at_a_step_honors_it_and_ignores_a_step_that_does_not_exist() {
    let mut state = template_state();
    solve_now(&mut state);
    open(&mut state, Some(3)).expect("opens");
    assert_eq!(current_step(&state), 3);
    open(&mut state, Some(10_000)).expect("opens");
    assert_eq!(
        current_step(&state),
        0,
        "nothing is done yet: the first step"
    );
}

#[test]
fn jump_goes_to_a_step_and_refuses_an_unknown_one() {
    let mut state = open_state();
    let count = view(&state).expect("open").count;
    assert!(jump(&mut state, 4));
    assert_eq!(current_step(&state), 4);
    assert!(!jump(&mut state, 4), "already there");
    assert!(!jump(&mut state, count));
    assert_eq!(current_step(&state), 4);
}

#[test]
fn the_view_carries_the_texts_of_a_step() {
    let mut state = open_state();
    let count = view(&state).expect("open").count;
    let mut sections = std::collections::BTreeSet::new();
    for step in 0..count {
        assert!(step == 0 || next(&mut state));
        let page = view(&state).expect("open");
        assert!(!page.code.is_empty(), "step {step} has a code");
        assert!(page.angle_text.ends_with('°'), "{}", page.angle_text);
        assert!(
            page.index_text
                .chars()
                .all(|c| c.is_ascii_digit() || c == '-' || c == '.'),
            "step {step}: {}",
            page.index_text
        );
        assert_ne!(page.index_text, "");
        sections.insert(page.section);
    }
    assert!(sections.contains("Pavilion"));
    assert!(sections.contains("Crown"));
}

#[test]
fn the_angle_and_index_text_follow_the_printed_sheet() {
    let mut state = open_state();
    // The first step of the sheet is a pavilion tier with a listed set of indices.
    let page = view(&state).expect("open");
    let mode = state.cutting.mode.as_ref().expect("open");
    let step = &mode.steps[0];
    assert_eq!(page.angle_text, format!("{:.2}°", step.angle_deg));
    let tier = match step.tier {
        TierRef::Flat(index) => &state.session.design.tiers[index],
        TierRef::Concave(_) => panic!("the template has no concave tier"),
    };
    assert_eq!(
        page.index_text,
        format_sheet_indices_on_gear(&tier.indices, state.session.design.meta.gear_teeth_abs())
    );
    assert!(next(&mut state));
}

#[test]
fn done_marks_persist_and_decide_where_the_mode_reopens() {
    let mut state = open_state();
    assert_eq!(toggle_done(&mut state), Some(true));
    assert!(view(&state).expect("open").done);
    assert!(next(&mut state));
    assert!(!view(&state).expect("open").done);
    close(&mut state);
    assert_eq!(toggle_done(&mut state), None, "closed: nothing to mark");
    open(&mut state, None).expect("reopens");
    assert_eq!(
        current_step(&state),
        1,
        "step 0 is done: resume at the next one"
    );
    assert!(jump(&mut state, 0));
    assert_eq!(
        toggle_done(&mut state),
        Some(false),
        "the mark is taken back"
    );
    assert!(!view(&state).expect("open").done);
}

#[test]
fn an_unchanged_design_is_fresh() {
    let mut state = open_state();
    assert!(!is_stale(&state));
    assert_eq!(restart_if_stale(&mut state), Staleness::Fresh);
    assert!(is_open(&state));
    close(&mut state);
    assert_eq!(restart_if_stale(&mut state), Staleness::Fresh);
}

#[test]
fn a_changed_design_closes_the_mode_until_it_is_solved_again() {
    let mut state = open_state();
    assert!(next(&mut state));
    change_design(&state);
    assert!(is_stale(&state));
    assert_eq!(restart_if_stale(&mut state), Staleness::Closed);
    assert!(!is_open(&state));
}

#[test]
fn a_changed_and_solved_design_restarts_the_mode() {
    let mut state = open_state();
    assert!(next(&mut state));
    assert!(next(&mut state));
    change_design(&state);
    solve_now(&mut state);
    assert_eq!(restart_if_stale(&mut state), Staleness::Restarted);
    assert!(is_open(&state));
    assert!(!is_stale(&state));
    assert_eq!(current_step(&state), 0);
}

#[test]
fn the_diagram_highlights_the_tier_being_cut() {
    let state = open_state();
    let scene = diagram_scene(&state).expect("a solved template closes");
    // Tier 0 is the Pavilion Main, tier 2 the Lower Girdle: both show on the pavilion panel.
    let pavilion = diagram::panel_for(StepSide::Pavilion);
    let render = |tier| {
        scene
            .render(tier, pavilion, 400, 400)
            .expect("an allowed frame size")
    };
    let plain = render(None);
    assert_eq!((plain.width, plain.height), (400, 400));
    assert_eq!(plain.rgba.len(), 400 * 400 * 4);
    let first = render(Some(0));
    let second = render(Some(2));
    assert_ne!(plain.rgba, first.rgba, "the highlight changes the picture");
    assert_ne!(
        first.rgba, second.rgba,
        "another tier highlights other facets"
    );
    // The same request draws the same picture.
    assert_eq!(first, render(Some(0)));
}

/// A diagram size over the frame limit is the typed size error, not
/// an empty `0 x 0` picture.
///
/// Fails while the mode diagram draws the refused size as an empty frame.
#[test]
fn a_diagram_over_the_frame_limit_is_refused() {
    let state = open_state();
    let scene = diagram_scene(&state).expect("a solved template closes");
    let pavilion = diagram::panel_for(StepSide::Pavilion);
    let refused = scene.render(None, pavilion, 20_000, 20_000);
    assert_eq!(
        refused.err(),
        Some(pleochroma_solid::raster::FrameSizeError {
            width: 20_000,
            height: 20_000
        })
    );
}

#[test]
fn each_side_picks_its_own_panel() {
    use pleochroma_solid::diagram2d::PanelKind;
    assert_eq!(diagram::panel_for(StepSide::Crown), PanelKind::Crown);
    assert_eq!(diagram::panel_for(StepSide::Pavilion), PanelKind::Pavilion);
    assert_eq!(diagram::panel_for(StepSide::Girdle), PanelKind::Profile);
}

#[test]
fn there_is_no_diagram_without_a_current_solve() {
    let state = open_state();
    change_design(&state);
    assert!(diagram_scene(&state).is_none());
}

#[test]
fn the_details_line_lists_depth_and_the_cutters_note() {
    let mut state = open_state();
    let mode = state.cutting.mode.as_mut().expect("open");
    mode.steps[0].notes = "Check the polish".to_owned();
    mode.steps[0].cheater_offset_deg = Some(1.5);
    mode.steps[0].mast = Some(0.5);
    mode.steps[0].depth_mm = Some(2.25);
    let page = view(&state).expect("open");
    let lines: Vec<&str> = page.notes.lines().collect();
    assert_eq!(lines[0], "Check the polish");
    assert_eq!(lines[1], "Cheater offset +1.50°");
    assert_eq!(lines[2], "Depth 2.25 mm  ·  mast 0.5000");
}

/// The phone writes plain lines without labels, so it says "Tool" itself.
#[test]
fn the_details_line_names_a_tool_step() {
    let mut state = open_state();
    let mode = state.cutting.mode.as_mut().expect("open");
    mode.steps[0].tool_line = Some("CYL  \u{b7}  azimuth +0.00\u{b0}".into());
    let page = view(&state).expect("open");
    assert_eq!(
        page.notes.lines().next_back(),
        Some("Tool CYL  \u{b7}  azimuth +0.00\u{b0}")
    );
}

/// The first step carries the small axis picture of the printed sheet; no other step does.
#[test]
fn the_first_step_carries_the_axis_picture() {
    let mut state = open_state();
    assert!(axis_picture(&state).is_none(), "no axis set");
    state.session.design.material.name = Some("Sapphire".to_owned());
    state.session.design.render_effects = pleochroma_cut_core::StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 40.0,
        c_axis_azimuth_deg: 90.0,
        ..pleochroma_cut_core::StoneRenderEffects::default()
    };
    let picture = axis_picture(&state).expect("the first step has one");
    assert!(!picture.frame.is_empty() && !picture.axis.is_empty());
    assert!(next(&mut state));
    assert!(axis_picture(&state).is_none(), "only the first step");
    assert!(previous(&mut state));
    // Diamond is isotropic: its axis is hidden, so is the picture.
    state.session.design.material.name = Some("Diamond".to_owned());
    assert!(axis_picture(&state).is_none());
}

#[test]
fn the_vertical_axis_picture_keeps_the_gear_reference() {
    let mut state = open_state();
    state.session.design.material.name = Some("Sapphire".to_owned());
    state.session.design.render_effects = pleochroma_cut_core::StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 0.0,
        c_axis_azimuth_deg: 0.0,
        ..pleochroma_cut_core::StoneRenderEffects::default()
    };
    assert_eq!(state.session.design.meta.gear_teeth_abs(), 96);

    // Four teeth on this gear turn the mark 15 degrees clockwise from up.
    for (offset, mark) in [
        (0.0, "M 95.0 98.0 L 95.0 20.0 "),
        (4.0, "M 95.0 98.0 L 115.2 22.7 "),
    ] {
        state.session.design.meta.gear_index_offset = offset;
        let picture = axis_picture(&state).expect("the first step shows the vertical axis");
        assert!(
            picture.frame.contains(mark),
            "index mark at offset {offset}: {}",
            picture.frame
        );
        assert!(
            picture.axis.starts_with(
                "M 89.0 98.0 A 6.0 6.0 0 1 1 101.0 98.0 A 6.0 6.0 0 1 1 89.0 98.0 Z "
            ),
            "centered axis ring at offset {offset}: {}",
            picture.axis
        );
        assert!(
            picture.axis_dots.starts_with(
                "M 93.0 98.0 A 2.0 2.0 0 1 1 97.0 98.0 A 2.0 2.0 0 1 1 93.0 98.0 Z "
            ),
            "centered dot at offset {offset}: {}",
            picture.axis_dots
        );
    }
}

/// The orientation sentence appears once on the first step, however it got there.
#[test]
fn the_orientation_sentence_is_never_said_twice() {
    let mut state = open_state();
    state.session.design.material.name = Some("Sapphire".to_owned());
    state.session.design.render_effects = pleochroma_cut_core::StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 90.0,
        c_axis_azimuth_deg: 33.0,
        ..pleochroma_cut_core::StoneRenderEffects::default()
    };
    let line = crate::design_props::orientation_line(&state).expect("an axis is set");
    let count = |text: &str| text.matches("Orient the rough so the crystal axis").count();
    assert_eq!(count(&view(&state).expect("open").notes), 1);

    // A cutter's note that already carries the sentence does not get it a second time.
    let mode = state.cutting.mode.as_mut().expect("open");
    mode.steps[0].notes = line;
    assert_eq!(count(&view(&state).expect("open").notes), 1);
}

/// The first step says how the crystal axis runs in the rough, in the cutting sheet's words;
/// later steps and a stone that keeps its material's own axis do not.
#[test]
fn the_first_step_carries_the_orientation_line() {
    let mut state = open_state();
    // Diamond is isotropic: there is no axis to describe, even with one set.
    state.session.design.render_effects.c_axis_override_enabled = true;
    assert!(!view(&state).expect("open").notes.contains("crystal axis"));

    state.session.design.material.name = Some("Sapphire".to_owned());
    state.session.design.render_effects = pleochroma_cut_core::StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 90.0,
        c_axis_azimuth_deg: 33.0,
        ..pleochroma_cut_core::StoneRenderEffects::default()
    };
    let first = view(&state).expect("open");
    assert_eq!(
        first.notes.lines().next(),
        Some(
            "Orient the rough so the crystal axis (c-axis) lies flat in the table plane, along azimuth 33\u{b0}."
        )
    );
    assert!(next(&mut state));
    assert!(!view(&state).expect("open").notes.contains("crystal axis"));

    // A sapphire whose design sets no axis keeps its material's own: no line.
    state.session.design.render_effects = pleochroma_cut_core::StoneRenderEffects::default();
    assert!(previous(&mut state));
    assert!(!view(&state).expect("open").notes.contains("crystal axis"));
}
