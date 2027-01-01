//! The Optimize tab alone: the Preview box, the picks of the candidate list and the Cancel
//! button.

use crate::commands::answer_commands;
use pleochroma_cut_test_support::app_source::{parts, source};
use pleochroma_cut_ui_units::{
    AccessibleLiveness, AccessibleRole, Calls, CompareModel, EditorModel, GuideModel,
    OptimizeCandidateRow, OptimizeChangeRow, OptimizeModel, OptimizeRunState, OptimizeTabUnit,
    PathsModel, PreferencesModel, TuneModel, click, exists, find, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel};

mod hints;
mod run_line;

/// Why the box is greyed out for a result the design has moved past.
const OUTDATED_REASON: &str = "The design changed after this run. Run Optimize again.";

fn candidate_row(rank: &str, score: &str) -> OptimizeCandidateRow {
    OptimizeCandidateRow {
        rank: rank.into(),
        score: score.into(),
        ..OptimizeCandidateRow::default()
    }
}

/// The tab with a finished run of two candidates, the first one picked and applicable, and the
/// log of what it asks for.
fn tab_with_results() -> (OptimizeTabUnit, Calls<String>) {
    let ui = OptimizeTabUnit::new().expect("the unit is built");
    let optimize = ui.global::<OptimizeModel>();
    optimize.set_has_results(true);
    optimize.set_baseline_row(candidate_row("Start", "80.0"));
    optimize.set_candidate_rows(ModelRc::new(VecModel::from(vec![
        candidate_row("1", "87.1"),
        candidate_row("2", "86.0"),
    ])));
    optimize.set_selected_candidate(0);
    ui.global::<EditorModel>().set_optimize_can_apply(true);
    let log = Calls::<String>::default();
    let toggled = log.sink();
    ui.global::<EditorModel>()
        .on_optimize_preview_toggled(move |on| toggled(format!("toggle {on}")));
    let closed = log.sink();
    ui.global::<CompareModel>()
        .on_close(move || closed("close".to_owned()));
    pump(0);
    (ui, log)
}

#[test]
fn the_reason_stands_where_the_list_would() {
    const HEAD: &str = "Tiers This Would Change:";
    const MARK: &str = "follows C0";
    const REASON: &str = "It no longer fits the design.";
    on_ui_thread(|| {
        let (ui, _log) = tab_with_results();
        let row = |name: &str, follows: &str| OptimizeChangeRow {
            name: name.into(),
            follows: follows.into(),
            ..OptimizeChangeRow::default()
        };
        // The head of the list, the mark under a name, the sentence.
        let seen = |rows: Vec<OptimizeChangeRow>, note: &str| {
            ui.global::<EditorModel>()
                .set_optimize_change_rows(ModelRc::new(VecModel::from(rows)));
            ui.global::<OptimizeModel>().set_change_note(note.into());
            pump(0);
            (exists(&ui, HEAD), exists(&ui, MARK), exists(&ui, REASON))
        };
        let rows = vec![row("C0", ""), row("C1", MARK)];
        assert_eq!(seen(rows, ""), (true, true, false));
        assert_eq!(seen(Vec::new(), REASON), (false, false, true));
        assert_eq!(seen(Vec::new(), ""), (false, false, false));
    });
}

#[test]
fn tune_is_chosen_only_when_it_is_what_the_tab_shows() {
    on_ui_thread(|| {
        let ui = OptimizeTabUnit::new().expect("the unit is built");
        for row in 0..8_u8 {
            let (active, advanced, paths) = (row & 1 != 0, row & 2 != 0, row & 4 != 0);
            ui.global::<TuneModel>().set_active(active);
            ui.global::<PreferencesModel>().set_simple_mode(!advanced);
            ui.global::<PathsModel>().set_active(paths);
            pump(0);
            let expected = active && advanced && !paths;
            let case = format!("active {active}, advanced {advanced}, paths {paths}");
            assert_eq!(ui.global::<TuneModel>().get_chosen(), expected, "{case}");
            assert_eq!(exists(&ui, "TIERS (TUNING ORDER)"), expected, "{case}");
        }
    });
}

