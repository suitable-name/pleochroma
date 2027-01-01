//! The command bar: who owns the hint line, its buttons' keys and reasons, and Deep Solve.

use pleochroma_cut_ui_units::{
    AccessibleRole, BarButtonUnit, Calls, CommandModel, EditorCommandBarUnit, EditorModel,
    ControlRules, CuttingModeModel, EditorTierItem, ElementHandle, HoverHint, PreferencesModel,
    ProblemBannerState, SolveGroupUnit, SolverState, VerdictModel, VerdictReasonData, click,
    click_at,
    exists, exists_id, find, find_id, focus_path, holds_focus, keys, on_ui_thread, pump,
};
use slint::{
    ComponentHandle, LogicalPosition, ModelRc, SharedString, VecModel, platform::WindowEvent,
};

use crate::commands::answer_commands;

/// The element id of the card under the bar that shows the hint line.
const CARD: &str = "EditorCommandBar::hint_card";

const NO_FIGURES: &str =
    "Deep Solve needs this design's printed proportions. Enter the figures from its published source.";
const WAIT: &str = "Wait for Optimize to finish.";
const DEEP_HINT: &str = "Deep Solve: a slow check of the solved stone against the proportions \
                         printed for this design. It never changes the design. See the glossary.";

/// Moves the pointer onto the middle of `element`.
fn point_at<C: ComponentHandle>(ui: &C, element: &ElementHandle) {
    let origin = element.absolute_position();
    let size = element.size();
    let position = LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    pump(0);
}

/// Moves the pointer out of the window, which closes the open tooltip: Tab would start in it
/// while nothing holds the keyboard.
pub(super) fn point_away<C: ComponentHandle>(ui: &C) {
    ui.window().dispatch_event(WindowEvent::PointerExited);
    pump(0);
}

fn button<C: ComponentHandle>(ui: &C, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::Button, label)
}

/// The owner of the hint line and its text.
fn line(ui: &BarButtonUnit) -> (String, String) {
    let hint = ui.global::<HoverHint>();
    (hint.get_owner().to_string(), hint.get_text().to_string())
}

fn pair(owner: &str, text: &str) -> (String, String) {
    (owner.to_owned(), text.to_owned())
}

#[test]
fn only_its_owner_clears_the_hint_line() {
    on_ui_thread(|| {
        let ui = BarButtonUnit::new().expect("the unit is built");
        let hint = ui.global::<HoverHint>();
        hint.invoke_show("A".into(), "one".into());
        assert_eq!(line(&ui), pair("A", "one"));
        hint.invoke_clear("B".into());
        assert_eq!(line(&ui), pair("A", "one"));
        hint.invoke_show("B".into(), "two".into());
        assert_eq!(line(&ui), pair("B", "two"));
        hint.invoke_clear("A".into());
        assert_eq!(line(&ui), pair("B", "two"));
        hint.invoke_clear("B".into());
        assert_eq!(line(&ui), pair("", ""));
    });
}

#[test]
fn a_bar_button_owns_the_hint_line_while_the_pointer_is_on_it() {
    on_ui_thread(|| {
        let ui = BarButtonUnit::new().expect("the unit is built");
        ui.set_first_hint("Undo: Add tier. (Ctrl+Z)".into());
        pump(0);

        point_at(&ui, &button(&ui, "Undo"));
        assert_eq!(line(&ui), pair("Undo", "Undo: Add tier. (Ctrl+Z)"));

        ui.set_first_hint("Undo the last edit. (Ctrl+Z)".into());
        pump(0);
        assert_eq!(line(&ui), pair("Undo", "Undo the last edit. (Ctrl+Z)"));

        // The label, not the drawn text, names the owner.
        point_at(&ui, &button(&ui, "Tilt Batch..."));
        assert_eq!(line(&ui), pair("Tilt Batch...", "Works the curves out."));

        ui.set_first_hint("Another hint.".into());
        pump(0);
        assert_eq!(line(&ui), pair("Tilt Batch...", "Works the curves out."));

        point_at(&ui, &button(&ui, "Undo"));
        ui.set_first_enabled(false);
        pump(0);
        assert_eq!(line(&ui), pair("", ""));

        ui.set_first_enabled(true);
        pump(0);
        point_at(&ui, &button(&ui, "Tilt Batch..."));
        point_away(&ui);
        assert_eq!(line(&ui), pair("", ""));
    });
}

/// Presses Tab until the element `id` holds the keyboard.
fn tab_to<C: ComponentHandle>(ui: &C, id: &str) {
    for _ in 0..12 {
        if holds_focus(ui, id) {
            return;
        }
        keys(ui, "Tab");
    }
    panic!("{id} never held the keyboard: {:?}", focus_path(ui));
}

