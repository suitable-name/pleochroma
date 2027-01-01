//! What the Optimize tab says: the state of each ending, the hint of every objective tile and
//! the line under "Custom".

use super::super::results::clear_results_ui;
use super::super::{
    is_problem, set_run_status, setup_optimize_panel, setup_simple_mode, state_of,
};
use super::super::view_switch::{optimize_view_at, register_show_view};
use super::super::{refusal_before_solve, results::picked_place, state::with_panel};
use super::{draft, fixture, stored};
use pleochroma::geometry::meet_solver::MeetConstraint;
use crate::{
    CompareModel, EditorModel, MainWindow, OptimizeModel, OptimizeRunState, PathsModel, TuneModel,
    gui::editor::{
        stale::{self, ResultKind},
        state::EditorState,
    },
};
use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_cut_test_support::{app_source::parts, markdown::Page};
use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use pleochroma_editor::{
    ResultBasis,
    guide::OptimizeView,
    optimize_view::{
        CUSTOM_PRESET_INDEX, MAX_YIELD_WEIGHT, RunEnding, RunForm, Toggle, Toggles, build_run_plan,
        parse_optimize_weights, preset_description, preset_hints,
    },
    rating::{GRADING_TRAY, RATING_LIGHTING},
};
use pleochroma_rules::{SlintTree, flat};
use slint::{ComponentHandle as _, Model as _};
use std::{cell::RefCell, rc::Rc};

/// The three results of a fresh design that `keep_results_current` carries.
fn three_results() -> EditorState {
    let state = EditorState::fresh();
    let (_, _, candidate) = fixture();
    let run = stored(&state.session, vec![candidate]);
    let outcome = run.selected_outcome().expect("a picked candidate");
    *state.pending_optimize.lock().expect("unpoisoned") = Some((outcome, run.basis.clone()));
    with_panel(|panel| panel.run = Some(run));
    stale::stamp_for_test(ResultKind::Retarget, ResultBasis::of(&state.session));
    state
}

/// Whether the panel's run, the pending result and the Retarget stamp describe the design.
fn describe_now(state: &EditorState) -> [bool; 3] {
    let now = state.current_design_id();
    let run = with_panel(|panel| panel.run.as_ref().map(|run| run.is_current(&now)));
    let pending = state
        .pending_optimize
        .lock()
        .expect("unpoisoned")
        .as_ref()
        .map(|(_, basis)| basis.describes(&now));
    [
        run == Some(true),
        pending == Some(true),
        !stale::is_stale_for_test(ResultKind::Retarget, &now),
    ]
}

fn lw_figure() -> ExternalProportions {
    ExternalProportions {
        lw: Some(1.3),
        ..ExternalProportions::default()
    }
}

#[test]
fn a_printed_figure_leaves_optimize_and_retarget_results_usable() {
    for figures in [true, false] {
        let mut state = three_results();
        let before = state.current_design_id();
        if figures {
            state
                .set_printed_proportions(Some(lw_figure()))
                .expect("the step applies")
                .expect("the figures differ");
        } else {
            super::edit_range(&mut state.session);
        }
        state.keep_results_current(&before);
        assert_eq!(describe_now(&state), [true; 3], "figures {figures}");
        state.session.undo().expect("undo").expect("a step");
        assert_eq!(describe_now(&state), [true; 3], "figures {figures}");
        state.session.redo().expect("redo").expect("a step");
        assert_eq!(describe_now(&state), [true; 3], "figures {figures}");
        with_panel(|panel| panel.run = None);
    }
}

#[test]
fn a_stale_result_is_not_renewed_by_a_printed_figure() {
    let mut state = three_results();
    super::edit_width(&mut state.session);
    let before = state.current_design_id();
    state
        .set_printed_proportions(Some(lw_figure()))
        .expect("the step applies")
        .expect("the figures differ");
    state.keep_results_current(&before);
    assert_eq!(describe_now(&state), [false; 3]);
    with_panel(|panel| panel.run = None);

    crate::gui::window_local::release_all();
    let mut empty = EditorState::fresh();
    let before = empty.current_design_id();
    empty
        .set_printed_proportions(Some(lw_figure()))
        .expect("the step applies")
        .expect("the figures differ");
    empty.keep_results_current(&before);
    assert!(empty.pending_retarget.is_none());
    assert!(empty.pending_optimize.lock().expect("unpoisoned").is_none());
    assert!(with_panel(|panel| panel.run.is_none()));
    let now = empty.current_design_id();
    assert!(!stale::is_stale_for_test(ResultKind::Retarget, &now));
}