#[test]
fn the_preview_box_shows_the_owner_of_the_preview() {
    on_ui_thread(|| {
        let (ui, log) = tab_with_results();
        let preview = || find(&ui, AccessibleRole::Checkbox, "Preview");

        for on in [true, false, true] {
            ui.global::<OptimizeModel>().set_previewing(on);
            pump(0);
            assert_eq!(preview().accessible_checked(), Some(on));
        }

        click(&preview());
        assert_eq!(log.take(), ["toggle false"]);
        assert_eq!(preview().accessible_checked(), Some(true), "no answer yet");

        let weak = ui.as_weak();
        let toggled = log.sink();
        ui.global::<EditorModel>()
            .on_optimize_preview_toggled(move |on| {
                toggled(format!("toggle {on}"));
                let ui = weak.upgrade().expect("the unit lives");
                ui.global::<OptimizeModel>().set_previewing(on);
            });
        pump(600);
        click(&preview());
        pump(0);
        assert_eq!(log.take(), ["toggle false"]);
        assert_eq!(preview().accessible_checked(), Some(false));

        ui.global::<CompareModel>().set_optimizer_inline_open(true);
        pump(600);
        click(&preview());
        assert_eq!(log.take(), ["close", "toggle true"]);

        ui.global::<EditorModel>().set_optimize_can_apply(false);
        pump(600);
        assert_eq!(preview().accessible_enabled(), Some(false));
        assert_eq!(
            preview().accessible_description().as_deref(),
            Some(OUTDATED_REASON)
        );
        click(&preview());
        assert_eq!(log.take(), [] as [String; 0]);

        ui.global::<EditorModel>().set_optimize_can_apply(true);
        ui.set_unlocked(false);
        pump(600);
        assert_eq!(preview().accessible_enabled(), Some(false));
        assert_eq!(
            preview().accessible_description(),
            Some(ui.global::<GuideModel>().get_locked_hint())
        );
    });
}

#[test]
fn a_pick_asks_for_the_preview_of_a_candidate_and_ends_it_for_the_start() {
    on_ui_thread(|| {
        let (ui, log) = tab_with_results();
        let weak = ui.as_weak();
        let selected = log.sink();
        ui.global::<OptimizeModel>()
            .on_select_candidate(move |index| {
                selected(format!("select {index}"));
                let ui = weak.upgrade().expect("the unit lives");
                ui.global::<OptimizeModel>().set_selected_candidate(index);
            });
        let row = |label: &str| find(&ui, AccessibleRole::ListItem, label);

        click(&row("Candidate 2, score 86.0"));
        assert_eq!(log.take(), ["select 1", "toggle true"]);
        pump(600);
        click(&row("Starting Stone, score 80.0"));
        assert_eq!(log.take(), ["select -1", "toggle false"]);
        keys(&ui, "Down");
        assert_eq!(log.take(), ["select 0", "toggle true"]);
        keys(&ui, "Up");
        assert_eq!(log.take(), ["select -1", "toggle false"]);
        keys(&ui, "Up");
        assert!(
            log.take().is_empty(),
            "nothing is before the starting stone"
        );
        keys(&ui, "Down");
        keys(&ui, "Down");
        assert_eq!(
            log.take(),
            ["select 0", "toggle true", "select 1", "toggle true"]
        );
        keys(&ui, "Down");
        assert!(log.take().is_empty(), "nothing is after the last candidate");
        keys(&ui, "Up");
        keys(&ui, "Up");
        assert_eq!(
            log.take(),
            ["select 0", "toggle true", "select -1", "toggle false"]
        );

        ui.global::<OptimizeModel>().set_results_stale(true);
        pump(600);
        click(&row("Candidate 1, score 87.1"));
        keys(&ui, "Down");
        assert!(log.take().is_empty(), "an outdated list takes no pick");
    });
}

