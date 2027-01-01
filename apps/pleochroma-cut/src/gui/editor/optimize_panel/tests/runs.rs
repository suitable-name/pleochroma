//! The runs and results of the tab: what a finished run shows, the list of changed tiers, the
//! candidate the preview builds, and what the form of the tab says about a run.

use super::super::{
    EditorState, Hinges, SearchSpace, listed_range_rows, movable_in, optimize_availability,
    panel_options, refresh, refresh_tone,
    results::{ChangeTable, FinishedRun, show_run, tone_swatches},
    scoped_availability, setup_optimize_panel,
    state::{MeasuredRate, with_panel},
    tone_note_for, usable_rate,
};
use super::{fixture, outcome_of, stored};
use crate::{
    EditorModel, MainWindow, OptimizeChangeRow, OptimizeModel,
    gui::editor::{callbacks::test_window::TestWindow, view::try_build_optimize_preview_design},
};
use pleochroma::{
    color::metrics::FaceUpTone,
    optics::materials::{GemMaterial, body_color::BODY_COLOR_PRESETS},
};
use pleochroma_cut_core::{Design, History, OptimizeOptions, free_tier_indices_with};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::{
    EditorSession, ResultBasis,
    material_lookup::design_stone_material,
    optimize_view::{
        CUSTOM_PRESET_INDEX, DEFAULT_BUDGET, baseline_line, candidate_lines, tone_lighting_label,
    },
    templates::gallery_design,
};
use slint::ComponentHandle as _;
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

#[test]
fn a_change_table_holds_rows_or_the_reason() {
    let rows = vec![OptimizeChangeRow::default(), OptimizeChangeRow::default()];

    let listed = ChangeTable::from(Ok(rows));
    assert_eq!((listed.rows.len(), listed.note.as_str()), (2, ""));

    let refused = ChangeTable::from(Err("It no longer fits.".to_owned()));
    assert_eq!(
        (refused.rows.len(), refused.note.as_str()),
        (0, "It no longer fits.")
    );

    let unpicked = ChangeTable::default();
    assert_eq!((unpicked.rows.len(), unpicked.note.as_str()), (0, ""));
}

#[test]
fn a_certified_candidate_is_built_with_its_masts() {
    let (session, accepted, candidate) = fixture();
    let outcome = outcome_of(&candidate);

    with_panel(|panel| panel.run = Some(stored(&session, vec![candidate.clone()])));
    let from_the_run = try_build_optimize_preview_design(&session.design, &outcome);
    with_panel(|panel| panel.run = None);
    let without_panel_state = try_build_optimize_preview_design(&session.design, &outcome);
    assert_eq!(from_the_run.as_ref(), Ok(&accepted));
    assert_eq!(without_panel_state.as_ref(), Ok(&accepted));

    let mut uncertified = outcome;
    uncertified.provenance = None;
    let refused = try_build_optimize_preview_design(&session.design, &uncertified);
    assert!(refused.is_err_and(|sentence| !sentence.is_empty()));
}

#[test]
fn a_measured_speed_counts_only_for_the_same_kind_of_run() {
    let rate = MeasuredRate {
        tier_count: 12,
        ms_per_evaluation: 40.0,
        lanes: 4,
        pattern_term: true,
    };
    let plain = MeasuredRate {
        pattern_term: false,
        ..rate
    };
    let rows = [
        (Some(rate), 12, true, Some(rate)),
        (Some(rate), 12, false, None),
        (Some(rate), 11, true, None),
        (Some(plain), 12, false, Some(plain)),
        (None, 12, true, None),
    ];
    for (measured, tier_count, pattern, expected) in rows {
        assert_eq!(usable_rate(measured, tier_count, pattern), expected);
    }
}