#[test]
fn a_candidate_that_goes_takes_its_preview_and_its_comparison_along() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let log = Calls::<String>::default();
        let toggled = log.sink();
        ui.global::<EditorModel>()
            .on_optimize_preview_toggled(move |on| toggled(format!("toggle {on}")));
        let closed = log.sink();
        let weak = ui.as_weak();
        ui.global::<CompareModel>().on_close(move || {
            closed("close".to_owned());
            let ui = weak.upgrade().expect("the window lives");
            ui.global::<CompareModel>().set_optimizer_inline_open(false);
        });

        let rounds: [(bool, bool, &[&str]); 4] = [
            (true, false, &["toggle false"]),
            (false, false, &[]),
            (false, true, &["close"]),
            (true, true, &["close", "toggle false"]),
        ];
        for (previewing, comparing, expected) in rounds {
            ui.global::<OptimizeModel>().set_previewing(previewing);
            ui.global::<CompareModel>()
                .set_optimizer_inline_open(comparing);
            clear_results_ui(&ui);
            assert_eq!(
                log.take(),
                expected,
                "previewing {previewing}, comparing {comparing}"
            );
            let model = ui.global::<OptimizeModel>();
            assert_eq!(model.get_selected_candidate(), -1);
            assert!(!model.get_has_results());
        }
    });
}

#[test]
fn each_ending_has_a_state_and_two_are_problems() {
    for (ending, state) in [
        (RunEnding::Found, OptimizeRunState::Found),
        (RunEnding::NoGain, OptimizeRunState::NoGain),
        (RunEnding::Nothing, OptimizeRunState::Nothing),
        (RunEnding::Stopped, OptimizeRunState::Stopped),
    ] {
        assert_eq!(state_of(ending), state);
    }
    for (state, problem) in [
        (OptimizeRunState::None, false),
        (OptimizeRunState::Running, false),
        (OptimizeRunState::Found, false),
        (OptimizeRunState::NoGain, true),
        (OptimizeRunState::Nothing, false),
        (OptimizeRunState::Stopped, false),
        (OptimizeRunState::Failed, true),
    ] {
        assert_eq!(is_problem(state), problem, "{state:?}");
    }
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let written = || {
            let editor = ui.global::<EditorModel>();
            (
                ui.global::<OptimizeModel>().get_run_state(),
                editor.get_optimize_status().to_string(),
                editor.get_optimize_status_is_problem(),
            )
        };
        set_run_status(&ui, OptimizeRunState::NoGain, "x");
        assert_eq!(written(), (OptimizeRunState::NoGain, "x".to_owned(), true));
        set_run_status(&ui, OptimizeRunState::None, "");
        assert_eq!(written(), (OptimizeRunState::None, String::new(), false));
    });
}

#[test]
fn setup_pushes_a_hint_for_every_tile() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<OptimizeModel>();
        setup_simple_mode(&model);
        let shown: Vec<String> = model.get_preset_hints().iter().map(String::from).collect();
        assert_eq!(shown, preset_hints());
    });
}