#[test]
fn a_bar_button_answers_its_keys_and_greys_out_with_a_reason() {
    on_ui_thread(|| {
        let ui = BarButtonUnit::new().expect("the unit is built");
        ui.set_first_hint("Undo the last edit.".into());
        let firsts = Calls::<()>::default();
        let sink = firsts.sink();
        ui.on_first_pressed(move || sink(()));
        let seconds = Calls::<()>::default();
        let sink = seconds.sink();
        ui.on_second_pressed(move || sink(()));

        tab_to(&ui, "BarButtonUnit::second");
        for key in ["Space", "Return", "Down", "A"] {
            keys(&ui, key);
        }
        assert_eq!(seconds.take().len(), 3);

        tab_to(&ui, "BarButtonUnit::first");
        keys(&ui, "Down");
        assert_eq!(firsts.take(), [] as [(); 0]);

        click(&button(&ui, "Tilt Batch..."));
        assert_eq!(seconds.take().len(), 1);
        assert!(holds_focus(&ui, "BarButtonUnit::first"), "{:?}", focus_path(&ui));

        let described = || {
            button(&ui, "Undo")
                .accessible_description()
                .map_or_default(|text| text.to_string())
        };
        assert_eq!(described(), "Undo the last edit.");
        ui.set_first_reason("Nothing to undo.".into());
        ui.set_first_enabled(false);
        pump(0);
        assert_eq!(described(), "Nothing to undo.");
    });
}

#[test]
fn a_warning_on_the_file_button_changes_its_words_and_not_its_width() {
    on_ui_thread(|| {
        const PLAIN: &str = "File: open and save.";
        const WARNING: &str = "The stone is not closed.";
        const WARNED: &str = "File: open and save. The stone is not closed.";
        let ui = BarButtonUnit::new().expect("the unit is built");
        let size = || {
            let size = button(&ui, "File").size();
            (size.width, size.height)
        };
        let described = || {
            button(&ui, "File")
                .accessible_description()
                .map_or_default(|text| text.to_string())
        };
        pump(0);
        let first = size();
        let same = |now: (f32, f32)| (now.0 - first.0).abs() < 0.01 && (now.1 - first.1).abs() < 0.01;

        for filled in [true, false] {
            ui.set_third_filled(filled);
            ui.set_warning(SharedString::new());
            pump(0);
            assert!(same(size()), "filled {filled}: {:?}", size());
            assert_eq!(described(), PLAIN);
            ui.set_warning(WARNING.into());
            pump(0);
            assert!(same(size()), "filled {filled}: {:?}", size());
            assert_eq!(described(), WARNED);
        }

        ui.set_third_reason("Locked.".into());
        ui.set_third_enabled(false);
        pump(0);
        assert_eq!(described(), "Locked. The stone is not closed.");

        ui.set_third_enabled(true);
        pump(0);
        point_at(&ui, &button(&ui, "File"));
        assert_eq!(line(&ui), pair("File", WARNED));
        ui.set_warning("Two tiers miss.".into());
        pump(0);
        assert_eq!(line(&ui), pair("File", "File: open and save. Two tiers miss."));
    });
}

fn bar() -> EditorCommandBarUnit {
    let ui = EditorCommandBarUnit::new().expect("the unit is built");
    answer_commands(&ui, &[]);
    pump(0);
    ui
}

fn owner_and_text(ui: &EditorCommandBarUnit) -> (String, String) {
    let hint = ui.global::<HoverHint>();
    (hint.get_owner().to_string(), hint.get_text().to_string())
}

#[test]
fn the_hint_line_follows_the_state_and_goes_with_the_pointer() {
    on_ui_thread(|| {
        let ui = bar();
        let editor = ui.global::<EditorModel>();
        assert!(!exists_id(&ui, CARD));

        editor.set_solve_state(SolverState::Stale);
        pump(0);
        point_at(&ui, &button(&ui, "Solve"));
        let (owner, text) = owner_and_text(&ui);
        assert_eq!(owner, "Solve");
        assert!(text.contains("changed since the last solve"), "{text}");
        assert!(exists_id(&ui, CARD));

        editor.set_solve_state(SolverState::Solved);
        pump(0);
        let (_, text) = owner_and_text(&ui);
        assert!(text.contains("match the design as it is now"), "{text}");

        point_away(&ui);
        assert_eq!(owner_and_text(&ui), pair("", ""));
        assert!(!exists_id(&ui, CARD));

        point_at(&ui, &button(&ui, "Deep Solve"));
        assert_eq!(owner_and_text(&ui).0, "Deep Solve");
        editor.set_deep_solve_running(true);
        pump(50);
        let (_, text) = owner_and_text(&ui);
        assert!(!text.contains("a slow check"), "{text}");

        point_at(&ui, &button(&ui, "Tilt Chart"));
        assert_eq!(owner_and_text(&ui).0, "Tilt Chart");
        ui.global::<PreferencesModel>().set_simple_mode(true);
        pump(0);
        assert_eq!(owner_and_text(&ui), pair("", ""));

        point_at(&ui, &button(&ui, "File"));
        assert_eq!(owner_and_text(&ui).0, "File");
    });
}