#[test]
fn each_ending_shows_its_sentence_on_the_tab() {
    on_ui_thread(|| {
        let ui = OptimizeTabUnit::new().expect("the unit is built");
        let model = ui.global::<OptimizeModel>();
        let editor = ui.global::<EditorModel>();
        editor.set_optimize_status("S.".into());
        model.set_has_results(true);
        let show = |state: OptimizeRunState| {
            model.set_run_state(state);
            pump(0);
        };
        // The sentence, the link "Details", the link "Hide details".
        let seen = || {
            (
                exists(&ui, "S."),
                exists(&ui, "Details"),
                exists(&ui, "Hide details"),
            )
        };
        let press = |link: &str| {
            click(&find(&ui, AccessibleRole::Button, link));
            pump(600);
        };
        let live = || find(&ui, AccessibleRole::Text, "S.").accessible_live_region();

        show(OptimizeRunState::None);
        assert_eq!(seen(), (false, false, false));
        show(OptimizeRunState::Running);
        assert_eq!(seen(), (true, false, false));
        assert!(!matches!(
            live(),
            Some(AccessibleLiveness::Polite | AccessibleLiveness::Assertive)
        ));
        show(OptimizeRunState::Found);
        assert_eq!(seen(), (false, true, false));
        press("Details");
        assert_eq!(seen(), (true, false, true));
        press("Hide details");
        assert_eq!(seen(), (false, true, false));
        model.set_has_results(false);
        pump(0);
        assert_eq!(seen(), (true, false, false));
        model.set_has_results(true);
        let warning = "The best candidate scores no better than the starting stone, so applying it is not recommended. Found 1 candidate in 40 evaluations. The best changes 5 tiers.";
        editor.set_optimize_status(warning.into());
        editor.set_optimize_status_is_problem(true);
        show(OptimizeRunState::NoGain);
        let text = find(&ui, AccessibleRole::Text, warning);
        assert!(text.size().height > 0.0 && text.size().width > 0.0);
        assert_eq!(
            text.accessible_live_region(),
            Some(AccessibleLiveness::Polite)
        );
        assert!(!exists(&ui, "Details") && !exists(&ui, "Hide details"));
        assert!(!exists(&ui, "S."));

        editor.set_optimize_status("S.".into());
        editor.set_optimize_status_is_problem(false);
        for state in [
            OptimizeRunState::Nothing,
            OptimizeRunState::Stopped,
            OptimizeRunState::Failed,
        ] {
            show(state);
            assert_eq!(seen(), (true, false, false), "{state:?}");
        }
        show(OptimizeRunState::Stopped);
        assert_eq!(live(), Some(AccessibleLiveness::Polite));
        editor.set_optimize_status("".into());
        pump(0);
        assert!(!exists(&ui, "S."));
    });
    the_box_takes_the_color_of_its_state();
}

/// The bindings of the status box's ink and border.
fn the_box_takes_the_color_of_its_state() {
    let text = source("ui/components/editor_inspector/optimize_tab/run_status.slint")
        .code_and_strings()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for wanted in [
        "status_neutral: OptimizeModel.run_state == OptimizeRunState.nothing || OptimizeModel.run_state == OptimizeRunState.stopped;",
        "status_ink: OptimizeModel.run_state == OptimizeRunState.running ? Theme.accent-amber",
        "(OptimizeModel.run_state == OptimizeRunState.no-gain || OptimizeModel.run_state == OptimizeRunState.failed) ? Theme.accent-ruby",
        "(root.status_neutral ? Theme.text-secondary : Theme.accent-emerald)",
        "border-color: root.status_neutral ? Theme.border-medium : root.status_ink;",
    ] {
        assert!(text.contains(wanted), "{wanted}");
    }
}

fn texts(list: &[&str]) -> ModelRc<SharedString> {
    let rows: Vec<SharedString> = list.iter().map(|text| (*text).into()).collect();
    ModelRc::new(VecModel::from(rows))
}

#[test]
fn an_objective_tile_explains_itself_before_it_is_picked() {
    on_ui_thread(|| {
        let ui = OptimizeTabUnit::new().expect("the unit is built");
        let model = ui.global::<OptimizeModel>();
        model.set_preset_labels(texts(&["Balanced", "Lively", "Custom"]));
        model.set_simple_preset_labels(texts(&["Balanced", "Lively"]));
        model.set_preset_hints(texts(&["B.", "L.", "C."]));
        model.set_preset_index(0);
        let picked = Calls::<i32>::default();
        model.on_preset_changed(picked.sink());
        ui.global::<PreferencesModel>().set_simple_mode(false);
        pump(0);
        let said = |names: &[&str]| -> Vec<String> {
            names
                .iter()
                .map(|name| {
                    find(&ui, AccessibleRole::RadioButton, name)
                        .accessible_description()
                        .map_or_default(String::from)
                })
                .collect()
        };
        assert_eq!(said(&["Balanced", "Lively", "Custom"]), ["B.", "L.", "C."]);
        ui.global::<PreferencesModel>().set_simple_mode(true);
        pump(0);
        assert_eq!(said(&["Balanced", "Lively"]), ["B.", "L."]);
        click(&find(&ui, AccessibleRole::RadioButton, "Lively"));
        pump(600);
        assert_eq!(said(&["Balanced", "Lively"]), ["B.", "L."]);
        assert_eq!(picked.take(), [1]);
    });
}