#[test]
fn the_tiles_picked_during_a_run_do_not_change_what_it_was() {
    on_ui_thread(|| {
        let (session, _, candidate) = fixture();
        let window = TestWindow::on(session.design.clone());
        let model = window.ui.global::<OptimizeModel>();
        model.set_preset_index(0); // Balanced is selected when the Lively run lands.
        let finished = |elapsed_secs: f32, pattern_term: bool| FinishedRun {
            result: stored(&session, vec![candidate.clone()]).result,
            design: Arc::new(session.design.clone()),
            basis: ResultBasis::of(&session),
            stale: true,
            elapsed_secs,
            lanes: 2,
            pattern_term,
            custom_materials: Arc::default(),
        };
        let pending = Arc::new(Mutex::new(None));
        with_panel(|panel| panel.measured = None);

        // The baseline and one candidate cost 2 * 30.08 s. A 60 s run supplies no rate.
        show_run(&window.ui, &pending, finished(60.0, true));
        assert_eq!(with_panel(|panel| panel.measured), None);

        // 75.16 s leaves 15 s for 30 evaluations, or 500 ms per evaluation.
        show_run(&window.ui, &pending, finished(75.16, true));
        let measured = with_panel(|panel| panel.measured).expect("a speed is measured");
        assert_eq!(model.get_preset_index(), 0);
        assert!(measured.pattern_term);
        assert_eq!((measured.tier_count, measured.lanes), (2, 2));
        assert!(
            (measured.ms_per_evaluation - 500.0).abs() < 0.001,
            "{measured:?}"
        );

        show_run(&window.ui, &pending, finished(60.0, false));
        assert_eq!(with_panel(|panel| panel.measured), Some(measured));
    });
}

#[test]
fn a_custom_material_gets_its_tone_note_with_and_without_an_own_color() {
    let mut garnet =
        GemMaterial::sapphire().with_body_color(BODY_COLOR_PRESETS[1].absorption_rgb);
    garnet.name = "My Garnet".into();
    // A built-in sapphire is blue, so the colorless custom material is a diamond.
    let mut plain = GemMaterial::diamond();
    plain.name = "My Garnet".into();
    let mut design = EditorSession::fresh().design;
    design.material.name = Some("My Garnet".into());

    let list = [garnet];
    let note = |design: &Design| tone_note_for(design, &list, true);
    assert!(note(&design).contains(&tone_lighting_label()));
    let mut recolored = design.clone();
    recolored.material.body_color_override = Some(BODY_COLOR_PRESETS[2].absorption_rgb);
    assert!(note(&recolored).contains(&tone_lighting_label()));
    let mut shouted = design.clone();
    shouted.material.name = Some("MY GARNET".into());
    assert!(note(&shouted).contains(&tone_lighting_label()));

    let colorless = tone_note_for(&design, &[plain], true);
    assert!(
        colorless.starts_with("The material has no body color"),
        "{colorless}"
    );
    let unlisted = tone_note_for(&design, &[], true);
    assert_eq!(
        unlisted,
        design_stone_material(&design, &[])
            .expect_err("the name is in no list")
            .sentence()
    );
    assert!(unlisted.contains("is not in the library"), "{unlisted}");
    assert_eq!(tone_note_for(&design, &list, false), "");
}

#[test]
fn the_note_reads_the_windows_list_and_is_empty_without_one() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<OptimizeModel>();
        model.set_preset_index(i32::try_from(CUSTOM_PRESET_INDEX).expect("a small index"));
        let editor = ui.global::<EditorModel>();
        editor.set_optimize_weight_tone(2.0);
        let mut state = EditorState::fresh();
        state.session.design.material.name = Some("My Garnet".into());

        refresh_tone(&ui, &state);
        assert!(model.get_tone_active());
        assert_eq!(model.get_tone_note(), "");
        editor.set_optimize_weight_tone(0.0);
        refresh_tone(&ui, &state);
        assert!(!model.get_tone_active());
        assert_eq!(model.get_tone_note(), "");
    });
}