#[test]
fn deep_solve_says_why_it_is_greyed_out() {
    on_ui_thread(|| {
        let ui = EditorCommandBarUnit::new().expect("the unit is built");
        let runs = Calls::<SharedString>::default();
        ui.global::<CommandModel>().on_run(runs.sink());
        let deep = || {
            let element = button(&ui, "Deep Solve");
            (
                element.accessible_enabled(),
                element
                    .accessible_description()
                    .map_or_default(|text| text.to_string()),
            )
        };

        answer_commands(&ui, &[("solve.deep", NO_FIGURES)]);
        pump(0);
        assert_eq!(deep(), (Some(false), NO_FIGURES.to_owned()));
        click(&button(&ui, "Deep Solve"));
        button(&ui, "Deep Solve").invoke_accessible_default_action();
        pump(0);
        assert_eq!(runs.take(), [] as [slint::SharedString; 0]);

        answer_commands(&ui, &[("solve.deep", WAIT)]);
        pump(0);
        assert_eq!(deep(), (Some(false), WAIT.to_owned()));

        answer_commands(&ui, &[]);
        pump(600);
        assert_eq!(deep(), (Some(true), DEEP_HINT.to_owned()));
        click(&button(&ui, "Deep Solve"));
        assert_eq!(runs.take(), [SharedString::from("solve.deep")]);
    });
}

/// Gives the unit a verdict of `level` with `reasons` reasons, and `warnings` manufacturability
/// warnings.
fn set_checks(ui: &EditorCommandBarUnit, level: i32, reasons: usize, warnings: usize) {
    let reason = VerdictReasonData {
        level: 1,
        text: "Too steep.".into(),
        tier: -1,
        fix_label: SharedString::new(),
        fix_hint: SharedString::new(),
    };
    let verdict = ui.global::<VerdictModel>();
    verdict.set_level(level);
    verdict.set_reasons(ModelRc::new(VecModel::from(vec![reason; reasons])));
    ui.global::<EditorModel>()
        .set_manufacturability_warnings(ModelRc::new(VecModel::from(vec![
            SharedString::from(
                "A warning"
            );
            warnings
        ])));
    pump(0);
}

/// What the Solve button tells a screen reader.
fn solve_said(ui: &EditorCommandBarUnit) -> String {
    button(ui, "Solve")
        .accessible_description()
        .map_or_default(|text| text.to_string())
}

#[test]
fn the_solve_hint_names_the_check_count_only_when_it_is_there() {
    const UNCHANGED: &str = "The tier table and the picture match the design as it is now.";
    on_ui_thread(|| {
        let ui = bar();
        let editor = ui.global::<EditorModel>();
        editor.set_solve_state(SolverState::Solved);
        for (level, reasons, warnings, count_button, said) in [
            (
                -1,
                0,
                2,
                false,
                "Solved, with 2 checks to look at. Details in the status strip lists them. \
                 Press here to solve again. (F5)",
            ),
            (
                0,
                0,
                1,
                false,
                "Solved, with 1 check to look at. Details in the status strip lists them. \
                 Press here to solve again. (F5)",
            ),
            (
                1,
                1,
                2,
                true,
                "Solved, with 1 check to look at. Press the check count for the reasons, or \
                 here to solve again. (F5)",
            ),
            (1, 0, 2, false, UNCHANGED),
            (0, 0, 0, false, UNCHANGED),
        ] {
            set_checks(&ui, level, reasons, warnings);
            let row = format!("{level}, {reasons}, {warnings}");
            assert!(solve_said(&ui).contains(said), "{row}: {}", solve_said(&ui));
            assert_eq!(exists(&ui, "Design Checks"), count_button, "{row}");
        }

        set_checks(&ui, -1, 0, 2);
        for (state, said) in [
            (SolverState::Stale, "The design changed since the last solve"),
            (SolverState::Failed, "did not give a valid stone"),
        ] {
            editor.set_solve_state(state);
            pump(0);
            assert!(solve_said(&ui).contains(said), "{state:?}: {}", solve_said(&ui));
        }
    });
}