/// The link of the angle ranges is spoken with the word it draws, in both states; the Simple
/// interface has neither the heading nor the link.
#[test]
fn the_angle_ranges_link_is_spoken_as_it_is_drawn() {
    on_ui_thread(|| {
        let ui = OptimizeTabUnit::new().expect("the unit is built");
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let toggled = Calls::<bool>::default();
        ui.global::<OptimizeModel>()
            .on_ranges_toggled(toggled.sink());
        pump(0);
        assert!(exists(&ui, "ANGLE RANGES"));
        assert!(!exists(&ui, "MIN"));

        click(&find(&ui, AccessibleRole::Button, "Edit Angle Ranges"));
        pump(600);
        assert!(exists(&ui, "MIN"));
        assert_eq!(toggled.take(), [true]);

        click(&find(&ui, AccessibleRole::Button, "Hide Angle Ranges"));
        pump(600);
        assert!(!exists(&ui, "MIN"));
        assert_eq!(toggled.take(), [false]);

        ui.global::<PreferencesModel>().set_simple_mode(true);
        pump(0);
        assert!(!exists(&ui, "ANGLE RANGES"));
        assert!(!exists(&ui, "Edit Angle Ranges"));
    });
}

/// The folded Run line counts candidates, the word of the field under it.
#[test]
fn the_run_line_counts_candidates() {
    on_ui_thread(|| {
        let ui = OptimizeTabUnit::new().expect("the unit is built");
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let model = ui.global::<OptimizeModel>();
        let editor = ui.global::<EditorModel>();
        for (candidates, budget, starts, polish, seed, expected) in [
            (
                1,
                "",
                "",
                false,
                "",
                "800 evaluations \u{b7} 8 starts \u{b7} 1 candidate \u{b7} seed 0",
            ),
            (
                5,
                "400",
                "2",
                true,
                "7",
                "400 evaluations \u{b7} 2 starts \u{b7} 5 candidates \u{b7} polish \u{b7} seed 7",
            ),
        ] {
            model.set_candidates(candidates);
            model.set_starts_text(starts.into());
            editor.set_optimize_budget_text(budget.into());
            editor.set_optimize_polish_enabled(polish);
            editor.set_optimize_seed_text(seed.into());
            pump(0);
            let line = find(&ui, AccessibleRole::Button, "Run Settings");
            assert_eq!(line.accessible_description().as_deref(), Some(expected));
        }
    });
    let literals: Vec<_> = parts("ui/components/editor_inspector/optimize_tab.slint")
        .iter()
        .flat_map(pleochroma_rules::SourceText::literals)
        .collect();
    assert!(
        literals
            .iter()
            .all(|literal| literal.text != " result" && literal.text != " results")
    );
}

/// State and reason of Optimize come from its command, the hint says what a run may vary; the
/// two ways to Paths say the lesson lock.
#[test]
fn a_grey_optimize_button_names_what_is_running() {
    const HINT: &str = "Optimize can vary 5 tier angles.";
    const WAIT: &str = "Wait for Deep Solve to finish.";
    on_ui_thread(|| {
        let ui = OptimizeTabUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        let runs = Calls::<(String, String, String, f32, f32)>::default();
        let sink = runs.sink();
        editor.on_optimize(move |windowing, extinction, tilt, yield_weight, tone| {
            sink((
                windowing.to_string(),
                extinction.to_string(),
                tilt.to_string(),
                yield_weight,
                tone,
            ));
        });
        editor.set_optimize_hint(HINT.into());
        let button = || find(&ui, AccessibleRole::Button, "Optimize");

        answer_commands(&ui, &[("solve.optimize", WAIT)]);
        pump(0);
        assert_eq!(button().accessible_enabled(), Some(false));
        assert_eq!(button().accessible_description().as_deref(), Some(WAIT));
        click(&button());
        pump(600);
        button().invoke_accessible_default_action();
        assert_eq!(runs.take(), [] as [(String, String, String, f32, f32); 0]);

        answer_commands(&ui, &[]);
        pump(0);
        assert_eq!(button().accessible_enabled(), Some(true));
        assert_eq!(button().accessible_description().as_deref(), Some(HINT));
        editor.set_optimize_weight_windowing("1".into());
        editor.set_optimize_weight_extinction("2".into());
        editor.set_optimize_weight_tilt_brilliance("3".into());
        editor.set_optimize_weight_yield(0.5);
        editor.set_optimize_weight_tone(-1.0);
        click(&button());
        assert_eq!(
            runs.take(),
            [("1".to_owned(), "2".to_owned(), "3".to_owned(), 0.5, -1.0)]
        );

        the_ways_to_paths_say_the_lock(&ui);
    });
}