#[test]
fn the_estimate_counts_the_tiers_the_run_may_move() {
    let mut design = gallery_design(1).expect("the template builds");
    let solved = design.solve().expect("the template solves");
    let options = panel_options(&design, true, Hinges::Solve(&solved));
    let rows = listed_range_rows(&design, &options);
    let all: Vec<_> = rows.iter().filter(|row| row.movable()).collect();
    assert!(all.len() > 1);
    assert_eq!(movable_in(&rows, None), all.len());
    let first = BTreeSet::from([all[0].tier]);
    assert_eq!(movable_in(&rows, Some(&first)), 1);
    assert_eq!(movable_in(&rows, Some(&BTreeSet::new())), 0);
    assert_eq!(movable_in(&rows, Some(&BTreeSet::from([7]))), 0, "the table");

    design.ensure_tier_ids();
    let relation = design
        .parse_relation("[Pavilion Main] + 1.5")
        .expect("reads");
    let follower = design.tier_ids[2];
    design.tier_relations.insert(follower, relation);
    let solved = design.solve().expect("the template solves");
    let options = panel_options(&design, true, Hinges::Solve(&solved));
    let rows = listed_range_rows(&design, &options);
    assert!(rows.iter().any(|row| row.tier == 2), "the row is there");
    assert_eq!(movable_in(&rows, Some(&BTreeSet::from([2]))), 0);
}

#[test]
fn no_estimate_is_shown_when_the_selection_can_move_nothing() {
    on_ui_thread(|| {
        let design = gallery_design(1).expect("the template builds");
        let solved = design.solve().expect("the template solves");
        let window = TestWindow::on(design);
        let editor = window.ui.global::<EditorModel>();
        let model = window.ui.global::<OptimizeModel>();
        let shown = || {
            refresh(&window.ui, &window.state.borrow(), Hinges::Solve(&solved));
            (
                model.get_estimate_text().to_string(),
                model.get_range_summary(),
                editor.get_optimize_available(),
            )
        };
        editor.set_optimize_only_selected(false);
        let whole = shown();
        editor.set_optimize_only_selected(true);
        window.state.borrow_mut().multi_selected.clear();
        let none = shown();
        window.state.borrow_mut().multi_selected.insert(5);
        let one = shown();

        assert!(whole.0.starts_with("Estimated time: "), "{}", whole.0);
        assert_eq!(none.0, "");
        assert!(one.0.starts_with("Estimated time: "), "{}", one.0);
        assert_eq!(whole.1, none.1);
        assert_eq!(whole.1, one.1);
        assert_eq!((whole.2, none.2, one.2), (true, false, true));
    });
}

#[test]
fn the_swatch_reads_like_the_candidate_row() {
    let (session, _, candidate) = fixture();
    let mut result = stored(&session, vec![candidate]).result;
    result.tone_before = Some(FaceUpTone {
        l_star: 62.34,
        ..FaceUpTone::NONE
    });
    result.candidates[0].tone = Some(FaceUpTone {
        l_star: 57.96,
        ..FaceUpTone::NONE
    });

    let shown = tone_swatches(&result, Some(0));
    assert!(shown.has);
    assert_eq!(shown.before_text, "L* 62.3");
    assert_eq!(shown.before_text, baseline_line(&result).tone.as_str());
    assert_eq!(shown.after_text, "L* 58.0");
    assert_eq!(
        shown.after_text,
        candidate_lines(&result, &session.design)[0].tone.as_str()
    );

    let unpicked = tone_swatches(&result, None);
    result.tone_before = None;
    let without_start = tone_swatches(&result, Some(0));
    for empty in [unpicked, without_start] {
        assert!(!empty.has);
        assert_eq!(empty.before_text, "");
        assert_eq!(empty.after_text, "");
    }
}