#[test]
fn a_press_on_the_check_count_opens_the_reasons_and_does_not_solve() {
    on_ui_thread(|| {
        let ui = bar();
        let runs = Calls::<SharedString>::default();
        ui.global::<CommandModel>().on_run(runs.sink());
        ui.global::<EditorModel>().set_solve_state(SolverState::Solved);
        set_checks(&ui, 1, 1, 0);
        let opened = ui.global::<VerdictModel>().get_open_pulse();

        click(&button(&ui, "Design Checks"));
        pump(600);
        point_away(&ui);
        tab_to(&ui, "SolveState::chip_press");
        keys(&ui, "Space");
        button(&ui, "Design Checks").invoke_accessible_default_action();
        pump(600);
        assert_eq!(ui.global::<VerdictModel>().get_open_pulse(), opened + 3);
        assert_eq!(runs.take(), [] as [slint::SharedString; 0]);

        // On the state word. The test font is 1 em per character, so the check chip is wide
        // enough to cover the middle of the button.
        let solve = button(&ui, "Solve");
        let origin = solve.absolute_position();
        click_at(&ui, origin.x + 20.0, origin.y + solve.size().height / 2.0);
        assert_eq!(runs.take(), [SharedString::from("solve.run")]);
    });
}

#[test]
fn the_solve_hint_names_no_number_of_tiers() {
    const START: &str = "Recompute every tier's depth and validate the design. A solve that can \
                         take longer than a moment runs in the background. ";
    on_ui_thread(|| {
        let ui = bar();
        let editor = ui.global::<EditorModel>();
        editor.set_solve_state(SolverState::Stale);
        pump(0);
        point_at(&ui, &button(&ui, "Solve"));
        for (state, said) in [
            (SolverState::Stale, "changed since the last solve"),
            (SolverState::Solved, "match the design as it is now"),
        ] {
            editor.set_solve_state(state);
            pump(0);
            let (_, text) = owner_and_text(&ui);
            assert!(text.starts_with(START), "{state:?}: {text}");
            assert!(!text.contains("16"), "{state:?}: {text}");
            assert!(text[START.len()..].contains(said), "{state:?}: {text}");
        }
    });
}

/// What the Solve button of the group alone tells a screen reader.
fn group_said(ui: &SolveGroupUnit) -> String {
    button(ui, "Solve")
        .accessible_description()
        .map_or_default(|text| text.to_string())
}

#[test]
fn the_solve_button_and_the_banner_follow_the_state() {
    const MATCHES: &str = "The tier table and the picture match";
    const REASON: &str =
        "This design does not solve yet. Fix the problem shown in the status bar first.";
    on_ui_thread(|| {
        let ui = SolveGroupUnit::new().expect("the unit is built");
        answer_commands(&ui, &[]);
        let editor = ui.global::<EditorModel>();
        editor.set_has_design(true);
        editor.set_enabled(true);
        editor.set_tiers(ModelRc::new(VecModel::from(vec![EditorTierItem::default()])));
        let banner = ui.global::<ProblemBannerState>();
        let cutting = ui.global::<CuttingModeModel>();
        for (state, start, failed) in [
            (SolverState::Solved, MATCHES, false),
            (SolverState::Solving, MATCHES, false),
            (SolverState::Stale, "The design changed since the last solve", false),
            (SolverState::Failed, "The last solve did not give a valid stone", true),
        ] {
            editor.set_solve_state(state);
            pump(0);
            let said = group_said(&ui);
            assert!(said.starts_with(start), "{state:?}: {said}");
            assert_eq!(banner.get_shown(), failed, "{state:?}");
            let reason = if failed { REASON } else { "" };
            assert_eq!(cutting.invoke_unavailable_reason(), reason, "{state:?}");
        }

        editor.set_solve_running(true);
        pump(0);
        assert!(!banner.get_shown(), "not while a solve runs");
        editor.set_solve_running(false);

        let verdict = ui.global::<VerdictModel>();
        verdict.set_level(2);
        verdict.set_reasons(ModelRc::new(VecModel::from(vec![VerdictReasonData {
            level: 2,
            text: "The solid is open.".into(),
            tier: -1,
            fix_label: SharedString::new(),
            fix_hint: SharedString::new(),
        }])));
        editor.set_status_text("No stone.".into());
        pump(0);
        assert_eq!(banner.get_words(), "No stone.");
        editor.set_solve_state(SolverState::Solved);
        pump(0);
        assert_eq!(banner.get_words(), "The solid is open.");
    });
}

