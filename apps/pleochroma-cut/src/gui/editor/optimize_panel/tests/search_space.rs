//! The kept search space and Tone note: what a refresh measures once and what it redoes.

use super::super::{
    EditorState, Hinges, SPACE_BUILDS, refresh, search_space, setup_optimize_panel,
    state::{SearchSpace, ToneNote, kept_tone, with_panel},
    tone_note_for,
};
use crate::{
    EditorModel, OptimizeModel, gui::editor::callbacks::test_window::TestWindow,
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::{Design, design::tier_hinge_points};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::{EditorSession, templates::gallery_design};
use slint::ComponentHandle as _;
use std::{rc::Rc, sync::Arc, time::Duration};

fn template() -> (Design, Vec<SolvedTier>) {
    let design = gallery_design(1).expect("the template builds");
    let solved = design.solve().expect("the template solves");
    (design, solved)
}

fn state_on(design: Design) -> EditorState {
    let mut state = EditorState::fresh();
    state.session.design = design;
    state
}

fn builds() -> usize {
    SPACE_BUILDS.with(std::cell::Cell::get)
}

fn movable(space: &SearchSpace) -> usize {
    space.rows.iter().filter(|row| row.movable()).count()
}

#[test]
fn a_typed_budget_measures_nothing() {
    let (design, solved) = template();
    let mut state = state_on(design);
    let start = builds();
    let first = search_space(&state, true, Hinges::Solve(&solved));
    assert_eq!(builds() - start, 1);
    for _ in 0..5 {
        let again = search_space(&state, true, Hinges::Unknown);
        assert!(Rc::ptr_eq(&first, &again));
    }
    assert_eq!(builds() - start, 1);

    let off = search_space(&state, false, Hinges::Unknown);
    assert_eq!((builds() - start, movable(&off)), (2, 0));
    let on = search_space(&state, true, Hinges::Solve(&solved));
    assert_eq!(builds() - start, 3);
    assert_eq!(on.rows, first.rows);

    state
        .set_tier_angle(0, -40.5, Duration::ZERO)
        .expect("the angle applies");
    let edited = state.design.solve().expect("the edited design solves");
    let _edited_space = search_space(&state, true, Hinges::Solve(&edited));
    assert_eq!(builds() - start, 4);

    state.undo().expect("the edit undoes");
    let back = search_space(&state, true, Hinges::Solve(&solved));
    assert!(builds() - start <= 5);
    assert_eq!(back.rows, first.rows);

    // Another document: nothing kept for the old one answers.
    with_panel(|panel| panel.reset_for_new_design(1));
    assert!(with_panel(|panel| panel.space.is_none() && panel.tone.is_none()));
}

#[test]
fn a_space_without_hinges_is_replaced_when_the_solve_arrives() {
    let (design, solved) = template();
    let state = state_on(design);
    let forget = || with_panel(|panel| panel.space = None);

    forget();
    let unsolved = search_space(&state, true, Hinges::Unknown);
    assert_eq!(unsolved.rows, [] as [pleochroma_editor::optimize_view::RangeRow; 0]);
    let with_solve = search_space(&state, true, Hinges::Solve(&solved));
    assert_ne!(with_solve.rows, [] as [pleochroma_editor::optimize_view::RangeRow; 0]);
    let after = search_space(&state, true, Hinges::Unknown);
    assert!(Rc::ptr_eq(&with_solve, &after));

    forget();
    let points = tier_hinge_points(&state.design, &solved);
    let measured = search_space(&state, true, Hinges::Measured(&points));
    assert_eq!(measured.rows, with_solve.rows);

    forget();
    let start = builds();
    let short = search_space(&state, true, Hinges::Solve(&solved[..3]));
    assert_eq!(short.rows, [] as [pleochroma_editor::optimize_view::RangeRow; 0]);
    let again = search_space(&state, true, Hinges::Solve(&solved[..3]));
    assert!(Rc::ptr_eq(&short, &again));
    assert_eq!(builds() - start, 1);
}

#[test]
fn a_callback_copies_the_masts_only_when_the_space_needs_them() {
    on_ui_thread(|| {
        let (design, solved) = template();
        let window = TestWindow::on(design);
        let ui = &window.ui;
        setup_optimize_panel(ui, &window.state);
        refresh(ui, &window.state.borrow(), Hinges::Solve(&solved));
        let start = builds();
        let editor = ui.global::<EditorModel>();
        for typed in ["4", "40", "400"] {
            editor.set_optimize_budget_text(typed.into());
            ui.global::<OptimizeModel>().invoke_settings_edited();
            let hint = editor.get_optimize_hint();
            assert!(
                hint.contains(&format!("{typed}-evaluation budget")),
                "{hint}"
            );
        }
        assert_eq!(builds(), start);

        let held = window.state.borrow_mut();
        let before = editor.get_optimize_hint();
        ui.global::<OptimizeModel>().invoke_settings_edited();
        assert_eq!(editor.get_optimize_hint(), before);
        assert_eq!(builds(), start);
        drop(held);
    });
}

#[test]
fn an_edited_material_gives_a_new_tone_note() {
    let mut colored = GemMaterial::sapphire().with_body_color(
        pleochroma::optics::materials::body_color::BODY_COLOR_PRESETS[1].absorption_rgb,
    );
    colored.name = "My Garnet".into();
    // A built-in sapphire is blue, so the colorless custom material is a diamond.
    let mut plain = GemMaterial::diamond();
    plain.name = "My Garnet".into();

    let mut session = EditorSession::fresh();
    session.design.material.name = Some("My Garnet".into());
    let a = session.current_design_id();
    let b = EditorSession::fresh().current_design_id();
    let one = Arc::new(vec![colored]);
    let other = Arc::new(vec![plain]);
    let held = ToneNote {
        design: a.clone(),
        custom: Arc::clone(&one),
        text: "kept".to_owned(),
    };
    assert_eq!(kept_tone(Some(&held), &a, &one), Some("kept".to_owned()));
    assert_eq!(kept_tone(Some(&held), &a, &other), None);
    assert_eq!(kept_tone(Some(&held), &b, &one), None);
    assert_eq!(kept_tone(None, &a, &one), None);
    let note = tone_note_for(&session.design, &other, true);
    assert!(note.starts_with("The material has no body color"), "{note}");
}