/// "Explore Paths..." under the button and "Explore Paths" of the offer, locked and free.
fn the_ways_to_paths_say_the_lock(ui: &OptimizeTabUnit) {
    let paths = ui.global::<PathsModel>();
    let optimize = ui.global::<OptimizeModel>();
    let asked = Calls::<i32>::default();
    let sink = asked.sink();
    optimize.on_show_view(sink);
    let offered = Calls::<()>::default();
    let sink = offered.sink();
    optimize.on_explore_paths_clicked(move || sink(()));
    ui.global::<PreferencesModel>().set_simple_mode(true);
    optimize.set_has_results(true);
    optimize.set_paths_offer("Try Paths.".into());
    ui.set_unlocked(false);
    pump(600);
    let hint = ui.global::<GuideModel>().get_locked_hint();
    for label in ["Explore Paths...", "Explore Paths"] {
        let way = find(ui, AccessibleRole::Button, label);
        assert_eq!(way.accessible_enabled(), Some(false), "{label}");
        assert_eq!(way.accessible_description(), Some(hint.clone()), "{label}");
        click(&way);
        pump(600);
    }
    assert!(!paths.get_active());
    assert_eq!(offered.take(), [] as [(); 0]);
    assert_eq!(asked.take(), [] as [i32; 0]);

    ui.set_unlocked(true);
    pump(600);
    click(&find(ui, AccessibleRole::Button, "Explore Paths..."));
    pump(600);
    assert_eq!(asked.take(), [2]);
    assert!(!paths.get_active(), "the view is the app's to write");
    click(&find(ui, AccessibleRole::Button, "Explore Paths"));
    assert_eq!(offered.take().len(), 1);
}

#[test]
fn a_click_on_a_segment_asks_for_its_view() {
    on_ui_thread(|| {
        let ui = OptimizeTabUnit::new().expect("the unit is built");
        let asked = Calls::<i32>::default();
        let sink = asked.sink();
        ui.global::<OptimizeModel>().on_show_view(sink);
        ui.global::<PreferencesModel>().set_simple_mode(false);
        pump(600);
        for name in ["Search", "Tune", "Paths"] {
            click(&find(&ui, AccessibleRole::RadioButton, name));
            pump(600);
        }
        assert_eq!(asked.take(), [0, 1, 2]);

        ui.global::<PreferencesModel>().set_simple_mode(true);
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "Explore Paths..."));
        assert_eq!(asked.take(), [2]);
        assert!(!ui.global::<TuneModel>().get_active());
        assert!(!ui.global::<PathsModel>().get_active());
    });
}

/// Where the keyboard is after a run: Space on "Next" asks for nothing, and the stop before
/// "Next" is then Optimize, which Space presses. The keyboard is left on "Next".
#[track_caller]
fn expect_on_next(ui: &OptimizeTabUnit, runs: &Calls<()>) {
    keys(ui, "Space");
    assert!(runs.take().is_empty(), "the keyboard left \"Next\"");
    keys(ui, "Backtab");
    keys(ui, "Space");
    assert_eq!(runs.take().len(), 1);
    keys(ui, "Tab");
}