#[test]
fn the_partner_list_shows_at_most_five_rows() {
    on_ui_thread(|| {
        let ui = SolveGroupUnit::new().expect("the unit is built");
        let rules = ui.global::<ControlRules>();
        assert_eq!(rules.invoke_partner_rows_shown(), 5);
        for (count, height) in [(0, 0.0), (4, 104.0), (5, 130.0), (6, 130.0), (12, 130.0)] {
            let got = rules.invoke_partner_list_height(count);
            assert!((got - height).abs() < 0.01, "{count}: {got}");
        }
        let scrolled = rules.invoke_partner_scroll_y(11, 0.0, 12);
        assert!((scrolled + 182.0).abs() < 0.01, "{scrolled}");
    });
}

#[test]
fn the_bar_shows_the_names_its_panel_has_room_for() {
    on_ui_thread(|| {
        let ui = bar();
        let editor = ui.global::<EditorModel>();
        // The room of the bar, a stored panel width that must not count, and the words shown.
        for (available, stored, deep, batch) in [
            (815.0, 1000.0, false, false),
            (816.0, 1000.0, true, false),
            (965.0, 1000.0, true, false),
            (966.0, 1000.0, true, true),
            (816.0, 600.0, true, false),
            (966.0, 600.0, true, true),
        ] {
            editor.set_dock_width(stored);
            ui.set_available(available);
            pump(50);
            let deep_width = button(&ui, "Deep Solve").size().width;
            assert_eq!(deep_width > 40.0, deep, "{available}: {deep_width}");
            // The spoken name finds the button at every width, including when it draws only an icon.
            let batch_width = button(&ui, "Tilt Batch...").size().width;
            assert_eq!(batch_width > 40.0, batch, "{available}: {batch_width}");
        }
    });
}

#[test]
fn the_deep_solve_place_keeps_its_width() {
    on_ui_thread(|| {
        let ui = bar();
        let editor = ui.global::<EditorModel>();
        // The width of the button in the place, where Retarget starts and the width of the bar.
        let read = |place: &str| {
            [
                button(&ui, place).size().width,
                button(&ui, "Retarget...").absolute_position().x,
                find_id(&ui, "EditorCommandBarUnit::bar").size().width,
            ]
        };
        for available in [1300.0, 700.0] {
            ui.set_available(available);
            pump(50);
            let before = read("Deep Solve");
            editor.set_deep_solve_running(true);
            pump(50);
            let running = read("Cancel Deep Solve");
            editor.set_deep_solve_running(false);
            pump(50);
            let after = read("Deep Solve");
            for now in [running, after] {
                let same = before.iter().zip(now).all(|(a, b)| (a - b).abs() < 0.5);
                assert!(same, "{available}: {before:?} and {now:?}");
            }
        }
    });
}

#[test]
fn the_cancel_of_deep_solve_is_drawn_short_and_spoken_whole() {
    on_ui_thread(|| {
        let ui = bar();
        let cancels = Calls::<()>::default();
        let sink = cancels.sink();
        let editor = ui.global::<EditorModel>();
        editor.on_deep_solve_cancel(move || sink(()));
        editor.set_deep_solve_running(true);
        pump(50);
        for simple in [false, true] {
            ui.global::<PreferencesModel>().set_simple_mode(simple);
            pump(600);
            assert!(exists(&ui, "Cancel"), "simple {simple}");
            click(&button(&ui, "Cancel Deep Solve"));
            assert_eq!(cancels.take().len(), 1, "simple {simple}");
        }
    });
}

#[test]
fn a_running_solve_is_cancelled_by_the_name_on_the_button() {
    on_ui_thread(|| {
        let ui = bar();
        let cancels = Calls::<()>::default();
        let sink = cancels.sink();
        let editor = ui.global::<EditorModel>();
        editor.on_solve_cancel(move || sink(()));
        editor.set_solve_running(true);
        pump(50);
        let described = |label: &str| {
            button(&ui, label)
                .accessible_description()
                .map_or_default(|text| text.to_string())
        };
        let solve = described("Solve");
        assert!(
            solve.contains("A solve is running. Press Cancel to stop it and discard its result."),
            "{solve}"
        );
        assert!(!exists(&ui, "Abandon Solve"));
        let chevron = described("Auto-Solve");
        assert!(chevron.ends_with("or cancel a running solve."), "{chevron}");

        click(&button(&ui, "Cancel Solve"));
        pump(600);
        point_away(&ui);
        tab_to(&ui, "SolveState::cancel_press");
        keys(&ui, "Space");
        button(&ui, "Cancel Solve").invoke_accessible_default_action();
        pump(0);
        assert_eq!(cancels.take().len(), 3);
    });
}