/// The availability of the tab's button, which is the only writer of it: it knows the anchored
/// tiers' hinges and the ticked rows.
#[test]
fn the_button_and_its_hint_know_the_ticked_rows() {
    let design = gallery_design(1).expect("the template builds");
    let solved = design.solve().expect("the template solves");
    let id = EditorSession::with_history(design.clone(), History::new()).current_design_id();
    let options = panel_options(&design, true, Hinges::Solve(&solved));
    let free = free_tier_indices_with(&design, &options);
    let girdle = design
        .tiers
        .iter()
        .position(|tier| tier.name == "Girdle")
        .expect("the template has a girdle");
    assert!(!free.contains(&girdle));
    let space = |options: OptimizeOptions| {
        let rows = listed_range_rows(&design, &options);
        SearchSpace::new(id.clone(), true, true, options, rows)
    };
    let hinged = space(options.clone());
    let answer = |space: &SearchSpace, scope: Option<BTreeSet<usize>>| {
        scoped_availability(&design, DEFAULT_BUDGET, space, scope.as_ref())
    };

    assert!(answer(&hinged, Some(BTreeSet::from([free[0]]))).0);

    let only_girdle = OptimizeOptions {
        only_tiers: Some(BTreeSet::from([girdle])),
        ..options
    };
    let (_, sentence) = optimize_availability(&design, DEFAULT_BUDGET, &only_girdle);
    assert_eq!(
        answer(&hinged, Some(BTreeSet::from([girdle]))),
        (false, sentence)
    );

    let (available, hint) = answer(&hinged, Some(BTreeSet::new()));
    assert!(!available);
    assert!(hint.contains("no tier is selected"), "{hint}");

    assert!(answer(&hinged, None).0);
    let unhinged = space(panel_options(&design, true, Hinges::Unknown));
    assert!(!answer(&unhinged, None).0);
}

/// The panel's refresh writes the button and its hint, with and without the masts.
#[test]
fn the_refresh_still_brings_the_button_up_to_date() {
    on_ui_thread(|| {
        let design = gallery_design(1).expect("the template builds");
        let solved = design.solve().expect("the template solves");
        let window = TestWindow::on(design.clone());
        let editor = window.ui.global::<EditorModel>();

        refresh(&window.ui, &window.state.borrow(), Hinges::Solve(&solved));
        assert!(editor.get_optimize_available());
        assert!(!editor.get_optimize_hint().is_empty());

        // Without the masts the kept search space must not answer.
        with_panel(|panel| panel.space = None);
        refresh(&window.ui, &window.state.borrow(), Hinges::Unknown);
        let options = panel_options(&design, true, Hinges::Unknown);
        let (available, sentence) = optimize_availability(&design, DEFAULT_BUDGET, &options);
        assert!(!available);
        assert!(!editor.get_optimize_available());
        assert_eq!(editor.get_optimize_hint().as_str(), sentence);
    });
}

#[test]
fn the_note_and_the_estimate_follow_the_custom_weights() {
    on_ui_thread(|| {
        let design = gallery_design(1).expect("the template builds");
        let solved = design.solve().expect("the template solves");
        let window = TestWindow::on(design);
        let ui = &window.ui;
        setup_optimize_panel(ui, &window.state);
        refresh(ui, &window.state.borrow(), Hinges::Solve(&solved));
        let model = ui.global::<OptimizeModel>();
        let editor = ui.global::<EditorModel>();
        model.set_preset_index(i32::try_from(CUSTOM_PRESET_INDEX).expect("a small index"));
        let estimate = |lively: f32| {
            editor.set_optimize_weight_lively(lively);
            model.invoke_settings_edited();
            model.get_estimate_text()
        };
        let without = estimate(0.0);
        let with = estimate(10.0);
        let again = estimate(0.0);
        let rocks = "each try also rocks the stone";
        assert!(!without.is_empty() && !without.contains(rocks), "{without}");
        assert!(with.contains(rocks), "{with}");
        assert_eq!(without, again);
        assert!(!model.get_tone_active());

        editor.set_optimize_weight_tone(2.0);
        model.invoke_settings_edited();
        assert!(model.get_tone_active());
    });
}