/// A run takes the Cancel button away at its end. The keyboard goes from it to Optimize, and
/// from nowhere else; a run whose button is off leaves no mark for the next one.
#[test]
fn the_end_of_a_run_moves_the_keyboard_only_from_cancel_to_optimize() {
    on_ui_thread(|| {
        let ui = OptimizeTabUnit::new().expect("the unit is built");
        ui.global::<PreferencesModel>().set_simple_mode(false);
        answer_commands(&ui, &[]);
        let editor = ui.global::<EditorModel>();
        let runs = Calls::<()>::default();
        let sink = runs.sink();
        editor.on_optimize(move |_, _, _, _, _| sink(()));
        let cancels = Calls::<()>::default();
        let sink = cancels.sink();
        editor.on_optimize_cancel(move || sink(()));
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "Run Settings"));
        pump(600);
        super::command_bar::point_away(&ui);
        let start = || {
            editor.set_optimize_running(true);
            pump(0);
        };
        let end = || {
            editor.set_optimize_running(false);
            pump(50);
        };
        // From "Next" back to Cancel, the stop before it while a run goes.
        let to_cancel = || {
            keys(&ui, "Backtab");
            keys(&ui, "Space");
            assert_eq!(cancels.take().len(), 1, "the keyboard is on Cancel");
        };

        // With nothing focused, Backtab takes the last stop.
        keys(&ui, "Backtab");
        start();
        end();
        expect_on_next(&ui, &runs);

        start();
        to_cancel();
        end();
        keys(&ui, "Space");
        assert_eq!(
            runs.take().len(),
            1,
            "Cancel hands the keyboard to Optimize"
        );

        keys(&ui, "Tab");
        start();
        to_cancel();
        keys(&ui, "Tab");
        end();
        expect_on_next(&ui, &runs);

        start();
        to_cancel();
        answer_commands(&ui, &[("solve.optimize", "Wait for Solve to finish.")]);
        end();
        keys(&ui, "Space");
        assert!(runs.take().is_empty(), "a button that is off takes nothing");

        answer_commands(&ui, &[]);
        pump(0);
        keys(&ui, "Backtab");
        start();
        end();
        expect_on_next(&ui, &runs);

        // The number box keeps the keyboard, and Up counts on.
        let said = find(&ui, AccessibleRole::Spinbox, "Number of Candidates to Keep")
            .accessible_description()
            .unwrap_or_default();
        assert!(said.contains("good designs to keep"), "{said}");
        let optimize = ui.global::<OptimizeModel>();
        optimize.set_candidates(1);
        pump(600);
        click(&find(
            &ui,
            AccessibleRole::Spinbox,
            "Number of Candidates to Keep",
        ));
        start();
        end();
        keys(&ui, "Up");
        assert_eq!(optimize.get_candidates(), 2);
    });
}

#[test]
fn the_cancel_button_shows_the_latch_of_the_model() {
    on_ui_thread(|| {
        let ui = OptimizeTabUnit::new().expect("the unit is built");
        let model = ui.global::<EditorModel>();
        let calls: Calls<()> = Calls::default();
        let sink = calls.sink();
        model.on_optimize_cancel(move || sink(()));
        model.set_optimize_running(true);
        pump(0);

        click(&find(&ui, AccessibleRole::Button, "Cancel"));
        assert_eq!(calls.take().len(), 1);
        assert_eq!(
            find(&ui, AccessibleRole::Button, "Cancel").accessible_enabled(),
            Some(true),
            "the button holds no latch of its own"
        );

        model.set_optimize_cancelling(true);
        pump(600);
        let stopping = find(&ui, AccessibleRole::Button, "Cancelling...");
        assert_eq!(stopping.accessible_enabled(), Some(false));
        click(&stopping);
        assert_eq!(calls.take().len(), 0);

        model.set_optimize_cancelling(false);
        pump(0);
        assert_eq!(
            find(&ui, AccessibleRole::Button, "Cancel").accessible_enabled(),
            Some(true)
        );
    });
}

/// The report the cutter opened is still open after the next run.
#[test]
fn the_details_of_a_run_stay_open_over_the_next_run() {
    const STATUS: &str = "Best of 800 evaluations.";
    on_ui_thread(|| {
        let ui = OptimizeTabUnit::new().expect("the unit is built");
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let optimize = ui.global::<OptimizeModel>();
        optimize.set_has_results(true);
        optimize.set_run_state(OptimizeRunState::Found);
        optimize.set_candidate_rows(ModelRc::new(VecModel::from(vec![candidate_row(
            "1", "87.1",
        )])));
        let editor = ui.global::<EditorModel>();
        editor.set_optimize_status(STATUS.into());
        editor.set_optimize_status_is_problem(false);
        // The status sentence, the "Details" link and the "Hide details" link.
        let seen = || {
            (
                exists(&ui, STATUS),
                exists(&ui, "Details"),
                exists(&ui, "Hide details"),
            )
        };
        pump(0);
        assert_eq!(seen(), (false, true, false));

        click(&find(&ui, AccessibleRole::Button, "Details"));
        pump(600);
        assert_eq!(seen(), (true, false, true));

        editor.set_optimize_running(true);
        optimize.set_run_state(OptimizeRunState::Running);
        pump(0);
        assert_eq!(seen(), (true, false, false));

        editor.set_optimize_running(false);
        optimize.set_run_state(OptimizeRunState::Found);
        pump(600);
        assert_eq!(seen(), (true, false, true));

        click(&find(&ui, AccessibleRole::Button, "Hide details"));
        pump(0);
        assert_eq!(seen(), (false, true, false));
    });
}