#[test]
fn the_custom_line_names_every_slider() {
    let labels: Vec<String> = parts("ui/components/editor_inspector/optimize_tab.slint")
        .iter()
        .flat_map(|part| {
            let tree = SlintTree::new(part);
            (0..tree.blocks().len())
                .filter(|&id| tree.blocks()[id].kind == "Slider")
                .filter_map(|id| {
                    tree.bindings(id)
                        .into_iter()
                        .find(|binding| binding.name == "accessible-label")
                        .map(|binding| binding.value.trim_matches('"').to_owned())
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(labels, ["Yield Weight", "Tone Weight", "Lively Weight"]);
    let line = preset_description(CUSTOM_PRESET_INDEX);
    let lower = line.to_lowercase();
    for label in &labels {
        let word = label.split_whitespace().next().unwrap_or_default().to_lowercase();
        assert!(lower.contains(&word), "{label}: {line}");
    }
    assert_eq!(
        line,
        "Custom: set the three weights, the yield weight, the tone and the Lively weight yourself."
    );
}

#[test]
fn the_panel_hands_the_yield_range_to_the_slider() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        setup_optimize_panel(&ui, &state);
        let shown = ui.global::<OptimizeModel>().get_max_yield_weight();
        assert_eq!(shown, MAX_YIELD_WEIGHT);
        assert_eq!(shown, 3.0);
    });
}

/// Zero is a weight the parser takes, and the three texts that ask for one say so.
#[test]
fn the_weight_texts_say_what_the_parser_takes() {
    let weights = parse_optimize_weights("0", "1", "1", 0.0, 0.0, false).expect("zero is allowed");
    assert_eq!(weights.windowing, 0.0);

    let literals: Vec<String> = parts("ui/components/editor_inspector/optimize_tab.slint")
        .iter()
        .flat_map(pleochroma_rules::SourceText::literals)
        .map(|literal| literal.text)
        .filter(|text| text.contains("any positive number"))
        .collect();
    assert_eq!(literals.len(), 2, "{literals:?}");
    for text in &literals {
        assert!(text.contains("zero or any positive number"), "{text}");
        assert!(text.contains("leaves the figure out"), "{text}");
    }
    let manual = Page::topic("08-deep-solve-optimize-adopt#objective");
    assert!(manual.contains(
        "A weight is zero or any positive number; zero leaves the figure out, and a higher \
         number matters more relative to the others."
    ));
}

/// Every run is rated under the grading tray, whatever the objective, and the hints that name
/// a light name that one.
#[test]
fn every_hint_about_the_rating_light_names_the_grading_tray() {
    let literals: Vec<String> = parts("ui/components/editor_inspector/optimize_tab.slint")
        .iter()
        .flat_map(pleochroma_rules::SourceText::literals)
        .map(|literal| flat(&literal.text))
        .collect();
    for start in ["predicted color of the light", "Pull the face-up color"] {
        let hint = literals
            .iter()
            .find(|text| text.contains(start))
            .unwrap_or_else(|| panic!("no hint with {start:?}"));
        assert!(hint.contains("grading tray"), "{hint}");
    }
    assert!(literals.iter().all(|text| !text.contains("lighting preset")));

    let (session, ..) = fixture();
    for preset_index in 0..=CUSTOM_PRESET_INDEX {
        let form = RunForm {
            preset_index,
            weight_windowing: "1",
            weight_extinction: "1",
            weight_tilt_brilliance: "1",
            yield_weight: 0.0,
            tone: 0.0,
            weight_lively: 0.0,
            toggles: Toggles::NONE.with(Toggle::VaryAnchored, true),
            budget_text: "",
            starts: 1,
            seed_text: "",
            candidates: 1,
            ranges: &[],
        };
        let run = build_run_plan(&session.design, &form).expect("the plan builds");
        assert_eq!(run.config.lighting, RATING_LIGHTING, "preset {preset_index}");
    }
    assert!(GRADING_TRAY.to_lowercase().contains("grading tray"));
}

#[test]
fn the_picked_place_counts_from_one() {
    let (session, _, candidate) = fixture();
    let mut run = stored(&session, vec![candidate.clone(), candidate]);
    run.selected = Some(1);
    with_panel(|panel| panel.run = Some(run));
    assert_eq!(picked_place(), Some((2, 2)));
    with_panel(|panel| {
        if let Some(run) = panel.run.as_mut() {
            run.selected = None;
        }
    });
    assert_eq!(picked_place(), None);
    with_panel(|panel| panel.run = None);
    assert_eq!(picked_place(), None);
}

/// Without a limit to the selection, a run that has no angle to change is refused too, and the
/// reason names the option as its label does.
#[test]
fn a_run_that_cannot_start_names_the_option_as_the_screen_does() {
    let mut design = pleochroma_editor::templates::gallery_design(1).expect("the template builds");
    let solved = design.solve().expect("the template solves");
    for (tier, placed) in design.tiers.iter_mut().zip(&solved) {
        tier.constraint = MeetConstraint::ScaleReference(placed.mast);
    }
    assert_eq!(
        refusal_before_solve(&design, &draft(&design, false, None)).as_deref(),
        Some("Every available angle is pinned. Turn on \"Vary Anchored Tiers\", or adopt a meet.")
    );
    let labels = parts("ui/components/editor_inspector/optimize_tab.slint");
    assert!(
        labels
            .iter()
            .flat_map(pleochroma_rules::SourceText::literals)
            .any(|label| label.text.starts_with("Vary Anchored Tiers"))
    );
    assert_eq!(
        refusal_before_solve(&design, &draft(&design, true, None)),
        None
    );
}

#[test]
fn the_segment_numbers_name_the_three_views() {
    let views = [-1, 0, 1, 2, 3].map(optimize_view_at);
    assert_eq!(
        views,
        [
            None,
            Some(OptimizeView::Search),
            Some(OptimizeView::Tune),
            Some(OptimizeView::Paths),
            None,
        ]
    );
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        register_show_view(&ui);
        let flags = || {
            (
                ui.global::<TuneModel>().get_active(),
                ui.global::<PathsModel>().get_active(),
            )
        };
        ui.global::<PathsModel>().set_active(true);
        ui.global::<OptimizeModel>().invoke_show_view(3);
        assert_eq!(flags(), (false, true));
        ui.global::<OptimizeModel>().invoke_show_view(0);
        assert_eq!(flags(), (false, false));
    });
}

#[test]
fn the_last_tile_is_custom() {
    use pleochroma_editor::optimize_view::{CUSTOM_PRESET_INDEX, preset_labels};

    let labels = preset_labels();
    assert_eq!(labels.last().copied(), Some("Custom"));
    assert_eq!(labels.len() - 1, CUSTOM_PRESET_INDEX);
}
